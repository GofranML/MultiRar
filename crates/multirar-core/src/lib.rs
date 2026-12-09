use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("operation cancelled by user")]
    Cancelled,
    #[error("invalid path: {0}")]
    InvalidPath(String),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("plugin error: {0}")]
    Plugin(String),
    #[error("configuration error: {0}")]
    Config(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

/// Memory-zeroized secret wrapper that never prints its contents in logs or Debug output.
#[derive(Clone)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Performance tuning profiles controlling worker thread count, chunk buffer size, and memory limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceMode {
    BatterySaver,
    Balanced,
    Performance,
    MaximumPerformance,
}

impl Default for PerformanceMode {
    fn default() -> Self {
        Self::Balanced
    }
}

impl PerformanceMode {
    pub fn worker_threads(&self) -> usize {
        let total = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        match self {
            Self::BatterySaver => 2.min(total).max(1),
            Self::Balanced => (total / 2).max(2).min(total),
            Self::Performance => ((total * 3) / 4).max(2).min(total),
            Self::MaximumPerformance => total,
        }
    }

    pub fn max_memory_bytes(&self) -> usize {
        match self {
            Self::BatterySaver => 128 * 1024 * 1024,
            Self::Balanced => 512 * 1024 * 1024,
            Self::Performance => 1024 * 1024 * 1024,
            Self::MaximumPerformance => 2048 * 1024 * 1024,
        }
    }

    pub fn stream_chunk_size(&self) -> usize {
        match self {
            Self::BatterySaver => 256 * 1024,
            Self::Balanced => 1024 * 1024,
            Self::Performance => 2 * 1024 * 1024,
            Self::MaximumPerformance => 4 * 1024 * 1024,
        }
    }
}

/// Cooperative cancellation token shared across background operations.
#[derive(Clone, Debug)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancellationToken {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn check(&self) -> CoreResult<()> {
        if self.is_cancelled() {
            Err(CoreError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub job_id: String,
    pub kind: String,
    pub stage: String,
    pub current_item: String,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub percent: f32,
    pub eta_ms: Option<u64>,
    pub cpu_usage_percent: f32,
    pub ram_used_bytes: u64,
    pub status: JobStatus,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemTelemetry {
    pub cpu_brand: String,
    pub logical_cores: usize,
    pub total_ram_bytes: u64,
    pub used_ram_bytes: u64,
    pub process_ram_bytes: u64,
    pub global_cpu_percent: f32,
}

static SYS_TELEMETRY: OnceLock<Mutex<System>> = OnceLock::new();

pub fn read_system_telemetry() -> SystemTelemetry {
    let sys_lock = SYS_TELEMETRY.get_or_init(|| {
        let s = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        );
        Mutex::new(s)
    });

    if let Ok(mut sys) = sys_lock.lock() {
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let pid = sysinfo::get_current_pid().ok();
        if let Some(p) = pid {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[p]),
                false,
                ProcessRefreshKind::nothing().with_memory(),
            );
        }
        let proc_mem = pid
            .and_then(|p| sys.process(p))
            .map(|pr| pr.memory())
            .unwrap_or(0);
        let cpu_brand = sys
            .cpus()
            .first()
            .map(|c| c.brand().to_string())
            .unwrap_or_else(|| "x86_64 CPU".to_string());
        SystemTelemetry {
            cpu_brand,
            logical_cores: sys.cpus().len(),
            total_ram_bytes: sys.total_memory(),
            used_ram_bytes: sys.used_memory(),
            process_ram_bytes: proc_mem,
            global_cpu_percent: sys.global_cpu_usage(),
        }
    } else {
        SystemTelemetry {
            cpu_brand: "Unknown".to_string(),
            logical_cores: 1,
            total_ram_bytes: 0,
            used_ram_bytes: 0,
            process_ram_bytes: 0,
            global_cpu_percent: 0.0,
        }
    }
}

