use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use calamine::{open_workbook_auto, Reader};
use image::{DynamicImage, GenericImageView, ImageFormat};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Object};
use rust_xlsxwriter::Workbook;
use serde::{Deserialize, Serialize};
use similar::TextDiff;
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use multirar_metadata::{inject_jpeg_metadata, inspect_jpeg_segments};

pub mod bg_ai;
pub mod bg_remove;
pub use bg_remove::*;

#[derive(Debug, Error)]
pub enum EditorError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("viewer/editor error: {0}")]
    Failed(String),
}

// ============================================================================
// A. TEXT & CODE EDITOR + DIFF + RECOVERY
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextDocumentData {
    pub path: String,
    pub detected_encoding: String,
    pub language_hint: String,
    pub line_count: usize,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub tag: String, // "equal", "insert", "delete"
    pub text: String,
}

pub fn load_text_document(path: &Path) -> Result<TextDocumentData, EditorError> {
    let bytes = fs::read(path)?;
    let mut det = chardetng::EncodingDetector::new();
    det.feed(&bytes, true);
    let enc = det.guess(None, true);
    let (cow, used_enc, _) = enc.decode(&bytes);
    let content = cow.into_owned();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let line_count = content.lines().count().max(1);
    Ok(TextDocumentData {
        path: path.display().to_string(),
        detected_encoding: used_enc.name().to_string(),
        language_hint: ext,
        line_count,
        content,
    })
}

pub fn save_text_document(path: &Path, content: &str, recovery_dir: Option<&Path>) -> Result<(), EditorError> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(path, content.as_bytes())?;
    if let Some(rdir) = recovery_dir {
        let _ = fs::remove_file(recovery_path(rdir, path));
    }
    Ok(())
}

pub fn write_autosave_draft(recovery_dir: &Path, original_path: &Path, content: &str) -> Result<String, EditorError> {
    fs::create_dir_all(recovery_dir)?;
    let rp = recovery_path(recovery_dir, original_path);
    fs::write(&rp, content.as_bytes())?;
    Ok(rp.display().to_string())
}

fn recovery_path(recovery_dir: &Path, original_path: &Path) -> std::path::PathBuf {
    let name = original_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("draft");
    recovery_dir.join(format!("{name}.autosave.tmp"))
}

pub fn diff_texts(left: &str, right: &str) -> Vec<DiffLine> {
    let diff = TextDiff::from_lines(left, right);
    diff.iter_all_changes()
        .map(|c| DiffLine {
            tag: match c.tag() {
                similar::ChangeTag::Equal => "equal",
                similar::ChangeTag::Delete => "delete",
                similar::ChangeTag::Insert => "insert",
            }
            .to_string(),
            text: c.value().to_string(),
        })
        .collect()
}

// ============================================================================
// B. IMAGE VIEWER & NON-DESTRUCTIVE EDITOR
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ImageEditParams {
    pub crop: Option<[u32; 4]>, // x, y, width, height
    pub rotate_deg: i32,        // 0, 90, 180, 270
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub resize: Option<[u32; 2]>, // width, height
    pub brightness: i32,          // -100..=100
    pub contrast: f32,            // -100.0..=100.0
    pub grayscale: bool,
    pub sepia: bool,
    pub invert: bool,
    pub blur_sigma: f32,
    pub preserve_metadata: bool,
    pub quality: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageInfo {
    pub width: u32,
    pub height: u32,
    pub color_type: String,
    pub has_exif: bool,
    pub has_icc: bool,
    pub has_gps: bool,
}

pub fn inspect_image_info(path: &Path) -> Result<ImageInfo, EditorError> {
    let img = image::open(path).map_err(|e| EditorError::Failed(e.to_string()))?;
    let (width, height) = img.dimensions();
    let meta = inspect_jpeg_segments(path).ok().flatten();
    Ok(ImageInfo {
        width,
        height,
        color_type: format!("{:?}", img.color()),
        has_exif: meta.as_ref().is_some_and(|m| m.exif_raw.is_some()),
        has_icc: meta.as_ref().is_some_and(|m| m.icc_profile.is_some()),
        has_gps: meta.as_ref().is_some_and(|m| m.has_gps),
    })
}

pub fn apply_image_edits_and_save(
    src: &Path,
    dst: &Path,
    params: &ImageEditParams,
) -> Result<ImageInfo, EditorError> {
    let mut img = image::open(src).map_err(|e| EditorError::Failed(e.to_string()))?;

    if let Some([x, y, w, h]) = params.crop {
        let (iw, ih) = img.dimensions();
        let cx = x.min(iw.saturating_sub(1));
        let cy = y.min(ih.saturating_sub(1));
        let cw = w.max(1).min(iw - cx);
        let ch = h.max(1).min(ih - cy);
        img = img.crop_imm(cx, cy, cw, ch);
    }

    match ((params.rotate_deg % 360) + 360) % 360 {
        90 => img = img.rotate90(),
        180 => img = img.rotate180(),
        270 => img = img.rotate270(),
        _ => {}
    }
    if params.flip_horizontal {
        img = img.fliph();
    }
    if params.flip_vertical {
        img = img.flipv();
    }
    if let Some([rw, rh]) = params.resize {
        img = img.resize_exact(rw.max(1), rh.max(1), image::imageops::FilterType::Lanczos3);
    }
    if params.brightness != 0 {
        img = img.brighten(params.brightness.clamp(-100, 100));
    }
    if params.contrast.abs() > 0.1 {
        img = img.adjust_contrast(params.contrast.clamp(-100.0, 100.0));
    }
    if params.blur_sigma > 0.1 {
        img = img.blur(params.blur_sigma.min(20.0));
    }
    if params.grayscale {
        img = DynamicImage::ImageRgba8(img.grayscale().to_rgba8());
    }
    if params.sepia {
        let mut rgba = img.to_rgba8();
        for px in rgba.pixels_mut() {
            let r = px[0] as f32;
            let g = px[1] as f32;
            let b = px[2] as f32;
            px[0] = (0.393 * r + 0.769 * g + 0.189 * b).min(255.0) as u8;
            px[1] = (0.349 * r + 0.686 * g + 0.168 * b).min(255.0) as u8;
            px[2] = (0.272 * r + 0.534 * g + 0.131 * b).min(255.0) as u8;
        }
        img = DynamicImage::ImageRgba8(rgba);
    }
    if params.invert {
        img.invert();
    }

    let ext = dst
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "png".into());
    if ext == "jpg" || ext == "jpeg" {
        let mut buf = Vec::new();
        let q = params.quality.clamp(10, 100);
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, q);
        enc.encode_image(&img.to_rgb8())
            .map_err(|e| EditorError::Failed(e.to_string()))?;
        let final_buf = if params.preserve_metadata {
            if let Ok(Some(meta)) = inspect_jpeg_segments(src) {
                inject_jpeg_metadata(&buf, &meta)
            } else {
                buf
            }
        } else {
            buf
        };
        fs::write(dst, final_buf)?;
    } else {
        let fmt = match ext.as_str() {
            "webp" => ImageFormat::WebP,
            "bmp" => ImageFormat::Bmp,
            "tiff" | "tif" => ImageFormat::Tiff,
            "gif" => ImageFormat::Gif,
            "ico" => ImageFormat::Ico,
            "qoi" => ImageFormat::Qoi,
            _ => ImageFormat::Png,
        };
        img.save_with_format(dst, fmt)
            .map_err(|e| EditorError::Failed(e.to_string()))?;
    }

    inspect_image_info(dst)
}

