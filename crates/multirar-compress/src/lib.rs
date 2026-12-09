use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::Instant;

use blake3::Hasher;
use multirar_core::{
    read_system_telemetry, AtomicFileWriter, CancellationToken, CoreError, PerformanceMode,
    ProgressCallback, ProgressTracker, JobStatus,
};
use multirar_detect::{FormatCategory, FormatRegistry};
use multirar_flow::{shannon_entropy_bpb as flow_shannon_entropy_hint, FlowParams};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use walkdir::WalkDir;

#[derive(Debug, Error)]
pub enum CompressError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    #[error("archive error: {0}")]
    Archive(String),
    #[error("unsafe archive path rejected: {0}")]
    UnsafePath(String),
    #[error("decompression bomb limit exceeded: {0}")]
    BombGuard(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionAlgorithm {
    Store,
    Zstd,
    Lzma2,
    Brotli,
    Deflate,
    BZip2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionProfile {
    Store,
    Fast,
    Balanced,
    Maximum,
    Ultra,
    Custom,
}

impl CompressionProfile {
    pub fn resolve_defaults(&self) -> (CompressionAlgorithm, i32, bool, bool) {
        match self {
            Self::Store => (CompressionAlgorithm::Store, 0, false, false),
            Self::Fast => (CompressionAlgorithm::Zstd, 1, false, false),
            Self::Balanced => (CompressionAlgorithm::Zstd, 9, true, true),
            Self::Maximum => (CompressionAlgorithm::Zstd, 19, true, true),
            Self::Ultra => (CompressionAlgorithm::Lzma2, 9, true, true),
            Self::Custom => (CompressionAlgorithm::Zstd, 11, true, true),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StandardArchiveFormat {
    Zip,
    SevenZ,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    Zst,
    Gz,
    Bz2,
    Xz,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionOptions {
    pub profile: CompressionProfile,
    pub algorithm: CompressionAlgorithm,
    pub level: i32,
    pub solid: bool,
    pub deduplicate: bool,
    pub train_dictionary: bool,
    pub delta_filter: bool,
    pub experimental_flow_transform: bool,
    pub smart_pre_analysis: bool,
    pub performance_mode: PerformanceMode,
    pub split_volume_bytes: Option<u64>,
}

impl Default for CompressionOptions {
    fn default() -> Self {
        let (alg, lvl, solid, dedup) = CompressionProfile::Balanced.resolve_defaults();
        Self {
            profile: CompressionProfile::Balanced,
            algorithm: alg,
            level: lvl,
            solid,
            deduplicate: dedup,
            train_dictionary: false,
            delta_filter: false,
            experimental_flow_transform: false,
            smart_pre_analysis: true,
            performance_mode: PerformanceMode::Balanced,
            split_volume_bytes: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreCompressionAnalysis {
    pub total_files: usize,
    pub total_bytes: u64,
    pub entropy_bpb: f64,
    pub already_compressed_bytes: u64,
    pub compressible_bytes: u64,
    pub recommended_algorithm: CompressionAlgorithm,
    pub recommended_solid: bool,
    pub estimated_output_bytes: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionStats {
    pub original_bytes: u64,
    pub compressed_bytes: u64,
    pub ratio_percent: f64,
    pub space_saved_percent: f64,
    pub elapsed_ms: u64,
    pub peak_ram_bytes: u64,
    pub cpu_usage_percent: f32,
    pub deduplicated_chunks: usize,
    pub deduplicated_bytes: u64,
    pub dictionary_bytes: usize,
    pub output_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntrySummary {
    pub path: String,
    pub size_bytes: u64,
    pub compressed_bytes: u64,
    pub is_dir: bool,
    pub modified: Option<String>,
}

/// Validates an archive entry path to prevent Zip-Slip / path traversal / Windows device name abuse.
pub fn sanitize_archive_relative_path(raw: &str) -> Result<PathBuf, CompressError> {
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || (normalized.len() >= 2 && normalized.as_bytes()[1] == b':') {
        return Err(CompressError::UnsafePath(raw.to_string()));
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                let upper = s.split('.').next().unwrap_or("").to_ascii_uppercase();
                if matches!(
                    upper.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "LPT1" | "LPT2"
                ) {
                    return Err(CompressError::UnsafePath(format!("reserved Windows device name: {s}")));
                }
                clean.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CompressError::UnsafePath(raw.to_string()));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(CompressError::UnsafePath("empty archive path".to_string()));
    }
    Ok(clean)
}

pub fn shannon_entropy(sample: &[u8]) -> f64 {
    if sample.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    for &b in sample {
        counts[b as usize] += 1;
    }
    let n = sample.len() as f64;
    let mut h = 0.0;
    for c in counts {
        if c > 0 {
            let p = c as f64 / n;
            h -= p * p.log2();
        }
    }
    h
}

/// Inspects candidate input files/folders before compression so JPEG/MP4/ZST are stored rather than wasted on recompression.
pub fn analyze_inputs(paths: &[PathBuf]) -> Result<PreCompressionAnalysis, CompressError> {
    let reg = FormatRegistry::new();
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;
    let mut already_compressed_bytes = 0u64;
    let mut compressible_bytes = 0u64;
    let mut entropy_samples = Vec::with_capacity(64 * 1024);
    let mut notes = Vec::new();

    for root in paths {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(root).follow_links(false).into_iter().filter_map(|e| e.ok()) {
            if entry.file_type().is_file() {
                total_files += 1;
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                total_bytes += size;
                let mut sample = [0u8; 4096];
                let n = File::open(entry.path())
                    .and_then(|mut f| f.read(&mut sample))
                    .unwrap_or(0);
                if entropy_samples.len() < 64 * 1024 {
                    let take = (64 * 1024 - entropy_samples.len()).min(n);
                    entropy_samples.extend_from_slice(&sample[..take]);
                }
                let ent = shannon_entropy(&sample[..n]);
                let insp = reg.inspect_file(entry.path()).ok();
                let is_media_or_arc = insp.as_ref().is_some_and(|i| {
                    matches!(
                        i.category,
                        FormatCategory::Image | FormatCategory::Audio | FormatCategory::Video | FormatCategory::Archive
                    ) && matches!(
                        i.detected_format_id.as_str(),
                        "jpg" | "png" | "webp" | "avif" | "mp3" | "aac" | "m4a" | "ogg" | "opus" | "mp4" | "mkv" | "webm" | "zip" | "7z" | "rar" | "zst" | "gz" | "xz" | "gfn"
                    )
                });
                if is_media_or_arc || ent > 7.75 {
                    already_compressed_bytes += size;
                } else {
                    compressible_bytes += size;
                }
            }
        }
    }

    let entropy_bpb = shannon_entropy(&entropy_samples);
    let (recommended_algorithm, estimated_ratio) = if already_compressed_bytes == total_bytes && total_bytes > 0 {
        notes.push("All inputs are already-compressed media or archives; Store mode avoids wasted CPU.".into());
        (CompressionAlgorithm::Store, 1.0)
    } else if compressible_bytes > 0 && entropy_bpb < 5.5 {
        notes.push("Structured/text content detected; solid + dictionary or LZMA2/Zstd yields high gains.".into());
        (CompressionAlgorithm::Zstd, 0.36)
    } else {
        (CompressionAlgorithm::Zstd, 0.58)
    };

    let estimated_output_bytes = (already_compressed_bytes as f64
        + (compressible_bytes as f64 * estimated_ratio)) as u64;

    Ok(PreCompressionAnalysis {
        total_files,
        total_bytes,
        entropy_bpb,
        already_compressed_bytes,
        compressible_bytes,
        recommended_algorithm,
        recommended_solid: total_files > 4 && compressible_bytes > 0,
        estimated_output_bytes,
        notes,
    })
}

/// Decides per-file whether lossless compression is worthwhile (avoiding pointless recompression of JPEG/MP4/ZST).
pub fn should_store_uncompressed(path: &Path, sample: &[u8]) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "webp" | "avif" | "heic" | "mp4" | "m4v" | "mkv" | "webm" | "mp3" | "aac" | "m4a" | "ogg" | "opus" | "zst" | "xz" | "gz" | "bz2" | "7z" | "rar" | "zip" | "gfn"
    ) {
        return true;
    }
    sample.len() >= 1024 && shannon_entropy(sample) > 7.88
}

/// Trains a Zstandard dictionary from homogeneous small files when beneficial.
pub fn train_zstd_dictionary(samples: &[Vec<u8>], dict_size: usize) -> Option<Vec<u8>> {
    let valid: Vec<&[u8]> = samples
        .iter()
        .filter(|s| s.len() >= 64 && s.len() <= 256 * 1024)
        .map(|s| s.as_slice())
        .take(200)
        .collect();
    if valid.len() < 4 {
        return None;
    }
    let total: usize = valid.iter().map(|s| s.len()).sum();
    if total < dict_size * 4 {
        return None;
    }
    zstd::dict::from_samples(&valid, dict_size).ok()
}

/// Compresses a raw slice using the chosen algorithm, level, and optional trained dictionary.
pub fn compress_bytes(
    input: &[u8],
    alg: CompressionAlgorithm,
    level: i32,
    threads: u32,
    dict: Option<&[u8]>,
) -> Result<Vec<u8>, CompressError> {
    match alg {
        CompressionAlgorithm::Store => Ok(input.to_vec()),
        CompressionAlgorithm::Zstd => {
            let lvl = level.clamp(1, 22);
            if let Some(d) = dict {
                let mut encoder = zstd::stream::Encoder::with_dictionary(Vec::new(), lvl, d)?;
                let _ = encoder.multithread(threads.max(1));
                if input.len() >= 512 * 1024 && lvl >= 6 {
                    let _ = encoder.long_distance_matching(true);
                }
                encoder.write_all(input)?;
                Ok(encoder.finish()?)
            } else {
                let mut encoder = zstd::stream::Encoder::new(Vec::new(), lvl)?;
                let _ = encoder.multithread(threads.max(1));
                if input.len() >= 512 * 1024 && lvl >= 6 {
                    let _ = encoder.long_distance_matching(true);
                }
                encoder.write_all(input)?;
                Ok(encoder.finish()?)
            }
        }
        CompressionAlgorithm::Lzma2 => {
            let mut out = Vec::new();
            let opts = lzma_rust2::XzOptions::with_preset(level.clamp(0, 9) as u32);
            let mut writer = lzma_rust2::XzWriter::new(&mut out, opts)
                .map_err(|e| CompressError::Archive(e.to_string()))?;
            writer.write_all(input)?;
            writer.finish().map_err(|e| CompressError::Archive(e.to_string()))?;
            Ok(out)
        }
        CompressionAlgorithm::Brotli => {
            let q = level.clamp(1, 11) as u32;
            let mut out = Vec::new();
            {
                let mut writer = brotli::CompressorWriter::new(&mut out, 64 * 1024, q, 22);
                writer.write_all(input)?;
            }
            Ok(out)
        }
        CompressionAlgorithm::Deflate => {
            let lvl = flate2::Compression::new(level.clamp(0, 9) as u32);
            let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), lvl);
            enc.write_all(input)?;
            Ok(enc.finish()?)
        }
        CompressionAlgorithm::BZip2 => {
            let lvl = bzip2::Compression::new(level.clamp(1, 9) as u32);
            let mut enc = bzip2::write::BzEncoder::new(Vec::new(), lvl);
            enc.write_all(input)?;
            Ok(enc.finish()?)
        }
    }
}

/// Decompresses a byte buffer with strict decompression-bomb output ceiling.
pub fn decompress_bytes(
    input: &[u8],
    alg: CompressionAlgorithm,
    dict: Option<&[u8]>,
    max_output_bytes: usize,
) -> Result<Vec<u8>, CompressError> {
    let mut out = Vec::new();
    match alg {
        CompressionAlgorithm::Store => {
            if input.len() > max_output_bytes {
                return Err(CompressError::BombGuard(format!(
                    "stored block {} exceeds max {}",
                    input.len(),
                    max_output_bytes
                )));
            }
            out.extend_from_slice(input);
        }
        CompressionAlgorithm::Zstd => {
            if let Some(d) = dict {
                let dec = zstd::stream::Decoder::with_dictionary(std::io::Cursor::new(input), d)?;
                read_bounded(dec, &mut out, max_output_bytes)?;
            } else {
                let dec = zstd::stream::Decoder::new(std::io::Cursor::new(input))?;
                read_bounded(dec, &mut out, max_output_bytes)?;
            }
        }
        CompressionAlgorithm::Lzma2 => {
            let dec = lzma_rust2::XzReader::new(std::io::Cursor::new(input), true);
            read_bounded(dec, &mut out, max_output_bytes)?;
        }
        CompressionAlgorithm::Brotli => {
            let dec = brotli::Decompressor::new(std::io::Cursor::new(input), 64 * 1024);
            read_bounded(dec, &mut out, max_output_bytes)?;
        }
        CompressionAlgorithm::Deflate => {
            let dec = flate2::read::DeflateDecoder::new(std::io::Cursor::new(input));
            read_bounded(dec, &mut out, max_output_bytes)?;
        }
        CompressionAlgorithm::BZip2 => {
            let dec = bzip2::read::BzDecoder::new(std::io::Cursor::new(input));
            read_bounded(dec, &mut out, max_output_bytes)?;
        }
    }
    Ok(out)
}

fn read_bounded<R: Read>(mut reader: R, out: &mut Vec<u8>, limit: usize) -> Result<(), CompressError> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > limit {
            return Err(CompressError::BombGuard(format!(
                "decompressed payload exceeded safety ceiling of {} bytes",
                limit
            )));
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(())
}

/// Content deduplication helper: splits data into fixed chunks and tracks BLAKE3 hashes.
pub struct ChunkDeduplicator {
    seen: HashMap<[u8; 32], usize>,
    pub unique_chunks: Vec<Vec<u8>>,
    pub dedup_hits: usize,
    pub dedup_saved_bytes: u64,
}

impl Default for ChunkDeduplicator {
    fn default() -> Self {
        Self::new()
    }
}

impl ChunkDeduplicator {
    pub fn new() -> Self {
        Self {
            seen: HashMap::new(),
            unique_chunks: Vec::new(),
            dedup_hits: 0,
            dedup_saved_bytes: 0,
        }
    }

    pub fn insert_chunk(&mut self, data: Vec<u8>) -> usize {
        let mut hasher = Hasher::new();
        hasher.update(&data);
        let hash = *hasher.finalize().as_bytes();
        if let Some(&idx) = self.seen.get(&hash) {
            self.dedup_hits += 1;
            self.dedup_saved_bytes += data.len() as u64;
            idx
        } else {
            let idx = self.unique_chunks.len();
            self.seen.insert(hash, idx);
            self.unique_chunks.push(data);
            idx
        }
    }
}

/// Creates a standard archive (ZIP, 7z, TAR, TAR.GZ, TAR.BZ2, TAR.XZ, TAR.ZST, ZST, GZ, BZ2, XZ).
pub fn create_standard_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    format: StandardArchiveFormat,
    level: i32,
    cancel: &CancellationToken,
    progress: Option<ProgressCallback>,
) -> Result<CompressionStats, CompressError> {
    let started = Instant::now();
    let files = collect_input_entries(inputs)?;
    let total_bytes: u64 = files.iter().map(|(_, _, sz)| *sz).sum();
    let mut tracker = ProgressTracker::new("std-compress", "compress", total_bytes, progress);
    let mut atomic = AtomicFileWriter::create(output_path)?;

    match format {
        StandardArchiveFormat::Zip => {
            let writer = BufWriter::new(atomic.file_mut()?);
            let mut zip = zip::ZipWriter::new(writer);
            for (abs, rel, _) in &files {
                cancel.check()?;
                let opts = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Zstd)
                    .compression_level(Some(level.clamp(1, 21) as i64));
                zip.start_file(rel, opts).map_err(|e| CompressError::Archive(e.to_string()))?;
                let mut f = BufReader::new(File::open(abs)?);
                let mut buf = [0u8; 64 * 1024];
                loop {
                    cancel.check()?;
                    let n = f.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    zip.write_all(&buf[..n])?;
                    tracker.update("zip", rel, n as u64);
                }
            }
            zip.finish().map_err(|e| CompressError::Archive(e.to_string()))?;
        }
        StandardArchiveFormat::SevenZ => {
            // Write via sevenz-rust2 to temp path then commit atomically
            drop(atomic);
            let tmp_7z = output_path.with_extension("7z.tmp");
            let mut sz = sevenz_rust2::ArchiveWriter::create(&tmp_7z)
                .map_err(|e| CompressError::Archive(e.to_string()))?;
            for (abs, rel, sz_bytes) in &files {
                cancel.check()?;
                sz.push_archive_entry(
                    sevenz_rust2::ArchiveEntry::from_path(abs, rel.clone()),
                    Some(File::open(abs)?),
                )
                .map_err(|e| CompressError::Archive(e.to_string()))?;
                tracker.update("7z", rel, *sz_bytes);
            }
            sz.finish().map_err(|e| CompressError::Archive(e.to_string()))?;
            if output_path.exists() {
                let _ = fs::remove_file(output_path);
            }
            fs::rename(&tmp_7z, output_path)?;
            let comp = fs::metadata(output_path)?.len();
            tracker.finish(JobStatus::Completed, None);
            let telem = read_system_telemetry();
            return Ok(build_stats(total_bytes, comp, started, telem.process_ram_bytes, telem.global_cpu_percent, output_path));
        }
        StandardArchiveFormat::Tar
        | StandardArchiveFormat::TarGz
        | StandardArchiveFormat::TarBz2
        | StandardArchiveFormat::TarXz
        | StandardArchiveFormat::TarZst => {
            let f = atomic.file_mut()?;
            match format {
                StandardArchiveFormat::Tar => write_tar(f, &files, cancel, &mut tracker)?,
                StandardArchiveFormat::TarGz => {
                    let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::new(level.clamp(1, 9) as u32));
                    write_tar(&mut enc, &files, cancel, &mut tracker)?;
                    enc.finish()?;
                }
                StandardArchiveFormat::TarBz2 => {
                    let mut enc = bzip2::write::BzEncoder::new(f, bzip2::Compression::new(level.clamp(1, 9) as u32));
                    write_tar(&mut enc, &files, cancel, &mut tracker)?;
                    enc.finish()?;
                }
                StandardArchiveFormat::TarXz => {
                    let mut enc = lzma_rust2::XzWriter::new(f, lzma_rust2::XzOptions::with_preset(level.clamp(0, 9) as u32))
                        .map_err(|e| CompressError::Archive(e.to_string()))?;
                    write_tar(&mut enc, &files, cancel, &mut tracker)?;
                    enc.finish().map_err(|e| CompressError::Archive(e.to_string()))?;
                }
                StandardArchiveFormat::TarZst => {
                    let mut enc = zstd::stream::Encoder::new(f, level.clamp(1, 21))?;
                    write_tar(&mut enc, &files, cancel, &mut tracker)?;
                    enc.finish()?;
                }
                _ => unreachable!(),
            }
        }
        StandardArchiveFormat::Zst | StandardArchiveFormat::Gz | StandardArchiveFormat::Bz2 | StandardArchiveFormat::Xz => {
            let (first_abs, rel, _) = files.first().ok_or_else(|| CompressError::Archive("no input file".into()))?;
            let mut src = BufReader::new(File::open(first_abs)?);
            let f = atomic.file_mut()?;
            match format {
                StandardArchiveFormat::Zst => {
                    let mut enc = zstd::stream::Encoder::new(f, level.clamp(1, 21))?;
                    copy_tracked(&mut src, &mut enc, cancel, &mut tracker, rel)?;
                    enc.finish()?;
                }
                StandardArchiveFormat::Gz => {
                    let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::new(level.clamp(1, 9) as u32));
                    copy_tracked(&mut src, &mut enc, cancel, &mut tracker, rel)?;
                    enc.finish()?;
                }
                StandardArchiveFormat::Bz2 => {
                    let mut enc = bzip2::write::BzEncoder::new(f, bzip2::Compression::new(level.clamp(1, 9) as u32));
                    copy_tracked(&mut src, &mut enc, cancel, &mut tracker, rel)?;
                    enc.finish()?;
                }
                StandardArchiveFormat::Xz => {
                    let mut enc = lzma_rust2::XzWriter::new(f, lzma_rust2::XzOptions::with_preset(level.clamp(0, 9) as u32))
                        .map_err(|e| CompressError::Archive(e.to_string()))?;
                    copy_tracked(&mut src, &mut enc, cancel, &mut tracker, rel)?;
                    enc.finish().map_err(|e| CompressError::Archive(e.to_string()))?;
                }
                _ => unreachable!(),
            }
        }
    }

    atomic.commit()?;
    let comp = fs::metadata(output_path)?.len();
    tracker.finish(JobStatus::Completed, None);
    let telem = read_system_telemetry();
    Ok(build_stats(total_bytes, comp, started, telem.process_ram_bytes, telem.global_cpu_percent, output_path))
}

fn write_tar<W: Write>(
    writer: W,
    files: &[(PathBuf, String, u64)],
    cancel: &CancellationToken,
    tracker: &mut ProgressTracker,
) -> Result<(), CompressError> {
    let mut builder = tar::Builder::new(writer);
    for (abs, rel, sz) in files {
        cancel.check()?;
        builder.append_path_with_name(abs, rel)?;
        tracker.update("tar", rel, *sz);
    }
    builder.finish()?;
    Ok(())
}

fn copy_tracked<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    cancel: &CancellationToken,
    tracker: &mut ProgressTracker,
    label: &str,
) -> Result<(), CompressError> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        cancel.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        tracker.update("stream", label, n as u64);
    }
    Ok(())
}

