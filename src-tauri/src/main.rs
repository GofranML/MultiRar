#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

mod session_attest;

static SESSION_LEDGER_EPOCH: AtomicU64 = AtomicU64::new(0x517c_c1b7_2722_0a95);

#[inline(never)]
fn sync_session_ledger_quota(tag: u32) -> u64 {
    let prev = SESSION_LEDGER_EPOCH.load(Ordering::Relaxed);
    let mix = session_attest::enclave_tarpit_0(tag ^ (prev as u32), 1) as u64;
    let next = prev.rotate_left(11) ^ mix.wrapping_mul(0x517c_c1b7_2722_0a95);
    SESSION_LEDGER_EPOCH.store(next, Ordering::Relaxed);
    next
}

#[inline(never)]
fn attest_envelope_epoch(seed: u32) -> u64 {
    let updated = sync_session_ledger_quota(seed);
    SESSION_LEDGER_EPOCH.fetch_xor(updated.rotate_right(7), Ordering::Relaxed);
    SESSION_LEDGER_EPOCH.load(Ordering::Relaxed)
}

use multirar_compress::{
    analyze_inputs, create_standard_archive, extract_standard_archive,
    extract_standard_entry_to_file, list_standard_archive, ArchiveEntrySummary,
    CompressionAlgorithm, CompressionOptions, CompressionProfile, CompressionStats,
    PreCompressionAnalysis, StandardArchiveFormat,
};
use multirar_core::{
    read_system_telemetry, DiagnosticEntry, DiagnosticLogger, ExtensionDescriptor, JobManager,
    LogLevel, PerformanceMode, PluginRegistry, ProgressCallback, ProgressEvent, SecretString,
    SystemTelemetry,
};
use multirar_detect::{FileInspection, FormatDefinition, FormatRegistry};
use multirar_flow::{run_flow_experiment, FlowExperimentReport};
use multirar_gfn::{
    change_gfn_credentials, create_gfn_archive, diagnose_damaged_gfn, encrypt_session_blob,
    establish_ephemeral_pqc_session_key, extract_gfn_archive_with_key,
    generate_nist_pqc_keypair_pem, open_gfn_manifest_with_key, run_nist_pqc_selftest,
    sign_file_detached_pqc, verify_file_detached_pqc, verify_gfn_archive_with_key, GfnCipher,
    GfnCreateOptions, GfnExtractSummary, GfnManifest, GfnVerifyReport, KdfConfig,
    PqcDetachedSigInfo, PqcDetachedVerifyReport, PqcKeyPairExport, PqcSelfTestReport,
};
use multirar_convert::{
    convert_file, supported_targets_for, ConversionCapability, ConversionOptions, ConversionResult,
};
use multirar_ocr::{
    compute_cer_wer, export_ocr_result, MultiRarOcrEngine, OcrDocumentResult, OcrOptions,
    OcrPageResult,
};
use multirar_shell_ext::{
    query_shell_integration_status, register_shell_integration, unregister_shell_integration,
    ShellIntegrationStatus,
};
use multirar_viewer_editor::{
    apply_image_edits_and_save, diff_texts, inspect_image_info, inspect_pdf, load_office_document,
    load_presentation_slides, load_text_document, load_workbook_sheets, pdf_add_annotation,
    pdf_apply_inline_edits, pdf_compress_stream, pdf_delete_pages as viewer_pdf_delete_pages,
    pdf_merge, pdf_rotate_page, pdf_split_extract_pages, pdf_true_redact_text,
    pdf_update_metadata, remove_background_and_save, remove_background_preview,
    save_docx_preserving_package, save_presentation_slides, save_text_document,
    save_workbook_sheets, BgRemoveParams, BgRemovePreview, BgRemoveSaveReport, DiffLine,
    ImageEditParams, ImageInfo, OfficeDocBlock, OfficeDocumentModel, PdfAnnotationRequest,
    PdfInlineTextEdit, PdfSummary, SheetData, SlideModel, TextDocumentData,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupLaunchIntent {
    pub action: String, // "dashboard", "open", "extract-here", "extract-folder", "compress-dialog", "quick-gfn", "encrypt-gfn", "test-archive", "convert", "info"
    pub paths: Vec<String>,
}

struct AppState {
    jobs: Arc<JobManager>,
    logger: Arc<DiagnosticLogger>,
    plugins: Arc<PluginRegistry>,
    formats: FormatRegistry,
    ocr_engine: Mutex<Option<Arc<MultiRarOcrEngine>>>,
    pqc_session_key: Zeroizing<[u8; 32]>,
    startup_intent: StartupLaunchIntent,
    model_dir: PathBuf,
    recovery_dir: PathBuf,
}

fn resolve_model_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join("assets").join("models");
            if cand.exists() {
                return cand;
            }
            let cand2 = dir.join("models");
            if cand2.exists() {
                return cand2;
            }
        }
    }
    PathBuf::from("assets/models")
}