// ============================================================================
// C. OFFICE SUITE (DOCX/ODT, XLSX/ODS/CSV, PPTX/ODP)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficeDocBlock {
    pub kind: String, // "heading", "paragraph", "table"
    pub text: String,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficeDocumentModel {
    pub format: String,
    pub title: Option<String>,
    pub author: Option<String>,
    pub blocks: Vec<OfficeDocBlock>,
}

pub fn load_office_document(path: &Path) -> Result<OfficeDocumentModel, EditorError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let text = multirar_convert::extract_document_text(path, &ext)
        .map_err(|e| EditorError::Failed(e.to_string()))?;
    let blocks = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| OfficeDocBlock {
            kind: "paragraph".into(),
            text: l.to_string(),
            rows: Vec::new(),
        })
        .collect();
    Ok(OfficeDocumentModel {
        format: ext,
        title: None,
        author: None,
        blocks,
    })
}

/// Saves updated paragraphs back into an existing `.docx` preserving untouched styles, images, and theme parts.
pub fn save_docx_preserving_package(
    original_or_new: &Path,
    dst: &Path,
    blocks: &[OfficeDocBlock],
) -> Result<(), EditorError> {
    let mut body_xml = String::new();
    for b in blocks {
        if b.kind == "table" && !b.rows.is_empty() {
            body_xml.push_str("<w:tbl>");
            for row in &b.rows {
                body_xml.push_str("<w:tr>");
                for cell in row {
                    body_xml.push_str("<w:tc><w:p><w:r><w:t xml:space=\"preserve\">");
                    body_xml.push_str(&escape_xml(cell));
                    body_xml.push_str("</w:t></w:r></w:p></w:tc>");
                }
                body_xml.push_str("</w:tr>");
            }
            body_xml.push_str("</w:tbl>");
        } else {
            body_xml.push_str("<w:p><w:r><w:t xml:space=\"preserve\">");
            body_xml.push_str(&escape_xml(&b.text));
            body_xml.push_str("</w:t></w:r></w:p>");
        }
    }
    let new_doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body_xml}<w:sectPr/></w:body></w:document>"#
    );

    if original_or_new.exists()
        && original_or_new
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
    {
        let raw = fs::read(original_or_new)?;
        let mut src_zip = ZipArchive::new(std::io::Cursor::new(raw))
            .map_err(|e| EditorError::Failed(e.to_string()))?;
        let mut dst_zip = ZipWriter::new(File::create(dst)?);
        let opts = SimpleFileOptions::default();
        for i in 0..src_zip.len() {
            let mut f = src_zip.by_index(i).map_err(|e| EditorError::Failed(e.to_string()))?;
            let name = f.name().to_string();
            dst_zip.start_file(&name, opts).map_err(|e| EditorError::Failed(e.to_string()))?;
            if name == "word/document.xml" {
                dst_zip.write_all(new_doc_xml.as_bytes())?;
            } else if !f.is_dir() {
                let mut buf = Vec::new();
                f.read_to_end(&mut buf)?;
                dst_zip.write_all(&buf)?;
            }
        }
        dst_zip.finish().map_err(|e| EditorError::Failed(e.to_string()))?;
        return Ok(());
    }

    let paras: Vec<String> = blocks
        .iter()
        .filter(|b| b.kind != "table")
        .map(|b| b.text.clone())
        .collect();
    let tables: Vec<Vec<Vec<String>>> = blocks
        .iter()
        .filter(|b| b.kind == "table")
        .map(|b| b.rows.clone())
        .collect();
    multirar_convert::write_minimal_docx(dst, &paras, &tables)
        .map_err(|e| EditorError::Failed(e.to_string()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SheetData {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

pub fn load_workbook_sheets(path: &Path) -> Result<Vec<SheetData>, EditorError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "csv" || ext == "tsv" {
        let delim = if ext == "tsv" { '\t' } else { ',' };
        let text = fs::read_to_string(path)?;
        let rows = text
            .lines()
            .map(|l| l.split(delim).map(|c| c.to_string()).collect())
            .collect();
        return Ok(vec![SheetData {
            name: "Sheet1".into(),
            rows,
        }]);
    }
    let mut wb = open_workbook_auto(path).map_err(|e| EditorError::Failed(e.to_string()))?;
    let mut sheets = Vec::new();
    for name in wb.sheet_names() {
        if let Ok(range) = wb.worksheet_range(&name) {
            let rows = range
                .rows()
                .map(|r| r.iter().map(|c| c.to_string()).collect())
                .collect();
            sheets.push(SheetData { name, rows });
        }
    }
    Ok(sheets)
}

pub fn save_workbook_sheets(dst: &Path, sheets: &[SheetData]) -> Result<(), EditorError> {
    let mut wb = Workbook::new();
    for sheet in sheets {
        let ws = wb.add_worksheet();
        let _ = ws.set_name(&sheet.name.chars().take(31).collect::<String>());
        for (r, row) in sheet.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if cell.starts_with('=') {
                    let _ = ws.write_formula(r as u32, c as u16, cell.as_str());
                } else if let Ok(n) = cell.parse::<f64>() {
                    let _ = ws.write_number(r as u32, c as u16, n);
                } else {
                    let _ = ws.write_string(r as u32, c as u16, cell);
                }
            }
        }
    }
    wb.save(dst).map_err(|e| EditorError::Failed(e.to_string()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlideModel {
    pub index: usize,
    pub title: String,
    pub body: String,
    pub notes: String,
}

pub fn load_presentation_slides(path: &Path) -> Result<Vec<SlideModel>, EditorError> {
    let mut zip = ZipArchive::new(File::open(path)?).map_err(|e| EditorError::Failed(e.to_string()))?;
    let mut names: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index_raw(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .collect();
    names.sort();
    let mut slides = Vec::new();
    for (idx, name) in names.iter().enumerate() {
        let mut xml = String::new();
        if let Ok(mut f) = zip.by_name(name) {
            let _ = f.read_to_string(&mut xml);
        }
        let text = extract_xml_text(&xml);
        let mut lines = text.lines();
        let title = lines.next().unwrap_or("").to_string();
        let body = lines.collect::<Vec<_>>().join("\n");
        let note_name = format!("ppt/notesSlides/notesSlide{}.xml", idx + 1);
        let mut notes = String::new();
        if let Ok(mut nf) = zip.by_name(&note_name) {
            let mut nxml = String::new();
            let _ = nf.read_to_string(&mut nxml);
            notes = extract_xml_text(&nxml);
        }
        slides.push(SlideModel {
            index: idx + 1,
            title,
            body,
            notes,
        });
    }
    Ok(slides)
}

pub fn save_presentation_slides(dst: &Path, slides: &[SlideModel]) -> Result<(), EditorError> {
    let mut zip = ZipWriter::new(File::create(dst)?);
    let opts = SimpleFileOptions::default();

    let mut overrides = String::from(
        r#"<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>"#,
    );
    let mut sld_id_lst = String::new();
    let mut pres_rels = String::new();

    for (idx, s) in slides.iter().enumerate() {
        let num = idx + 1;
        overrides.push_str(&format!(
            r#"<Override PartName="/ppt/slides/slide{num}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#
        ));
        sld_id_lst.push_str(&format!(r#"<p:sldId id="{}" r:id="rId{num}"/>"#, 256 + num));
        pres_rels.push_str(&format!(
            r#"<Relationship Id="rId{num}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide{num}.xml"/>"#
        ));
        let slide_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p><a:p><a:r><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            escape_xml(&s.title),
            escape_xml(&s.body)
        );
        zip.start_file(format!("ppt/slides/slide{num}.xml"), opts)
            .map_err(|e| EditorError::Failed(e.to_string()))?;
        zip.write_all(slide_xml.as_bytes())?;
    }

    zip.start_file("[Content_Types].xml", opts).map_err(|e| EditorError::Failed(e.to_string()))?;
    zip.write_all(
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{overrides}</Types>"#
        )
        .as_bytes(),
    )?;
    zip.start_file("_rels/.rels", opts).map_err(|e| EditorError::Failed(e.to_string()))?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#)?;
    zip.start_file("ppt/_rels/presentation.xml.rels", opts).map_err(|e| EditorError::Failed(e.to_string()))?;
    zip.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{pres_rels}</Relationships>"#).as_bytes())?;
    zip.start_file("ppt/presentation.xml", opts).map_err(|e| EditorError::Failed(e.to_string()))?;
    zip.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst>{sld_id_lst}</p:sldIdLst></p:presentation>"#).as_bytes())?;
    zip.finish().map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(())
}

// ============================================================================
// D. PDF VIEWER & REAL EDITOR (TRUE REDACTION, ANNOTATIONS, MERGE/SPLIT)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfSummary {
    pub page_count: usize,
    pub encrypted: bool,
    pub has_digital_signatures: bool,
    pub signature_warning: Option<String>,
    pub metadata: HashMap<String, String>,
    pub form_fields: Vec<String>,
    pub page_texts: Vec<String>,
}

pub fn inspect_pdf(path: &Path, password: Option<&str>) -> Result<PdfSummary, EditorError> {
    let mut doc = lopdf::Document::load(path).map_err(|e| EditorError::Failed(e.to_string()))?;

    let encrypted = doc.is_encrypted();
    if encrypted {
        if let Some(pw) = password {
            doc.decrypt(pw).map_err(|e| EditorError::Failed(e.to_string()))?;
        }
    }

    let pages = doc.get_pages();
    let page_count = pages.len();
    // Eagerly inspect text only on the first 20 pages so massive PDFs open instantaneously;
    // PDF.js handles on-demand text rendering and search across all pages without blocking open.
    let eager_limit = page_count.min(20);
    let mut page_texts = Vec::with_capacity(page_count);
    for pnum in 1..=page_count as u32 {
        if (pnum as usize) <= eager_limit {
            let t = doc.extract_text(&[pnum]).unwrap_or_default();
            page_texts.push(t);
        } else {
            page_texts.push(String::new());
        }
    }

    let mut metadata = HashMap::new();
    if let Ok(info_ref) = doc.trailer.get(b"Info").and_then(|o| o.as_reference()) {
        if let Ok(dict) = doc.get_dictionary(info_ref) {
            for (k, v) in dict.iter() {
                if let Ok(s) = v.as_string() {
                    metadata.insert(String::from_utf8_lossy(k).to_string(), s.to_string());
                }
            }
        }
    }

    let mut has_digital_signatures = false;
    let mut form_fields = Vec::new();
    for (_, obj) in &doc.objects {
        if let Ok(dict) = obj.as_dict() {
            if let Ok(ft) = dict.get(b"FT").and_then(|o| o.as_name()) {
                if ft == b"Sig" {
                    has_digital_signatures = true;
                }
                if let Ok(t) = dict.get(b"T").and_then(|o| o.as_string()) {
                    form_fields.push(t.to_string());
                }
            }
            if dict.has(b"ByteRange") && dict.get(b"Type").and_then(|o| o.as_name()).ok() == Some(b"Sig") {
                has_digital_signatures = true;
            }
        }
    }

    let signature_warning = if has_digital_signatures {
        Some("This PDF contains digital signatures. Modifying, annotating, or redacting this document will invalidate existing signature hashes.".to_string())
    } else {
        None
    };

    Ok(PdfSummary {
        page_count,
        encrypted,
        has_digital_signatures,
        signature_warning,
        metadata,
        form_fields,
        page_texts,
    })
}

pub fn pdf_merge(inputs: &[std::path::PathBuf], dst: &Path) -> Result<usize, EditorError> {
    let mut docs = Vec::new();
    for p in inputs {
        docs.push(lopdf::Document::load(p).map_err(|e| EditorError::Failed(e.to_string()))?);
    }
    if docs.is_empty() {
        return Err(EditorError::Failed("no input PDFs to merge".into()));
    }
    let mut max_id = 1u32;
    let mut pages_object_ids = Vec::new();
    let mut merged = lopdf::Document::with_version("1.5");

    for mut doc in docs {
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;
        let pages = doc.get_pages();
        for (_, page_id) in pages {
            pages_object_ids.push(page_id);
        }
        merged.objects.extend(doc.objects);
    }

    let pages_id = merged.add_object(dictionary! {
        "Type" => "Pages",
        "Kids" => pages_object_ids.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>(),
        "Count" => pages_object_ids.len() as i64,
    });
    for pid in &pages_object_ids {
        if let Ok(dict) = merged.get_dictionary_mut(*pid) {
            dict.set("Parent", pages_id);
        }
    }
    let catalog_id = merged.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    merged.trailer.set("Root", catalog_id);
    merged.max_id = max_id.max(catalog_id.0) + 1;
    merged.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(pages_object_ids.len())
}

pub fn pdf_split_extract_pages(src: &Path, dst: &Path, keep_pages_1based: &[u32]) -> Result<usize, EditorError> {
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let all_pages = doc.get_pages();
    let to_delete: Vec<u32> = all_pages
        .keys()
        .copied()
        .filter(|p| !keep_pages_1based.contains(p))
        .collect();
    if !to_delete.is_empty() {
        doc.delete_pages(&to_delete);
    }
    doc.prune_objects();
    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(doc.get_pages().len())
}

pub fn pdf_delete_pages(src: &Path, dst: &Path, delete_pages_1based: &[u32]) -> Result<usize, EditorError> {
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let total = doc.get_pages().len();
    if delete_pages_1based.is_empty() {
        doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
        return Ok(total);
    }
    if delete_pages_1based.len() >= total {
        return Err(EditorError::Failed("cannot delete all pages from a PDF document".into()));
    }
    doc.delete_pages(delete_pages_1based);
    doc.prune_objects();
    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(doc.get_pages().len())
}

pub fn pdf_rotate_page(src: &Path, dst: &Path, page_1based: u32, delta_deg: i64) -> Result<(), EditorError> {
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let pages = doc.get_pages();
    let page_id = *pages
        .get(&page_1based)
        .ok_or_else(|| EditorError::Failed(format!("page {page_1based} not found")))?;
    let current = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|d| d.get(b"Rotate").ok())
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(0);
    let next = ((current + delta_deg) % 360 + 360) % 360;
    if let Ok(dict) = doc.get_dictionary_mut(page_id) {
        dict.set("Rotate", next);
    }
    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(())
}

/// Applies Acrobat-style in-place text edits directly onto PDF pages (covering old scanned/native
/// regions with sampled background paper color and rendering updated WinAnsi Helvetica text)
/// without converting the document to Word or any external format.
pub fn pdf_apply_inline_edits(
    src: &Path,
    dst: &Path,
    edits: &[PdfInlineTextEdit],
) -> Result<usize, EditorError> {
    if edits.is_empty() {
        fs::copy(src, dst)?;
        return Ok(0);
    }
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let pages = doc.get_pages();

    let mut by_page: HashMap<u32, Vec<&PdfInlineTextEdit>> = HashMap::new();
    for ed in edits {
        by_page.entry(ed.page).or_default().push(ed);
    }

    let mut applied = 0usize;
    for (page_num, page_edits) in by_page {
        let page_id = *pages
            .get(&page_num)
            .ok_or_else(|| EditorError::Failed(format!("page {page_num} not found")))?;
        ensure_page_resources_for_annotation(&mut doc, page_id, true, false)?;

        let mut ops = Vec::new();
        for ed in page_edits {
            let bg_r = ed.bg_rgb[0].clamp(0.0, 1.0);
            let bg_g = ed.bg_rgb[1].clamp(0.0, 1.0);
            let bg_b = ed.bg_rgb[2].clamp(0.0, 1.0);
            let tx_r = ed.text_rgb[0].clamp(0.0, 1.0);
            let tx_g = ed.text_rgb[1].clamp(0.0, 1.0);
            let tx_b = ed.text_rgb[2].clamp(0.0, 1.0);

            let pad_x = 1.8f32;
            let pad_y = 2.0f32;
            let rect_x = (ed.x - pad_x).max(0.0);
            let rect_y = (ed.y - pad_y).max(0.0);
            let rect_w = ed.width.max(12.0) + pad_x * 2.0;
            let rect_h = ed.height.max(10.0) + pad_y * 2.0;

            ops.push(Operation::new("q", vec![]));
            // 1. Seamless paper-matched background patch over the original glyphs/scan region
            ops.push(Operation::new("rg", vec![bg_r.into(), bg_g.into(), bg_b.into()]));
            ops.push(Operation::new(
                "re",
                vec![rect_x.into(), rect_y.into(), rect_w.into(), rect_h.into()],
            ));
            ops.push(Operation::new("f", vec![]));

            // 2. Render updated text lines cleanly inside the patched box
            let lines: Vec<String> = ed
                .text
                .replace("\r\n", "\n")
                .split('\n')
                .map(|l| {
                    l.chars()
                        .map(|c| {
                            if (0x20..=0x7E).contains(&(c as u32)) {
                                c
                            } else {
                                ' '
                            }
                        })
                        .collect::<String>()
                })
                .collect();

            if lines.iter().any(|l| !l.trim().is_empty()) {
                let font_sz = ed.font_size.clamp(6.0, 72.0);
                let leading = font_sz * 1.18;
                let baseline_y = if lines.len() <= 1 {
                    ed.y + ((ed.height - font_sz).max(0.0) * 0.45) + font_sz * 0.18
                } else {
                    (ed.y + ed.height) - font_sz * 0.88
                };
                ops.push(Operation::new("BT", vec![]));
                ops.push(Operation::new("Tf", vec!["MRHelv".into(), font_sz.into()]));
                ops.push(Operation::new("TL", vec![leading.into()]));
                ops.push(Operation::new("rg", vec![tx_r.into(), tx_g.into(), tx_b.into()]));
                ops.push(Operation::new(
                    "Tm",
                    vec![
                        1.into(),
                        0.into(),
                        0.into(),
                        1.into(),
                        ed.x.into(),
                        baseline_y.into(),
                    ],
                ));
                for (li, line) in lines.iter().enumerate() {
                    if li > 0 {
                        ops.push(Operation::new("T*", vec![]));
                    }
                    ops.push(Operation::new("Tj", vec![Object::string_literal(line.as_str())]));
                }
                ops.push(Operation::new("ET", vec![]));
            }
            ops.push(Operation::new("Q", vec![]));
            applied += 1;
        }

        // Isolate any existing page CTM/clipping state inside balanced q ... Q so our edits always
        // render in clean PDF user-space coordinates even if the original stream left unclosed q's.
        let mut applied_via_replace = false;
        if let Ok(existing_bytes) = doc.get_page_content(page_id) {
            if let Ok(mut existing_content) = Content::decode(&existing_bytes) {
                let mut q_depth: i32 = 0;
                for op in &existing_content.operations {
                    match op.operator.as_str() {
                        "q" => q_depth += 1,
                        "Q" => q_depth = (q_depth - 1).max(0),
                        _ => {}
                    }
                }
                let extra_q = (q_depth + 1) as usize;
                let mut wrapped =
                    Vec::with_capacity(existing_content.operations.len() + 1 + extra_q + ops.len());
                wrapped.push(Operation::new("q", vec![]));
                wrapped.append(&mut existing_content.operations);
                for _ in 0..extra_q {
                    wrapped.push(Operation::new("Q", vec![]));
                }
                wrapped.extend(ops.clone());
                if let Ok(encoded) = (Content { operations: wrapped }).encode() {
                    doc.change_page_content(page_id, encoded)
                        .map_err(|e| EditorError::Failed(e.to_string()))?;
                    applied_via_replace = true;
                }
            }
        }
        if !applied_via_replace {
            let content = Content { operations: ops };
            doc.add_to_page_content(page_id, content)
                .map_err(|e| EditorError::Failed(e.to_string()))?;
        }
    }

    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(applied)
}

pub fn pdf_update_metadata(
    src: &Path,
    dst: &Path,
    title: Option<&str>,
    author: Option<&str>,
    subject: Option<&str>,
    keywords: Option<&str>,
) -> Result<(), EditorError> {
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let info_id = if let Ok(r) = doc.trailer.get(b"Info").and_then(|o| o.as_reference()) {
        r
    } else {
        let id = doc.add_object(Dictionary::new());
        doc.trailer.set("Info", id);
        id
    };
    if let Ok(dict) = doc.get_dictionary_mut(info_id) {
        if let Some(t) = title {
            dict.set("Title", Object::string_literal(t));
        }
        if let Some(a) = author {
            dict.set("Author", Object::string_literal(a));
        }
        if let Some(s) = subject {
            dict.set("Subject", Object::string_literal(s));
        }
        if let Some(k) = keywords {
            dict.set("Keywords", Object::string_literal(k));
        }
    }
    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfAnnotationRequest {
    pub page: u32,
    pub kind: String, // "text", "highlight", "underline", "strikethrough", "comment", "draw", "freehand"
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub text: Option<String>,
    #[serde(default)]
    pub points: Option<Vec<[f32; 2]>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfInlineTextEdit {
    pub page: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
    pub text: String,
    #[serde(default = "default_white_rgb")]
    pub bg_rgb: [f32; 3],
    #[serde(default = "default_ink_rgb")]
    pub text_rgb: [f32; 3],
}

fn default_white_rgb() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_ink_rgb() -> [f32; 3] {
    [0.08, 0.09, 0.12]
}

fn ensure_page_resources_for_annotation(
    doc: &mut lopdf::Document,
    page_id: lopdf::ObjectId,
    need_font: bool,
    need_highlight_gs: bool,
) -> Result<(), EditorError> {
    let font_id = if need_font {
        Some(doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        }))
    } else {
        None
    };

    let gs_id = if need_highlight_gs {
        Some(doc.add_object(dictionary! {
            "Type" => "ExtGState",
            "ca" => 0.36f32,
            "CA" => 0.36f32,
            "BM" => "Multiply",
        }))
    } else {
        None
    };

    // Resolve existing /Resources on page or inherited from ancestors.
    let mut res_ref: Option<lopdf::ObjectId> = None;
    let mut base_dict: Option<Dictionary> = None;
    let mut cursor = Some(page_id);
    while let Some(oid) = cursor {
        if let Ok(d) = doc.get_dictionary(oid) {
            if let Ok(res_obj) = d.get(b"Resources") {
                match res_obj {
                    Object::Reference(r) => {
                        if oid == page_id {
                            res_ref = Some(*r);
                        } else if let Ok(inherited) = doc.get_dictionary(*r) {
                            base_dict = Some(inherited.clone());
                        }
                        break;
                    }
                    Object::Dictionary(rd) => {
                        base_dict = Some(rd.clone());
                        break;
                    }
                    _ => {}
                }
            }
            cursor = d.get(b"Parent").and_then(|o| o.as_reference()).ok();
        } else {
            break;
        }
    }

    let apply_updates = |doc: &mut lopdf::Document, res_dict: &mut Dictionary| {
        if let Some(fid) = font_id {
            let mut font_dict = match res_dict.get(b"Font").ok() {
                Some(Object::Dictionary(d)) => d.clone(),
                Some(Object::Reference(r)) => doc.get_dictionary(*r).cloned().unwrap_or_default(),
                _ => Dictionary::new(),
            };
            font_dict.set("MRHelv", Object::Reference(fid));
            res_dict.set("Font", Object::Dictionary(font_dict));
        }
        if let Some(gid) = gs_id {
            let mut gs_dict = match res_dict.get(b"ExtGState").ok() {
                Some(Object::Dictionary(d)) => d.clone(),
                Some(Object::Reference(r)) => doc.get_dictionary(*r).cloned().unwrap_or_default(),
                _ => Dictionary::new(),
            };
            gs_dict.set("MRHl", Object::Reference(gid));
            res_dict.set("ExtGState", Object::Dictionary(gs_dict));
        }
    };

    if let Some(rid) = res_ref {
        let mut cloned = doc.get_dictionary(rid).cloned().unwrap_or_default();
        apply_updates(doc, &mut cloned);
        if let Ok(target) = doc.get_dictionary_mut(rid) {
            *target = cloned;
        }
    } else {
        let mut res_dict = base_dict.unwrap_or_default();
        apply_updates(doc, &mut res_dict);
        if let Ok(pdict) = doc.get_dictionary_mut(page_id) {
            pdict.set("Resources", Object::Dictionary(res_dict));
        }
    }
    Ok(())
}

pub fn pdf_add_annotation(src: &Path, dst: &Path, req: &PdfAnnotationRequest) -> Result<(), EditorError> {
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let pages = doc.get_pages();
    let page_id = *pages
        .get(&req.page)
        .ok_or_else(|| EditorError::Failed(format!("page {} not found", req.page)))?;

    let is_hl = req.kind == "highlight";
    let is_text_or_comment = !matches!(
        req.kind.as_str(),
        "highlight" | "underline" | "strikethrough" | "draw" | "freehand"
    );
    ensure_page_resources_for_annotation(&mut doc, page_id, is_text_or_comment, is_hl)?;

    let mut ops = Vec::new();
    match req.kind.as_str() {
        "highlight" => {
            ops.push(Operation::new("q", vec![]));
            ops.push(Operation::new("gs", vec!["MRHl".into()]));
            ops.push(Operation::new("rg", vec![1.0.into(), 0.92.into(), 0.23.into()]));
            ops.push(Operation::new(
                "re",
                vec![req.x.into(), req.y.into(), req.width.max(10.0).into(), req.height.max(12.0).into()],
            ));
            ops.push(Operation::new("f", vec![]));
            ops.push(Operation::new("Q", vec![]));
        }
        "underline" => {
            ops.push(Operation::new("q", vec![]));
            ops.push(Operation::new("RG", vec![0.12.into(), 0.35.into(), 0.91.into()]));
            ops.push(Operation::new("w", vec![1.5.into()]));
            ops.push(Operation::new("m", vec![req.x.into(), req.y.into()]));
            ops.push(Operation::new("l", vec![(req.x + req.width.max(20.0)).into(), req.y.into()]));
            ops.push(Operation::new("S", vec![]));
            ops.push(Operation::new("Q", vec![]));
        }
        "strikethrough" => {
            let mid_y = req.y + req.height * 0.5;
            ops.push(Operation::new("q", vec![]));
            ops.push(Operation::new("RG", vec![0.88.into(), 0.16.into(), 0.24.into()]));
            ops.push(Operation::new("w", vec![1.6.into()]));
            ops.push(Operation::new("m", vec![req.x.into(), mid_y.into()]));
            ops.push(Operation::new("l", vec![(req.x + req.width.max(20.0)).into(), mid_y.into()]));
            ops.push(Operation::new("S", vec![]));
            ops.push(Operation::new("Q", vec![]));
        }
        "freehand" => {
            if let Some(pts) = &req.points {
                if pts.len() >= 2 {
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new("RG", vec![0.92.into(), 0.20.into(), 0.28.into()]));
                    ops.push(Operation::new("w", vec![2.0.into()]));
                    ops.push(Operation::new("J", vec![1.into()])); // round line cap
                    ops.push(Operation::new("j", vec![1.into()])); // round line join
                    ops.push(Operation::new("m", vec![pts[0][0].into(), pts[0][1].into()]));
                    for p in &pts[1..] {
                        ops.push(Operation::new("l", vec![p[0].into(), p[1].into()]));
                    }
                    ops.push(Operation::new("S", vec![]));
                    ops.push(Operation::new("Q", vec![]));
                }
            }
        }
        "draw" => {
            ops.push(Operation::new("q", vec![]));
            ops.push(Operation::new("RG", vec![0.88.into(), 0.22.into(), 0.22.into()]));
            ops.push(Operation::new("w", vec![2.0.into()]));
            ops.push(Operation::new("m", vec![req.x.into(), req.y.into()]));
            ops.push(Operation::new(
                "l",
                vec![(req.x + req.width).into(), (req.y + req.height).into()],
            ));
            ops.push(Operation::new("S", vec![]));
            ops.push(Operation::new("Q", vec![]));
        }
        _ => {
            // "text" or "comment" overlay using guaranteed MRHelv Helvetica resource
            let txt = req.text.as_deref().unwrap_or("Multi Rar Note");
            ops.push(Operation::new("q", vec![]));
            ops.push(Operation::new("BT", vec![]));
            ops.push(Operation::new("Tf", vec!["MRHelv".into(), 11.into()]));
            ops.push(Operation::new("rg", vec![0.05.into(), 0.25.into(), 0.62.into()]));
            ops.push(Operation::new("Td", vec![req.x.into(), req.y.into()]));
            ops.push(Operation::new("Tj", vec![Object::string_literal(txt)]));
            ops.push(Operation::new("ET", vec![]));
            ops.push(Operation::new("Q", vec![]));
        }
    }

    let content = Content { operations: ops };
    doc.add_to_page_content(page_id, content)
        .map_err(|e| EditorError::Failed(e.to_string()))?;

    if req.kind == "comment" {
        let annot_id = doc.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Text",
            "Rect" => vec![req.x.into(), req.y.into(), (req.x + 24.0).into(), (req.y + 24.0).into()],
            "Contents" => Object::string_literal(req.text.as_deref().unwrap_or("")),
            "C" => vec![1.0.into(), 0.85.into(), 0.2.into()],
        });
        if let Ok(pdict) = doc.get_dictionary_mut(page_id) {
            if let Ok(arr) = pdict.get_mut(b"Annots").and_then(|o| o.as_array_mut()) {
                arr.push(annot_id.into());
            } else {
                pdict.set("Annots", vec![annot_id.into()]);
            }
        }
    }

    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(())
}