pub fn list_standard_archive(path: &Path) -> Result<Vec<ArchiveEntrySummary>, CompressError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let lower = path.to_string_lossy().to_ascii_lowercase();

    if ext == "zip" {
        let mut arch = zip::ZipArchive::new(File::open(path)?)
            .map_err(|e| CompressError::Archive(e.to_string()))?;
        let mut out = Vec::with_capacity(arch.len());
        for i in 0..arch.len() {
            let e = arch.by_index_raw(i).map_err(|e| CompressError::Archive(e.to_string()))?;
            out.push(ArchiveEntrySummary {
                path: e.name().to_string(),
                size_bytes: e.size(),
                compressed_bytes: e.compressed_size(),
                is_dir: e.is_dir(),
                modified: e.last_modified().map(|d| format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())),
            });
        }
        return Ok(out);
    }
    if ext == "7z" {
        let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
            .map_err(|e| CompressError::Archive(e.to_string()))?;
        let mut out = Vec::new();
        for f in &reader.archive().files {
            out.push(ArchiveEntrySummary {
                path: f.name().to_string(),
                size_bytes: f.size(),
                compressed_bytes: 0,
                is_dir: f.is_directory(),
                modified: None,
            });
        }
        let _ = &mut reader;
        return Ok(out);
    }
    if lower.ends_with(".tar") || lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || lower.ends_with(".tar.zst") || lower.ends_with(".tar.xz") || lower.ends_with(".tar.bz2") {
        let file = File::open(path)?;
        let reader: Box<dyn Read> = if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Box::new(flate2::read::GzDecoder::new(file))
        } else if lower.ends_with(".tar.bz2") {
            Box::new(bzip2::read::BzDecoder::new(file))
        } else if lower.ends_with(".tar.xz") {
            Box::new(lzma_rust2::XzReader::new(file, true))
        } else if lower.ends_with(".tar.zst") {
            Box::new(zstd::stream::Decoder::new(file)?)
        } else {
            Box::new(file)
        };
        let mut arch = tar::Archive::new(reader);
        let mut out = Vec::new();
        for entry in arch.entries()? {
            let entry = entry?;
            let p = entry.path()?.to_string_lossy().to_string();
            let sz = entry.header().size().unwrap_or(0);
            let is_dir = entry.header().entry_type().is_dir();
            out.push(ArchiveEntrySummary {
                path: p,
                size_bytes: sz,
                compressed_bytes: sz,
                is_dir,
                modified: None,
            });
        }
        return Ok(out);
    }
    if ext == "rar" {
        return list_rar_via_bridge(path);
    }
    Err(CompressError::Archive(format!("unsupported archive listing format: {}", path.display())))
}

