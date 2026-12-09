use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zip::ZipArchive;

#[derive(Debug, Error)]
pub enum DetectError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatCategory {
    Document,
    Spreadsheet,
    Presentation,
    Image,
    Audio,
    Video,
    Archive,
    DataDeveloper,
    Cad3d,
    Font,
    SecurityCert,
    ExecutableLib,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportStatus {
    Full,
    Partial,
    InspectOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParserRisk {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatDefinition {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    pub category: FormatCategory,
    pub mime: String,
    pub signature_hex: String,
    pub support_status: SupportStatus,
    pub viewer: bool,
    pub editor: bool,
    pub converter: bool,
    pub compression_friendly: bool,
    pub metadata_capable: bool,
    pub parser_risk: ParserRisk,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileInspection {
    pub path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub claimed_extension: Option<String>,
    pub detected_format_id: String,
    pub detected_format_name: String,
    pub category: FormatCategory,
    pub mime: String,
    pub magic_hex_preview: String,
    pub container_type: Option<String>,
    pub codec_or_subtype: Option<String>,
    pub format_version: Option<String>,
    pub extension_mismatch: bool,
    pub mismatch_warning: Option<String>,
    pub header_valid: bool,
    pub metadata_summary: Vec<(String, String)>,
    pub parser_risk: ParserRisk,
    pub viewer_available: bool,
    pub editor_available: bool,
    pub converter_available: bool,
}

pub struct FormatRegistry {
    formats: Vec<FormatDefinition>,
}

impl Default for FormatRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatRegistry {
    pub fn new() -> Self {
        Self {
            formats: builtin_formats(),
        }
    }

    pub fn register(&mut self, def: FormatDefinition) {
        if !self.formats.iter().any(|f| f.id == def.id) {
            self.formats.push(def);
        }
    }

    pub fn list(&self) -> &[FormatDefinition] {
        &self.formats
    }

    pub fn find_by_id(&self, id: &str) -> Option<&FormatDefinition> {
        self.formats.iter().find(|f| f.id == id)
    }

    pub fn find_by_extension(&self, ext: &str) -> Option<&FormatDefinition> {
        let lower = ext.trim_start_matches('.').to_ascii_lowercase();
        self.formats
            .iter()
            .find(|f| f.extensions.iter().any(|e| e == &lower))
    }

    /// Inspects file signature, container internals, codec hints, and extension consistency without loading the whole file.
    pub fn inspect_file(&self, path: &Path) -> Result<FileInspection, DetectError> {
        let meta = std::fs::metadata(path)?;
        let size_bytes = meta.len();
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let claimed_extension = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase());

        let mut file = File::open(path)?;
        let mut head = [0u8; 8192];
        let n = file.read(&mut head)?;
        let header = &head[..n];

        let preview_len = n.min(16);
        let magic_hex_preview = header[..preview_len]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");

        let mut container_type = None;
        let mut codec_or_subtype = None;
        let mut format_version = None;
        let mut header_valid = true;
        let mut metadata_summary = Vec::new();

        let detected_id = detect_signature_id(
            path,
            header,
            size_bytes,
            &mut container_type,
            &mut codec_or_subtype,
            &mut format_version,
            &mut header_valid,
            &mut metadata_summary,
        );

        let def = self
            .find_by_id(&detected_id)
            .or_else(|| {
                claimed_extension
                    .as_deref()
                    .and_then(|ext| self.find_by_extension(ext))
                    .map(|d| d)
            })
            .unwrap_or_else(|| self.find_by_id("bin").expect("bin format present"));

        let mut extension_mismatch = false;
        let mut mismatch_warning = None;
        if let Some(ext) = &claimed_extension {
            let matches_ext = def.extensions.iter().any(|e| e == ext)
                || (def.id == "txt" && is_plain_text_extension(ext))
                || (def.id == "zip" && ext == "zip")
                || (def.id == "bin" && !has_strong_magic(header));
            if !matches_ext && has_strong_magic(header) {
                extension_mismatch = true;
                mismatch_warning = Some(format!(
                    "Extension '.{ext}' does not match detected magic signature '{}' ({}). Do not trust the filename extension blindly.",
                    def.id.to_ascii_uppercase(),
                    def.mime
                ));
            }
        }

        // Extra header parsing for specific containers
        if def.id == "pe_exe" || def.id == "pe_dll" {
            if let Some((arch, is_dll)) = inspect_pe_header(&mut file) {
                codec_or_subtype = Some(arch.to_string());
                metadata_summary.push(("pe_kind".into(), if is_dll { "DLL" } else { "EXE" }.into()));
            }
        }

        Ok(FileInspection {
            path: path.display().to_string(),
            file_name,
            size_bytes,
            claimed_extension,
            detected_format_id: def.id.clone(),
            detected_format_name: def.name.clone(),
            category: def.category,
            mime: def.mime.clone(),
            magic_hex_preview,
            container_type,
            codec_or_subtype,
            format_version,
            extension_mismatch,
            mismatch_warning,
            header_valid,
            metadata_summary,
            parser_risk: def.parser_risk,
            viewer_available: def.viewer,
            editor_available: def.editor,
            converter_available: def.converter,
        })
    }
}

fn has_strong_magic(h: &[u8]) -> bool {
    if h.len() < 4 {
        return false;
    }
    h.starts_with(b"GFN!")
        || h.starts_with(b"PK\x03\x04")
        || h.starts_with(b"Rar!\x1A\x07")
        || h.starts_with(b"7z\xBC\xAF\x27\x1C")
        || h.starts_with(b"%PDF-")
        || h.starts_with(b"\x89PNG\r\n\x1A\n")
        || h.starts_with(b"\xFF\xD8\xFF")
        || h.starts_with(b"GIF8")
        || h.starts_with(b"RIFF")
        || h.starts_with(b"fLaC")
        || h.starts_with(b"OggS")
        || h.starts_with(b"MZ")
        || h.starts_with(b"\x7FELF")
        || h.starts_with(b"SQLite format 3\0")
        || h.starts_with(b"\x28\xB5\x2F\xFD")
        || h.starts_with(b"\xFD7zXZ\x00")
        || h.starts_with(b"\x1F\x8B")
        || h.starts_with(b"BZh")
        || (h.len() >= 12 && &h[4..8] == b"ftyp")
        || h.starts_with(b"\x1A\x45\xDF\xA3")
}

fn detect_signature_id(
    path: &Path,
    h: &[u8],
    size_bytes: u64,
    container_type: &mut Option<String>,
    codec_or_subtype: &mut Option<String>,
    format_version: &mut Option<String>,
    header_valid: &mut bool,
    metadata: &mut Vec<(String, String)>,
) -> String {
    if h.starts_with(b"GFN!") {
        *container_type = Some("GFN Container".into());
        if h.len() >= 6 {
            let ver = u16::from_le_bytes([h[4], h[5]]);
            *format_version = Some(format!("v{ver}"));
        }
        return "gfn".into();
    }
    if h.starts_with(b"PK\x03\x04") || h.starts_with(b"PK\x05\x06") {
        *container_type = Some("ZIP Container".into());
        return classify_zip_container(path, codec_or_subtype, metadata);
    }
    if h.starts_with(b"Rar!\x1A\x07\x01\x00") {
        *container_type = Some("RAR5 Archive".into());
        *format_version = Some("5.0".into());
        return "rar".into();
    }
    if h.starts_with(b"Rar!\x1A\x07\x00") {
        *container_type = Some("RAR4 Archive".into());
        *format_version = Some("4.x".into());
        return "rar".into();
    }
    if h.starts_with(b"7z\xBC\xAF\x27\x1C") {
        *container_type = Some("7-Zip Container".into());
        if h.len() >= 8 {
            *format_version = Some(format!("{}.{}", h[6], h[7]));
        }
        return "7z".into();
    }
    if h.starts_with(b"\x28\xB5\x2F\xFD") {
        *container_type = Some("Zstandard Frame".into());
        return "zst".into();
    }
    if h.starts_with(b"\xFD7zXZ\x00") {
        *container_type = Some("XZ Stream".into());
        return "xz".into();
    }
    if h.starts_with(b"\x1F\x8B") {
        *container_type = Some("Gzip Stream".into());
        return "gz".into();
    }
    if h.starts_with(b"BZh") {
        *container_type = Some("BZip2 Stream".into());
        return "bz2".into();
    }
    if h.len() >= 263 && &h[257..262] == b"ustar" {
        *container_type = Some("POSIX TAR".into());
        return "tar".into();
    }
    if h.starts_with(b"%PDF-") {
        *container_type = Some("PDF Document".into());
        let ver_line = String::from_utf8_lossy(&h[5..h.len().min(12)]);
        let ver = ver_line.lines().next().unwrap_or("").trim().to_string();
        *format_version = Some(ver);
        return "pdf".into();
    }
    if h.starts_with(b"{\\rtf") {
        *container_type = Some("Rich Text Format".into());
        return "rtf".into();
    }
    if h.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") {
        *container_type = Some("OLE2 Compound Document".into());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        return match ext.as_str() {
            "xls" => "xls".into(),
            "ppt" => "ppt".into(),
            _ => "doc".into(),
        };
    }
    if h.starts_with(b"\x89PNG\r\n\x1A\n") {
        *container_type = Some("PNG Image".into());
        if h.len() >= 24 && &h[12..16] == b"IHDR" {
            let w = u32::from_be_bytes([h[16], h[17], h[18], h[19]]);
            let hgt = u32::from_be_bytes([h[20], h[21], h[22], h[23]]);
            metadata.push(("dimensions".into(), format!("{w}x{hgt}")));
        }
        return "png".into();
    }
    if h.starts_with(b"\xFF\xD8\xFF") {
        *container_type = Some("JPEG / JFIF / EXIF".into());
        return "jpg".into();
    }
    if h.starts_with(b"GIF87a") || h.starts_with(b"GIF89a") {
        *container_type = Some("GIF".into());
        *format_version = Some(String::from_utf8_lossy(&h[3..6]).to_string());
        return "gif".into();
    }
    if h.starts_with(b"BM") && h.len() >= 14 {
        *container_type = Some("BMP".into());
        return "bmp".into();
    }
    if h.starts_with(b"II*\0") || h.starts_with(b"MM\0*") {
        *container_type = Some("TIFF".into());
        return "tiff".into();
    }
    if h.starts_with(b"\x00\x00\x01\x00") {
        *container_type = Some("ICO".into());
        return "ico".into();
    }
    if h.starts_with(b"qoif") {
        *container_type = Some("QOI Image".into());
        return "qoi".into();
    }
    if h.starts_with(b"RIFF") && h.len() >= 12 {
        let sub = &h[8..12];
        *container_type = Some("RIFF Container".into());
        *codec_or_subtype = Some(String::from_utf8_lossy(sub).to_string());
        return match sub {
            b"WEBP" => "webp".into(),
            b"WAVE" => "wav".into(),
            b"AVI " => "avi".into(),
            _ => "bin".into(),
        };
    }
    if h.starts_with(b"FORM") && h.len() >= 12 && &h[8..12] == b"AIFF" {
        *container_type = Some("IFF/AIFF".into());
        return "aiff".into();
    }
    if h.starts_with(b"fLaC") {
        *container_type = Some("FLAC Stream".into());
        *codec_or_subtype = Some("FLAC Lossless".into());
        return "flac".into();
    }
    if h.starts_with(b"OggS") {
        *container_type = Some("Ogg Container".into());
        if h.windows(6).any(|w| w == b"vorbis") {
            *codec_or_subtype = Some("Vorbis".into());
            return "ogg".into();
        }
        if h.windows(8).any(|w| w == b"OpusHead") {
            *codec_or_subtype = Some("Opus".into());
            return "opus".into();
        }
        return "ogg".into();
    }
    if h.starts_with(b"ID3") || (h.len() >= 2 && h[0] == 0xFF && (h[1] & 0xE0) == 0xE0) {
        *container_type = Some("MPEG Audio".into());
        *codec_or_subtype = Some("MP3".into());
        return "mp3".into();
    }
    if h.len() >= 12 && &h[4..8] == b"ftyp" {
        let brand = String::from_utf8_lossy(&h[8..12]).to_string();
        *container_type = Some("ISO Base Media (ISOBMFF)".into());
        *codec_or_subtype = Some(brand.clone());
        return match brand.as_str() {
            "avif" | "avis" => "avif".into(),
            "heic" | "heix" | "mif1" => "heic".into(),
            "qt  " => "mov".into(),
            "M4A " | "M4B " => "m4a".into(),
            "3gp4" | "3gp5" | "3gp6" => "3gp".into(),
            _ => "mp4".into(),
        };
    }
    if h.starts_with(b"\x1A\x45\xDF\xA3") {
        *container_type = Some("EBML / Matroska".into());
        if h.windows(4).any(|w| w == b"webm") {
            *codec_or_subtype = Some("WebM (VP8/VP9/AV1)".into());
            return "webm".into();
        }
        *codec_or_subtype = Some("Matroska".into());
        return "mkv".into();
    }
    if h.starts_with(b"FLV\x01") {
        *container_type = Some("Flash Video".into());
        return "flv".into();
    }
    if h.starts_with(b"\x30\x26\xB2\x75\x8E\x66\xCF\x11") {
        *container_type = Some("ASF Container".into());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        return if ext == "wma" { "wma".into() } else { "wmv".into() };
    }
    if h.starts_with(b"SQLite format 3\0") {
        *container_type = Some("SQLite 3 Database".into());
        return "sqlite".into();
    }
    if h.starts_with(b"PAR1") {
        *container_type = Some("Apache Parquet".into());
        return "parquet".into();
    }
    if h.starts_with(b"\x93NUMPY") {
        *container_type = Some("NumPy Array".into());
        return "npy".into();
    }
    if h.starts_with(b"glTF") {
        *container_type = Some("GLTF Binary (GLB)".into());
        return "glb".into();
    }
    if h.starts_with(b"ply\n") || h.starts_with(b"ply\r\n") {
        *container_type = Some("Polygon File Format".into());
        return "ply".into();
    }
    if h.starts_with(b"wOFF") {
        *container_type = Some("WOFF 1.0 Font".into());
        return "woff".into();
    }
    if h.starts_with(b"wOF2") {
        *container_type = Some("WOFF 2.0 Font".into());
        return "woff2".into();
    }
    if h.starts_with(b"\x00\x01\x00\x00\x00") {
        *container_type = Some("TrueType SFNT".into());
        return "ttf".into();
    }
    if h.starts_with(b"OTTO") {
        *container_type = Some("OpenType CFF".into());
        return "otf".into();
    }
    if h.starts_with(b"MZ") {
        *container_type = Some("PE/COFF Binary".into());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        return if ext == "dll" { "pe_dll".into() } else { "pe_exe".into() };
    }
    if h.starts_with(b"\x7FELF") {
        *container_type = Some("ELF Binary".into());
        return "elf".into();
    }
    if h.starts_with(b"-----BEGIN ") {
        *container_type = Some("PEM Certificate / Key".into());
        return "pem".into();
    }

    // Text-based & structured heuristics
    if is_likely_utf8_text(h) || size_bytes == 0 {
        let text = String::from_utf8_lossy(h);
        let trimmed = text.trim_start();
        if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && text.contains("<svg")) {
            return "svg".into();
        }
        if trimmed.starts_with("<!DOCTYPE html") || trimmed.starts_with("<html") {
            return "html".into();
        }
        if trimmed.starts_with("<?xml") || trimmed.starts_with('<') && trimmed.contains("</") {
            return "xml".into();
        }
        if (trimmed.starts_with('{') || trimmed.starts_with('['))
            && trimmed.contains(':')
        {
            if text.contains("\"nbformat\"") && text.contains("\"cells\"") {
                return "ipynb".into();
            }
            return "json".into();
        }
        if trimmed.starts_with("solid ") && text.contains("facet normal") {
            return "stl".into();
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(id) = match_text_ext(&ext) {
            return id.into();
        }
        return "txt".into();
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "stl" && size_bytes >= 84 {
        return "stl".into();
    }
    if ext == "der" || ext == "cer" || ext == "crt" {
        if h.starts_with(&[0x30, 0x82]) {
            return "der".into();
        }
    }

    *header_valid = !h.is_empty() || size_bytes == 0;
    "bin".into()
}

fn classify_zip_container(
    path: &Path,
    codec_or_subtype: &mut Option<String>,
    metadata: &mut Vec<(String, String)>,
) -> String {
    let Ok(f) = File::open(path) else {
        return "zip".into();
    };
    let Ok(mut archive) = ZipArchive::new(f) else {
        return "zip".into();
    };
    let mut names = HashSet::new();
    let count = archive.len().min(64);
    for i in 0..count {
        if let Ok(entry) = archive.by_index_raw(i) {
            names.insert(entry.name().to_string());
        }
    }
    metadata.push(("zip_entries".into(), archive.len().to_string()));

    if names.iter().any(|n| n.starts_with("word/")) {
        *codec_or_subtype = Some("Office Open XML (Word)".into());
        return "docx".into();
    }
    if names.iter().any(|n| n.starts_with("xl/")) {
        *codec_or_subtype = Some("Office Open XML (Excel)".into());
        return "xlsx".into();
    }
    if names.iter().any(|n| n.starts_with("ppt/")) {
        *codec_or_subtype = Some("Office Open XML (PowerPoint)".into());
        return "pptx".into();
    }
    if let Ok(mut mimetype_file) = archive.by_name("mimetype") {
        let mut s = String::new();
        let _ = mimetype_file.read_to_string(&mut s);
        let s = s.trim();
        if s == "application/epub+zip" {
            *codec_or_subtype = Some("EPUB E-Book".into());
            return "epub".into();
        }
        if s == "application/vnd.oasis.opendocument.text" {
            return "odt".into();
        }
        if s == "application/vnd.oasis.opendocument.spreadsheet" {
            return "ods".into();
        }
        if s == "application/vnd.oasis.opendocument.presentation" {
            return "odp".into();
        }
    }
    if names.iter().any(|n| n == "META-INF/MANIFEST.MF") {
        *codec_or_subtype = Some("Java Archive".into());
        return "jar".into();
    }
    "zip".into()
}

fn inspect_pe_header(file: &mut File) -> Option<(&'static str, bool)> {
    file.seek(SeekFrom::Start(0x3C)).ok()?;
    let mut off_buf = [0u8; 4];
    file.read_exact(&mut off_buf).ok()?;
    let pe_off = u32::from_le_bytes(off_buf) as u64;
    file.seek(SeekFrom::Start(pe_off)).ok()?;
    let mut sig = [0u8; 24];
    file.read_exact(&mut sig).ok()?;
    if &sig[..4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes([sig[4], sig[5]]);
    let characteristics = u16::from_le_bytes([sig[22], sig[23]]);
    let arch = match machine {
        0x8664 => "x86_64 (AMD64)",
        0xAA64 => "ARM64",
        0x014C => "x86 (32-bit)",
        _ => "PE Unknown Arch",
    };
    let is_dll = (characteristics & 0x2000) != 0;
    Some((arch, is_dll))
}

fn is_likely_utf8_text(h: &[u8]) -> bool {
    if h.is_empty() {
        return true;
    }
    if h.contains(&0) {
        return false;
    }
    std::str::from_utf8(h).is_ok()
}

fn is_plain_text_extension(ext: &str) -> bool {
    matches!(
        ext,
        "txt"
            | "md"
            | "markdown"
            | "csv"
            | "tsv"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "cfg"
            | "conf"
            | "log"
            | "rs"
            | "py"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "css"
            | "scss"
            | "sql"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "go"
            | "java"
            | "sh"
            | "ps1"
            | "bat"
            | "obj"
            | "gltf"
            | "dxf"
    )
}

fn match_text_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "md" | "markdown" => Some("md"),
        "csv" => Some("csv"),
        "tsv" => Some("tsv"),
        "yaml" | "yml" => Some("yaml"),
        "toml" => Some("toml"),
        "sql" => Some("sql"),
        "css" => Some("css"),
        "js" => Some("js"),
        "ts" | "tsx" => Some("ts"),
        "py" => Some("py"),
        "rs" => Some("rs"),
        "log" => Some("log"),
        "ini" | "cfg" | "conf" => Some("ini"),
        "obj" => Some("obj"),
        "gltf" => Some("gltf"),
        "dxf" => Some("dxf"),
        _ => None,
    }
}

fn fmt(
    id: &str,
    name: &str,
    exts: &[&str],
    category: FormatCategory,
    mime: &str,
    sig: &str,
    status: SupportStatus,
    viewer: bool,
    editor: bool,
    converter: bool,
    compression_friendly: bool,
    metadata_capable: bool,
    parser_risk: ParserRisk,
) -> FormatDefinition {
    FormatDefinition {
        id: id.into(),
        name: name.into(),
        extensions: exts.iter().map(|s| (*s).into()).collect(),
        category,
        mime: mime.into(),
        signature_hex: sig.into(),
        support_status: status,
        viewer,
        editor,
        converter,
        compression_friendly,
        metadata_capable,
        parser_risk,
    }
}

fn builtin_formats() -> Vec<FormatDefinition> {
    use FormatCategory::*;
    use ParserRisk::*;
    use SupportStatus::*;
    vec![
        // Proprietary & Archives
        fmt("gfn", "GFN Secure Archive", &["gfn"], Archive, "application/x-gfn-archive", "47 46 4E 21", Full, true, true, true, false, true, Medium),
        fmt("zip", "ZIP Archive", &["zip"], Archive, "application/zip", "50 4B 03 04", Full, true, true, true, false, true, Medium),
        fmt("7z", "7-Zip Archive", &["7z"], Archive, "application/x-7z-compressed", "37 7A BC AF 27 1C", Full, true, true, true, false, true, Medium),
        fmt("rar", "RAR Archive", &["rar"], Archive, "application/vnd.rar", "52 61 72 21 1A 07", Partial, true, false, true, false, true, High),
        fmt("tar", "POSIX TAR Archive", &["tar"], Archive, "application/x-tar", "75 73 74 61 72 (@257)", Full, true, true, true, true, true, Low),
        fmt("gz", "Gzip Compressed Stream", &["gz", "tgz"], Archive, "application/gzip", "1F 8B", Full, true, false, true, false, false, Low),
        fmt("bz2", "BZip2 Compressed Stream", &["bz2", "tbz2"], Archive, "application/x-bzip2", "42 5A 68", Full, true, false, true, false, false, Low),
        fmt("xz", "XZ / LZMA2 Stream", &["xz", "txz"], Archive, "application/x-xz", "FD 37 7A 58 5A 00", Full, true, false, true, false, false, Medium),
        fmt("zst", "Zstandard Frame", &["zst", "tzst"], Archive, "application/zstd", "28 B5 2F FD", Full, true, false, true, false, false, Low),
        fmt("jar", "Java Archive", &["jar"], Archive, "application/java-archive", "50 4B 03 04", Partial, true, false, true, false, false, Medium),
        // Documents
        fmt("pdf", "Portable Document Format", &["pdf"], Document, "application/pdf", "25 50 44 46 2D", Full, true, true, true, true, true, High),
        fmt("docx", "Microsoft Word (OpenXML)", &["docx"], Document, "application/vnd.openxmlformats-officedocument.wordprocessingml.document", "50 4B 03 04 + word/", Full, true, true, true, true, true, Medium),
        fmt("doc", "Microsoft Word Legacy (OLE2)", &["doc"], Document, "application/msword", "D0 CF 11 E0 A1 B1 1A E1", Partial, true, false, true, true, true, High),
        fmt("odt", "OpenDocument Text", &["odt"], Document, "application/vnd.oasis.opendocument.text", "50 4B 03 04 + mimetype", Full, true, true, true, true, true, Medium),
        fmt("rtf", "Rich Text Format", &["rtf"], Document, "application/rtf", "7B 5C 72 74 66", Full, true, true, true, true, false, Medium),
        fmt("epub", "EPUB Electronic Publication", &["epub"], Document, "application/epub+zip", "50 4B 03 04 + epub", Partial, true, false, true, true, true, Medium),
        fmt("txt", "Plain Text", &["txt"], Document, "text/plain", "UTF-8/ASCII", Full, true, true, true, true, false, Low),
        fmt("md", "Markdown Document", &["md", "markdown"], Document, "text/markdown", "UTF-8", Full, true, true, true, true, false, Low),
        fmt("html", "HTML Document", &["html", "htm"], Document, "text/html", "3C 68 74 6D 6C", Full, true, true, true, true, false, Medium),
        fmt("xml", "XML Document", &["xml"], Document, "application/xml", "3C 3F 78 6D 6C", Full, true, true, true, true, false, Medium),
        // Spreadsheets
        fmt("xlsx", "Microsoft Excel (OpenXML)", &["xlsx"], Spreadsheet, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "50 4B 03 04 + xl/", Full, true, true, true, true, true, Medium),
        fmt("xlsm", "Excel Macro-Enabled", &["xlsm"], Spreadsheet, "application/vnd.ms-excel.sheet.macroEnabled.12", "50 4B 03 04 + xl/", Partial, true, false, true, true, true, High),
        fmt("xlsb", "Excel Binary Workbook", &["xlsb"], Spreadsheet, "application/vnd.ms-excel.sheet.binary.macroEnabled.12", "50 4B 03 04", Partial, true, false, true, true, false, Medium),
        fmt("xls", "Microsoft Excel Legacy", &["xls"], Spreadsheet, "application/vnd.ms-excel", "D0 CF 11 E0 A1 B1 1A E1", Partial, true, false, true, true, true, High),
        fmt("ods", "OpenDocument Spreadsheet", &["ods"], Spreadsheet, "application/vnd.oasis.opendocument.spreadsheet", "50 4B 03 04 + mimetype", Full, true, true, true, true, true, Medium),
        fmt("csv", "Comma-Separated Values", &["csv"], Spreadsheet, "text/csv", "UTF-8", Full, true, true, true, true, false, Low),
        fmt("tsv", "Tab-Separated Values", &["tsv"], Spreadsheet, "text/tab-separated-values", "UTF-8", Full, true, true, true, true, false, Low),
        // Presentations
        fmt("pptx", "Microsoft PowerPoint (OpenXML)", &["pptx", "ppsx"], Presentation, "application/vnd.openxmlformats-officedocument.presentationml.presentation", "50 4B 03 04 + ppt/", Full, true, true, true, true, true, Medium),
        fmt("ppt", "Microsoft PowerPoint Legacy", &["ppt"], Presentation, "application/vnd.ms-powerpoint", "D0 CF 11 E0 A1 B1 1A E1", InspectOnly, false, false, false, true, true, High),
        fmt("odp", "OpenDocument Presentation", &["odp"], Presentation, "application/vnd.oasis.opendocument.presentation", "50 4B 03 04 + mimetype", Partial, true, false, true, true, true, Medium),
        // Images
        fmt("png", "Portable Network Graphics", &["png"], Image, "image/png", "89 50 4E 47 0D 0A 1A 0A", Full, true, true, true, false, true, Low),
        fmt("jpg", "JPEG Image", &["jpg", "jpeg"], Image, "image/jpeg", "FF D8 FF", Full, true, true, true, false, true, Low),
        fmt("webp", "WebP Image", &["webp"], Image, "image/webp", "52 49 46 46 .. 57 45 42 50", Full, true, true, true, false, true, Low),
        fmt("gif", "GIF Image", &["gif"], Image, "image/gif", "47 49 46 38", Full, true, true, true, false, false, Low),
        fmt("svg", "Scalable Vector Graphics", &["svg"], Image, "image/svg+xml", "3C 73 76 67", Full, true, true, true, true, false, Medium),
        fmt("bmp", "Windows Bitmap", &["bmp"], Image, "image/bmp", "42 4D", Full, true, true, true, true, false, Low),
        fmt("tiff", "Tagged Image File Format", &["tif", "tiff"], Image, "image/tiff", "49 49 2A 00 / 4D 4D 00 2A", Full, true, true, true, true, true, Medium),
        fmt("ico", "Windows Icon", &["ico"], Image, "image/x-icon", "00 00 01 00", Full, true, true, true, true, false, Low),
        fmt("qoi", "Quite OK Image", &["qoi"], Image, "image/qoi", "71 6F 69 66", Full, true, true, true, false, false, Low),
        fmt("avif", "AV1 Image File Format", &["avif"], Image, "image/avif", ".. 66 74 79 70 61 76 69 66", Partial, true, false, true, false, true, Medium),
        fmt("heic", "HEIF / HEIC Image", &["heic", "heif"], Image, "image/heic", ".. 66 74 79 70 68 65 69 63", InspectOnly, false, false, false, false, true, Medium),
        // Audio
        fmt("wav", "Waveform Audio", &["wav"], Audio, "audio/wav", "52 49 46 46 .. 57 41 56 45", Full, true, true, true, true, true, Low),
        fmt("mp3", "MPEG Layer-3 Audio", &["mp3"], Audio, "audio/mpeg", "49 44 33 / FF FB", Full, true, false, true, false, true, Low),
        fmt("flac", "Free Lossless Audio Codec", &["flac"], Audio, "audio/flac", "66 4C 61 43", Full, true, false, true, false, true, Low),
        fmt("ogg", "Ogg Vorbis Audio", &["ogg"], Audio, "audio/ogg", "4F 67 67 53", Full, true, false, true, false, true, Low),
        fmt("opus", "Ogg Opus Audio", &["opus"], Audio, "audio/opus", "4F 67 67 53 .. OpusHead", Partial, true, false, false, false, true, Low),
        fmt("aac", "AAC ADTS Audio", &["aac"], Audio, "audio/aac", "FF F1 / FF F9", Partial, true, false, true, false, false, Low),
        fmt("m4a", "MPEG-4 Audio", &["m4a"], Audio, "audio/mp4", ".. 66 74 79 70 4D 34 41", Full, true, false, true, false, true, Low),
        fmt("aiff", "Audio Interchange File Format", &["aif", "aiff"], Audio, "audio/aiff", "46 4F 52 4D .. 41 49 46 46", Full, true, false, true, true, true, Low),
        fmt("wma", "Windows Media Audio", &["wma"], Audio, "audio/x-ms-wma", "30 26 B2 75 8E 66 CF 11", InspectOnly, false, false, false, false, true, Medium),
        // Video
        fmt("mp4", "MPEG-4 Video", &["mp4", "m4v"], Video, "video/mp4", ".. 66 74 79 70", Full, true, false, false, false, true, Medium),
        fmt("mkv", "Matroska Video", &["mkv"], Video, "video/x-matroska", "1A 45 DF A3", Partial, true, false, false, false, true, Medium),
        fmt("webm", "WebM Video", &["webm"], Video, "video/webm", "1A 45 DF A3 .. webm", Full, true, false, false, false, true, Medium),
        fmt("avi", "Audio Video Interleave", &["avi"], Video, "video/x-msvideo", "52 49 46 46 .. 41 56 49 20", Partial, true, false, false, false, true, Medium),
        fmt("mov", "QuickTime Movie", &["mov"], Video, "video/quicktime", ".. 66 74 79 70 71 74", Partial, true, false, false, false, true, Medium),
        fmt("wmv", "Windows Media Video", &["wmv"], Video, "video/x-ms-wmv", "30 26 B2 75 8E 66 CF 11", InspectOnly, false, false, false, false, true, Medium),
        fmt("flv", "Flash Video", &["flv"], Video, "video/x-flv", "46 4C 56 01", InspectOnly, false, false, false, false, true, Medium),
        fmt("3gp", "3GPP Multimedia", &["3gp"], Video, "video/3gpp", ".. 66 74 79 70 33 67 70", InspectOnly, false, false, false, false, true, Low),
        // Data & Developer
        fmt("json", "JSON Data", &["json"], DataDeveloper, "application/json", "UTF-8", Full, true, true, true, true, false, Low),
        fmt("yaml", "YAML Document", &["yaml", "yml"], DataDeveloper, "application/yaml", "UTF-8", Full, true, true, true, true, false, Medium),
        fmt("toml", "TOML Configuration", &["toml"], DataDeveloper, "application/toml", "UTF-8", Full, true, true, true, true, false, Low),
        fmt("sql", "SQL Script", &["sql"], DataDeveloper, "application/sql", "UTF-8", Full, true, true, true, true, false, Low),
        fmt("sqlite", "SQLite 3 Database", &["sqlite", "db", "sqlite3"], DataDeveloper, "application/vnd.sqlite3", "53 51 4C 69 74 65", Full, true, false, true, true, true, Medium),
        fmt("parquet", "Apache Parquet", &["parquet"], DataDeveloper, "application/vnd.apache.parquet", "50 41 52 31", InspectOnly, true, false, false, false, true, Medium),
        fmt("npy", "NumPy Array", &["npy"], DataDeveloper, "application/x-npy", "93 4E 55 4D 50 59", Full, true, false, true, true, true, Medium),
        fmt("ipynb", "Jupyter Notebook", &["ipynb"], DataDeveloper, "application/x-ipynb+json", "UTF-8 JSON", Full, true, true, true, true, false, Low),
        fmt("css", "Cascading Style Sheets", &["css"], DataDeveloper, "text/css", "UTF-8", Full, true, true, false, true, false, Low),
        fmt("js", "JavaScript Source", &["js", "mjs"], DataDeveloper, "text/javascript", "UTF-8", Full, true, true, false, true, false, Low),
        fmt("ts", "TypeScript Source", &["ts", "tsx"], DataDeveloper, "text/typescript", "UTF-8", Full, true, true, false, true, false, Low),
        fmt("py", "Python Source", &["py"], DataDeveloper, "text/x-python", "UTF-8", Full, true, true, false, true, false, Low),
        fmt("rs", "Rust Source", &["rs"], DataDeveloper, "text/rust", "UTF-8", Full, true, true, false, true, false, Low),
        fmt("ini", "Configuration File", &["ini", "cfg", "conf"], DataDeveloper, "text/plain", "UTF-8", Full, true, true, false, true, false, Low),
        fmt("log", "Log File", &["log"], DataDeveloper, "text/plain", "UTF-8", Full, true, true, true, true, false, Low),
        // 3D & CAD
        fmt("obj", "Wavefront OBJ 3D", &["obj"], Cad3d, "model/obj", "UTF-8", Full, true, true, true, true, false, Low),
        fmt("stl", "Stereolithography 3D", &["stl"], Cad3d, "model/stl", "solid / 80-byte header", Full, true, false, true, true, false, Low),
        fmt("ply", "Polygon 3D Mesh", &["ply"], Cad3d, "model/ply", "70 6C 79", Full, true, false, true, true, false, Low),
        fmt("gltf", "glTF 2.0 JSON", &["gltf"], Cad3d, "model/gltf+json", "UTF-8 JSON", Full, true, true, true, true, false, Low),
        fmt("glb", "glTF 2.0 Binary", &["glb"], Cad3d, "model/gltf-binary", "67 6C 54 46", Partial, true, false, true, true, false, Low),
        fmt("dxf", "AutoCAD DXF Drawing", &["dxf"], Cad3d, "image/vnd.dxf", "UTF-8 ASCII", Partial, true, true, false, true, false, Medium),
        // Fonts
        fmt("ttf", "TrueType Font", &["ttf"], Font, "font/ttf", "00 01 00 00 00", Full, true, false, true, true, true, Low),
        fmt("otf", "OpenType Font", &["otf"], Font, "font/otf", "4F 54 54 4F", Full, true, false, true, true, true, Low),
        fmt("woff", "Web Open Font Format 1.0", &["woff"], Font, "font/woff", "77 4F 46 46", Full, true, false, true, false, true, Low),
        fmt("woff2", "Web Open Font Format 2.0", &["woff2"], Font, "font/woff2", "77 4F 46 32", InspectOnly, true, false, false, false, true, Low),
        // Certificates & Binaries
        fmt("pem", "PEM Certificate / Key", &["pem"], SecurityCert, "application/x-pem-file", "2D 2D 2D 2D 2D 42 45 47 49 4E", Full, true, true, true, true, true, Low),
        fmt("der", "DER X.509 Certificate", &["der", "cer", "crt"], SecurityCert, "application/pkix-cert", "30 82", Full, true, false, true, true, true, Low),
        fmt("pe_exe", "Windows PE Executable", &["exe"], ExecutableLib, "application/vnd.microsoft.portable-executable", "4D 5A", InspectOnly, true, false, false, true, true, High),
        fmt("pe_dll", "Windows Dynamic Library", &["dll"], ExecutableLib, "application/x-msdownload", "4D 5A", InspectOnly, true, false, false, true, true, High),
        fmt("elf", "ELF Executable / Object", &["elf", "so"], ExecutableLib, "application/x-elf", "7F 45 4C 46", InspectOnly, true, false, false, true, true, High),
        fmt("bin", "Generic Binary Stream", &["bin", "dat"], ExecutableLib, "application/octet-stream", "Unstructured", InspectOnly, true, false, false, true, false, Medium),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn detects_extension_mismatch_on_spoofed_png() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("innocent.txt");
        let mut f = File::create(&path).unwrap();
        // Write valid PNG magic bytes into a .txt file
        f.write_all(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13])
            .unwrap();
        f.write_all(b"IHDR\x00\x00\x00\x10\x00\x00\x00\x10\x08\x02\x00\x00\x00")
            .unwrap();

        let reg = FormatRegistry::new();
        let insp = reg.inspect_file(&path).unwrap();
        assert_eq!(insp.detected_format_id, "png");
        assert!(insp.extension_mismatch);
        assert!(insp.mismatch_warning.is_some());
    }

    #[test]
    fn registry_has_over_80_formats() {
        let reg = FormatRegistry::new();
        assert!(reg.list().len() >= 80);
    }
}
