# Automated Test Report

## 1. Execution Command & Summary
```powershell
powershell -ExecutionPolicy Bypass -File "D:\projects random\multi rar\scripts\run-with-env.ps1" "cargo test --workspace --exclude multirar-desktop --offline"
```
- **Total Tests Executed**: **24 passed, 0 failed, 0 ignored** (all workspace crates except `multirar-desktop`, which was verified via `cargo check --workspace` and release `MultiRar.exe` link).

## 2. Per-Crate Test Evidence
| Crate | Passed | Failed | Verified Behaviors |
|---|---:|---:|---|
| `multirar-core` | 4 | 0 | `SecretString` redaction, logger password scrubbing, `AtomicFileWriter` drop rollback, `CancellationToken` mid-stream abort |
| `multirar-detect` | 2 | 0 | 85+ format registry count (`>= 80`), PNG-disguised-as-TXT extension mismatch warning |
| `multirar-metadata` | 2 | 0 | Creation/modification timestamp round-trip, Windows NTFS Alternate Data Streams (`FindFirstStreamW`/restore), explicit privacy strip mode |
| `multirar-flow` | 2 | 0 | 100% bit-exact 1D/2D Navier-Stokes causal integer lifting reversibility, smooth 2D field compression gain |
| `multirar-compress` | 4 | 0 | Zip-Slip / path-traversal / Windows device name rejection, Store/Zstd/LZMA2/Brotli/Deflate/BZip2 round-trips, decompression bomb ceiling, ZIP/7Z/TAR.ZST round-trips |
| `multirar-gfn` | 3 | 0 | XChaCha20-Poly1305 & AES-256-GCM create/verify/extract with Unicode paths, wrong-password rejection, encrypted manifest (no plaintext filenames), tampered & truncated archive rejection + diagnostics, multi-volume `.gfn.001` split/extract, safe in-memory password rotation |
| `multirar-convert` | 1 | 0 | End-to-end real conversions: SVG -> PNG -> JPG -> PDF, MD -> DOCX -> TXT, CSV -> XLSX -> JSON, JSON -> YAML -> TOML, OBJ -> STL -> PLY, PEM -> DER |
| `multirar-viewer-editor` | 2 | 0 | DOCX & XLSX edit/save round-trip, PDF true content-stream redaction (`[REDACTED]` verified absent from extracted text) |
| `multirar-ocr` | 2 | 0 | Exact CER/WER Levenshtein evaluation, real `text-detection.rten` + `text-recognition.rten` model loading + synthetic document OCR + Searchable PDF / DOCX / XLSX export |
| `multirar-shell-ext` | 2 | 0 | Context-aware subcommands (`.gfn` vs regular files), live COM `DllGetClassObject` -> `IClassFactory::CreateInstance` -> `IExplorerCommand::GetTitle`/`GetFlags`/`EnumSubCommands` -> `IEnumExplorerCommand::Next` -> `DllCanUnloadNow() == S_OK` |

## 3. Build, Installer & UI Verification
- **Release Binaries & DLL Exports (`dumpbin /EXPORTS`)**: `MultiRar.exe` (33,123,840 B), `multirar-cli.exe` (21,769,728 B), `multirar_shell_ext.dll` (255,488 B, exports `DllCanUnloadNow` and `DllGetClassObject`), `MultiRar-Setup.exe` (26,584,558 B).
- **NSIS Staging Install / Uninstall (`/S /NOREGISTRY`)**: Installed cleanly to `bench_tmp\stage_install`, verified all executables, OCR `.rten` models, `AppxManifest.xml`, and `Uninstall.exe`, ran `Uninstall.exe /S /NOREGISTRY`, confirmed zero leftover installed files and zero host registry mutations (`HKCU\Software\Classes\.gfn` absent).
- **Playwright Browser UI Verification**: Verified `multirar-light` and `multirar-dark` themes, navigated across Dashboard, GFN Archive, File Converter, PDF Studio, OCR Workspace, and Windows Integration with **0 JS runtime errors** (only benign `/favicon.ico` 404 on static HTTP preview).