/// TRUE PDF REDACTION: Strips matching target text tokens directly from every page's PDF content stream
/// (and compresses/rewrites streams), rather than merely painting a black rectangle over intact text!
pub fn pdf_true_redact_text(
    src: &Path,
    dst: &Path,
    target_text: &str,
) -> Result<usize, EditorError> {
    if target_text.is_empty() {
        return Err(EditorError::Failed("redaction target string cannot be empty".into()));
    }
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let page_ids: Vec<lopdf::ObjectId> = doc.get_pages().values().copied().collect();
    let mut redacted_ops = 0usize;

    for page_id in page_ids {
        let raw_content = doc
            .get_page_content(page_id)
            .map_err(|e| EditorError::Failed(e.to_string()))?;
        let mut content = Content::decode(&raw_content)
            .map_err(|e| EditorError::Failed(e.to_string()))?;

        for op in &mut content.operations {
            if op.operator == "Tj" || op.operator == "TJ" {
                for operand in &mut op.operands {
                    match operand {
                        Object::String(bytes, _) => {
                            let s = String::from_utf8_lossy(bytes).to_string();
                            if s.contains(target_text) {
                                let cleaned = s.replace(target_text, "[REDACTED]");
                                *bytes = cleaned.into_bytes();
                                redacted_ops += 1;
                            }
                        }
                        Object::Array(arr) => {
                            let combined: String = arr
                                .iter()
                                .filter_map(|o| o.as_string().ok())
                                .collect();
                            if combined.contains(target_text) {
                                let cleaned = combined.replace(target_text, "[REDACTED]");
                                arr.clear();
                                arr.push(Object::string_literal(cleaned));
                                redacted_ops += 1;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        let encoded = content.encode().map_err(|e| EditorError::Failed(e.to_string()))?;
        doc.change_page_content(page_id, encoded)
            .map_err(|e| EditorError::Failed(e.to_string()))?;
    }

    doc.compress();
    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    Ok(redacted_ops)
}

pub fn pdf_compress_stream(src: &Path, dst: &Path) -> Result<(u64, u64), EditorError> {
    let before = fs::metadata(src)?.len();
    let mut doc = lopdf::Document::load(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    doc.prune_objects();
    doc.compress();
    doc.save(dst).map_err(|e| EditorError::Failed(e.to_string()))?;
    let after = fs::metadata(dst)?.len();
    Ok((before, after))
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn extract_xml_text(xml: &str) -> String {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = String::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    if !t.trim().is_empty() {
                        out.push_str(&t);
                        out.push('\n');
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

#[cfg(test)]
mod tests {
    use super::*;
    use printpdf::{BuiltinFont, Mm, PdfDocument};

    #[test]
    fn pdf_true_redaction_strips_secret_from_content_streams() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("secret.pdf");
        let dst = dir.path().join("redacted.pdf");

        let (doc, p1, l1) = PdfDocument::new("Secret Doc", Mm(210.0), Mm(297.0), "L1");
        let font = doc.add_builtin_font(BuiltinFont::Helvetica).unwrap();
        doc.get_page(p1)
            .get_layer(l1)
            .use_text("Confidential Code: TOPSECRET999", 12.0, Mm(20.0), Mm(250.0), &font);
        doc.save(&mut std::io::BufWriter::new(File::create(&src).unwrap()))
            .unwrap();

        let hits = pdf_true_redact_text(&src, &dst, "TOPSECRET999").unwrap();
        assert!(hits >= 1);

        let info = inspect_pdf(&dst, None).unwrap();
        assert!(!info.page_texts[0].contains("TOPSECRET999"));
        assert!(info.page_texts[0].contains("[REDACTED]"));
    }

    #[test]
    fn pdf_annotation_registers_font_and_extgstate_on_fontless_page() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("scanned.pdf");
        let dst_hl = dir.path().join("hl.pdf");
        let dst_txt = dir.path().join("txt.pdf");

        let mut doc = lopdf::Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let content_id = doc.add_object(lopdf::Stream::new(dictionary! {}, b"0.9 g 0 0 200 200 re f".to_vec()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Contents" => content_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.save(&src).unwrap();

        pdf_add_annotation(
            &src,
            &dst_hl,
            &PdfAnnotationRequest {
                page: 1,
                kind: "highlight".into(),
                x: 40.0,
                y: 700.0,
                width: 140.0,
                height: 22.0,
                text: None,
                points: None,
            },
        )
        .unwrap();

        pdf_add_annotation(
            &dst_hl,
            &dst_txt,
            &PdfAnnotationRequest {
                page: 1,
                kind: "text".into(),
                x: 40.0,
                y: 660.0,
                width: 160.0,
                height: 18.0,
                text: Some("Scanned note".into()),
                points: None,
            },
        )
        .unwrap();

        let reloaded = lopdf::Document::load(&dst_txt).unwrap();
        let p_id = *reloaded.get_pages().get(&1).unwrap();
        let res = reloaded.get_dictionary(p_id).unwrap().get(b"Resources").unwrap().as_dict().unwrap();
        assert!(res.get(b"ExtGState").unwrap().as_dict().unwrap().has(b"MRHl"));
        assert!(res.get(b"Font").unwrap().as_dict().unwrap().has(b"MRHelv"));
        let sum = inspect_pdf(&dst_txt, None).unwrap();
        assert!(sum.page_texts[0].contains("Scanned note"));
    }

    #[test]
    fn docx_and_xlsx_editor_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let docx = dir.path().join("doc.docx");
        let docx2 = dir.path().join("doc_edited.docx");
        let blocks = vec![OfficeDocBlock {
            kind: "paragraph".into(),
            text: "Updated Multi Rar paragraph".into(),
            rows: vec![],
        }];
        save_docx_preserving_package(&docx, &docx2, &blocks).unwrap();
        let loaded = load_office_document(&docx2).unwrap();
        assert!(loaded.blocks.iter().any(|b| b.text.contains("Updated Multi Rar")));

        let xlsx = dir.path().join("sheet.xlsx");
        save_workbook_sheets(
            &xlsx,
            &[SheetData {
                name: "Budget".into(),
                rows: vec![
                    vec!["Item".into(), "Cost".into()],
                    vec!["Server".into(), "420".into()],
                ],
            }],
        )
        .unwrap();
        let sheets = load_workbook_sheets(&xlsx).unwrap();
        assert_eq!(sheets[0].rows[1][1], "420");
    }

    #[test]
    fn pdf_inline_text_edit_patches_scanned_or_native_page_without_word_conversion() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("scan_edit.pdf");
        let dst = dir.path().join("edited_in_place.pdf");

        let (doc, p1, l1) = PdfDocument::new("Invoice", Mm(210.0), Mm(297.0), "L1");
        let font = doc.add_builtin_font(BuiltinFont::Helvetica).unwrap();
        doc.get_page(p1)
            .get_layer(l1)
            .use_text("OLD PRICE: $100", 12.0, Mm(20.0), Mm(250.0), &font);
        doc.save(&mut std::io::BufWriter::new(File::create(&src).unwrap()))
            .unwrap();

        let applied = pdf_apply_inline_edits(
            &src,
            &dst,
            &[PdfInlineTextEdit {
                page: 1,
                x: 56.0,
                y: 700.0,
                width: 140.0,
                height: 16.0,
                font_size: 12.0,
                text: "NEW PRICE: $250".into(),
                bg_rgb: [1.0, 1.0, 1.0],
                text_rgb: [0.05, 0.05, 0.05],
            }],
        )
        .unwrap();
        assert_eq!(applied, 1);
        let summary = inspect_pdf(&dst, None).unwrap();
        assert_eq!(summary.page_count, 1);
        assert!(summary.page_texts[0].contains("NEW PRICE: $250"));
    }

    #[test]
    fn pdf_delete_pages_removes_requested_page() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("two_pages.pdf");
        let dst = dir.path().join("one_page.pdf");
        let (doc, p1, l1) = PdfDocument::new("Two", Mm(210.0), Mm(297.0), "L1");
        let font = doc.add_builtin_font(BuiltinFont::Helvetica).unwrap();
        doc.get_page(p1).get_layer(l1).use_text("Page One", 12.0, Mm(20.0), Mm(250.0), &font);
        let (p2, l2) = doc.add_page(Mm(210.0), Mm(297.0), "L2");
        doc.get_page(p2).get_layer(l2).use_text("Page Two", 12.0, Mm(20.0), Mm(250.0), &font);
        doc.save(&mut std::io::BufWriter::new(File::create(&src).unwrap())).unwrap();

        let remaining = pdf_delete_pages(&src, &dst, &[2]).unwrap();
        assert_eq!(remaining, 1);
        let summary = inspect_pdf(&dst, None).unwrap();
        assert_eq!(summary.page_count, 1);
        assert!(summary.page_texts[0].contains("Page One"));
    }

    #[test]
    fn pdf_inline_edits_balances_unclosed_q_and_flip_cm() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("flipped.pdf");
        let dst = dir.path().join("flipped_out.pdf");
        let (doc, p1, l1) = PdfDocument::new("Flipped", Mm(210.0), Mm(297.0), "L1");
        let font = doc.add_builtin_font(BuiltinFont::Helvetica).unwrap();
        doc.get_page(p1)
            .get_layer(l1)
            .use_text("Original", 12.0, Mm(20.0), Mm(250.0), &font);
        doc.save(&mut std::io::BufWriter::new(File::create(&src).unwrap()))
            .unwrap();

        // Inject an unclosed `q` and a vertical-flip `1 0 0 -1 0 842 cm` into page 1
        let mut raw_doc = lopdf::Document::load(&src).unwrap();
        let page_id = *raw_doc.get_pages().get(&1).unwrap();
        let mut c = Content::decode(&raw_doc.get_page_content(page_id).unwrap()).unwrap();
        c.operations.insert(0, Operation::new("q", vec![]));
        c.operations.insert(
            1,
            Operation::new(
                "cm",
                vec![1.into(), 0.into(), 0.into(), (-1).into(), 0.into(), 842.into()],
            ),
        );
        raw_doc
            .change_page_content(page_id, c.encode().unwrap())
            .unwrap();
        raw_doc.save(&src).unwrap();

        let applied = pdf_apply_inline_edits(
            &src,
            &dst,
            &[PdfInlineTextEdit {
                page: 1,
                x: 56.0,
                y: 700.0,
                width: 120.0,
                height: 16.0,
                font_size: 12.0,
                text: "Upright Text".into(),
                bg_rgb: [1.0, 1.0, 1.0],
                text_rgb: [0.0, 0.0, 0.0],
            }],
        )
        .unwrap();
        assert_eq!(applied, 1);

        let out_doc = lopdf::Document::load(&dst).unwrap();
        let out_page = *out_doc.get_pages().get(&1).unwrap();
        let out_c = Content::decode(&out_doc.get_page_content(out_page).unwrap()).unwrap();
        let mut depth = 0i32;
        let mut saw_tm = false;
        for op in &out_c.operations {
            if op.operator == "q" {
                depth += 1;
            } else if op.operator == "Q" {
                depth -= 1;
            } else if op.operator == "Tm" {
                saw_tm = true;
                assert_eq!(depth, 1, "Tm must run at clean outer graphics state depth");
            }
        }
        assert_eq!(depth, 0, "all q/Q operators must be balanced");
        assert!(saw_tm);
    }
}
