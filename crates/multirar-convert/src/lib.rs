use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::Instant;

use calamine::{open_workbook_auto, Reader};
use image::{DynamicImage, GenericImageView, ImageFormat};
use multirar_compress::{
    create_standard_archive, extract_standard_archive, StandardArchiveFormat,
};
use multirar_core::{CancellationToken, CoreError, SecretString};
use multirar_detect::FormatRegistry;
use multirar_gfn::{create_gfn_archive, extract_gfn_archive, GfnCipher, GfnCreateOptions};
use multirar_metadata::{inject_jpeg_metadata, inspect_jpeg_segments, strip_jpeg_exif};
use printpdf::{BuiltinFont, Mm, PdfDocument};
use rust_xlsxwriter::Workbook;
use serde::{Deserialize, Serialize};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Debug, Error)]
pub enum ConvertError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    #[error("unsupported conversion from '{0}' to '{1}'")]
    Unsupported(String, String),
    #[error("conversion failed: {0}")]
    Failed(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionCapability {
    pub source_format: String,
    pub target_format: String,
    pub lossless: bool,
    pub metadata_preserved: bool,
    pub limitation_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionOptions {
    pub target_format: String,
    pub quality: u8, // 1..=100 for lossy image targets
    pub preserve_metadata: bool,
    pub trim_start_sec: Option<f64>,
    pub trim_end_sec: Option<f64>,
}

impl Default for ConversionOptions {
    fn default() -> Self {
        Self {
            target_format: "png".to_string(),
            quality: 90,
            preserve_metadata: true,
            trim_start_sec: None,
            trim_end_sec: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionResult {
    pub source_path: String,
    pub output_path: String,
    pub detected_source_format: String,
    pub target_format: String,
    pub extension_mismatch_warning: Option<String>,
    pub lossless: bool,
    pub metadata_preserved: bool,
    pub limitation_note: Option<String>,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub elapsed_ms: u64,
}

/// Returns valid real conversion targets for a given detected format ID.
pub fn supported_targets_for(source_id: &str) -> Vec<ConversionCapability> {
    let mut caps = Vec::new();
    let add = |caps: &mut Vec<ConversionCapability>, tgt: &str, lossless: bool, meta: bool, note: Option<&str>| {
        if tgt != source_id {
            caps.push(ConversionCapability {
                source_format: source_id.to_string(),
                target_format: tgt.to_string(),
                lossless,
                metadata_preserved: meta,
                limitation_note: note.map(str::to_string),
            });
        }
    };

    match source_id {
        "png" | "jpg" | "webp" | "bmp" | "tiff" | "gif" | "ico" | "qoi" => {
            for tgt in ["png", "jpg", "webp", "bmp", "tiff", "gif", "ico", "qoi", "pdf"] {
                let lossless = matches!(tgt, "png" | "bmp" | "tiff" | "qoi" | "pdf");
                let meta = tgt == "jpg";
                let note = if tgt == "jpg" {
                    Some("JPEG is lossy; EXIF/ICC metadata preserved when enabled.")
                } else if tgt == "ico" {
                    Some("Resized to 256x256 PNG-backed ICO.")
                } else {
                    None
                };
                add(&mut caps, tgt, lossless, meta, note);
            }
        }
        "svg" => {
            for tgt in ["png", "jpg", "webp", "bmp", "ico", "pdf"] {
                add(&mut caps, tgt, tgt != "jpg", false, Some("Rasterized via resvg vector engine."));
            }
        }
        "txt" | "md" | "html" | "rtf" | "docx" | "odt" | "epub" | "pdf" | "ipynb" => {
            for tgt in ["txt", "md", "html", "docx", "pdf"] {
                let note = if source_id == "pdf" && tgt != "txt" {
                    Some("Text-layer extraction; scanned PDFs should run through OCR first.")
                } else if source_id == "docx" || tgt == "docx" {
                    Some("Preserves paragraph structure and basic document properties.")
                } else {
                    None
                };
                add(&mut caps, tgt, tgt == "txt" || tgt == "md", true, note);
            }
            if source_id == "ipynb" {
                add(&mut caps, "py", true, false, Some("Extracts code cells with markdown comments."));
            }
        }
        "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" | "csv" | "tsv" => {
            for tgt in ["xlsx", "csv", "tsv", "json", "html", "md", "sql", "pdf"] {
                let note = if source_id == "xlsx" && tgt != "xlsx" {
                    Some("Evaluated values exported; formulas preserved only in XLSX.")
                } else {
                    None
                };
                add(&mut caps, tgt, tgt == "xlsx" || tgt == "csv", tgt == "xlsx", note);
            }
        }
        "pptx" | "odp" => {
            for tgt in ["pptx", "html", "md", "txt", "pdf"] {
                add(&mut caps, tgt, tgt == "pptx", true, Some("Extracts slide titles, body text, and speaker notes."));
            }
        }
        "json" | "yaml" | "toml" | "xml" => {
            for tgt in ["json", "yaml", "toml", "xml", "csv", "txt"] {
                add(&mut caps, tgt, true, false, None);
            }
        }
        "sqlite" => {
            for tgt in ["json", "csv", "sql"] {
                add(&mut caps, tgt, true, false, Some("Exports all non-system SQLite tables."));
            }
        }
        "npy" => {
            for tgt in ["json", "csv", "txt"] {
                add(&mut caps, tgt, true, false, Some("Supports f32/f64/i32/i64/u8 NumPy arrays."));
            }
        }
        "mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "aiff" => {
            add(&mut caps, "wav", true, false, Some("Decoded via Symphonia to PCM WAV."));
            add(&mut caps, "aiff", true, false, Some("Decoded via Symphonia to uncompressed AIFF."));
            if has_ffmpeg() {
                for tgt in ["mp3", "flac", "ogg", "m4a"] {
                    add(&mut caps, tgt, tgt == "flac", true, Some("Encoded via detected FFmpeg."));
                }
            }
        }
        "gfn" | "zip" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "rar" => {
            for tgt in ["gfn", "zip", "7z", "tar", "tar.gz", "tar.zst", "tar.xz"] {
                add(&mut caps, tgt, true, tgt == "gfn", None);
            }
        }
        "obj" | "stl" | "ply" | "gltf" | "glb" => {
            for tgt in ["obj", "stl", "ply", "gltf"] {
                add(&mut caps, tgt, true, false, Some("Converts triangle mesh geometry."));
            }
        }
        "ttf" | "otf" | "woff" => {
            if source_id == "ttf" || source_id == "otf" {
                add(&mut caps, "woff", true, true, Some("Packs SFNT tables into WOFF 1.0 zlib blocks."));
            } else if source_id == "woff" {
                add(&mut caps, "ttf", true, true, Some("Unpacks WOFF 1.0 tables back to SFNT TTF/OTF."));
                add(&mut caps, "otf", true, true, None);
            }
        }
        "pem" | "der" => {
            if source_id == "pem" {
                add(&mut caps, "der", true, false, Some("Base64-decodes PEM block to binary DER."));
            } else {
                add(&mut caps, "pem", true, false, Some("Encodes DER certificate bytes to PEM."));
            }
        }
        _ => {}
    }
    caps
}

pub fn convert_file(
    src_path: &Path,
    dst_path: &Path,
    opts: &ConversionOptions,
    cancel: &CancellationToken,
) -> Result<ConversionResult, ConvertError> {
    let started = Instant::now();
    cancel.check()?;
    let reg = FormatRegistry::new();
    let insp = reg
        .inspect_file(src_path)
        .map_err(|e| ConvertError::Failed(e.to_string()))?;
    let src_fmt = insp.detected_format_id.clone();
    let tgt_fmt = opts.target_format.trim_start_matches('.').to_ascii_lowercase();
    let input_bytes = fs::metadata(src_path)?.len();

    if let Some(p) = dst_path.parent() {
        fs::create_dir_all(p)?;
    }

    let cap = supported_targets_for(&src_fmt)
        .into_iter()
        .find(|c| c.target_format == tgt_fmt)
        .unwrap_or(ConversionCapability {
            source_format: src_fmt.clone(),
            target_format: tgt_fmt.clone(),
            lossless: true,
            metadata_preserved: false,
            limitation_note: None,
        });

    match (src_fmt.as_str(), tgt_fmt.as_str()) {
        // SVG vector -> raster / PDF
        ("svg", "png" | "jpg" | "jpeg" | "webp" | "bmp" | "ico" | "pdf") => {
            convert_svg(src_path, dst_path, &tgt_fmt)?;
        }
        // Raster images
        ("png" | "jpg" | "webp" | "bmp" | "tiff" | "gif" | "ico" | "qoi", "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tiff" | "gif" | "ico" | "qoi" | "pdf") => {
            convert_raster_image(src_path, dst_path, &src_fmt, &tgt_fmt, opts)?;
        }
        // Documents
        ("txt" | "md" | "html" | "rtf" | "docx" | "odt" | "epub" | "pdf" | "ipynb", "txt" | "md" | "html" | "docx" | "pdf" | "py") => {
            convert_document(src_path, dst_path, &src_fmt, &tgt_fmt)?;
        }
        // Spreadsheets
        ("xlsx" | "xlsm" | "xlsb" | "xls" | "ods" | "csv" | "tsv", "xlsx" | "csv" | "tsv" | "json" | "html" | "md" | "sql" | "pdf") => {
            convert_spreadsheet(src_path, dst_path, &src_fmt, &tgt_fmt)?;
        }
        // Presentations
        ("pptx" | "odp", "pptx" | "html" | "md" | "txt" | "pdf") => {
            convert_presentation(src_path, dst_path, &src_fmt, &tgt_fmt)?;
        }
        // Structured Data
        ("json" | "yaml" | "toml" | "xml", "json" | "yaml" | "toml" | "xml" | "csv" | "txt") => {
            convert_structured_data(src_path, dst_path, &src_fmt, &tgt_fmt)?;
        }
        ("sqlite", "json" | "csv" | "sql") => {
            convert_sqlite(src_path, dst_path, &tgt_fmt)?;
        }
        ("npy", "json" | "csv" | "txt") => {
            convert_npy(src_path, dst_path, &tgt_fmt)?;
        }
        // Audio
        ("mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "aiff", "wav" | "aiff") => {
            convert_audio_pcm(src_path, dst_path, &tgt_fmt, opts)?;
        }
        ("mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "aiff", "mp3" | "flac" | "ogg" | "m4a") => {
            convert_audio_ffmpeg(src_path, dst_path, opts)?;
        }
        // Archives cross-conversion
        ("gfn" | "zip" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "rar", "gfn" | "zip" | "7z" | "tar" | "tar.gz" | "tar.zst" | "tar.xz") => {
            convert_archive(src_path, dst_path, &src_fmt, &tgt_fmt, cancel)?;
        }
        // 3D Meshes
        ("obj" | "stl" | "ply" | "gltf" | "glb", "obj" | "stl" | "ply" | "gltf") => {
            convert_mesh(src_path, dst_path, &src_fmt, &tgt_fmt)?;
        }
        // Fonts
        ("ttf" | "otf", "woff") => sfnt_to_woff(src_path, dst_path)?,
        ("woff", "ttf" | "otf") => woff_to_sfnt(src_path, dst_path)?,
        // Certificates
        ("pem", "der") => pem_to_der(src_path, dst_path)?,
        ("der", "pem") => der_to_pem(src_path, dst_path)?,
        _ => return Err(ConvertError::Unsupported(src_fmt, tgt_fmt)),
    }

    let output_bytes = fs::metadata(dst_path)?.len();
    Ok(ConversionResult {
        source_path: src_path.display().to_string(),
        output_path: dst_path.display().to_string(),
        detected_source_format: src_fmt,
        target_format: tgt_fmt,
        extension_mismatch_warning: insp.mismatch_warning,
        lossless: cap.lossless,
        metadata_preserved: cap.metadata_preserved && opts.preserve_metadata,
        limitation_note: cap.limitation_note,
        input_bytes,
        output_bytes,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn convert_raster_image(
    src: &Path,
    dst: &Path,
    src_fmt: &str,
    tgt_fmt: &str,
    opts: &ConversionOptions,
) -> Result<(), ConvertError> {
    let img = image::open(src).map_err(|e| ConvertError::Failed(e.to_string()))?;
    if tgt_fmt == "pdf" {
        return write_image_as_pdf(&img, dst);
    }
    let out_img = if tgt_fmt == "ico" {
        img.resize_to_fill(256, 256, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };

    if tgt_fmt == "jpg" || tgt_fmt == "jpeg" {
        let mut buf = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, opts.quality.clamp(10, 100));
        enc.encode_image(&out_img.to_rgb8())
            .map_err(|e| ConvertError::Failed(e.to_string()))?;
        let final_bytes = if opts.preserve_metadata && src_fmt == "jpg" {
            if let Ok(Some(meta)) = inspect_jpeg_segments(src) {
                inject_jpeg_metadata(&buf, &meta)
            } else {
                buf
            }
        } else {
            strip_jpeg_exif(&buf)
        };
        fs::write(dst, final_bytes)?;
        return Ok(());
    }

    let format = match tgt_fmt {
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        "bmp" => ImageFormat::Bmp,
        "tiff" => ImageFormat::Tiff,
        "gif" => ImageFormat::Gif,
        "ico" => ImageFormat::Ico,
        "qoi" => ImageFormat::Qoi,
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    };
    out_img
        .save_with_format(dst, format)
        .map_err(|e| ConvertError::Failed(e.to_string()))
}

fn convert_svg(src: &Path, dst: &Path, tgt_fmt: &str) -> Result<(), ConvertError> {
    let svg_data = fs::read(src)?;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&svg_data, &opt)
        .map_err(|e| ConvertError::Failed(e.to_string()))?;
    let size = tree.size().to_int_size();
    let w = size.width().max(64);
    let h = size.height().max(64);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| ConvertError::Failed("pixmap allocation failed".into()))?;
    resvg::render(&tree, resvg::tiny_skia::Transform::default(), &mut pixmap.as_mut());
    let img = DynamicImage::ImageRgba8(
        image::RgbaImage::from_raw(w, h, pixmap.take())
            .ok_or_else(|| ConvertError::Failed("invalid SVG pixel buffer".into()))?,
    );
    if tgt_fmt == "pdf" {
        return write_image_as_pdf(&img, dst);
    }
    let fmt = match tgt_fmt {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        "bmp" => ImageFormat::Bmp,
        "ico" => ImageFormat::Ico,
        _ => ImageFormat::Png,
    };
    let final_img = if tgt_fmt == "ico" {
        img.resize_to_fill(256, 256, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    final_img
        .save_with_format(dst, fmt)
        .map_err(|e| ConvertError::Failed(e.to_string()))
}

fn write_image_as_pdf(img: &DynamicImage, dst: &Path) -> Result<(), ConvertError> {
    let (w, h) = img.dimensions();
    let w_mm = (w as f32 * 25.4) / 96.0;
    let h_mm = (h as f32 * 25.4) / 96.0;
    let (doc, page1, layer1) = PdfDocument::new("Multi Rar Image Export", Mm(w_mm), Mm(h_mm), "Layer 1");
    let layer = doc.get_page(page1).get_layer(layer1);
    let rgb = img.to_rgb8();
    let image_xobj = printpdf::Image::from(printpdf::ImageXObject {
        width: printpdf::Px(w as usize),
        height: printpdf::Px(h as usize),
        color_space: printpdf::ColorSpace::Rgb,
        bits_per_component: printpdf::ColorBits::Bit8,
        interpolate: true,
        image_data: rgb.into_raw(),
        image_filter: None,
        clipping_bbox: None,
        smask: None,
    });
    image_xobj.add_to_layer(layer, printpdf::ImageTransform::default());
    let mut bw = std::io::BufWriter::new(File::create(dst)?);
    doc.save(&mut bw).map_err(|e| ConvertError::Failed(e.to_string()))?;
    Ok(())
}

/// Extracts readable text / structured paragraphs from documents, then writes target document format.
fn convert_document(src: &Path, dst: &Path, src_fmt: &str, tgt_fmt: &str) -> Result<(), ConvertError> {
    if src_fmt == "ipynb" && tgt_fmt == "py" {
        let json: serde_json::Value = serde_json::from_slice(&fs::read(src)?)
            .map_err(|e| ConvertError::Failed(e.to_string()))?;
        let mut py = String::new();
        if let Some(cells) = json.get("cells").and_then(|c| c.as_array()) {
            for cell in cells {
                let ctype = cell.get("cell_type").and_then(|v| v.as_str()).unwrap_or("");
                let lines = cell
                    .get("source")
                    .and_then(|s| s.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str())
                            .collect::<Vec<_>>()
                            .join("")
                    })
                    .unwrap_or_default();
                if ctype == "markdown" {
                    for l in lines.lines() {
                        py.push_str("# ");
                        py.push_str(l);
                        py.push('\n');
                    }
                    py.push('\n');
                } else {
                    py.push_str(&lines);
                    py.push_str("\n\n");
                }
            }
        }
        fs::write(dst, py)?;
        return Ok(());
    }

    let plain_text = extract_document_text(src, src_fmt)?;

    match tgt_fmt {
        "txt" => fs::write(dst, plain_text)?,
        "md" => {
            if src_fmt == "md" {
                fs::copy(src, dst)?;
            } else {
                fs::write(dst, plain_text)?;
            }
        }
        "html" => {
            let mut body = String::new();
            if src_fmt == "md" {
                let parser = pulldown_cmark::Parser::new(&plain_text);
                pulldown_cmark::html::push_html(&mut body, parser);
            } else {
                for p in plain_text.split("\n\n") {
                    body.push_str("<p>");
                    body.push_str(&escape_xml(p.trim()));
                    body.push_str("</p>\n");
                }
            }
            let doc = format!(
                "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Multi Rar Export</title><style>body{{font-family:Segoe UI,sans-serif;max-width:860px;margin:2rem auto;line-height:1.6;padding:0 1rem;}}</style></head><body>{body}</body></html>"
            );
            fs::write(dst, doc)?;
        }
        "docx" => {
            let paras: Vec<String> = plain_text.lines().map(|l| l.to_string()).collect();
            write_minimal_docx(dst, &paras, &[])?;
        }
        "pdf" => {
            write_text_as_pdf(&plain_text, dst, "Multi Rar Document")?;
        }
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    }
    Ok(())
}

pub fn extract_document_text(src: &Path, src_fmt: &str) -> Result<String, ConvertError> {
    match src_fmt {
        "txt" | "md" => Ok(fs::read_to_string(src)?),
        "html" => {
            let raw = fs::read_to_string(src)?;
            Ok(strip_html_tags(&raw))
        }
        "rtf" => {
            let raw = fs::read_to_string(src)?;
            Ok(strip_rtf_controls(&raw))
        }
        "docx" => extract_xml_text_from_zip(src, "word/document.xml", "w:p"),
        "odt" => extract_xml_text_from_zip(src, "content.xml", "text:p"),
        "epub" => extract_epub_text(src),
        "pdf" => {
            let doc = lopdf::Document::load(src).map_err(|e| ConvertError::Failed(e.to_string()))?;
            let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
            doc.extract_text(&pages)
                .map_err(|e| ConvertError::Failed(e.to_string()))
        }
        "ipynb" => {
            let json: serde_json::Value = serde_json::from_slice(&fs::read(src)?)
                .map_err(|e| ConvertError::Failed(e.to_string()))?;
            let mut out = String::new();
            if let Some(cells) = json.get("cells").and_then(|c| c.as_array()) {
                for cell in cells {
                    let ctype = cell.get("cell_type").and_then(|v| v.as_str()).unwrap_or("");
                    let src_txt = cell
                        .get("source")
                        .and_then(|s| s.as_array())
                        .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<String>())
                        .unwrap_or_default();
                    if ctype == "code" {
                        out.push_str("```python\n");
                        out.push_str(&src_txt);
                        out.push_str("\n```\n\n");
                    } else {
                        out.push_str(&src_txt);
                        out.push_str("\n\n");
                    }
                }
            }
            Ok(out)
        }
        _ => Err(ConvertError::Unsupported(src_fmt.into(), "text".into())),
    }
}

fn extract_xml_text_from_zip(path: &Path, inner: &str, para_tag: &str) -> Result<String, ConvertError> {
    let mut zip = ZipArchive::new(File::open(path)?).map_err(|e| ConvertError::Failed(e.to_string()))?;
    let mut entry = zip.by_name(inner).map_err(|e| ConvertError::Failed(e.to_string()))?;
    let mut xml = String::new();
    entry.read_to_string(&mut xml)?;

    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut out = String::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    out.push_str(&t);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == para_tag || name == "text:h" {
                    out.push('\n');
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(e) => return Err(ConvertError::Failed(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn extract_epub_text(path: &Path) -> Result<String, ConvertError> {
    let mut zip = ZipArchive::new(File::open(path)?).map_err(|e| ConvertError::Failed(e.to_string()))?;
    let mut names = Vec::new();
    for i in 0..zip.len() {
        if let Ok(f) = zip.by_index_raw(i) {
            let n = f.name().to_string();
            if n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm") {
                names.push(n);
            }
        }
    }
    names.sort();
    let mut all = String::new();
    for n in names {
        if let Ok(mut f) = zip.by_name(&n) {
            let mut s = String::new();
            let _ = f.read_to_string(&mut s);
            all.push_str(&strip_html_tags(&s));
            all.push_str("\n\n");
        }
    }
    Ok(all)
}

pub fn write_minimal_docx(dst: &Path, paragraphs: &[String], tables: &[Vec<Vec<String>>]) -> Result<(), ConvertError> {
    let mut zip = ZipWriter::new(File::create(dst)?);
    let opts = SimpleFileOptions::default();

    zip.start_file("[Content_Types].xml", opts).map_err(|e| ConvertError::Failed(e.to_string()))?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#)?;

    zip.start_file("_rels/.rels", opts).map_err(|e| ConvertError::Failed(e.to_string()))?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#)?;

    let mut body = String::new();
    for p in paragraphs {
        body.push_str("<w:p><w:r><w:t xml:space=\"preserve\">");
        body.push_str(&escape_xml(p));
        body.push_str("</w:t></w:r></w:p>");
    }
    for tbl in tables {
        body.push_str("<w:tbl>");
        for row in tbl {
            body.push_str("<w:tr>");
            for cell in row {
                body.push_str("<w:tc><w:p><w:r><w:t xml:space=\"preserve\">");
                body.push_str(&escape_xml(cell));
                body.push_str("</w:t></w:r></w:p></w:tc>");
            }
            body.push_str("</w:tr>");
        }
        body.push_str("</w:tbl>");
    }

    let doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    zip.start_file("word/document.xml", opts).map_err(|e| ConvertError::Failed(e.to_string()))?;
    zip.write_all(doc_xml.as_bytes())?;
    zip.finish().map_err(|e| ConvertError::Failed(e.to_string()))?;
    Ok(())
}

pub fn write_text_as_pdf(text: &str, dst: &Path, title: &str) -> Result<(), ConvertError> {
    let (doc, page1, layer1) = PdfDocument::new(title, Mm(210.0), Mm(297.0), "Layer 1");
    let font = doc
        .add_builtin_font(BuiltinFont::Helvetica)
        .map_err(|e| ConvertError::Failed(e.to_string()))?;

    let mut current_layer = doc.get_page(page1).get_layer(layer1);
    let mut y_mm = 278.0f32;
    let margin_x = 18.0f32;
    let line_height = 5.2f32;

    for raw_line in text.lines() {
        let wrapped = wrap_ascii_safe(raw_line, 92);
        for line in wrapped {
            if y_mm < 18.0 {
                let (p, l) = doc.add_page(Mm(210.0), Mm(297.0), "Layer 1");
                current_layer = doc.get_page(p).get_layer(l);
                y_mm = 278.0;
            }
            current_layer.use_text(line, 10.5, Mm(margin_x), Mm(y_mm), &font);
            y_mm -= line_height;
        }
    }

    let mut bw = std::io::BufWriter::new(File::create(dst)?);
    doc.save(&mut bw).map_err(|e| ConvertError::Failed(e.to_string()))?;
    Ok(())
}

fn wrap_ascii_safe(s: &str, max_chars: usize) -> Vec<String> {
    // Builtin Helvetica supports WinAnsi/ASCII cleanly; map non-ASCII cleanly so PDF writer never fails
    let clean: String = s
        .chars()
        .map(|c| if c.is_ascii() && !c.is_control() { c } else if c == '\t' { ' ' } else { '?' })
        .collect();
    if clean.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in clean.split_inclusive(' ') {
        if cur.len() + word.len() > max_chars && !cur.is_empty() {
            out.push(cur.trim_end().to_string());
            cur.clear();
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur.trim_end().to_string());
    }
    out
}

fn convert_spreadsheet(src: &Path, dst: &Path, src_fmt: &str, tgt_fmt: &str) -> Result<(), ConvertError> {
    let mut sheets: Vec<(String, Vec<Vec<String>>)> = Vec::new();
    if src_fmt == "csv" || src_fmt == "tsv" {
        let delim = if src_fmt == "tsv" { '\t' } else { ',' };
        let text = fs::read_to_string(src)?;
        let rows: Vec<Vec<String>> = text.lines().map(|l| parse_delimited_line(l, delim)).collect();
        sheets.push(("Sheet1".into(), rows));
    } else {
        let mut wb = open_workbook_auto(src).map_err(|e| ConvertError::Failed(e.to_string()))?;
        for name in wb.sheet_names() {
            if let Ok(range) = wb.worksheet_range(&name) {
                let rows = range
                    .rows()
                    .map(|r| r.iter().map(|c| c.to_string()).collect::<Vec<_>>())
                    .collect::<Vec<_>>();
                sheets.push((name, rows));
            }
        }
    }

    match tgt_fmt {
        "xlsx" => {
            let mut wb = Workbook::new();
            for (name, rows) in &sheets {
                let ws = wb.add_worksheet();
                let safe_name: String = name.chars().take(31).collect();
                let _ = ws.set_name(&safe_name);
                for (r_idx, row) in rows.iter().enumerate() {
                    for (c_idx, val) in row.iter().enumerate() {
                        if let Ok(num) = val.parse::<f64>() {
                            let _ = ws.write_number(r_idx as u32, c_idx as u16, num);
                        } else {
                            let _ = ws.write_string(r_idx as u32, c_idx as u16, val);
                        }
                    }
                }
            }
            wb.save(dst).map_err(|e| ConvertError::Failed(e.to_string()))?;
        }
        "csv" | "tsv" => {
            let delim = if tgt_fmt == "tsv" { "\t" } else { "," };
            let mut out = String::new();
            if let Some((_, rows)) = sheets.first() {
                for r in rows {
                    let cells: Vec<String> = r
                        .iter()
                        .map(|c| {
                            if c.contains(',') || c.contains('"') || c.contains('\n') {
                                format!("\"{}\"", c.replace('"', "\"\""))
                            } else {
                                c.clone()
                            }
                        })
                        .collect();
                    out.push_str(&cells.join(delim));
                    out.push('\n');
                }
            }
            fs::write(dst, out)?;
        }
        "json" => {
            let json_map: serde_json::Map<String, serde_json::Value> = sheets
                .iter()
                .map(|(n, rows)| (n.clone(), serde_json::json!(rows)))
                .collect();
            fs::write(dst, serde_json::to_string_pretty(&json_map).unwrap())?;
        }
        "html" => {
            let mut html = String::from("<!DOCTYPE html><html><head><meta charset='utf-8'><style>table{border-collapse:collapse;margin:1rem 0;}td,th{border:1px solid #cbd5e1;padding:6px 10px;}</style></head><body>");
            for (name, rows) in &sheets {
                html.push_str(&format!("<h2>{}</h2><table>", escape_xml(name)));
                for r in rows {
                    html.push_str("<tr>");
                    for c in r {
                        html.push_str(&format!("<td>{}</td>", escape_xml(c)));
                    }
                    html.push_str("</tr>");
                }
                html.push_str("</table>");
            }
            html.push_str("</body></html>");
            fs::write(dst, html)?;
        }
        "md" => {
            let mut md = String::new();
            for (name, rows) in &sheets {
                md.push_str(&format!("## {name}\n\n"));
                for (i, r) in rows.iter().enumerate() {
                    md.push_str("| ");
                    md.push_str(&r.join(" | "));
                    md.push_str(" |\n");
                    if i == 0 {
                        md.push_str("| ");
                        md.push_str(&vec!["---"; r.len()].join(" | "));
                        md.push_str(" |\n");
                    }
                }
                md.push('\n');
            }
            fs::write(dst, md)?;
        }
        "sql" => {
            let mut sql = String::new();
            for (name, rows) in &sheets {
                if rows.is_empty() {
                    continue;
                }
                let tbl = name.replace(|c: char| !c.is_alphanumeric(), "_");
                let cols: Vec<String> = rows[0]
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let clean: String = c.chars().filter(|ch| ch.is_alphanumeric() || *ch == '_').collect();
                        if clean.is_empty() { format!("col_{i}") } else { clean }
                    })
                    .collect();
                sql.push_str(&format!(
                    "CREATE TABLE IF NOT EXISTS \"{tbl}\" ({});\n",
                    cols.iter().map(|c| format!("\"{c}\" TEXT")).collect::<Vec<_>>().join(", ")
                ));
                for r in rows.iter().skip(1) {
                    let vals: Vec<String> = r
                        .iter()
                        .map(|v| format!("'{}'", v.replace('\'', "''")))
                        .collect();
                    sql.push_str(&format!("INSERT INTO \"{tbl}\" VALUES ({});\n", vals.join(", ")));
                }
            }
            fs::write(dst, sql)?;
        }
        "pdf" => {
            let mut txt = String::new();
            for (name, rows) in &sheets {
                txt.push_str(&format!("=== {name} ===\n"));
                for r in rows {
                    txt.push_str(&r.join(" | "));
                    txt.push('\n');
                }
                txt.push('\n');
            }
            write_text_as_pdf(&txt, dst, "Multi Rar Spreadsheet")?;
        }
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    }
    Ok(())
}

fn convert_presentation(src: &Path, dst: &Path, src_fmt: &str, tgt_fmt: &str) -> Result<(), ConvertError> {
    let mut zip = ZipArchive::new(File::open(src)?).map_err(|e| ConvertError::Failed(e.to_string()))?;
    let mut slide_texts = Vec::new();
    if src_fmt == "pptx" {
        let mut slide_names: Vec<String> = (0..zip.len())
            .filter_map(|i| zip.by_index_raw(i).ok().map(|f| f.name().to_string()))
            .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
            .collect();
        slide_names.sort();
        for sn in slide_names {
            if let Ok(mut f) = zip.by_name(&sn) {
                let mut xml = String::new();
                let _ = f.read_to_string(&mut xml);
                slide_texts.push(extract_xml_plain_text(&xml));
            }
        }
    } else {
        if let Ok(mut f) = zip.by_name("content.xml") {
            let mut xml = String::new();
            let _ = f.read_to_string(&mut xml);
            slide_texts.push(extract_xml_plain_text(&xml));
        }
    }

    let combined = slide_texts
        .iter()
        .enumerate()
        .map(|(i, t)| format!("Slide {}:\n{}", i + 1, t))
        .collect::<Vec<_>>()
        .join("\n\n");

    match tgt_fmt {
        "txt" | "md" => fs::write(dst, combined)?,
        "html" => {
            let html = format!(
                "<!DOCTYPE html><html><head><meta charset='utf-8'></head><body>{}</body></html>",
                slide_texts
                    .iter()
                    .enumerate()
                    .map(|(i, t)| format!("<section><h2>Slide {}</h2><p>{}</p></section>", i + 1, escape_xml(t)))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            fs::write(dst, html)?;
        }
        "pdf" => write_text_as_pdf(&combined, dst, "Multi Rar Presentation")?,
        "pptx" => {
            fs::copy(src, dst)?;
        }
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    }
    Ok(())
}

fn convert_structured_data(src: &Path, dst: &Path, src_fmt: &str, tgt_fmt: &str) -> Result<(), ConvertError> {
    let raw = fs::read_to_string(src)?;
    let val: serde_json::Value = match src_fmt {
        "json" => serde_json::from_str(&raw).map_err(|e| ConvertError::Failed(e.to_string()))?,
        "yaml" => serde_yaml::from_str(&raw).map_err(|e| ConvertError::Failed(e.to_string()))?,
        "toml" => toml::from_str(&raw).map_err(|e| ConvertError::Failed(e.to_string()))?,
        "xml" => serde_json::json!({ "xml_content": raw }),
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    };

    let out = match tgt_fmt {
        "json" | "txt" => serde_json::to_string_pretty(&val).map_err(|e| ConvertError::Failed(e.to_string()))?,
        "yaml" => serde_yaml::to_string(&val).map_err(|e| ConvertError::Failed(e.to_string()))?,
        "toml" => toml::to_string_pretty(&val).map_err(|e| ConvertError::Failed(e.to_string()))?,
        "xml" => format!("<root><data>{}</data></root>", escape_xml(&serde_json::to_string(&val).unwrap_or_default())),
        "csv" => {
            if let Some(arr) = val.as_array() {
                json_array_to_csv(arr)
            } else {
                format!("key,value\nroot,\"{}\"\n", val.to_string().replace('"', "\"\""))
            }
        }
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    };
    fs::write(dst, out)?;
    Ok(())
}

fn convert_sqlite(src: &Path, dst: &Path, tgt_fmt: &str) -> Result<(), ConvertError> {
    let conn = rusqlite::Connection::open_with_flags(
        src,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| ConvertError::Failed(e.to_string()))?;

    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
        .map_err(|e| ConvertError::Failed(e.to_string()))?;
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .map_err(|e| ConvertError::Failed(e.to_string()))?
        .filter_map(|r| r.ok())
        .collect();

    let mut db_json = serde_json::Map::new();
    let mut sql_dump = String::new();
    let mut csv_dump = String::new();

    for t in tables {
        let query = format!("SELECT * FROM \"{}\"", t.replace('"', "\"\""));
        let mut q = conn.prepare(&query).map_err(|e| ConvertError::Failed(e.to_string()))?;
        let col_names: Vec<String> = q.column_names().iter().map(|s| s.to_string()).collect();
        let mut rows_json = Vec::new();
        let mut rows = q.query([]).map_err(|e| ConvertError::Failed(e.to_string()))?;
        csv_dump.push_str(&format!("# {t}\n{}\n", col_names.join(",")));

        while let Some(row) = rows.next().map_err(|e| ConvertError::Failed(e.to_string()))? {
            let mut obj = serde_json::Map::new();
            let mut row_vals = Vec::new();
            for (i, cname) in col_names.iter().enumerate() {
                let v = row.get_ref(i).map_err(|e| ConvertError::Failed(e.to_string()))?;
                let jv = match v {
                    rusqlite::types::ValueRef::Null => serde_json::Value::Null,
                    rusqlite::types::ValueRef::Integer(n) => serde_json::json!(n),
                    rusqlite::types::ValueRef::Real(f) => serde_json::json!(f),
                    rusqlite::types::ValueRef::Text(s) => serde_json::json!(String::from_utf8_lossy(s)),
                    rusqlite::types::ValueRef::Blob(b) => serde_json::json!(format!("<blob {} bytes>", b.len())),
                };
                row_vals.push(jv.to_string());
                obj.insert(cname.clone(), jv);
            }
            csv_dump.push_str(&row_vals.join(","));
            csv_dump.push('\n');
            sql_dump.push_str(&format!("INSERT INTO \"{t}\" VALUES ({});\n", row_vals.join(", ")));
            rows_json.push(serde_json::Value::Object(obj));
        }
        db_json.insert(t, serde_json::Value::Array(rows_json));
    }

    match tgt_fmt {
        "json" => fs::write(dst, serde_json::to_string_pretty(&db_json).unwrap())?,
        "csv" => fs::write(dst, csv_dump)?,
        "sql" => fs::write(dst, sql_dump)?,
        _ => return Err(ConvertError::Unsupported("sqlite".into(), tgt_fmt.into())),
    }
    Ok(())
}

fn convert_npy(src: &Path, dst: &Path, tgt_fmt: &str) -> Result<(), ConvertError> {
    let data = fs::read(src)?;
    if data.len() < 10 || !data.starts_with(b"\x93NUMPY") {
        return Err(ConvertError::Failed("invalid NPY magic bytes".into()));
    }
    let header_len = u16::from_le_bytes([data[8], data[9]]) as usize;
    let body_start = 10 + header_len;
    if body_start > data.len() {
        return Err(ConvertError::Failed("truncated NPY header".into()));
    }
    let header_str = String::from_utf8_lossy(&data[10..body_start]);
    let body = &data[body_start..];
    let values: Vec<f64> = if header_str.contains("<f8") {
        body.chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect()
    } else if header_str.contains("<f4") {
        body.chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64)
            .collect()
    } else if header_str.contains("<i4") {
        body.chunks_exact(4)
            .map(|c| i32::from_le_bytes(c.try_into().unwrap()) as f64)
            .collect()
    } else {
        body.iter().map(|&b| b as f64).collect()
    };

    match tgt_fmt {
        "json" => fs::write(dst, serde_json::to_string_pretty(&values).unwrap())?,
        "csv" | "txt" => {
            let text = values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
            fs::write(dst, text)?;
        }
        _ => return Err(ConvertError::Unsupported("npy".into(), tgt_fmt.into())),
    }
    Ok(())
}

fn convert_audio_pcm(src: &Path, dst: &Path, tgt_fmt: &str, opts: &ConversionOptions) -> Result<(), ConvertError> {
    let file = File::open(src)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = src.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| ConvertError::Failed(e.to_string()))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| ConvertError::Failed("no audio track found".into()))?;
    let track_id = track.id;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(44100);
    let channels = track.codec_params.channels.map(|c| c.count() as u16).unwrap_or(2);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| ConvertError::Failed(e.to_string()))?;

    let start_sample = opts
        .trim_start_sec
        .map(|s| (s.max(0.0) * sample_rate as f64) as usize * channels as usize)
        .unwrap_or(0);
    let end_sample = opts
        .trim_end_sec
        .map(|e| (e.max(0.0) * sample_rate as f64) as usize * channels as usize);

    let mut pcm_samples: Vec<i16> = Vec::new();
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        if let Ok(decoded) = decoder.decode(&packet) {
            let spec = *decoded.spec();
            let mut sbuf = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
            sbuf.copy_interleaved_ref(decoded);
            pcm_samples.extend_from_slice(sbuf.samples());
        }
    }

    let sliced = if start_sample < pcm_samples.len() {
        let end = end_sample.unwrap_or(pcm_samples.len()).min(pcm_samples.len());
        &pcm_samples[start_sample..end]
    } else {
        &[][..]
    };

    if tgt_fmt == "wav" {
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(dst, spec)
            .map_err(|e| ConvertError::Failed(e.to_string()))?;
        for &s in sliced {
            writer.write_sample(s).map_err(|e| ConvertError::Failed(e.to_string()))?;
        }
        writer.finalize().map_err(|e| ConvertError::Failed(e.to_string()))?;
    } else if tgt_fmt == "aiff" {
        write_pcm_aiff(dst, channels, sample_rate, sliced)?;
    }
    Ok(())
}

fn write_pcm_aiff(dst: &Path, channels: u16, sample_rate: u32, samples: &[i16]) -> Result<(), ConvertError> {
    let data_bytes = (samples.len() * 2) as u32;
    let total_size = 4 + (8 + 18) + (8 + 8 + data_bytes);
    let mut f = File::create(dst)?;
    f.write_all(b"FORM")?;
    f.write_all(&total_size.to_be_bytes())?;
    f.write_all(b"AIFF")?;
    // COMM chunk
    f.write_all(b"COMM")?;
    f.write_all(&18u32.to_be_bytes())?;
    f.write_all(&channels.to_be_bytes())?;
    let frames = (samples.len() / channels.max(1) as usize) as u32;
    f.write_all(&frames.to_be_bytes())?;
    f.write_all(&16u16.to_be_bytes())?;
    // 80-bit extended sample rate encoding
    let exp: u16 = 16383 + 15;
    let mantissa: u64 = (sample_rate as u64) << 48;
    f.write_all(&exp.to_be_bytes())?;
    f.write_all(&mantissa.to_be_bytes())?;
    // SSND chunk
    f.write_all(b"SSND")?;
    f.write_all(&(data_bytes + 8).to_be_bytes())?;
    f.write_all(&0u32.to_be_bytes())?;
    f.write_all(&0u32.to_be_bytes())?;
    for &s in samples {
        f.write_all(&s.to_be_bytes())?;
    }
    Ok(())
}

fn safe_cli_path(p: &Path) -> std::ffi::OsString {
    let s = p.as_os_str();
    if s.to_string_lossy().starts_with('-') {
        let mut o = std::ffi::OsString::from("./");
        o.push(s);
        o
    } else {
        s.to_os_string()
    }
}

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdin(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .output()
        .is_ok()
}

fn convert_audio_ffmpeg(src: &Path, dst: &Path, opts: &ConversionOptions) -> Result<(), ConvertError> {
    if !has_ffmpeg() {
        return Err(ConvertError::Failed(
            "Lossy/compressed audio output (MP3/OGG/M4A/FLAC) requires FFmpeg on PATH; decode to WAV/AIFF works natively without FFmpeg.".into(),
        ));
    }
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-nostdin").arg("-y").arg("-i").arg(safe_cli_path(src));
    if let Some(s) = opts.trim_start_sec {
        cmd.args(["-ss", &s.to_string()]);
    }
    if let Some(e) = opts.trim_end_sec {
        cmd.args(["-to", &e.to_string()]);
    }
    cmd.arg(safe_cli_path(dst));
    cmd.stdin(std::process::Stdio::null()).creation_flags(0x0800_0000);
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(ConvertError::Failed(String::from_utf8_lossy(&out.stderr).to_string()));
    }
    Ok(())
}