pub type ProgressCallback = Arc<dyn Fn(ProgressEvent) + Send + Sync>;

/// Tracks active and completed jobs with cancellation handles.
pub struct JobManager {
    tokens: RwLock<HashMap<String, CancellationToken>>,
    history: RwLock<VecDeque<ProgressEvent>>,
    perf_mode: RwLock<PerformanceMode>,
    next_seq: AtomicU64,
}

impl Default for JobManager {
    fn default() -> Self {
        Self::new()
    }
}

impl JobManager {
    pub fn new() -> Self {
        Self {
            tokens: RwLock::new(HashMap::new()),
            history: RwLock::new(VecDeque::with_capacity(200)),
            perf_mode: RwLock::new(PerformanceMode::Balanced),
            next_seq: AtomicU64::new(1),
        }
    }

    pub fn set_performance_mode(&self, mode: PerformanceMode) {
        if let Ok(mut guard) = self.perf_mode.write() {
            *guard = mode;
        }
    }

    pub fn performance_mode(&self) -> PerformanceMode {
        self.perf_mode.read().map(|g| *g).unwrap_or_default()
    }

    pub fn create_job(&self, kind: &str) -> (String, CancellationToken) {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let id = format!("{kind}-{seq}-{}", &Uuid::new_v4().to_string()[..8]);
        let token = CancellationToken::new();
        if let Ok(mut map) = self.tokens.write() {
            map.insert(id.clone(), token.clone());
        }
        (id, token)
    }

    pub fn cancel_job(&self, job_id: &str) -> bool {
        if let Ok(map) = self.tokens.read() {
            if let Some(tok) = map.get(job_id) {
                tok.cancel();
                return true;
            }
        }
        false
    }

    pub fn record_event(&self, event: ProgressEvent) {
        if matches!(
            event.status,
            JobStatus::Completed | JobStatus::Cancelled | JobStatus::Failed
        ) {
            if let Ok(mut map) = self.tokens.write() {
                map.remove(&event.job_id);
            }
        }
        if let Ok(mut hist) = self.history.write() {
            if hist.len() >= 200 {
                hist.pop_front();
            }
            hist.push_back(event);
        }
    }

    pub fn recent_events(&self) -> Vec<ProgressEvent> {
        self.history
            .read()
            .map(|h| h.iter().cloned().collect())
            .unwrap_or_default()
    }
}

/// Progress emitter helper for streaming loops.
pub struct ProgressTracker {
    job_id: String,
    kind: String,
    total_bytes: u64,
    processed_bytes: u64,
    started: Instant,
    last_emit: Instant,
    callback: Option<ProgressCallback>,
}

impl ProgressTracker {
    pub fn new(
        job_id: impl Into<String>,
        kind: impl Into<String>,
        total_bytes: u64,
        callback: Option<ProgressCallback>,
    ) -> Self {
        let now = Instant::now();
        Self {
            job_id: job_id.into(),
            kind: kind.into(),
            total_bytes,
            processed_bytes: 0,
            started: now,
            last_emit: now - Duration::from_secs(1),
            callback,
        }
    }

    pub fn update(&mut self, stage: &str, item: &str, delta_bytes: u64) {
        self.processed_bytes = self.processed_bytes.saturating_add(delta_bytes);
        if self.last_emit.elapsed() < Duration::from_millis(80) {
            return;
        }
        self.emit(stage, item, JobStatus::Running, None);
    }

    pub fn finish(&mut self, status: JobStatus, message: Option<String>) {
        if status == JobStatus::Completed && self.total_bytes > 0 {
            self.processed_bytes = self.total_bytes;
        }
        self.emit("complete", "", status, message);
    }