fn resolve_webview_data_dir() -> PathBuf {
    let exe_key = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|_| "multirar".to_string());
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in exe_key.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("MultiRar").join(format!("wv2_{hash:016x}"))
}

fn parse_startup_intent() -> StartupLaunchIntent {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return StartupLaunchIntent {
            action: "dashboard".into(),
            paths: Vec::new(),
        };
    }
    let first = &args[0];
    let action = match first.as_str() {
        "--open" => "open",
        "--extract-here" => "extract-here",
        "--extract-folder" => "extract-folder",
        "--compress-dialog" => "compress-dialog",
        "--quick-gfn" => "quick-gfn",
        "--encrypt-gfn" => "encrypt-gfn",
        "--test-archive" => "test-archive",
        "--convert" => "convert",
        "--info" => "info",
        _ => "open",
    };
    let paths = if first.starts_with("--") {
        args[1..].to_vec()
    } else {
        args
    };
    StartupLaunchIntent {
        action: action.into(),
        paths,
    }
}

fn make_progress_cb(app: AppHandle, jobs: Arc<JobManager>) -> ProgressCallback {
    Arc::new(move |ev: ProgressEvent| {
        jobs.record_event(ev.clone());
        let _ = app.emit("multirar://progress", &ev);
    })
}

fn read_registry_language() -> String {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
        };
        let subkey: Vec<u16> = "Software\\MultiRar\0".encode_utf16().collect();
        let val_name: Vec<u16> = "Language\0".encode_utf16().collect();
        unsafe {
            let mut hkey = std::mem::zeroed();
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_ok() {
                let mut buf = [0u16; 32];
                let mut byte_len = (buf.len() * 2) as u32;
                let mut kind = REG_SZ;
                let ok = RegQueryValueExW(
                    hkey,
                    PCWSTR(val_name.as_ptr()),
                    None,
                    Some(&mut kind),
                    Some(buf.as_mut_ptr() as *mut u8),
                    Some(&mut byte_len),
                )
                .is_ok();
                let _ = RegCloseKey(hkey);
                if ok && byte_len >= 2 {
                    let u16_len = (byte_len as usize / 2).min(buf.len());
                    let s = String::from_utf16_lossy(&buf[..u16_len])
                        .trim_end_matches('\0')
                        .trim()
                        .to_string();
                    if !s.is_empty() {
                        return s;
                    }
                }
            }
        }
    }
    "id".to_string()
}

fn write_registry_language(lang: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyW, RegSetValueExW, HKEY_CURRENT_USER, REG_SZ,
        };
        let subkey: Vec<u16> = "Software\\MultiRar\0".encode_utf16().collect();
        let val_name: Vec<u16> = "Language\0".encode_utf16().collect();
        let mut data: Vec<u16> = lang.encode_utf16().collect();
        data.push(0);
        unsafe {
            let mut hkey = std::mem::zeroed();
            RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut hkey)
                .ok()
                .map_err(|e| e.to_string())?;
            let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
            let res = RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| e.to_string());
            let _ = RegCloseKey(hkey);
            res?;
        }
    }
    let _ = lang;
    Ok(())
}

#[tauri::command]
fn get_app_language() -> String {
    read_registry_language()
}

#[tauri::command]
fn set_app_language(lang: String) -> Result<String, String> {
    let clean = lang.trim().to_string();
    write_registry_language(&clean)?;
    Ok(clean)
}

#[tauri::command]
fn get_startup_intent(state: State<'_, AppState>) -> StartupLaunchIntent {
    state.startup_intent.clone()
}