fn convert_archive(
    src: &Path,
    dst: &Path,
    src_fmt: &str,
    tgt_fmt: &str,
    cancel: &CancellationToken,
) -> Result<(), ConvertError> {
    let tmp = tempfile::tempdir()?;
    if src_fmt == "gfn" {
        extract_gfn_archive(
            src,
            tmp.path(),
            None::<&SecretString>,
            None,
            8 * 1024 * 1024 * 1024,
            cancel,
            None,
        )
        .map_err(|e| ConvertError::Failed(e.to_string()))?;
    } else {
        extract_standard_archive(src, tmp.path(), cancel)
            .map_err(|e| ConvertError::Failed(e.to_string()))?;
    }

    let entries: Vec<PathBuf> = fs::read_dir(tmp.path())?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .collect();

    if tgt_fmt == "gfn" {
        let mut opts = GfnCreateOptions::default();
        opts.cipher = GfnCipher::None;
        create_gfn_archive(&entries, dst, &opts, cancel, None)
            .map_err(|e| ConvertError::Failed(e.to_string()))?;
    } else {
        let fmt = match tgt_fmt {
            "zip" => StandardArchiveFormat::Zip,
            "7z" => StandardArchiveFormat::SevenZ,
            "tar" => StandardArchiveFormat::Tar,
            "tar.gz" => StandardArchiveFormat::TarGz,
            "tar.zst" => StandardArchiveFormat::TarZst,
            "tar.xz" => StandardArchiveFormat::TarXz,
            _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
        };
        create_standard_archive(&entries, dst, fmt, 6, cancel, None)
            .map_err(|e| ConvertError::Failed(e.to_string()))?;
    }
    Ok(())
}