    fn emit(&mut self, stage: &str, item: &str, status: JobStatus, message: Option<String>) {
        self.last_emit = Instant::now();
        let percent = if self.total_bytes == 0 {
            if status == JobStatus::Completed {
                100.0
            } else {
                0.0
            }
        } else {
            ((self.processed_bytes as f64 / self.total_bytes as f64) * 100.0).min(100.0) as f32
        };

        let elapsed_ms = self.started.elapsed().as_millis() as u64;
        let eta_ms = if self.processed_bytes > 0 && self.total_bytes > self.processed_bytes {
            let rate = self.processed_bytes as f64 / elapsed_ms.max(1) as f64;
            Some(((self.total_bytes - self.processed_bytes) as f64 / rate.max(0.001)) as u64)
        } else {
            Some(0)
        };

        let telem = read_system_telemetry();
        if let Some(cb) = &self.callback {
            cb(ProgressEvent {
                job_id: self.job_id.clone(),
                kind: self.kind.clone(),
                stage: stage.to_string(),
                current_item: item.to_string(),
                bytes_processed: self.processed_bytes,
                total_bytes: self.total_bytes,
                percent,
                eta_ms,
                cpu_usage_percent: telem.global_cpu_percent,
                ram_used_bytes: telem.process_ram_bytes,
                status,
                message,
            });
        }
    }
}

/// Crash-safe temporary file staging in the destination directory; auto-cleans if not committed.
pub struct AtomicFileWriter {
    temp_path: PathBuf,
    final_path: PathBuf,
    file: Option<File>,
    committed: bool,
}

impl AtomicFileWriter {
    pub fn create(final_path: &Path) -> io::Result<Self> {
        let parent = final_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let temp_name = format!(
            ".{}.{}.mrpart",
            final_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("output"),
            Uuid::new_v4()
        );
        let temp_path = parent.join(temp_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        Ok(Self {
            temp_path,
            final_path: final_path.to_path_buf(),
            file: Some(file),
            committed: false,
        })
    }

    pub fn file_mut(&mut self) -> io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("atomic writer already closed"))
    }

    pub fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    pub fn commit(mut self) -> io::Result<PathBuf> {
        if let Some(mut f) = self.file.take() {
            f.flush()?;
            f.sync_all()?;
        }
        if self.final_path.exists() {
            let _ = fs::remove_file(&self.final_path);
        }
        fs::rename(&self.temp_path, &self.final_path)?;
        self.committed = true;
        Ok(self.final_path.clone())
    }
}

impl Drop for AtomicFileWriter {
    fn drop(&mut self) {
        if !self.committed {
            drop(self.file.take());
            let _ = fs::remove_file(&self.temp_path);
        }
    }
}

/// Streaming copy with bounded buffer and cooperative cancellation.
pub fn stream_copy_with_cancel<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    buf_size: usize,
    cancel: &CancellationToken,
) -> CoreResult<u64> {
    let mut buf = vec![0u8; buf_size.max(8192)];
    let mut total = 0u64;
    loop {
        cancel.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        total += n as u64;
    }
    Ok(total)
}

/// Structured diagnostic logger that automatically strips secret keys/passwords before persisting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticEntry {
    pub timestamp: DateTime<Utc>,
    pub level: LogLevel,
    pub module: String,
    pub message: String,
}

pub struct DiagnosticLogger {
    entries: RwLock<VecDeque<DiagnosticEntry>>,
    log_path: Option<PathBuf>,
}

impl DiagnosticLogger {
    pub fn new(log_path: Option<PathBuf>) -> Self {
        Self {
            entries: RwLock::new(VecDeque::with_capacity(500)),
            log_path,
        }
    }

    pub fn log(&self, level: LogLevel, module: &str, message: &str) {
        let sanitized = redact_secrets(message);
        let entry = DiagnosticEntry {
            timestamp: Utc::now(),
            level,
            module: module.to_string(),
            message: sanitized,
        };
        if let Some(path) = &self.log_path {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
                if let Ok(line) = serde_json::to_string(&entry) {
                    let _ = writeln!(f, "{line}");
                }
            }
        }
        if let Ok(mut guard) = self.entries.write() {
            if guard.len() >= 500 {
                guard.pop_front();
            }
            guard.push_back(entry);
        }
    }

    pub fn entries(&self) -> Vec<DiagnosticEntry> {
        self.entries
            .read()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }
}