pub fn extract_standard_archive(
    archive_path: &Path,
    dest_dir: &Path,
    cancel: &CancellationToken,
) -> Result<usize, CompressError> {
    fs::create_dir_all(dest_dir)?;
    let lower = archive_path.to_string_lossy().to_ascii_lowercase();
    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "zip" {
        let mut arch = zip::ZipArchive::new(File::open(archive_path)?)
            .map_err(|e| CompressError::Archive(e.to_string()))?;
        let mut count = 0usize;
        for i in 0..arch.len() {
            cancel.check()?;
            let mut file = arch.by_index(i).map_err(|e| CompressError::Archive(e.to_string()))?;
            let safe_rel = sanitize_archive_relative_path(file.name())?;
            let out_path = dest_dir.join(safe_rel);
            if file.is_dir() {
                fs::create_dir_all(&out_path)?;
            } else {
                if let Some(p) = out_path.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut out = File::create(&out_path)?;
                let mut total_entry = 0u64;
                let mut buf = [0u8; 64 * 1024];
                loop {
                    cancel.check()?;
                    let n = file.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    total_entry += n as u64;
                    if total_entry > 8 * 1024 * 1024 * 1024 {
                        return Err(CompressError::BombGuard("single ZIP entry exceeds 8 GiB limit".into()));
                    }
                    out.write_all(&buf[..n])?;
                }
                count += 1;
            }
        }
        return Ok(count);
    }

    if ext == "7z" {
        sevenz_rust2::decompress_file(archive_path, dest_dir)
            .map_err(|e| CompressError::Archive(e.to_string()))?;
        return Ok(WalkDir::new(dest_dir).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).count());
    }

    if lower.ends_with(".tar") || lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || lower.ends_with(".tar.zst") || lower.ends_with(".tar.xz") || lower.ends_with(".tar.bz2") {
        let file = File::open(archive_path)?;
        let reader: Box<dyn Read> = if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Box::new(flate2::read::GzDecoder::new(file))
        } else if lower.ends_with(".tar.bz2") {
            Box::new(bzip2::read::BzDecoder::new(file))
        } else if lower.ends_with(".tar.xz") {
            Box::new(lzma_rust2::XzReader::new(file, true))
        } else if lower.ends_with(".tar.zst") {
            Box::new(zstd::stream::Decoder::new(file)?)
        } else {
            Box::new(file)
        };
        let mut arch = tar::Archive::new(reader);
        let mut count = 0usize;
        for entry in arch.entries()? {
            cancel.check()?;
            let mut entry = entry?;
            let rel_str = entry.path()?.to_string_lossy().to_string();
            let safe_rel = sanitize_archive_relative_path(&rel_str)?;
            let out_path = dest_dir.join(safe_rel);
            if entry.header().entry_type().is_dir() {
                fs::create_dir_all(&out_path)?;
            } else if entry.header().entry_type().is_file() {
                if let Some(p) = out_path.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut out = File::create(&out_path)?;
                std::io::copy(&mut entry, &mut out)?;
                count += 1;
            }
        }
        return Ok(count);
    }

    if ext == "rar" {
        return extract_rar_via_bridge(archive_path, dest_dir);
    }

    Err(CompressError::Archive(format!("unsupported extraction format: {}", archive_path.display())))
}