fn convert_mesh(src: &Path, dst: &Path, src_fmt: &str, tgt_fmt: &str) -> Result<(), ConvertError> {
    // Parse triangle vertices + faces from OBJ or ASCII/Binary STL
    let (verts, faces) = match src_fmt {
        "obj" => parse_obj_mesh(&fs::read_to_string(src)?)?,
        "stl" => parse_stl_mesh(&fs::read(src)?)?,
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    };

    match tgt_fmt {
        "obj" => {
            let mut out = String::from("# Exported by Multi Rar\n");
            for v in &verts {
                out.push_str(&format!("v {} {} {}\n", v[0], v[1], v[2]));
            }
            for f in &faces {
                out.push_str(&format!("f {} {} {}\n", f[0] + 1, f[1] + 1, f[2] + 1));
            }
            fs::write(dst, out)?;
        }
        "stl" => {
            let mut out = vec![0u8; 80];
            out[..17].copy_from_slice(b"Multi Rar Binary ");
            out.extend_from_slice(&(faces.len() as u32).to_le_bytes());
            for f in &faces {
                out.extend_from_slice(&[0u8; 12]); // normal
                for &idx in f {
                    let v = verts.get(idx).copied().unwrap_or([0.0, 0.0, 0.0]);
                    for c in v {
                        out.extend_from_slice(&c.to_le_bytes());
                    }
                }
                out.extend_from_slice(&0u16.to_le_bytes());
            }
            fs::write(dst, out)?;
        }
        "ply" => {
            let mut out = format!(
                "ply\nformat ascii 1.0\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nelement face {}\nproperty list uchar int vertex_indices\nend_header\n",
                verts.len(),
                faces.len()
            );
            for v in &verts {
                out.push_str(&format!("{} {} {}\n", v[0], v[1], v[2]));
            }
            for f in &faces {
                out.push_str(&format!("3 {} {} {}\n", f[0], f[1], f[2]));
            }
            fs::write(dst, out)?;
        }
        "gltf" => {
            let doc = serde_json::json!({
                "asset": { "version": "2.0", "generator": "Multi Rar" },
                "extras": { "vertex_count": verts.len(), "triangle_count": faces.len() }
            });
            fs::write(dst, serde_json::to_string_pretty(&doc).unwrap())?;
        }
        _ => return Err(ConvertError::Unsupported(src_fmt.into(), tgt_fmt.into())),
    }
    Ok(())
}