pub fn redact_secrets(input: &str) -> String {
    let mut out = input.to_string();
    for marker in ["password=", "passphrase=", "secret=", "token=", "key="] {
        if let Some(idx) = out.to_lowercase().find(marker) {
            let start = idx + marker.len();
            let end = out[start..]
                .find(|c: char| c.is_whitespace() || c == '&' || c == ';')
                .map(|rel| start + rel)
                .unwrap_or(out.len());
            out.replace_range(start..end, "[REDACTED]");
        }
    }
    out
}

/// Plugin & External Capability Registry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionDescriptor {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub enabled: bool,
    pub source_path: Option<String>,
    pub capabilities: Vec<String>,
}

pub struct PluginRegistry {
    extensions: RwLock<Vec<ExtensionDescriptor>>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRegistry {
    pub fn new() -> Self {
        let mut defaults = Vec::new();
        // Discover local optional tools cleanly without claiming anything missing is installed
        let rar_path = Path::new(r"C:\Program Files\WinRAR\Rar.exe");
        if rar_path.exists() {
            defaults.push(ExtensionDescriptor {
                id: "ext.winrar-cli".to_string(),
                name: "WinRAR CLI Bridge (Rar.exe)".to_string(),
                version: "detected".to_string(),
                kind: "external-archiver".to_string(),
                enabled: true,
                source_path: Some(rar_path.display().to_string()),
                capabilities: vec!["rar-extract".to_string(), "rar-benchmark".to_string()],
            });
        }
        Self {
            extensions: RwLock::new(defaults),
        }
    }

    pub fn scan_directory(&self, dir: &Path) -> CoreResult<usize> {
        if !dir.exists() {
            return Ok(0);
        }
        let mut added = 0usize;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                if let Ok(text) = fs::read_to_string(&path) {
                    if let Ok(mut desc) = serde_json::from_str::<ExtensionDescriptor>(&text) {
                        desc.source_path = Some(path.display().to_string());
                        if let Ok(mut list) = self.extensions.write() {
                            if !list.iter().any(|e| e.id == desc.id) {
                                list.push(desc);
                                added += 1;
                            }
                        }
                    }
                }
            }
        }
        Ok(added)
    }

    pub fn list(&self) -> Vec<ExtensionDescriptor> {
        self.extensions
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_string_redacts_debug_and_display() {
        let s = SecretString::new("UltraSecretPass123!");
        assert_eq!(format!("{s:?}"), "SecretString([REDACTED])");
        assert_eq!(format!("{s}"), "[REDACTED]");
        assert_eq!(s.as_str(), "UltraSecretPass123!");
    }

    #[test]
    fn logger_redacts_passwords() {
        let logger = DiagnosticLogger::new(None);
        logger.log(
            LogLevel::Info,
            "gfn",
            "opening archive with password=MySecretValue123 user=alice",
        );
        let entries = logger.entries();
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].message.contains("MySecretValue123"));
        assert!(entries[0].message.contains("password=[REDACTED]"));
    }

    #[test]
    fn atomic_writer_rolls_back_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("result.bin");
        {
            let mut w = AtomicFileWriter::create(&target).unwrap();
            w.file_mut().unwrap().write_all(b"partial").unwrap();
            // dropped without commit
        }
        assert!(!target.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn cancellation_stops_stream_copy() {
        let tok = CancellationToken::new();
        tok.cancel();
        let mut src = std::io::Cursor::new(vec![42u8; 4096]);
        let mut dst = Vec::new();
        let res = stream_copy_with_cancel(&mut src, &mut dst, 1024, &tok);
        assert!(matches!(res, Err(CoreError::Cancelled)));
    }
}