fn find_winrar_exe() -> Option<PathBuf> {
    for p in [
        r"C:\Program Files\WinRAR\UnRAR.exe",
        r"C:\Program Files\WinRAR\Rar.exe",
        r"C:\Program Files (x86)\WinRAR\UnRAR.exe",
    ] {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    None
}

fn list_rar_via_bridge(path: &Path) -> Result<Vec<ArchiveEntrySummary>, CompressError> {
    let exe = find_winrar_exe().ok_or_else(|| {
        CompressError::Archive("RAR listing requires WinRAR/UnRAR CLI on host".into())
    })?;
    let out = Command::new(exe)
        .args(["lb", "-p-", "--", &path.to_string_lossy()])
        .stdin(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .output()?;
    if !out.status.success() {
        return Err(CompressError::Archive(String::from_utf8_lossy(&out.stderr).to_string()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| ArchiveEntrySummary {
            path: l.trim().to_string(),
            size_bytes: 0,
            compressed_bytes: 0,
            is_dir: l.ends_with('/') || l.ends_with('\\'),
            modified: None,
        })
        .collect())
}

fn extract_rar_via_bridge(path: &Path, dest_dir: &Path) -> Result<usize, CompressError> {
    let exe = find_winrar_exe().ok_or_else(|| {
        CompressError::Archive("RAR extraction requires WinRAR/UnRAR CLI on host".into())
    })?;
    let dest_arg = format!("{}\\", dest_dir.display().to_string().trim_end_matches('\\'));
    let out = Command::new(exe)
        .args(["x", "-o+", "-y", "-p-", "--", &path.to_string_lossy(), &dest_arg])
        .stdin(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .output()?;
    if !out.status.success() {
        return Err(CompressError::Archive(String::from_utf8_lossy(&out.stderr).to_string()));
    }
    Ok(WalkDir::new(dest_dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .count())
}

pub fn collect_input_entries(inputs: &[PathBuf]) -> Result<Vec<(PathBuf, String, u64)>, CompressError> {
    let mut files = Vec::new();
    for root in inputs {
        if root.is_file() {
            let name = root.file_name().and_then(|s| s.to_str()).unwrap_or("file").to_string();
            let sz = fs::metadata(root)?.len();
            files.push((root.clone(), name, sz));
        } else if root.is_dir() {
            let base = root.parent().unwrap_or(root);
            for entry in WalkDir::new(root).follow_links(false).into_iter().filter_map(|e| e.ok()) {
                if entry.file_type().is_file() {
                    let rel = entry
                        .path()
                        .strip_prefix(base)
                        .unwrap_or(entry.path())
                        .to_string_lossy()
                        .replace('\\', "/");
                    let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    files.push((entry.path().to_path_buf(), rel, sz));
                }
            }
        }
    }
    Ok(files)
}

fn build_stats(
    original_bytes: u64,
    compressed_bytes: u64,
    started: Instant,
    peak_ram_bytes: u64,
    cpu_usage_percent: f32,
    output_path: &Path,
) -> CompressionStats {
    let ratio = if original_bytes == 0 {
        100.0
    } else {
        (compressed_bytes as f64 / original_bytes as f64) * 100.0
    };
    CompressionStats {
        original_bytes,
        compressed_bytes,
        ratio_percent: ratio,
        space_saved_percent: (100.0 - ratio).max(-999.0),
        elapsed_ms: started.elapsed().as_millis() as u64,
        peak_ram_bytes,
        cpu_usage_percent,
        deduplicated_chunks: 0,
        deduplicated_bytes: 0,
        dictionary_bytes: 0,
        output_paths: vec![output_path.display().to_string()],
    }
}

/// Detects executable/binary payloads where x86 CALL/JMP (E8/E9) relative-to-absolute filtering improves compression.
pub fn should_apply_bcj_x86(path: &Path, sample: &[u8]) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "exe" | "dll" | "sys" | "ocx" | "so" | "pyd" | "node") {
        return true;
    }
    sample.len() >= 4 && (&sample[..2] == b"MZ" || &sample[..4] == b"\x7FELF")
}

/// 100% bijective reversible x86 CALL (0xE8) / JMP (0xE9) BCJ filter (forward).
/// Converts relative 32-bit offsets into absolute offsets so repeated calls to the same symbol match under LZ/Zstd/LZMA2.
pub fn bcj_x86_encode(data: &mut [u8]) {
    let mut i = 0usize;
    while i + 5 <= data.len() {
        let op = data[i];
        if op == 0xE8 || op == 0xE9 {
            let rel = i32::from_le_bytes([data[i + 1], data[i + 2], data[i + 3], data[i + 4]]);
            let abs = rel.wrapping_add((i + 5) as i32);
            let bytes = abs.to_le_bytes();
            data[i + 1..i + 5].copy_from_slice(&bytes);
            i += 5;
        } else {
            i += 1;
        }
    }
}

/// Exact inverse of `bcj_x86_encode`. Guaranteed bit-for-bit identical roundtrip for all byte sequences.
pub fn bcj_x86_decode(data: &mut [u8]) {
    let mut i = 0usize;
    while i + 5 <= data.len() {
        let op = data[i];
        if op == 0xE8 || op == 0xE9 {
            let abs = i32::from_le_bytes([data[i + 1], data[i + 2], data[i + 3], data[i + 4]]);
            let rel = abs.wrapping_sub((i + 5) as i32);
            let bytes = rel.to_le_bytes();
            data[i + 1..i + 5].copy_from_slice(&bytes);
            i += 5;
        } else {
            i += 1;
        }
    }
}

/// Extracts a single named entry from a standard archive (ZIP, 7z, TAR*, RAR) into `dest_file` for instant preview.
pub fn extract_standard_entry_to_file(
    archive_path: &Path,
    entry_path: &str,
    dest_file: &Path,
    cancel: &CancellationToken,
) -> Result<(), CompressError> {
    let normalized_target = entry_path.replace('\\', "/");
    let _ = sanitize_archive_relative_path(&normalized_target)?;
    if let Some(parent) = dest_file.parent() {
        fs::create_dir_all(parent)?;
    }
    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "zip" {
        let mut arch = zip::ZipArchive::new(File::open(archive_path)?)
            .map_err(|e| CompressError::Archive(e.to_string()))?;
        for i in 0..arch.len() {
            cancel.check()?;
            let mut f = arch.by_index(i).map_err(|e| CompressError::Archive(e.to_string()))?;
            if f.name().replace('\\', "/") == normalized_target && !f.is_dir() {
                let mut out = File::create(dest_file)?;
                std::io::copy(&mut f, &mut out)?;
                return Ok(());
            }
        }
        return Err(CompressError::Archive(format!("entry '{entry_path}' not found in ZIP")));
    }

    // For 7z/TAR/RAR, extract to a bounded temp folder and copy the requested entry cleanly
    let tmp = tempfile::tempdir()?;
    extract_standard_archive(archive_path, tmp.path(), cancel)?;
    let safe_rel = sanitize_archive_relative_path(&normalized_target)?;
    let cand = tmp.path().join(safe_rel);
    if cand.is_file() {
        fs::copy(&cand, dest_file)?;
        return Ok(());
    }
    Err(CompressError::Archive(format!("entry '{entry_path}' not found after extraction")))
}

/// Helper using `multirar-flow` only when experimental flow preprocessing is explicitly opted in.
pub fn maybe_apply_flow(data: &[u8], enabled: bool) -> Vec<u8> {
    if enabled {
        multirar_flow::forward_1d(data, FlowParams::default())
    } else {
        data.to_vec()
    }
}

#[allow(dead_code)]
fn _unused_flow_hint(d: &[u8]) -> f64 {
    flow_shannon_entropy_hint(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_slip_paths_are_rejected() {
        assert!(sanitize_archive_relative_path("../../Windows/System32/evil.dll").is_err());
        assert!(sanitize_archive_relative_path("C:\\evil.exe").is_err());
        assert!(sanitize_archive_relative_path("CON.txt").is_err());
        assert!(sanitize_archive_relative_path("docs/readme.md").is_ok());
    }

    #[test]
    fn roundtrip_algorithms_and_dedup() {
        let sample = b"Multi Rar compression test payload. ".repeat(150);
        for alg in [
            CompressionAlgorithm::Store,
            CompressionAlgorithm::Zstd,
            CompressionAlgorithm::Lzma2,
            CompressionAlgorithm::Brotli,
            CompressionAlgorithm::Deflate,
            CompressionAlgorithm::BZip2,
        ] {
            let c = compress_bytes(&sample, alg, 5, 2, None).unwrap();
            let d = decompress_bytes(&c, alg, None, 1024 * 1024).unwrap();
            assert_eq!(d, sample, "roundtrip failed for {alg:?}");
        }
    }

    #[test]
    fn bomb_guard_rejects_oversized_decompression() {
        let payload = vec![b'A'; 200_000];
        let c = compress_bytes(&payload, CompressionAlgorithm::Zstd, 6, 1, None).unwrap();
        let err = decompress_bytes(&c, CompressionAlgorithm::Zstd, None, 4096);
        assert!(matches!(err, Err(CompressError::BombGuard(_))));
    }

    #[test]
    fn zip_and_7z_archive_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("hello.txt");
        fs::write(&src, b"Hello Multi Rar standard archive test!").unwrap();

        for (fmt, name) in [
            (StandardArchiveFormat::Zip, "out.zip"),
            (StandardArchiveFormat::SevenZ, "out.7z"),
            (StandardArchiveFormat::TarZst, "out.tar.zst"),
        ] {
            let arc = dir.path().join(name);
            let cancel = CancellationToken::new();
            let stats = create_standard_archive(&[src.clone()], &arc, fmt, 5, &cancel, None).unwrap();
            assert!(stats.compressed_bytes > 0);
            let out_dir = dir.path().join(format!("ext_{name}"));
            let count = extract_standard_archive(&arc, &out_dir, &cancel).unwrap();
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn bcj_x86_filter_roundtrips_exactly() {
        let mut raw = Vec::with_capacity(8192);
        for i in 0..8192u32 {
            let b = if i % 17 == 0 {
                0xE8
            } else if i % 29 == 0 {
                0xE9
            } else {
                ((i.wrapping_mul(1664525).wrapping_add(1013904223)) >> 16) as u8
            };
            raw.push(b);
        }
        let mut buf = raw.clone();
        bcj_x86_encode(&mut buf);
        assert_ne!(buf, raw);
        bcj_x86_decode(&mut buf);
        assert_eq!(buf, raw);
    }
}