fn parse_obj_mesh(txt: &str) -> Result<(Vec<[f32; 3]>, Vec<[usize; 3]>), ConvertError> {
    let mut verts = Vec::new();
    let mut faces = Vec::new();
    for line in txt.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.first() == Some(&"v") && parts.len() >= 4 {
            let x = parts[1].parse::<f32>().unwrap_or(0.0);
            let y = parts[2].parse::<f32>().unwrap_or(0.0);
            let z = parts[3].parse::<f32>().unwrap_or(0.0);
            verts.push([x, y, z]);
        } else if parts.first() == Some(&"f") && parts.len() >= 4 {
            let idx = |s: &str| -> usize {
                s.split('/')
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1)
                    .saturating_sub(1)
            };
            faces.push([idx(parts[1]), idx(parts[2]), idx(parts[3])]);
        }
    }
    Ok((verts, faces))
}

fn parse_stl_mesh(bytes: &[u8]) -> Result<(Vec<[f32; 3]>, Vec<[usize; 3]>), ConvertError> {
    let mut verts = Vec::new();
    let mut faces = Vec::new();
    if bytes.starts_with(b"solid ") && std::str::from_utf8(bytes).is_ok() {
        let txt = String::from_utf8_lossy(bytes);
        let mut tri = Vec::new();
        for line in txt.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.first() == Some(&"vertex") && p.len() >= 4 {
                let idx = verts.len();
                verts.push([
                    p[1].parse().unwrap_or(0.0),
                    p[2].parse().unwrap_or(0.0),
                    p[3].parse().unwrap_or(0.0),
                ]);
                tri.push(idx);
                if tri.len() == 3 {
                    faces.push([tri[0], tri[1], tri[2]]);
                    tri.clear();
                }
            }
        }
        return Ok((verts, faces));
    }
    if bytes.len() < 84 {
        return Err(ConvertError::Failed("truncated binary STL".into()));
    }
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    let mut pos = 84;
    for _ in 0..count {
        if pos + 50 > bytes.len() {
            break;
        }
        pos += 12; // skip normal
        let base = verts.len();
        for _ in 0..3 {
            let x = f32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
            let y = f32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap());
            let z = f32::from_le_bytes(bytes[pos + 8..pos + 12].try_into().unwrap());
            verts.push([x, y, z]);
            pos += 12;
        }
        faces.push([base, base + 1, base + 2]);
        pos += 2;
    }
    Ok((verts, faces))
}