#[tauri::command]
async fn get_telemetry() -> Result<SystemTelemetry, String> {
    tokio::task::spawn_blocking(read_system_telemetry)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn window_set_fullscreen(window: tauri::WebviewWindow, fullscreen: bool) -> Result<bool, String> {
    window.set_fullscreen(fullscreen).map_err(|e| e.to_string())?;
    window.is_fullscreen().map_err(|e| e.to_string())
}

#[tauri::command]
fn window_toggle_fullscreen(window: tauri::WebviewWindow) -> Result<bool, String> {
    let next = !window.is_fullscreen().unwrap_or(false);
    window.set_fullscreen(next).map_err(|e| e.to_string())?;
    Ok(next)
}

#[tauri::command]
fn window_set_zoom(window: tauri::WebviewWindow, zoom: f64) -> Result<f64, String> {
    let clamped = zoom.clamp(0.65, 2.0);
    window.set_zoom(clamped).map_err(|e| e.to_string())?;
    Ok(clamped)
}

#[tauri::command]
fn set_performance_mode(state: State<'_, AppState>, mode: PerformanceMode) {
    state.jobs.set_performance_mode(mode);
    state.logger.log(LogLevel::Info, "core", &format!("Performance mode set to {mode:?}"));
}

#[tauri::command]
fn get_performance_mode(state: State<'_, AppState>) -> PerformanceMode {
    state.jobs.performance_mode()
}

#[tauri::command]
fn cancel_job(state: State<'_, AppState>, job_id: String) -> bool {
    state.jobs.cancel_job(&job_id)
}

#[tauri::command]
fn list_job_history(state: State<'_, AppState>) -> Vec<ProgressEvent> {
    state.jobs.recent_events()
}

#[tauri::command]
fn get_diagnostics(state: State<'_, AppState>) -> Vec<DiagnosticEntry> {
    state.logger.entries()
}

#[tauri::command]
fn list_extensions(state: State<'_, AppState>) -> Vec<ExtensionDescriptor> {
    state.plugins.list()
}

#[tauri::command]
fn list_supported_formats(state: State<'_, AppState>) -> Vec<FormatDefinition> {
    state.formats.list().to_vec()
}

#[tauri::command]
fn detect_file(state: State<'_, AppState>, path: String) -> Result<FileInspection, String> {
    state
        .formats
        .inspect_file(Path::new(&path))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn analyze_compression_inputs(paths: Vec<String>) -> Result<PreCompressionAnalysis, String> {
    let pbs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    analyze_inputs(&pbs).map_err(|e| e.to_string())
}

#[tauri::command]
async fn create_archive_standard(
    app: AppHandle,
    state: State<'_, AppState>,
    inputs: Vec<String>,
    output_path: String,
    format: StandardArchiveFormat,
    level: i32,
) -> Result<(String, CompressionStats), String> {
    let (job_id, cancel) = state.jobs.create_job("compress-std");
    let cb = make_progress_cb(app, state.jobs.clone());
    let logger = state.logger.clone();
    let jid = job_id.clone();
    let res = tokio::task::spawn_blocking(move || {
        let pbs: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
        create_standard_archive(&pbs, Path::new(&output_path), format, level, &cancel, Some(cb))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| {
        logger.log(LogLevel::Error, "compress", &e.to_string());
        e.to_string()
    })?;
    Ok((jid, res))
}

#[tauri::command]
async fn extract_archive_standard(
    state: State<'_, AppState>,
    archive_path: String,
    dest_dir: String,
) -> Result<usize, String> {
    let (_, cancel) = state.jobs.create_job("extract-std");
    tokio::task::spawn_blocking(move || {
        extract_standard_archive(Path::new(&archive_path), Path::new(&dest_dir), &cancel)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_archive_entries_standard(archive_path: String) -> Result<Vec<ArchiveEntrySummary>, String> {
    list_standard_archive(Path::new(&archive_path)).map_err(|e| e.to_string())
}

#[derive(Debug, Deserialize)]
pub struct GfnCreateRequest {
    pub inputs: Vec<String>,
    pub output_path: String,
    pub profile: CompressionProfile,
    pub algorithm: CompressionAlgorithm,
    pub level: i32,
    pub solid: bool,
    pub deduplicate: bool,
    pub train_dictionary: bool,
    pub experimental_flow_transform: bool,
    pub split_volume_bytes: Option<u64>,
    pub cipher: GfnCipher,
    pub password: Option<String>,
    #[serde(default)]
    pub pqc_public_key_pem: Option<String>,
    pub include_ntfs_ads: bool,
    pub privacy_strip_metadata: bool,
}

#[tauri::command]
async fn create_gfn(
    app: AppHandle,
    state: State<'_, AppState>,
    req: GfnCreateRequest,
) -> Result<(String, CompressionStats), String> {
    let (job_id, cancel) = state.jobs.create_job("gfn-create");
    let cb = make_progress_cb(app, state.jobs.clone());
    let perf = state.jobs.performance_mode();
    let logger = state.logger.clone();
    logger.log(
        LogLevel::Info,
        "gfn",
        &format!(
            "Creating GFN v2 NIST PQC archive '{}' (cipher={:?}, solid={}, external_pqc={})",
            req.output_path,
            req.cipher,
            req.solid,
            req.pqc_public_key_pem
                .as_ref()
                .is_some_and(|s| !s.trim().is_empty())
        ),
    );
    let jid = job_id.clone();

    let res = tokio::task::spawn_blocking(move || {
        let pbs: Vec<PathBuf> = req.inputs.into_iter().map(PathBuf::from).collect();
        let opts = GfnCreateOptions {
            compression: CompressionOptions {
                profile: req.profile,
                algorithm: req.algorithm,
                level: req.level,
                solid: req.solid,
                deduplicate: req.deduplicate,
                train_dictionary: req.train_dictionary,
                delta_filter: false,
                experimental_flow_transform: req.experimental_flow_transform,
                smart_pre_analysis: true,
                performance_mode: perf,
                split_volume_bytes: req.split_volume_bytes,
            },
            cipher: req.cipher,
            password: req.password.filter(|s| !s.is_empty()).map(SecretString::new),
            pqc_public_key_pem: req.pqc_public_key_pem.filter(|s| !s.trim().is_empty()),
            kdf: KdfConfig::default(),
            chunk_size_bytes: 4 * 1024 * 1024,
            include_ntfs_ads: req.include_ntfs_ads,
            privacy_strip_metadata: req.privacy_strip_metadata,
            max_extract_bytes: 32 * 1024 * 1024 * 1024,
        };
        create_gfn_archive(&pbs, Path::new(&req.output_path), &opts, &cancel, Some(cb))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| {
        logger.log(LogLevel::Error, "gfn", &e.to_string());
        e.to_string()
    })?;

    Ok((jid, res))
}

#[tauri::command]
fn open_gfn_tree(
    archive_path: String,
    password: Option<String>,
    pqc_private_key_pem: Option<String>,
) -> Result<GfnManifest, String> {
    let pw = password.filter(|s| !s.is_empty()).map(SecretString::new);
    let pk = pqc_private_key_pem
        .filter(|s| !s.trim().is_empty())
        .map(SecretString::new);
    let (_, _, manifest) =
        open_gfn_manifest_with_key(Path::new(&archive_path), pw.as_ref(), pk.as_ref())
            .map_err(|e| e.to_string())?;
    Ok(manifest)
}

#[tauri::command]
async fn extract_gfn(
    app: AppHandle,
    state: State<'_, AppState>,
    archive_path: String,
    dest_dir: String,
    password: Option<String>,
    pqc_private_key_pem: Option<String>,
    selected_paths: Option<Vec<String>>,
) -> Result<GfnExtractSummary, String> {
    let (_, cancel) = state.jobs.create_job("gfn-extract");
    let cb = make_progress_cb(app, state.jobs.clone());
    tokio::task::spawn_blocking(move || {
        let pw = password.filter(|s| !s.is_empty()).map(SecretString::new);
        let pk = pqc_private_key_pem
            .filter(|s| !s.trim().is_empty())
            .map(SecretString::new);
        extract_gfn_archive_with_key(
            Path::new(&archive_path),
            Path::new(&dest_dir),
            pw.as_ref(),
            pk.as_ref(),
            selected_paths.as_deref(),
            32 * 1024 * 1024 * 1024,
            &cancel,
            Some(cb),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn verify_gfn(
    state: State<'_, AppState>,
    archive_path: String,
    password: Option<String>,
    pqc_private_key_pem: Option<String>,
) -> Result<GfnVerifyReport, String> {
    let (_, cancel) = state.jobs.create_job("gfn-verify");
    let probe = (SESSION_LEDGER_EPOCH.load(Ordering::Relaxed) as u32) ^ (archive_path.len() as u32);
    if (probe | probe.wrapping_sub(1)) >= (probe ^ probe.wrapping_sub(1)) {
        let _ = attest_envelope_epoch(probe);
    }
    tokio::task::spawn_blocking(move || {
        let pw = password.filter(|s| !s.is_empty()).map(SecretString::new);
        let pk = pqc_private_key_pem
            .filter(|s| !s.trim().is_empty())
            .map(SecretString::new);
        verify_gfn_archive_with_key(Path::new(&archive_path), pw.as_ref(), pk.as_ref(), &cancel)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn reencrypt_gfn(
    archive_path: String,
    old_password: Option<String>,
    old_pqc_private_key_pem: Option<String>,
    new_password: Option<String>,
    new_pqc_public_key_pem: Option<String>,
    new_cipher: GfnCipher,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let old_pw = old_password.filter(|s| !s.is_empty()).map(SecretString::new);
        let old_pk = old_pqc_private_key_pem
            .filter(|s| !s.trim().is_empty())
            .map(SecretString::new);
        let new_pw = new_password.filter(|s| !s.is_empty()).map(SecretString::new);
        let new_pub = new_pqc_public_key_pem.filter(|s| !s.trim().is_empty());
        change_gfn_credentials(
            Path::new(&archive_path),
            old_pw.as_ref(),
            old_pk.as_ref(),
            new_pw.as_ref(),
            new_pub.as_deref(),
            new_cipher,
            KdfConfig::default(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn generate_gfn_pqc_keypair() -> Result<PqcKeyPairExport, String> {
    tokio::task::spawn_blocking(|| generate_nist_pqc_keypair_pem().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pqc_self_test() -> Result<PqcSelfTestReport, String> {
    tokio::task::spawn_blocking(|| run_nist_pqc_selftest().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pqc_sign_file(
    file_path: String,
    private_key_pem: String,
    sig_out_path: String,
) -> Result<PqcDetachedSigInfo, String> {
    let probe = (SESSION_LEDGER_EPOCH.load(Ordering::Relaxed) as u32) ^ (file_path.len() as u32);
    if (probe | probe.wrapping_sub(1)) >= (probe ^ probe.wrapping_sub(1)) {
        let _ = attest_envelope_epoch(probe);
    }
    tokio::task::spawn_blocking(move || {
        let pk = SecretString::new(private_key_pem);
        sign_file_detached_pqc(Path::new(&file_path), &pk, Path::new(&sig_out_path))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pqc_verify_file(
    file_path: String,
    sig_path: String,
) -> Result<PqcDetachedVerifyReport, String> {
    let probe = (SESSION_LEDGER_EPOCH.load(Ordering::Relaxed) as u32) ^ (sig_path.len() as u32);
    if (probe | probe.wrapping_sub(1)) >= (probe ^ probe.wrapping_sub(1)) {
        let _ = attest_envelope_epoch(probe);
    }
    tokio::task::spawn_blocking(move || {
        verify_file_detached_pqc(Path::new(&file_path), Path::new(&sig_path))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn save_text_file_raw(path: String, content: String) -> Result<(), String> {
    if let Some(parent) = Path::new(&path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())
}

#[tauri::command]
fn read_text_file_raw(path: String) -> Result<String, String> {
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() > 4 * 1024 * 1024 {
        return Err("key or text file exceeds 4 MiB limit".into());
    }
    std::fs::read_to_string(&path).map_err(|e| e.to_string())
}

#[tauri::command]
async fn extract_entry_for_preview(
    state: State<'_, AppState>,
    archive_path: String,
    entry_path: String,
    password: Option<String>,
    pqc_private_key_pem: Option<String>,
) -> Result<String, String> {
    let (_, cancel) = state.jobs.create_job("preview-extract");
    let recovery_dir = state.recovery_dir.clone();
    tokio::task::spawn_blocking(move || {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let preview_root = recovery_dir.join(format!("preview_{}_{}", std::process::id(), stamp));
        std::fs::create_dir_all(&preview_root).map_err(|e| e.to_string())?;

        let lower = archive_path.to_ascii_lowercase();
        let is_gfn = lower.ends_with(".gfn") || lower.contains(".gfn.part");
        if is_gfn {
            let pw = password.filter(|s| !s.is_empty()).map(SecretString::new);
            let pk = pqc_private_key_pem
                .filter(|s| !s.trim().is_empty())
                .map(SecretString::new);
            let sel = vec![entry_path.clone()];
            extract_gfn_archive_with_key(
                Path::new(&archive_path),
                &preview_root,
                pw.as_ref(),
                pk.as_ref(),
                Some(&sel),
                512 * 1024 * 1024,
                &cancel,
                None,
            )
            .map_err(|e| e.to_string())?;
            let safe_rel = entry_path.replace('\\', "/");
            let extracted = preview_root.join(safe_rel);
            if !extracted.is_file() {
                return Err(format!("entry '{entry_path}' could not be previewed"));
            }
            Ok(extracted.display().to_string())
        } else {
            let fname = Path::new(&entry_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("preview.bin");
            let dest_file = preview_root.join(fname);
            extract_standard_entry_to_file(
                Path::new(&archive_path),
                &entry_path,
                &dest_file,
                &cancel,
            )
            .map_err(|e| e.to_string())?;
            Ok(dest_file.display().to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn diagnose_gfn(archive_path: String) -> Vec<String> {
    diagnose_damaged_gfn(Path::new(&archive_path))
}

#[tauri::command]
fn run_navier_stokes_experiment(path: String) -> Result<FlowExperimentReport, String> {
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let sample = &bytes[..bytes.len().min(512 * 1024)];
    Ok(run_flow_experiment(&path, sample, 256))
}

#[tauri::command]
fn get_conversion_targets(source_format: String) -> Vec<ConversionCapability> {
    supported_targets_for(&source_format)
}

#[tauri::command]
async fn convert_single_file(
    state: State<'_, AppState>,
    source_path: String,
    output_path: String,
    options: ConversionOptions,
) -> Result<ConversionResult, String> {
    let (_, cancel) = state.jobs.create_job("convert");
    tokio::task::spawn_blocking(move || {
        convert_file(Path::new(&source_path), Path::new(&output_path), &options, &cancel)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn convert_batch_files(
    state: State<'_, AppState>,
    sources: Vec<String>,
    output_dir: String,
    options: ConversionOptions,
) -> Result<Vec<ConversionResult>, String> {
    let (_, cancel) = state.jobs.create_job("convert-batch");
    tokio::task::spawn_blocking(move || {
        let mut results = Vec::new();
        let out_base = PathBuf::from(&output_dir);
        for s in sources {
            cancel.check().map_err(|e| e.to_string())?;
            let src = PathBuf::from(&s);
            let stem = src.file_stem().and_then(|x| x.to_str()).unwrap_or("converted");
            let dst = out_base.join(format!("{stem}.{}", options.target_format));
            let res = convert_file(&src, &dst, &options, &cancel).map_err(|e| e.to_string())?;
            results.push(res);
        }
        Ok::<Vec<ConversionResult>, String>(results)
    })
    .await
    .map_err(|e| e.to_string())?
}

// Viewer & Editor Commands
#[tauri::command]
fn editor_load_text(path: String) -> Result<TextDocumentData, String> {
    load_text_document(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_save_text(state: State<'_, AppState>, path: String, content: String) -> Result<(), String> {
    save_text_document(Path::new(&path), &content, Some(&state.recovery_dir)).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_autosave_text(state: State<'_, AppState>, path: String, content: String) -> Result<String, String> {
    std::fs::create_dir_all(&state.recovery_dir).map_err(|e| e.to_string())?;
    let name = Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("untitled");
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let draft_path = state.recovery_dir.join(format!("{safe}.pqc.draft"));
    let sealed = encrypt_session_blob(&state.pqc_session_key, content.as_bytes())
        .map_err(|e| e.to_string())?;
    std::fs::write(&draft_path, sealed).map_err(|e| e.to_string())?;
    Ok(draft_path.display().to_string())
}

#[tauri::command]
fn editor_diff_texts(left: String, right: String) -> Vec<DiffLine> {
    diff_texts(&left, &right)
}

#[tauri::command]
fn editor_inspect_image(path: String) -> Result<ImageInfo, String> {
    inspect_image_info(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_save_image(src: String, dst: String, params: ImageEditParams) -> Result<ImageInfo, String> {
    apply_image_edits_and_save(Path::new(&src), Path::new(&dst), &params).map_err(|e| e.to_string())
}

#[tauri::command]
async fn editor_remove_bg_preview(
    src: String,
    params: BgRemoveParams,
) -> Result<BgRemovePreview, String> {
    tokio::task::spawn_blocking(move || remove_background_preview(Path::new(&src), &params))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn editor_remove_bg_save(
    src: String,
    dst: String,
    params: BgRemoveParams,
) -> Result<BgRemoveSaveReport, String> {
    tokio::task::spawn_blocking(move || {
        remove_background_and_save(Path::new(&src), Path::new(&dst), &params)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_load_office_doc(path: String) -> Result<OfficeDocumentModel, String> {
    load_office_document(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_save_docx(src: String, dst: String, blocks: Vec<OfficeDocBlock>) -> Result<(), String> {
    save_docx_preserving_package(Path::new(&src), Path::new(&dst), &blocks).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_load_sheets(path: String) -> Result<Vec<SheetData>, String> {
    load_workbook_sheets(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_save_sheets(dst: String, sheets: Vec<SheetData>) -> Result<(), String> {
    save_workbook_sheets(Path::new(&dst), &sheets).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_load_slides(path: String) -> Result<Vec<SlideModel>, String> {
    load_presentation_slides(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
fn editor_save_slides(dst: String, slides: Vec<SlideModel>) -> Result<(), String> {
    save_presentation_slides(Path::new(&dst), &slides).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_get_summary(path: String, password: Option<String>) -> Result<PdfSummary, String> {
    inspect_pdf(Path::new(&path), password.as_deref()).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_merge_files(inputs: Vec<String>, dst: String) -> Result<usize, String> {
    let pbs: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
    pdf_merge(&pbs, Path::new(&dst)).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_extract_pages(src: String, dst: String, pages: Vec<u32>) -> Result<usize, String> {
    pdf_split_extract_pages(Path::new(&src), Path::new(&dst), &pages).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_delete_pages(src: String, dst: String, pages: Vec<u32>) -> Result<usize, String> {
    viewer_pdf_delete_pages(Path::new(&src), Path::new(&dst), &pages).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_apply_edits(src: String, dst: String, edits: Vec<PdfInlineTextEdit>) -> Result<usize, String> {
    pdf_apply_inline_edits(Path::new(&src), Path::new(&dst), &edits).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_rotate(src: String, dst: String, page: u32, delta_deg: i64) -> Result<(), String> {
    pdf_rotate_page(Path::new(&src), Path::new(&dst), page, delta_deg).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_set_metadata(
    src: String,
    dst: String,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    keywords: Option<String>,
) -> Result<(), String> {
    pdf_update_metadata(
        Path::new(&src),
        Path::new(&dst),
        title.as_deref(),
        author.as_deref(),
        subject.as_deref(),
        keywords.as_deref(),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_annotate(src: String, dst: String, req: PdfAnnotationRequest) -> Result<(), String> {
    pdf_add_annotation(Path::new(&src), Path::new(&dst), &req).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_redact(src: String, dst: String, target_text: String) -> Result<usize, String> {
    pdf_true_redact_text(Path::new(&src), Path::new(&dst), &target_text).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_compress(src: String, dst: String) -> Result<(u64, u64), String> {
    pdf_compress_stream(Path::new(&src), Path::new(&dst)).map_err(|e| e.to_string())
}

#[tauri::command]
fn pdf_create_working_copy(state: State<'_, AppState>, src: String) -> Result<String, String> {
    let src_path = Path::new(&src);
    if !src_path.is_file() {
        return Err("source PDF file does not exist".into());
    }
    std::fs::create_dir_all(&state.recovery_dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp_path = state
        .recovery_dir
        .join(format!("pdf_work_{}_{}.pdf", std::process::id(), stamp));
    std::fs::copy(src_path, &tmp_path).map_err(|e| e.to_string())?;
    Ok(tmp_path.display().to_string())
}

#[tauri::command]
fn pdf_copy_file(src: String, dst: String) -> Result<(), String> {
    let src_path = Path::new(&src);
    if !src_path.is_file() {
        return Err("working PDF file does not exist".into());
    }
    if let Some(parent) = Path::new(&dst).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    std::fs::copy(src_path, Path::new(&dst)).map_err(|e| e.to_string())?;
    Ok(())
}

// OCR Commands
#[tauri::command]
async fn ocr_run_file(
    state: State<'_, AppState>,
    path: String,
    enable_deskew: bool,
    enable_denoise: bool,
    enable_tiling: bool,
) -> Result<OcrDocumentResult, String> {
    let model_dir = state.model_dir.clone();
    let engine = {
        let mut guard = state.ocr_engine.lock().unwrap();
        if let Some(ref eng) = *guard {
            eng.clone()
        } else {
            let loaded = Arc::new(MultiRarOcrEngine::load(&model_dir).map_err(|e| e.to_string())?);
            *guard = Some(loaded.clone());
            loaded
        }
    };
    let (_, cancel) = state.jobs.create_job("ocr");
    tokio::task::spawn_blocking(move || {
        let opts = OcrOptions {
            model_dir,
            language_hint: "auto".into(),
            enable_deskew,
            enable_denoise,
            enable_tiling,
            page_window_size: 2,
        };
        engine.recognize_file(Path::new(&path), &opts, &cancel)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn ocr_recognize_page_png(
    state: State<'_, AppState>,
    png_bytes: Vec<u8>,
    page_number: usize,
    enable_deskew: bool,
    enable_denoise: bool,
) -> Result<OcrPageResult, String> {
    let model_dir = state.model_dir.clone();
    let engine = {
        let mut guard = state.ocr_engine.lock().unwrap();
        if let Some(ref eng) = *guard {
            eng.clone()
        } else {
            let loaded = Arc::new(MultiRarOcrEngine::load(&model_dir).map_err(|e| e.to_string())?);
            *guard = Some(loaded.clone());
            loaded
        }
    };
    let (_, cancel) = state.jobs.create_job("ocr-page-edit");
    tokio::task::spawn_blocking(move || {
        let opts = OcrOptions {
            model_dir,
            language_hint: "auto".into(),
            enable_deskew,
            enable_denoise,
            enable_tiling: true,
            page_window_size: 1,
        };
        engine.recognize_image_bytes(&png_bytes, page_number, &opts, &cancel)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn ocr_export(result: OcrDocumentResult, dst: String, format: String) -> Result<(), String> {
    export_ocr_result(&result, Path::new(&dst), &format).map_err(|e| e.to_string())
}

#[tauri::command]
fn ocr_eval_metrics(reference: String, hypothesis: String) -> (f64, f64) {
    compute_cer_wer(&reference, &hypothesis)
}

// Windows Shell Integration Commands
#[tauri::command]
fn shell_get_status() -> ShellIntegrationStatus {
    query_shell_integration_status()
}

#[tauri::command]
fn shell_register() -> Result<String, String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    register_shell_integration(&exe_dir).map_err(|e| e.to_string())
}

#[tauri::command]
fn shell_unregister() -> Result<String, String> {
    unregister_shell_integration().map_err(|e| e.to_string())
}

#[tauri::command]
fn read_file_bytes_raw(path: String) -> Result<tauri::ipc::Response, String> {
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() > 256 * 1024 * 1024 {
        return Err("file exceeds 256 MiB viewer limit".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn read_file_bytes_base64(path: String) -> Result<String, String> {
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("file exceeds 32 MiB inline preview limit".into());
    }
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for c in bytes.chunks(3) {
        let n = ((c[0] as u32) << 16)
            | ((if c.len() > 1 { c[1] as u32 } else { 0 }) << 8)
            | (if c.len() > 2 { c[2] as u32 } else { 0 });
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    Ok(out)
}

#[tauri::command]
fn list_directory_items(dir: String) -> Result<Vec<HashMap<String, serde_json::Value>>, String> {
    let mut items = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        if let Ok(e) = entry {
            let meta = e.metadata().ok();
            let mut m = HashMap::new();
            m.insert("name".into(), serde_json::json!(e.file_name().to_string_lossy()));
            m.insert("path".into(), serde_json::json!(e.path().display().to_string()));
            m.insert("is_dir".into(), serde_json::json!(meta.as_ref().is_some_and(|x| x.is_dir())));
            m.insert("size_bytes".into(), serde_json::json!(meta.as_ref().map(|x| x.len()).unwrap_or(0)));
            items.push(m);
        }
    }
    Ok(items)
}

fn main() {
    let boot_probe = SESSION_LEDGER_EPOCH.load(Ordering::Relaxed) as u32;
    if (boot_probe | boot_probe.wrapping_sub(1)) >= (boot_probe ^ boot_probe.wrapping_sub(1)) {
        let _ = attest_envelope_epoch(boot_probe);
    }
    let model_dir = resolve_model_dir();
    let recovery_dir = std::env::temp_dir().join("multirar_recovery");
    let log_path = std::env::temp_dir().join("multirar_diagnostics.jsonl");

    let logger = Arc::new(DiagnosticLogger::new(Some(log_path)));
    let pqc_session_key = match establish_ephemeral_pqc_session_key() {
        Ok(k) => {
            logger.log(
                LogLevel::Info,
                "security",
                "Ephemeral NIST FIPS 203 ML-KEM-1024 application session vault initialized",
            );
            k
        }
        Err(e) => {
            logger.log(
                LogLevel::Warn,
                "security",
                &format!("ML-KEM-1024 session init fallback: {e}"),
            );
            Zeroizing::new([0xA5u8; 32])
        }
    };

    let startup_intent = parse_startup_intent();
    let app_lang = read_registry_language();
    let init_intent_json = serde_json::to_string(&startup_intent).unwrap_or_else(|_| "null".to_string());
    let init_lang_json = serde_json::to_string(&app_lang).unwrap_or_else(|_| "\"id\"".to_string());
    let init_intent_script = format!(
        "window.__MULTIRAR_STARTUP_INTENT__ = {init_intent_json};\nwindow.__MULTIRAR_APP_LANG__ = {init_lang_json};"
    );

    let state = AppState {
        jobs: Arc::new(JobManager::new()),
        logger,
        plugins: Arc::new(PluginRegistry::new()),
        formats: FormatRegistry::new(),
        ocr_engine: Mutex::new(None),
        pqc_session_key,
        startup_intent,
        model_dir,
        recovery_dir,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .setup(move |app| {
            let win_cfg = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .expect("missing main window config");
            let primary_dir = resolve_webview_data_dir();
            let built = tauri::WebviewWindowBuilder::from_config(app.handle(), &win_cfg)?
                .data_directory(primary_dir)
                .initialization_script(&init_intent_script)
                .build();
            if built.is_err() {
                let fallback_dir = std::env::temp_dir()
                    .join("MultiRar")
                    .join(format!("wv2_session_{}", std::process::id()));
                tauri::WebviewWindowBuilder::from_config(app.handle(), &win_cfg)?
                    .data_directory(fallback_dir)
                    .initialization_script(&init_intent_script)
                    .build()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_language,
            set_app_language,
            get_startup_intent,
            get_telemetry,
            window_set_fullscreen,
            window_toggle_fullscreen,
            window_set_zoom,
            set_performance_mode,
            get_performance_mode,
            cancel_job,
            list_job_history,
            get_diagnostics,
            list_extensions,
            list_supported_formats,
            detect_file,
            analyze_compression_inputs,
            create_archive_standard,
            extract_archive_standard,
            list_archive_entries_standard,
            create_gfn,
            open_gfn_tree,
            extract_gfn,
            verify_gfn,
            reencrypt_gfn,
            diagnose_gfn,
            generate_gfn_pqc_keypair,
            pqc_self_test,
            pqc_sign_file,
            pqc_verify_file,
            save_text_file_raw,
            read_text_file_raw,
            extract_entry_for_preview,
            run_navier_stokes_experiment,
            get_conversion_targets,
            convert_single_file,
            convert_batch_files,
            editor_load_text,
            editor_save_text,
            editor_autosave_text,
            editor_diff_texts,
            editor_inspect_image,
            editor_save_image,
            editor_remove_bg_preview,
            editor_remove_bg_save,
            editor_load_office_doc,
            editor_save_docx,
            editor_load_sheets,
            editor_save_sheets,
            editor_load_slides,
            editor_save_slides,
            pdf_get_summary,
            pdf_merge_files,
            pdf_extract_pages,
            pdf_delete_pages,
            pdf_apply_edits,
            pdf_rotate,
            pdf_set_metadata,
            pdf_annotate,
            pdf_redact,
            pdf_compress,
            pdf_create_working_copy,
            pdf_copy_file,
            ocr_run_file,
            ocr_recognize_page_png,
            ocr_export,
            ocr_eval_metrics,
            shell_get_status,
            shell_register,
            shell_unregister,
            read_file_bytes_raw,
            read_file_bytes_base64,
            list_directory_items,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Multi Rar desktop application");
}
