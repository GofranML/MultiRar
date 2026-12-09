# Multi Rar System Architecture

## 1. High-Level Stack
- **Core & Engines**: Rust (`edition = 2021`, `rustc 1.100.0`, `x86_64-pc-windows-msvc`).
- **Desktop Shell**: Tauri v2 (`WebView2` runtime on Windows 11 x64) exposing typed async `#[tauri::command]` handlers and streaming `multirar://progress` events.
- **Frontend UI**: TypeScript + Vite + Tailwind CSS v4 + daisyUI v5 (`multirar-light` and `multirar-dark` themes) + Anime.js v4 (`animate`, `stagger`) + local bundled assets (zero external network requirements).
- **Windows Explorer Bridge**: Native x64 Rust COM DLL (`multirar_shell_ext.dll`) implementing `IExplorerCommand`, `IEnumExplorerCommand`, and `IObjectWithSite`, paired with an MSIX Sparse Package manifest (`installer/sparse/AppxManifest.xml`) and per-user (`HKCU`) registry integration.

## 2. Modular Workspace Crates
| Crate | Responsibility |
|---|---|
| `multirar-core` | `PerformanceMode`, `JobManager`, `CancellationToken`, `AtomicFileWriter`, `SecretString`, `DiagnosticLogger`, `PluginRegistry`, `sysinfo` telemetry |
| `multirar-detect` | Magic-byte & container-aware format registry (85+ formats), extension-mismatch alerts, PE/ZIP/OLE2/ISOBMFF inspection |
| `multirar-metadata` | Timestamps (`SetFileTime` + `filetime`), Windows attributes, NTFS ADS (`FindFirstStreamW`), JPEG EXIF/ICC, OpenXML & PDF properties, opt-in privacy scrubber |
| `multirar-flow` | Experimental reversible causal integer lifting (GFN Flow Transform) + entropy/Zstd comparison harness |
| `multirar-compress` | Zstd/LZMA2/Brotli/Deflate/BZip2 engines, smart entropy pre-analyzer, BLAKE3 chunk deduplicator, dictionary trainer, ZIP/7Z/TAR/RAR handlers |
| `multirar-gfn` | Proprietary `.gfn` v1 binary format, Argon2id + HKDF-SHA256 + XChaCha20-Poly1305 / AES-256-GCM AEAD, streaming verify, re-encryption, multi-volume |
| `multirar-convert` | Directed lossless/lossy file conversion matrix with real encoders/decoders across 10+ categories |
| `multirar-viewer-editor` | Text/Diff, Image, DOCX/XLSX/PPTX, and PDF (merge/split/rotate/annotate/true-redaction/signature check) engines |
| `multirar-ocr` | 11-stage pure-Rust OCR pipeline using `ocrs` + `rten` offline models, deskew, denoise, tiling, XY-cut layout, Searchable PDF & DOCX/XLSX export |
| `multirar-shell-ext` | Rust COM `cdylib` (`DllGetClassObject`, `IExplorerCommand`) + safe HKCU / Sparse Package registrar |
| `multirar-cli` | Headless CLI (`detect`, `gfn-create`, `gfn-extract`, `gfn-test`, `convert`, `ocr`, `benchmark`) |
| `src-tauri` (`MultiRar.exe`) | Desktop application entry point, Explorer CLI intent router, and Tauri IPC commands |

## 3. Concurrency & Memory Model
- Heavy operations execute inside `tokio::task::spawn_blocking` worker threads bounded by `PerformanceMode` (`2` threads / `128 MiB` up to `all cores` / `2 GiB`).
- Streaming chunk sizes (`64 KiB` to `4 MiB`) prevent loading multi-gigabyte archives into RAM.
- File writes stage through `AtomicFileWriter` on the target volume and auto-delete partial temp files on drop/cancellation.