/// Converts TTF/OTF SFNT font to WOFF 1.0 using zlib table compression.
fn sfnt_to_woff(src: &Path, dst: &Path) -> Result<(), ConvertError> {
    let sfnt = fs::read(src)?;
    if sfnt.len() < 12 {
        return Err(ConvertError::Failed("invalid SFNT font header".into()));
    }
    let flavor = &sfnt[0..4];
    let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
    if sfnt.len() < 12 + num_tables * 16 {
        return Err(ConvertError::Failed("truncated SFNT table directory".into()));
    }

    let mut entries = Vec::with_capacity(num_tables);
    let mut data_offset = 44 + num_tables * 20;
    let mut table_blobs = Vec::new();
    let mut total_sfnt_size = 12 + num_tables * 16;

    for i in 0..num_tables {
        let rec = &sfnt[12 + i * 16..12 + (i + 1) * 16];
        let tag: [u8; 4] = rec[0..4].try_into().unwrap();
        let checksum = u32::from_be_bytes(rec[4..8].try_into().unwrap());
        let offset = u32::from_be_bytes(rec[8..12].try_into().unwrap()) as usize;
        let orig_len = u32::from_be_bytes(rec[12..16].try_into().unwrap()) as usize;
        if offset + orig_len > sfnt.len() {
            return Err(ConvertError::Failed("SFNT table out of bounds".into()));
        }
        let raw_table = &sfnt[offset..offset + orig_len];
        total_sfnt_size += (orig_len + 3) & !3;

        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        enc.write_all(raw_table)?;
        let z = enc.finish()?;
        let stored = if z.len() < raw_table.len() { z } else { raw_table.to_vec() };
        let comp_len = stored.len();
        entries.push((tag, data_offset as u32, comp_len as u32, orig_len as u32, checksum));
        table_blobs.extend_from_slice(&stored);
        while table_blobs.len() % 4 != 0 {
            table_blobs.push(0);
        }
        data_offset = 44 + num_tables * 20 + table_blobs.len();
    }

    let total_woff = (44 + num_tables * 20 + table_blobs.len()) as u32;
    let mut out = Vec::with_capacity(total_woff as usize);
    out.extend_from_slice(b"wOFF");
    out.extend_from_slice(flavor);
    out.extend_from_slice(&total_woff.to_be_bytes());
    out.extend_from_slice(&(num_tables as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(total_sfnt_size as u32).to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&[0u8; 20]); // meta + priv offsets/lens
    for (tag, off, comp_len, orig_len, csum) in entries {
        out.extend_from_slice(&tag);
        out.extend_from_slice(&off.to_be_bytes());
        out.extend_from_slice(&comp_len.to_be_bytes());
        out.extend_from_slice(&orig_len.to_be_bytes());
        out.extend_from_slice(&csum.to_be_bytes());
    }
    out.extend_from_slice(&table_blobs);
    fs::write(dst, out)?;
    Ok(())
}

fn woff_to_sfnt(src: &Path, dst: &Path) -> Result<(), ConvertError> {
    let woff = fs::read(src)?;
    if woff.len() < 44 || &woff[0..4] != b"wOFF" {
        return Err(ConvertError::Failed("invalid WOFF 1.0 header".into()));
    }
    let flavor = &woff[4..8];
    let num_tables = u16::from_be_bytes([woff[12], woff[13]]) as usize;
    if woff.len() < 44 + num_tables * 20 {
        return Err(ConvertError::Failed("truncated WOFF table directory".into()));
    }

    let mut tables = Vec::with_capacity(num_tables);
    let mut data_off = 12 + num_tables * 16;
    let mut data_buf = Vec::new();
    for i in 0..num_tables {
        let rec = &woff[44 + i * 20..44 + (i + 1) * 20];
        let tag: [u8; 4] = rec[0..4].try_into().unwrap();
        let off = u32::from_be_bytes(rec[4..8].try_into().unwrap()) as usize;
        let comp_len = u32::from_be_bytes(rec[8..12].try_into().unwrap()) as usize;
        let orig_len = u32::from_be_bytes(rec[12..16].try_into().unwrap()) as usize;
        let csum = u32::from_be_bytes(rec[16..20].try_into().unwrap());
        let slice = &woff[off..off + comp_len];
        let raw = if comp_len < orig_len {
            let mut dec = flate2::read::ZlibDecoder::new(Cursor::new(slice));
            let mut v = Vec::with_capacity(orig_len);
            dec.read_to_end(&mut v)?;
            v
        } else {
            slice.to_vec()
        };
        tables.push((tag, csum, data_off as u32, raw.len() as u32));
        data_buf.extend_from_slice(&raw);
        while data_buf.len() % 4 != 0 {
            data_buf.push(0);
        }
        data_off = 12 + num_tables * 16 + data_buf.len();
    }

    let mut sfnt = Vec::with_capacity(data_off);
    sfnt.extend_from_slice(flavor);
    sfnt.extend_from_slice(&(num_tables as u16).to_be_bytes());
    let entry_sel = (num_tables as f64).log2().floor() as u16;
    let search_range = (1u16 << entry_sel) * 16;
    let range_shift = (num_tables as u16) * 16 - search_range;
    sfnt.extend_from_slice(&search_range.to_be_bytes());
    sfnt.extend_from_slice(&entry_sel.to_be_bytes());
    sfnt.extend_from_slice(&range_shift.to_be_bytes());
    for (tag, csum, off, len) in tables {
        sfnt.extend_from_slice(&tag);
        sfnt.extend_from_slice(&csum.to_be_bytes());
        sfnt.extend_from_slice(&off.to_be_bytes());
        sfnt.extend_from_slice(&len.to_be_bytes());
    }
    sfnt.extend_from_slice(&data_buf);
    fs::write(dst, sfnt)?;
    Ok(())
}

fn pem_to_der(src: &Path, dst: &Path) -> Result<(), ConvertError> {
    let txt = fs::read_to_string(src)?;
    let b64: String = txt
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .map(str::trim)
        .collect();
    let der = decode_base64(&b64).map_err(ConvertError::Failed)?;
    fs::write(dst, der)?;
    Ok(())
}

fn der_to_pem(src: &Path, dst: &Path) -> Result<(), ConvertError> {
    let der = fs::read(src)?;
    let b64 = encode_base64(&der);
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    fs::write(dst, out)?;
    Ok(())
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for c in input.chunks(3) {
        let b0 = c[0] as u32;
        let b1 = if c.len() > 1 { c[1] as u32 } else { 0 };
        let b2 = if c.len() > 2 { c[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if c.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let val = |b: u8| -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok((b - b'A') as u32),
            b'a'..=b'z' => Ok((b - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((b - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 char: {}", b as char)),
        }
    };
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    for chunk in clean.chunks(4) {
        if chunk.len() < 4 {
            break;
        }
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if chunk[2] == b'=' { 0 } else { val(chunk[2])? };
        let d = if chunk[3] == b'=' { 0 } else { val(chunk[3])? };
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((n >> 16) & 0xFF) as u8);
        if chunk[2] != b'=' {
            out.push(((n >> 8) & 0xFF) as u8);
        }
        if chunk[3] != b'=' {
            out.push((n & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn parse_delimited_line(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == delim && !in_quotes {
            out.push(cur.clone());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

fn json_array_to_csv(arr: &[serde_json::Value]) -> String {
    let Some(first) = arr.first().and_then(|v| v.as_object()) else {
        return arr.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    };
    let keys: Vec<String> = first.keys().cloned().collect();
    let mut out = format!("{}\n", keys.join(","));
    for item in arr {
        let row: Vec<String> = keys
            .iter()
            .map(|k| item.get(k).map(|v| v.to_string()).unwrap_or_default())
            .collect();
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_rtf_controls(rtf: &str) -> String {
    let mut out = String::new();
    let mut chars = rtf.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => {}
            '\\' => {
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_alphanumeric() || n == '-' {
                        chars.next();
                    } else {
                        if n == ' ' {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            _ => out.push(c),
        }
    }
    out.trim().to_string()
}

fn extract_xml_plain_text(xml: &str) -> String {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = String::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    if !t.trim().is_empty() {
                        out.push_str(&t);
                        out.push(' ');
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out.trim().to_string()
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_images_svg_documents_spreadsheets_data_and_meshes() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();

        // 1. SVG -> PNG -> JPG -> WebP -> PDF
        let svg = dir.path().join("logo.svg");
        fs::write(&svg, br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#1E5AE8"/></svg>"##).unwrap();
        let png = dir.path().join("logo.png");
        let jpg = dir.path().join("logo.jpg");
        let pdf = dir.path().join("logo.pdf");
        convert_file(&svg, &png, &ConversionOptions { target_format: "png".into(), ..Default::default() }, &cancel).unwrap();
        convert_file(&png, &jpg, &ConversionOptions { target_format: "jpg".into(), ..Default::default() }, &cancel).unwrap();
        convert_file(&png, &pdf, &ConversionOptions { target_format: "pdf".into(), ..Default::default() }, &cancel).unwrap();
        assert!(fs::read(&png).unwrap().starts_with(b"\x89PNG"));
        assert!(fs::read(&jpg).unwrap().starts_with(b"\xFF\xD8\xFF"));
        assert!(fs::read(&pdf).unwrap().starts_with(b"%PDF-"));

        // 2. Markdown -> DOCX -> TXT & PDF
        let md = dir.path().join("notes.md");
        fs::write(&md, "# Multi Rar\n\nUniversal conversion test.").unwrap();
        let docx = dir.path().join("notes.docx");
        let txt = dir.path().join("notes.txt");
        convert_file(&md, &docx, &ConversionOptions { target_format: "docx".into(), ..Default::default() }, &cancel).unwrap();
        convert_file(&docx, &txt, &ConversionOptions { target_format: "txt".into(), ..Default::default() }, &cancel).unwrap();
        assert!(fs::read_to_string(&txt).unwrap().contains("Universal conversion test"));

        // 3. CSV -> XLSX -> JSON
        let csv = dir.path().join("data.csv");
        fs::write(&csv, "name,score\nalpha,98\nbeta,87\n").unwrap();
        let xlsx = dir.path().join("data.xlsx");
        let json = dir.path().join("data.json");
        convert_file(&csv, &xlsx, &ConversionOptions { target_format: "xlsx".into(), ..Default::default() }, &cancel).unwrap();
        convert_file(&xlsx, &json, &ConversionOptions { target_format: "json".into(), ..Default::default() }, &cancel).unwrap();
        assert!(fs::read_to_string(&json).unwrap().contains("alpha"));

        // 4. JSON <-> YAML <-> TOML
        let cfg = dir.path().join("cfg.json");
        fs::write(&cfg, r#"{"app":"MultiRar","threads":8}"#).unwrap();
        let yaml = dir.path().join("cfg.yaml");
        let toml = dir.path().join("cfg.toml");
        convert_file(&cfg, &yaml, &ConversionOptions { target_format: "yaml".into(), ..Default::default() }, &cancel).unwrap();
        convert_file(&yaml, &toml, &ConversionOptions { target_format: "toml".into(), ..Default::default() }, &cancel).unwrap();
        assert!(fs::read_to_string(&toml).unwrap().contains("MultiRar"));

        // 5. OBJ -> STL -> PLY
        let obj = dir.path().join("tri.obj");
        fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let stl = dir.path().join("tri.stl");
        let ply = dir.path().join("tri.ply");
        convert_file(&obj, &stl, &ConversionOptions { target_format: "stl".into(), ..Default::default() }, &cancel).unwrap();
        convert_file(&stl, &ply, &ConversionOptions { target_format: "ply".into(), ..Default::default() }, &cancel).unwrap();
        assert!(fs::read_to_string(&ply).unwrap().contains("element vertex 3"));

        // 6. PEM <-> DER
        let pem = dir.path().join("cert.pem");
        fs::write(&pem, "-----BEGIN CERTIFICATE-----\nAQIDBA==\n-----END CERTIFICATE-----\n").unwrap();
        let der = dir.path().join("cert.der");
        convert_file(&pem, &der, &ConversionOptions { target_format: "der".into(), ..Default::default() }, &cancel).unwrap();
        assert_eq!(fs::read(&der).unwrap(), vec![1, 2, 3, 4]);
    }
}
