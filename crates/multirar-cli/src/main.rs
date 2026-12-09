use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{bail, Result};
use multirar_compress::{
    create_standard_archive, extract_standard_archive, CompressionAlgorithm, CompressionOptions,
    CompressionProfile, StandardArchiveFormat,
};
use multirar_core::{CancellationToken, SecretString};
use multirar_detect::FormatRegistry;
use multirar_flow::{run_flow_experiment, FlowExperimentReport};
use multirar_gfn::{
    create_gfn_archive, extract_gfn_archive_with_key, generate_nist_pqc_keypair_pem,
    run_nist_pqc_selftest, verify_gfn_archive_with_key, GfnCipher, GfnCreateOptions, KdfConfig,
};
use multirar_convert::{convert_file, ConversionOptions};
use multirar_ocr::{MultiRarOcrEngine, OcrOptions};
use serde::Serialize;

#[derive(Debug, Serialize)]
struct BenchmarkRow {
    dataset: String,
    archiver: String,
    original_bytes: u64,
    compressed_bytes: u64,
    ratio_percent: f64,
    compress_ms: u64,
    extract_ms: u64,
    notes: String,
}

#[derive(Debug, Serialize)]
struct FullBenchmarkSuite {
    hardware_cpu: String,
    logical_cores: usize,
    total_ram_bytes: u64,
    winrar_version: Option<String>,
    sevenzip_version: Option<String>,
    compression_results: Vec<BenchmarkRow>,
    flow_experiments: Vec<FlowExperimentReport>,
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        return Ok(());
    }

    match args[1].as_str() {
        "detect" => {
            let path = Path::new(args.get(2).map(String::as_str).unwrap_or(""));
            let reg = FormatRegistry::new();
            let insp = reg.inspect_file(path)?;
            println!("{}", serde_json::to_string_pretty(&insp)?);
        }
        "gfn-pqc-keygen" => {
            let kp = generate_nist_pqc_keypair_pem()?;
            println!("{}", serde_json::to_string_pretty(&kp)?);
        }
        "pqc-selftest" => {
            let rep = run_nist_pqc_selftest()?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        "gfn-create" => {
            if args.len() < 4 {
                bail!("usage: multirar-cli gfn-create <output.gfn> <input...> [--password PASS] [--pqc-pub PUB.PEM]");
            }
            let out = PathBuf::from(&args[2]);
            let mut pw = None;
            let mut pqc_pub = None;
            let mut inputs = Vec::new();
            let mut i = 3;
            while i < args.len() {
                if args[i] == "--password" && i + 1 < args.len() {
                    pw = Some(SecretString::new(&args[i + 1]));
                    i += 2;
                } else if args[i] == "--pqc-pub" && i + 1 < args.len() {
                    pqc_pub = Some(fs::read_to_string(&args[i + 1])?);
                    i += 2;
                } else {
                    inputs.push(PathBuf::from(&args[i]));
                    i += 1;
                }
            }
            let mut opts = GfnCreateOptions::default();
            opts.cipher = if pw.is_some() || pqc_pub.is_some() {
                GfnCipher::CascadeNistPqc
            } else {
                GfnCipher::None
            };
            opts.password = pw;
            opts.pqc_public_key_pem = pqc_pub;
            let stats = create_gfn_archive(&inputs, &out, &opts, &CancellationToken::new(), None)?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        "gfn-extract" => {
            if args.len() < 4 {
                bail!("usage: multirar-cli gfn-extract <archive.gfn> <dest_dir> [--password PASS] [--pqc-priv PRIV.PEM]");
            }
            let arc = PathBuf::from(&args[2]);
            let dst = PathBuf::from(&args[3]);
            let pw = args
                .windows(2)
                .find(|w| w[0] == "--password")
                .map(|w| SecretString::new(&w[1]));
            let pqc_priv = args
                .windows(2)
                .find(|w| w[0] == "--pqc-priv")
                .map(|w| fs::read_to_string(&w[1]).map(SecretString::new))
                .transpose()?;
            let sum = extract_gfn_archive_with_key(
                &arc,
                &dst,
                pw.as_ref(),
                pqc_priv.as_ref(),
                None,
                32 * 1024 * 1024 * 1024,
                &CancellationToken::new(),
                None,
            )?;
            println!("{}", serde_json::to_string_pretty(&sum)?);
        }
        "gfn-test" => {
            let arc = PathBuf::from(args.get(2).map(String::as_str).unwrap_or(""));
            let pw = args
                .windows(2)
                .find(|w| w[0] == "--password")
                .map(|w| SecretString::new(&w[1]));
            let pqc_priv = args
                .windows(2)
                .find(|w| w[0] == "--pqc-priv")
                .map(|w| fs::read_to_string(&w[1]).map(SecretString::new))
                .transpose()?;
            let rep = verify_gfn_archive_with_key(&arc, pw.as_ref(), pqc_priv.as_ref(), &CancellationToken::new())?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        "convert" => {
            if args.len() < 4 {
                bail!("usage: multirar-cli convert <input> <output>");
            }
            let src = PathBuf::from(&args[2]);
            let dst = PathBuf::from(&args[3]);
            let tgt = dst.extension().and_then(|e| e.to_str()).unwrap_or("txt").to_string();
            let res = convert_file(&src, &dst, &ConversionOptions { target_format: tgt, ..Default::default() }, &CancellationToken::new())?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        "ocr" => {
            if args.len() < 3 {
                bail!("usage: multirar-cli ocr <image_or_pdf> [model_dir]");
            }
            let src = PathBuf::from(&args[2]);
            let model_dir = PathBuf::from(args.get(3).map(String::as_str).unwrap_or("assets/models"));
            let engine = MultiRarOcrEngine::load(&model_dir)?;
            let mut opts = OcrOptions::default();
            opts.model_dir = model_dir;
            let res = engine.recognize_file(&src, &opts, &CancellationToken::new())?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        "benchmark" => {
            let out_json = args
                .windows(2)
                .find(|w| w[0] == "--output")
                .map(|w| PathBuf::from(&w[1]))
                .unwrap_or_else(|| PathBuf::from("benchmark_results.json"));
            run_full_benchmarks(&out_json)?;
        }
        _ => print_usage(),
    }
    Ok(())
}

fn print_usage() {
    println!("Multi Rar CLI 1.0.0");
    println!("Subcommands: detect | gfn-create | gfn-extract | gfn-test | convert | ocr | benchmark");
}

fn run_full_benchmarks(out_json: &Path) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let corpora_dir = tmp.path().join("corpora");
    fs::create_dir_all(&corpora_dir)?;

    // Build deterministic, realistic benchmark datasets across 5 categories
    let text_corpus = corpora_dir.join("text_logs.txt");
    {
        let mut f = File::create(&text_corpus)?;
        for i in 0..25_000 {
            writeln!(f, "2026-11-27T03:00:{:02}Z INFO multirar::worker[{}] processed chunk={} status=OK ratio=0.{:02}", i % 60, i % 12, i, (i * 7) % 99)?;
        }
    }

    let source_dir = corpora_dir.join("source_project");
    fs::create_dir_all(&source_dir)?;
    for idx in 0..40 {
        let p = source_dir.join(format!("module_{idx}.rs"));
        let code = format!(
            "pub struct EngineModule{idx} {{\n    pub id: u64,\n    pub name: &'static str,\n}}\nimpl EngineModule{idx} {{\n    pub fn checksum(&self, buf: &[u8]) -> u64 {{\n        buf.iter().fold(self.id, |acc, &b| acc.wrapping_mul(31).wrapping_add(b as u64))\n    }}\n}}\n"
        )
        .repeat(35);
        fs::write(p, code)?;
    }

    let db_corpus = corpora_dir.join("telemetry.sqlite");
    {
        let conn = rusqlite::Connection::open(&db_corpus)?;
        conn.execute("CREATE TABLE events (id INTEGER PRIMARY KEY, kind TEXT, payload TEXT, val REAL)", [])?;
        let tx = conn.unchecked_transaction()?;
        for i in 0..5000 {
            tx.execute(
                "INSERT INTO events (kind, payload, val) VALUES (?1, ?2, ?3)",
                rusqlite::params![format!("evt_{}", i % 10), format!("record_payload_sample_{}", i % 120), (i as f64) * 0.25],
            )?;
        }
        tx.commit()?;
    }

    let image_corpus = corpora_dir.join("bitmap_ui.png");
    {
        let mut img = image::RgbaImage::new(1024, 1024);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = image::Rgba([((x * 2) & 255) as u8, ((y * 2) & 255) as u8, ((x ^ y) & 255) as u8, 255]);
        }
        image::DynamicImage::ImageRgba8(img).save(&image_corpus)?;
    }

    let mixed_dir = corpora_dir.join("mixed_bundle");
    fs::create_dir_all(&mixed_dir)?;
    fs::copy(&text_corpus, mixed_dir.join("logs.txt"))?;
    fs::copy(&db_corpus, mixed_dir.join("telemetry.sqlite"))?;
    fs::copy(&image_corpus, mixed_dir.join("preview.png"))?;

    let datasets: Vec<(&str, PathBuf)> = vec![
        ("Text Logs (~2.3 MB)", text_corpus.clone()),
        ("Source Code Folder (40 Rust files)", source_dir.clone()),
        ("SQLite Database (5000 rows)", db_corpus.clone()),
        ("PNG Image (1024x1024)", image_corpus.clone()),
        ("Mixed Folder (Text+DB+PNG)", mixed_dir.clone()),
    ];

    let rar_exe = Path::new(r"C:\Program Files\WinRAR\Rar.exe");
    let has_rar = rar_exe.exists();
    let sevenz_exe = Path::new(r".toolchain\7zip\7za.exe");
    let has_7z = sevenz_exe.exists();

    let mut rows = Vec::new();
    let cancel = CancellationToken::new();

    for (label, path) in &datasets {
        let orig_bytes = dir_or_file_bytes(path);

        // 1. Multi Rar GFN Balanced (Zstd L6)
        {
            let arc = tmp.path().join("out_bal.gfn");
            let ext = tmp.path().join("ext_bal");
            let mut opts = GfnCreateOptions::default();
            opts.cipher = GfnCipher::None;
            opts.compression = CompressionOptions::default();
            let t0 = Instant::now();
            create_gfn_archive(&[path.clone()], &arc, &opts, &cancel, None)?;
            let c_ms = t0.elapsed().as_millis() as u64;
            let comp_sz = fs::metadata(&arc)?.len();
            let t1 = Instant::now();
            extract_gfn_archive_with_key(&arc, &ext, None, None, None, 1024 * 1024 * 1024, &cancel, None)?;
            let e_ms = t1.elapsed().as_millis() as u64;
            rows.push(BenchmarkRow {
                dataset: (*label).into(),
                archiver: "Multi Rar GFN (Zstd Balanced)".into(),
                original_bytes: orig_bytes,
                compressed_bytes: comp_sz,
                ratio_percent: (comp_sz as f64 / orig_bytes.max(1) as f64) * 100.0,
                compress_ms: c_ms,
                extract_ms: e_ms,
                notes: "Solid=false, Dedup=true".into(),
            });
        }

        // 2. Multi Rar GFN Ultra (LZMA2 + Solid + Dedup)
        {
            let arc = tmp.path().join("out_ultra.gfn");
            let ext = tmp.path().join("ext_ultra");
            let mut opts = GfnCreateOptions::default();
            opts.cipher = GfnCipher::None;
            opts.compression.profile = CompressionProfile::Ultra;
            opts.compression.algorithm = CompressionAlgorithm::Lzma2;
            opts.compression.level = 9;
            opts.compression.solid = true;
            opts.compression.deduplicate = true;
            let t0 = Instant::now();
            create_gfn_archive(&[path.clone()], &arc, &opts, &cancel, None)?;
            let c_ms = t0.elapsed().as_millis() as u64;
            let comp_sz = fs::metadata(&arc)?.len();
            let t1 = Instant::now();
            extract_gfn_archive_with_key(&arc, &ext, None, None, None, 1024 * 1024 * 1024, &cancel, None)?;
            let e_ms = t1.elapsed().as_millis() as u64;
            rows.push(BenchmarkRow {
                dataset: (*label).into(),
                archiver: "Multi Rar GFN (Ultra LZMA2 Solid)".into(),
                original_bytes: orig_bytes,
                compressed_bytes: comp_sz,
                ratio_percent: (comp_sz as f64 / orig_bytes.max(1) as f64) * 100.0,
                compress_ms: c_ms,
                extract_ms: e_ms,
                notes: "Solid=true, Dedup=true".into(),
            });
        }

        // 3. Multi Rar GFN Encrypted (XChaCha20-Poly1305 + Argon2id + Zstd)
        {
            let arc = tmp.path().join("out_enc.gfn");
            let ext = tmp.path().join("ext_enc");
            let mut opts = GfnCreateOptions::default();
            opts.cipher = GfnCipher::XChaCha20Poly1305;
            opts.password = Some(SecretString::new("BenchmarkKey#2026"));
            opts.kdf = KdfConfig::default();
            let t0 = Instant::now();
            create_gfn_archive(&[path.clone()], &arc, &opts, &cancel, None)?;
            let c_ms = t0.elapsed().as_millis() as u64;
            let comp_sz = fs::metadata(&arc)?.len();
            let t1 = Instant::now();
            extract_gfn_archive_with_key(&arc, &ext, opts.password.as_ref(), None, None, 1024 * 1024 * 1024, &cancel, None)?;
            let e_ms = t1.elapsed().as_millis() as u64;
            rows.push(BenchmarkRow {
                dataset: (*label).into(),
                archiver: "Multi Rar GFN (Encrypted XChaCha20+Argon2id)".into(),
                original_bytes: orig_bytes,
                compressed_bytes: comp_sz,
                ratio_percent: (comp_sz as f64 / orig_bytes.max(1) as f64) * 100.0,
                compress_ms: c_ms,
                extract_ms: e_ms,
                notes: "Includes 64 MiB Argon2id KDF overhead".into(),
            });
        }

        // 4. ZIP (Deflate/Zstd standard)
        {
            let arc = tmp.path().join("out.zip");
            let ext = tmp.path().join("ext_zip");
            let t0 = Instant::now();
            create_standard_archive(&[path.clone()], &arc, StandardArchiveFormat::Zip, 6, &cancel, None)?;
            let c_ms = t0.elapsed().as_millis() as u64;
            let comp_sz = fs::metadata(&arc)?.len();
            let t1 = Instant::now();
            extract_standard_archive(&arc, &ext, &cancel)?;
            let e_ms = t1.elapsed().as_millis() as u64;
            rows.push(BenchmarkRow {
                dataset: (*label).into(),
                archiver: "ZIP (Standard)".into(),
                original_bytes: orig_bytes,
                compressed_bytes: comp_sz,
                ratio_percent: (comp_sz as f64 / orig_bytes.max(1) as f64) * 100.0,
                compress_ms: c_ms,
                extract_ms: e_ms,
                notes: "Per-file framing".into(),
            });
        }

        // 5. Real WinRAR 7.23 x64 (Rar.exe -ma5 -m5 -s)
        if has_rar {
            let arc = tmp.path().join("out.rar");
            let ext = tmp.path().join("ext_rar");
            fs::create_dir_all(&ext)?;
            let t0 = Instant::now();
            let c_out = Command::new(rar_exe)
                .args(["a", "-ep1", "-ma5", "-m5", "-s", "-y", &arc.to_string_lossy(), &path.to_string_lossy()])
                .output()?;
            let c_ms = t0.elapsed().as_millis() as u64;
            if c_out.status.success() && arc.exists() {
                let comp_sz = fs::metadata(&arc)?.len();
                let t1 = Instant::now();
                let _ = Command::new(rar_exe)
                    .args(["x", "-o+", "-y", &arc.to_string_lossy(), &format!("{}\\", ext.display())])
                    .output()?;
                let e_ms = t1.elapsed().as_millis() as u64;
                rows.push(BenchmarkRow {
                    dataset: (*label).into(),
                    archiver: "WinRAR 7.23 x64 (RAR5 -m5 -s)".into(),
                    original_bytes: orig_bytes,
                    compressed_bytes: comp_sz,
                    ratio_percent: (comp_sz as f64 / orig_bytes.max(1) as f64) * 100.0,
                    compress_ms: c_ms,
                    extract_ms: e_ms,
                    notes: "Host C:\\Program Files\\WinRAR\\Rar.exe".into(),
                });
            }
        }

        // 6. Real 7-Zip (7za.exe -mx=9)
        if has_7z {
            let arc = tmp.path().join("out_7z.7z");
            let ext = tmp.path().join("ext_7z");
            fs::create_dir_all(&ext)?;
            let t0 = Instant::now();
            let c_out = Command::new(sevenz_exe)
                .args(["a", "-t7z", "-mx=9", "-y", &arc.to_string_lossy(), &path.to_string_lossy()])
                .output()?;
            let c_ms = t0.elapsed().as_millis() as u64;
            if c_out.status.success() && arc.exists() {
                let comp_sz = fs::metadata(&arc)?.len();
                let t1 = Instant::now();
                let _ = Command::new(sevenz_exe)
                    .args(["x", "-y", &format!("-o{}", ext.display()), &arc.to_string_lossy()])
                    .output()?;
                let e_ms = t1.elapsed().as_millis() as u64;
                rows.push(BenchmarkRow {
                    dataset: (*label).into(),
                    archiver: "7-Zip 24.09 (7za -mx=9)".into(),
                    original_bytes: orig_bytes,
                    compressed_bytes: comp_sz,
                    ratio_percent: (comp_sz as f64 / orig_bytes.max(1) as f64) * 100.0,
                    compress_ms: c_ms,
                    extract_ms: e_ms,
                    notes: "Standalone 7za.exe".into(),
                });
            }
        }
    }

    // Navier-Stokes Experimental Flow Transform Benchmarks
    let mut flow_experiments = Vec::new();
    let txt_bytes = fs::read(&text_corpus)?;
    flow_experiments.push(run_flow_experiment("Text Logs (2.3 MB)", &txt_bytes[..txt_bytes.len().min(262_144)], 512));

    let mut smooth_2d = Vec::with_capacity(256 * 256);
    for y in 0..256 {
        for x in 0..256 {
            smooth_2d.push(((x * 2 + y * 3) & 0xFF) as u8);
        }
    }
    flow_experiments.push(run_flow_experiment("Smooth 2D Scalar Field (64 KB)", &smooth_2d, 256));

    let mut sine_pcm = Vec::with_capacity(65536);
    for i in 0..32768 {
        let sample = ((i as f64 * 0.08).sin() * 12000.0) as i16;
        sine_pcm.extend_from_slice(&sample.to_le_bytes());
    }
    flow_experiments.push(run_flow_experiment("16-bit Audio Waveform (64 KB)", &sine_pcm, 256));

    let mut sys = sysinfo::System::new_all();
    sys.refresh_all();
    let suite = FullBenchmarkSuite {
        hardware_cpu: sys.cpus().first().map(|c| c.brand().to_string()).unwrap_or_default(),
        logical_cores: sys.cpus().len(),
        total_ram_bytes: sys.total_memory(),
        winrar_version: if has_rar { Some("RAR 7.23 x64".into()) } else { None },
        sevenzip_version: if has_7z { Some("7-Zip 24.09".into()) } else { None },
        compression_results: rows,
        flow_experiments,
    };

    fs::write(out_json, serde_json::to_string_pretty(&suite)?)?;
    println!("Benchmark suite completed. Wrote {}", out_json.display());
    Ok(())
}

fn dir_or_file_bytes(p: &Path) -> u64 {
    if p.is_file() {
        return fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    }
    let mut sum = 0u64;
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        sum += dir_or_file_bytes(&e.path());
    }
    sum
}
