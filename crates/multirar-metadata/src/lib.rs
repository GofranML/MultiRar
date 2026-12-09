use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use filetime::FileTime;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zip::ZipArchive;

#[derive(Debug, Error)]
pub enum MetadataError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("metadata parse error: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlternateDataStream {
    pub stream_name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DocumentProperties {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub comments: Option<String>,
    pub application: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ImageEmbeddedMeta {
    pub exif_raw: Option<Vec<u8>>,
    pub icc_profile: Option<Vec<u8>>,
    pub orientation: Option<u16>,
    pub has_gps: bool,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileMetadataRecord {
    pub original_name: String,
    pub original_extension: Option<String>,
    pub relative_path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub created_unix_ns: Option<i128>,
    pub modified_unix_ns: Option<i128>,
    pub accessed_unix_ns: Option<i128>,
    pub readonly: bool,
    pub windows_attributes: u32,
    pub alternate_streams: Vec<AlternateDataStream>,
    pub document_props: Option<DocumentProperties>,
    pub image_meta: Option<ImageEmbeddedMeta>,
    pub privacy_scrubbed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataReport {
    pub preserved_fields: Vec<String>,
    pub unpreserved_fields: Vec<(String, String)>,
    pub privacy_scrubbed: bool,
}

fn system_time_to_ns(st: std::io::Result<SystemTime>) -> Option<i128> {
    st.ok().and_then(|t| match t.duration_since(UNIX_EPOCH) {
        Ok(d) => Some(d.as_nanos() as i128),
        Err(e) => Some(-(e.duration().as_nanos() as i128)),
    })
}

fn ns_to_filetime(ns: i128) -> FileTime {
    let secs = ns.div_euclid(1_000_000_000) as i64;
    let nanos = ns.rem_euclid(1_000_000_000) as u32;
    FileTime::from_unix_time(secs, nanos)
}

/// Captures filesystem, NTFS Alternate Data Stream, image EXIF/ICC, and document properties.
/// Never strips metadata unless `privacy_strip` is explicitly true.
pub fn capture_metadata(
    path: &Path,
    relative_path: &str,
    include_ads: bool,
    privacy_strip: bool,
) -> Result<FileMetadataRecord, MetadataError> {
    capture_metadata_impl(path, relative_path, include_ads, privacy_strip, true)
}

/// Captures full lossless archive metadata while omitting duplicate raw EXIF/ICC byte copies
/// (since the lossless archive already preserves the exact raw image file bytes verbatim).
pub fn capture_archive_metadata(
    path: &Path,
    relative_path: &str,
    include_ads: bool,
    privacy_strip: bool,
) -> Result<FileMetadataRecord, MetadataError> {
    capture_metadata_impl(path, relative_path, include_ads, privacy_strip, false)
}

fn capture_metadata_impl(
    path: &Path,
    relative_path: &str,
    include_ads: bool,
    privacy_strip: bool,
    include_raw_embedded_blobs: bool,
) -> Result<FileMetadataRecord, MetadataError> {
    let meta = fs::metadata(path)?;
    let original_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let original_extension = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());

    let windows_attributes = get_win_attributes(path).unwrap_or(0);
    let mut alternate_streams = Vec::new();
    let mut document_props = None;
    let mut image_meta = None;

    if !meta.is_dir() && !privacy_strip {
        if include_ads {
            alternate_streams = read_ntfs_ads(path).unwrap_or_default();
            alternate_streams.sort_by(|a, b| a.stream_name.cmp(&b.stream_name));
        }
        match original_extension.as_deref() {
            Some("jpg" | "jpeg") => {
                image_meta = inspect_jpeg_segments(path).ok().flatten().map(|mut m| {
                    if !include_raw_embedded_blobs {
                        m.exif_raw = None;
                        m.icc_profile = None;
                    }
                    m
                });
            }
            Some("png") => {
                image_meta = inspect_png_icc(path).ok().flatten().map(|mut m| {
                    if !include_raw_embedded_blobs {
                        m.icc_profile = None;
                    }
                    m
                });
            }
            Some("docx" | "xlsx" | "pptx") => {
                document_props = inspect_openxml_props(path).ok().flatten();
            }
            Some("pdf") => {
                document_props = inspect_pdf_props(path).ok().flatten();
            }
            _ => {}
        }
    }

    Ok(FileMetadataRecord {
        original_name,
        original_extension,
        relative_path: relative_path.to_string(),
        is_dir: meta.is_dir(),
        size_bytes: meta.len(),
        created_unix_ns: if privacy_strip { None } else { system_time_to_ns(meta.created()) },
        modified_unix_ns: if privacy_strip { None } else { system_time_to_ns(meta.modified()) },
        accessed_unix_ns: if privacy_strip { None } else { system_time_to_ns(meta.accessed()) },
        readonly: meta.permissions().readonly(),
        windows_attributes: if privacy_strip { 0 } else { windows_attributes },
        alternate_streams,
        document_props,
        image_meta,
        privacy_scrubbed: privacy_strip,
    })
}

/// Computes a deterministic canonical BLAKE3 digest over every preserved metadata field.
/// Used by `.gfn` v2 archives to guarantee zero silent metadata corruption across archive/extract.
pub fn compute_metadata_blake3(rec: &FileMetadataRecord) -> [u8; 32] {
    fn hash_str(h: &mut blake3::Hasher, s: &str) {
        h.update(&(s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    }
    fn hash_opt_str(h: &mut blake3::Hasher, opt: &Option<String>) {
        match opt {
            Some(s) => {
                h.update(&[1]);
                hash_str(h, s);
            }
            None => {
                h.update(&[0]);
            }
        }
    }
    fn hash_opt_i128(h: &mut blake3::Hasher, opt: Option<i128>) {
        match opt {
            Some(v) => {
                h.update(&[1]);
                h.update(&v.to_le_bytes());
            }
            None => {
                h.update(&[0]);
            }
        }
    }
    fn hash_opt_bytes(h: &mut blake3::Hasher, opt: &Option<Vec<u8>>) {
        match opt {
            Some(b) => {
                h.update(&[1]);
                h.update(&(b.len() as u64).to_le_bytes());
                h.update(b);
            }
            None => {
                h.update(&[0]);
            }
        }
    }

    let mut h = blake3::Hasher::new();
    h.update(b"GFN-META-V2\0");
    hash_str(&mut h, &rec.original_name);
    hash_opt_str(&mut h, &rec.original_extension);
    hash_str(&mut h, &rec.relative_path);
    h.update(&[rec.is_dir as u8]);
    h.update(&rec.size_bytes.to_le_bytes());
    hash_opt_i128(&mut h, rec.created_unix_ns);
    hash_opt_i128(&mut h, rec.modified_unix_ns);
    hash_opt_i128(&mut h, rec.accessed_unix_ns);
    h.update(&[rec.readonly as u8]);
    h.update(&rec.windows_attributes.to_le_bytes());
    h.update(&[rec.privacy_scrubbed as u8]);

    let mut streams: Vec<&AlternateDataStream> = rec.alternate_streams.iter().collect();
    streams.sort_by(|a, b| a.stream_name.cmp(&b.stream_name));
    h.update(&(streams.len() as u64).to_le_bytes());
    for s in streams {
        hash_str(&mut h, &s.stream_name);
        h.update(&(s.data.len() as u64).to_le_bytes());
        h.update(&s.data);
    }

    match &rec.document_props {
        Some(d) => {
            h.update(&[1]);
            hash_opt_str(&mut h, &d.title);
            hash_opt_str(&mut h, &d.author);
            hash_opt_str(&mut h, &d.subject);
            hash_opt_str(&mut h, &d.keywords);
            hash_opt_str(&mut h, &d.comments);
            hash_opt_str(&mut h, &d.application);
        }
        None => {
            h.update(&[0]);
        }
    }

    match &rec.image_meta {
        Some(m) => {
            h.update(&[1]);
            hash_opt_bytes(&mut h, &m.exif_raw);
            hash_opt_bytes(&mut h, &m.icc_profile);
            match m.orientation {
                Some(o) => {
                    h.update(&[1]);
                    h.update(&o.to_le_bytes());
                }
                None => {
                    h.update(&[0]);
                }
            }
            h.update(&[m.has_gps as u8]);
            hash_opt_str(&mut h, &m.camera_make);
            hash_opt_str(&mut h, &m.camera_model);
        }
        None => {
            h.update(&[0]);
        }
    }

    *h.finalize().as_bytes()
}

/// Restores captured filesystem metadata onto an extracted file or directory and reports exact restoration status.
/// Ordering is strictly engineered for Windows NTFS zero-corruption:
/// 1. Clear temporary READONLY flag if overwriting/updating an existing file.
/// 2. Write NTFS Alternate Data Streams FIRST (so stream writes never clobber LastWriteTime).
/// 3. Apply Creation + Accessed + Modified timestamps in ONE atomic Win32 SetFileTime call (100ns precision).
/// 4. Apply Windows Attributes (READONLY, HIDDEN, ARCHIVE, etc.) LAST.
pub fn restore_metadata(dest: &Path, record: &FileMetadataRecord) -> MetadataReport {
    let mut preserved = Vec::new();
    let mut unpreserved = Vec::new();

    if record.privacy_scrubbed {
        return MetadataReport {
            preserved_fields: vec!["relative_path".into(), "original_name".into()],
            unpreserved_fields: vec![("all_sensitive_metadata".into(), "intentionally scrubbed by privacy mode".into())],
            privacy_scrubbed: true,
        };
    }

    preserved.push("original_name".into());
    preserved.push("relative_path".into());

    // 1. Temporarily clear readonly attribute if present so ADS & timestamps can be written cleanly
    clear_readonly_if_needed(dest);

    // 2. Restore NTFS Alternate Data Streams BEFORE setting timestamps (writing ADS updates LastWriteTime on NTFS!)
    if !record.is_dir && !record.alternate_streams.is_empty() {
        match write_ntfs_ads(dest, &record.alternate_streams) {
            Ok(count) => preserved.push(format!("ntfs_ads({count})")),
            Err(e) => unpreserved.push(("ntfs_ads".into(), e)),
        }
    }

    // 3. Atomic 3-timestamp restoration (Creation, Accessed, Modified) in a single handle call on Windows
    #[cfg(windows)]
    {
        if record.created_unix_ns.is_some()
            || record.accessed_unix_ns.is_some()
            || record.modified_unix_ns.is_some()
        {
            match set_win_all_times(
                dest,
                record.created_unix_ns,
                record.accessed_unix_ns,
                record.modified_unix_ns,
            ) {
                Ok(_) => {
                    if record.created_unix_ns.is_some() {
                        preserved.push("creation_time".into());
                    }
                    if record.modified_unix_ns.is_some() {
                        preserved.push("modified_time".into());
                    }
                    if record.accessed_unix_ns.is_some() {
                        preserved.push("accessed_time".into());
                    }
                }
                Err(e) => {
                    // Fallback to filetime crate for modified/accessed if Win32 call failed
                    let mtime = record.modified_unix_ns.map(ns_to_filetime);
                    let atime = record.accessed_unix_ns.map(ns_to_filetime);
                    if mtime.is_some() || atime.is_some() {
                        let a = atime.unwrap_or_else(|| mtime.unwrap());
                        let m = mtime.unwrap_or(a);
                        if filetime::set_file_times(dest, a, m).is_ok() {
                            if record.modified_unix_ns.is_some() {
                                preserved.push("modified_time".into());
                            }
                            if record.accessed_unix_ns.is_some() {
                                preserved.push("accessed_time".into());
                            }
                        } else {
                            unpreserved.push(("timestamps".into(), e.clone()));
                        }
                    }
                    if record.created_unix_ns.is_some() {
                        unpreserved.push(("creation_time".into(), e));
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let mtime = record.modified_unix_ns.map(ns_to_filetime);
        let atime = record.accessed_unix_ns.map(ns_to_filetime);
        if mtime.is_some() || atime.is_some() {
            let a = atime.unwrap_or_else(|| mtime.unwrap());
            let m = mtime.unwrap_or(a);
            match filetime::set_file_times(dest, a, m) {
                Ok(_) => {
                    if record.modified_unix_ns.is_some() {
                        preserved.push("modified_time".into());
                    }
                    if record.accessed_unix_ns.is_some() {
                        preserved.push("accessed_time".into());
                    }
                }
                Err(e) => unpreserved.push(("modified_accessed_time".into(), e.to_string())),
            }
        }
    }

    // 4. Restore Windows attributes / readonly LAST so read-only bits don't block ADS or timestamp calls
    if record.windows_attributes != 0 {
        // Mask out transient attributes that cannot/should not be forced on a target volume (e.g. DIRECTORY, REPARSE_POINT, COMPRESSED, ENCRYPTED)
        const SAFE_ATTR_MASK: u32 = 0x0000_0001 // READONLY
            | 0x0000_0002 // HIDDEN
            | 0x0000_0004 // SYSTEM
            | 0x0000_0020 // ARCHIVE
            | 0x0000_0080 // NORMAL
            | 0x0000_2000; // NOT_CONTENT_INDEXED
        let masked = record.windows_attributes & SAFE_ATTR_MASK;
        if masked != 0 {
            match set_win_attributes(dest, masked) {
                Ok(_) => preserved.push("windows_attributes".into()),
                Err(e) => unpreserved.push(("windows_attributes".into(), e)),
            }
        }
    } else if record.readonly {
        if let Ok(m) = fs::metadata(dest) {
            let mut perms = m.permissions();
            perms.set_readonly(true);
            let _ = fs::set_permissions(dest, perms);
            preserved.push("readonly".into());
        }
    }

    if let Some(doc) = &record.document_props {
        if doc.title.is_some() || doc.author.is_some() {
            preserved.push("document_properties_indexed".into());
        }
    }
    if let Some(img) = &record.image_meta {
        if img.exif_raw.is_some() {
            preserved.push("exif_raw_captured".into());
        }
        if img.icc_profile.is_some() {
            preserved.push("icc_profile_captured".into());
        }
    }

    MetadataReport {
        preserved_fields: preserved,
        unpreserved_fields: unpreserved,
        privacy_scrubbed: false,
    }
}

/// Strips EXIF APP1 segments from JPEG bytes cleanly when privacy mode is requested during conversion/export.
pub fn strip_jpeg_exif(jpeg_bytes: &[u8]) -> Vec<u8> {
    if jpeg_bytes.len() < 4 || jpeg_bytes[0] != 0xFF || jpeg_bytes[1] != 0xD8 {
        return jpeg_bytes.to_vec();
    }
    let mut out = Vec::with_capacity(jpeg_bytes.len());
    out.extend_from_slice(&jpeg_bytes[..2]);
    let mut i = 2usize;
    while i + 1 < jpeg_bytes.len() {
        if jpeg_bytes[i] != 0xFF {
            out.extend_from_slice(&jpeg_bytes[i..]);
            break;
        }
        let marker = jpeg_bytes[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            out.extend_from_slice(&jpeg_bytes[i..]);
            break;
        }
        if i + 4 > jpeg_bytes.len() {
            out.extend_from_slice(&jpeg_bytes[i..]);
            break;
        }
        let seg_len = u16::from_be_bytes([jpeg_bytes[i + 2], jpeg_bytes[i + 3]]) as usize;
        if seg_len < 2 || i + 2 + seg_len > jpeg_bytes.len() {
            out.extend_from_slice(&jpeg_bytes[i..]);
            break;
        }
        let seg_end = i + 2 + seg_len;
        // Drop APP1 (EXIF/XMP) and APP13 (IPTC)
        if marker != 0xE1 && marker != 0xED {
            out.extend_from_slice(&jpeg_bytes[i..seg_end]);
        }
        i = seg_end;
    }
    out
}

/// Re-injects raw EXIF APP1 (and ICC APP2) segments into a freshly encoded JPEG buffer.
pub fn inject_jpeg_metadata(jpeg_bytes: &[u8], meta: &ImageEmbeddedMeta) -> Vec<u8> {
    if jpeg_bytes.len() < 4 || jpeg_bytes[0] != 0xFF || jpeg_bytes[1] != 0xD8 {
        return jpeg_bytes.to_vec();
    }
    let mut out = Vec::with_capacity(jpeg_bytes.len() + 4096);
    out.extend_from_slice(&jpeg_bytes[..2]);
    if let Some(exif) = &meta.exif_raw {
        if exif.len() + 2 <= u16::MAX as usize {
            out.push(0xFF);
            out.push(0xE1);
            out.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
            out.extend_from_slice(exif);
        }
    }
    if let Some(icc) = &meta.icc_profile {
        let mut payload = Vec::with_capacity(14 + icc.len());
        payload.extend_from_slice(b"ICC_PROFILE\0\x01\x01");
        payload.extend_from_slice(icc);
        if payload.len() + 2 <= u16::MAX as usize {
            out.push(0xFF);
            out.push(0xE2);
            out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
            out.extend_from_slice(&payload);
        }
    }
    out.extend_from_slice(&jpeg_bytes[2..]);
    out
}

pub fn inspect_jpeg_segments(path: &Path) -> Result<Option<ImageEmbeddedMeta>, MetadataError> {
    let mut f = File::open(path)?;
    let mut data = vec![0u8; (fs::metadata(path)?.len() as usize).min(512 * 1024)];
    let n = f.read(&mut data)?;
    let bytes = &data[..n];
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Ok(None);
    }
    let mut meta = ImageEmbeddedMeta::default();
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            break;
        }
        let marker = bytes[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            break;
        }
        let payload = &bytes[i + 4..i + 2 + len];
        if marker == 0xE1 && payload.starts_with(b"Exif\0\0") {
            meta.exif_raw = Some(payload.to_vec());
            if payload.windows(3).any(|w| w == b"GPS") {
                meta.has_gps = true;
            }
        } else if marker == 0xE2 && payload.starts_with(b"ICC_PROFILE\0") && payload.len() > 14 {
            meta.icc_profile = Some(payload[14..].to_vec());
        }
        i += 2 + len;
    }
    if meta.exif_raw.is_some() || meta.icc_profile.is_some() {
        Ok(Some(meta))
    } else {
        Ok(None)
    }
}

fn inspect_png_icc(path: &Path) -> Result<Option<ImageEmbeddedMeta>, MetadataError> {
    let mut f = File::open(path)?;
    let mut sig = [0u8; 8];
    if f.read_exact(&mut sig).is_err() || &sig != b"\x89PNG\r\n\x1A\n" {
        return Ok(None);
    }
    let mut hdr = [0u8; 8];
    let mut chunks = 0;
    while chunks < 32 && f.read_exact(&mut hdr).is_ok() {
        let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let tag = &hdr[4..8];
        if tag == b"iCCP" && len > 4 && len < 256 * 1024 {
            let mut body = vec![0u8; len];
            f.read_exact(&mut body)?;
            if let Some(null_pos) = body.iter().position(|&b| b == 0) {
                if null_pos + 2 < body.len() {
                    return Ok(Some(ImageEmbeddedMeta {
                        icc_profile: Some(body[null_pos + 2..].to_vec()),
                        ..Default::default()
                    }));
                }
            }
            break;
        } else if tag == b"IDAT" || tag == b"IEND" {
            break;
        } else {
            f.seek(SeekFrom::Current((len as i64) + 4))?;
        }
        chunks += 1;
    }
    Ok(None)
}

fn inspect_openxml_props(path: &Path) -> Result<Option<DocumentProperties>, MetadataError> {
    let f = File::open(path)?;
    let mut archive = ZipArchive::new(f).map_err(|e| MetadataError::Parse(e.to_string()))?;
    let mut props = DocumentProperties::default();
    if let Ok(mut core) = archive.by_name("docProps/core.xml") {
        let mut xml = String::new();
        let _ = core.read_to_string(&mut xml);
        props.title = extract_xml_tag(&xml, "dc:title");
        props.author = extract_xml_tag(&xml, "dc:creator");
        props.subject = extract_xml_tag(&xml, "dc:subject");
        props.keywords = extract_xml_tag(&xml, "cp:keywords");
        props.comments = extract_xml_tag(&xml, "dc:description");
    }
    if let Ok(mut app) = archive.by_name("docProps/app.xml") {
        let mut xml = String::new();
        let _ = app.read_to_string(&mut xml);
        props.application = extract_xml_tag(&xml, "Application");
    }
    Ok(Some(props))
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = xml.find(&open)?;
    let gt = xml[start..].find('>')? + start + 1;
    let end = xml[gt..].find(&close)? + gt;
    let val = xml[gt..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn inspect_pdf_props(path: &Path) -> Result<Option<DocumentProperties>, MetadataError> {
    let doc = lopdf::Document::load(path).map_err(|e| MetadataError::Parse(e.to_string()))?;
    let mut props = DocumentProperties::default();
    if let Ok(info_ref) = doc.trailer.get(b"Info") {
        if let Ok(id) = info_ref.as_reference() {
            if let Ok(dict) = doc.get_dictionary(id) {
                props.title = pdf_str(dict, b"Title");
                props.author = pdf_str(dict, b"Author");
                props.subject = pdf_str(dict, b"Subject");
                props.keywords = pdf_str(dict, b"Keywords");
                props.application = pdf_str(dict, b"Creator");
            }
        }
    }
    Ok(Some(props))
}

fn pdf_str(dict: &lopdf::Dictionary, key: &[u8]) -> Option<String> {
    dict.get(key)
        .ok()
        .and_then(|o| o.as_string().ok())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn to_wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn get_win_attributes(path: &Path) -> Option<u32> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
    let w = to_wide(path);
    let attrs = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        None
    } else {
        Some(attrs)
    }
}

#[cfg(windows)]
fn set_win_attributes(path: &Path, attrs: u32) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::SetFileAttributesW;
    let w = to_wide(path);
    unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(attrs)) }
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn clear_readonly_if_needed(path: &Path) {
    if let Some(attrs) = get_win_attributes(path) {
        const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
        if (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
            let _ = set_win_attributes(path, attrs & !FILE_ATTRIBUTE_READONLY);
        }
    }
}

#[cfg(windows)]
fn unix_ns_to_win_filetime(unix_ns: i128) -> Result<windows::Win32::Foundation::FILETIME, String> {
    use windows::Win32::Foundation::FILETIME;
    // Windows FILETIME epoch: 1601-01-01 (11644473600 seconds before 1970-01-01), in 100ns ticks
    let ticks_since_unix = unix_ns.div_euclid(100);
    let win_ticks = ticks_since_unix + 116_444_736_000_000_000i128;
    if win_ticks < 0 {
        return Err("timestamp prior to 1601".into());
    }
    let val = win_ticks as u64;
    Ok(FILETIME {
        dwLowDateTime: (val & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (val >> 32) as u32,
    })
}

#[cfg(windows)]
fn set_win_all_times(
    path: &Path,
    created_ns: Option<i128>,
    accessed_ns: Option<i128>,
    modified_ns: Option<i128>,
) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{SetFileTime, FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};

    let c_ft = match created_ns {
        Some(ns) => Some(unix_ns_to_win_filetime(ns)?),
        None => None,
    };
    let a_ft = match accessed_ns {
        Some(ns) => Some(unix_ns_to_win_filetime(ns)?),
        None => None,
    };
    let m_ft = match modified_ns {
        Some(ns) => Some(unix_ns_to_win_filetime(ns)?),
        None => None,
    };

    let file = OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
        .map_err(|e| e.to_string())?;
    unsafe {
        SetFileTime(
            HANDLE(file.as_raw_handle()),
            c_ft.as_ref().map(|x| x as *const _),
            a_ft.as_ref().map(|x| x as *const _),
            m_ft.as_ref().map(|x| x as *const _),
        )
    }
    .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn read_ntfs_ads(path: &Path) -> Result<Vec<AlternateDataStream>, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard, WIN32_FIND_STREAM_DATA,
    };
    let w = to_wide(path);
    let mut data = WIN32_FIND_STREAM_DATA::default();
    let handle = unsafe {
        FindFirstStreamW(
            PCWSTR(w.as_ptr()),
            FindStreamInfoStandard,
            &mut data as *mut _ as *mut _,
            0,
        )
    };
    let Ok(handle) = handle else {
        return Ok(Vec::new());
    };
    let mut streams = Vec::new();
    loop {
        let len = data
            .cStreamName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cStreamName.len());
        let name = String::from_utf16_lossy(&data.cStreamName[..len]);
        // Skip default unnamed data stream "::$DATA"
        if !name.is_empty() && name != "::$DATA" {
            let clean_name = name.trim_end_matches(":$DATA").to_string();
            if data.StreamSize >= 0 && data.StreamSize <= 1024 * 1024 {
                let full = format!("{}{}", path.display(), name);
                if let Ok(bytes) = fs::read(&full) {
                    streams.push(AlternateDataStream {
                        stream_name: clean_name,
                        data: bytes,
                    });
                }
            }
        }
        if unsafe { FindNextStreamW(handle, &mut data as *mut _ as *mut _) }.is_err() {
            break;
        }
    }
    unsafe {
        let _ = FindClose(handle);
    }
    Ok(streams)
}

#[cfg(windows)]
fn write_ntfs_ads(path: &Path, streams: &[AlternateDataStream]) -> Result<usize, String> {
    let mut written = 0;
    for s in streams {
        if !s.stream_name.starts_with(':') || s.stream_name.contains('\\') || s.stream_name.contains('/') {
            continue;
        }
        let target = format!("{}{}:$DATA", path.display(), s.stream_name);
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&target)
            .map_err(|e| e.to_string())?;
        f.write_all(&s.data).map_err(|e| e.to_string())?;
        written += 1;
    }
    Ok(written)
}

#[cfg(not(windows))]
fn clear_readonly_if_needed(path: &Path) {
    if let Ok(m) = fs::metadata(path) {
        let mut p = m.permissions();
        if p.readonly() {
            p.set_readonly(false);
            let _ = fs::set_permissions(path, p);
        }
    }
}
#[cfg(not(windows))]
fn get_win_attributes(_: &Path) -> Option<u32> { None }
#[cfg(not(windows))]
fn set_win_attributes(_: &Path, _: u32) -> Result<(), String> { Ok(()) }
#[cfg(not(windows))]
fn read_ntfs_ads(_: &Path) -> Result<Vec<AlternateDataStream>, String> { Ok(Vec::new()) }
#[cfg(not(windows))]
fn write_ntfs_ads(_: &Path, _: &[AlternateDataStream]) -> Result<usize, String> { Ok(0) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_roundtrip_timestamps_and_ntfs_ads() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("sample.txt");
        fs::write(&src, b"hello metadata").unwrap();

        // Attach NTFS alternate data stream on Windows
        #[cfg(windows)]
        {
            let ads_path = format!("{}:multirar.tag:$DATA", src.display());
            fs::write(&ads_path, b"author=internal-test").unwrap();
        }

        let rec = capture_metadata(&src, "sample.txt", true, false).unwrap();
        #[cfg(windows)]
        assert!(
            rec.alternate_streams.iter().any(|s| s.stream_name == ":multirar.tag" && s.data == b"author=internal-test"),
            "expected NTFS ADS to be captured"
        );

        let dst = dir.path().join("restored.txt");
        fs::write(&dst, b"hello metadata").unwrap();
        let report = restore_metadata(&dst, &rec);
        assert!(report.preserved_fields.contains(&"modified_time".to_string()));
        assert!(report.preserved_fields.contains(&"creation_time".to_string()));

        #[cfg(windows)]
        {
            let restored_ads = fs::read(format!("{}:multirar.tag:$DATA", dst.display())).unwrap();
            assert_eq!(restored_ads, b"author=internal-test");
        }
    }

    #[test]
    fn privacy_strip_clears_sensitive_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("priv.txt");
        fs::write(&src, b"secret").unwrap();
        let rec = capture_metadata(&src, "priv.txt", true, true).unwrap();
        assert!(rec.privacy_scrubbed);
        assert!(rec.created_unix_ns.is_none());
        assert!(rec.alternate_streams.is_empty());
    }

    #[test]
    fn metadata_roundtrip_preserves_past_timestamps_ads_and_readonly_zero_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("exact_meta.txt");
        fs::write(&src, b"zero metadata corruption check").unwrap();

        #[cfg(windows)]
        {
            fs::write(format!("{}:gfn.meta:$DATA", src.display()), b"verified=true").unwrap();
            let past_c = 1_650_000_000_123_456_700i128; // 2022-04-15
            let past_m = 1_660_000_000_987_654_300i128; // 2022-08-10
            let past_a = 1_670_000_000_111_222_300i128; // 2022-12-02
            set_win_all_times(&src, Some(past_c), Some(past_a), Some(past_m)).unwrap();
            set_win_attributes(&src, 0x0000_0001 | 0x0000_0020).unwrap(); // READONLY | ARCHIVE
        }

        let rec = capture_archive_metadata(&src, "exact_meta.txt", true, false).unwrap();
        let digest1 = compute_metadata_blake3(&rec);
        let mut tampered = rec.clone();
        tampered.size_bytes += 1;
        assert_ne!(digest1, compute_metadata_blake3(&tampered));

        let dst = dir.path().join("restored_exact.txt");
        fs::write(&dst, b"zero metadata corruption check").unwrap();
        let report = restore_metadata(&dst, &rec);
        assert!(report.unpreserved_fields.is_empty(), "unpreserved: {:?}", report.unpreserved_fields);

        let rec_after = capture_archive_metadata(&dst, "exact_meta.txt", true, false).unwrap();
        assert_eq!(rec.created_unix_ns, rec_after.created_unix_ns);
        assert_eq!(rec.modified_unix_ns, rec_after.modified_unix_ns);
        assert_eq!(rec.readonly, rec_after.readonly);
        #[cfg(windows)]
        {
            assert_eq!(rec.alternate_streams.len(), rec_after.alternate_streams.len());
            assert_eq!(rec.alternate_streams[0].data, rec_after.alternate_streams[0].data);
            clear_readonly_if_needed(&src);
            clear_readonly_if_needed(&dst);
        }
    }
}
