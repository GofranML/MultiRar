# Troubleshooting Guide

## 1. Windows 11 Modern Context Menu (Sparse Package) Not Appearing
- Ensure **Windows 11 Explorer Integration** was enabled during installation or via **Settings -> Windows Integration -> Register**.
- On Windows 11 systems with Developer Mode disabled, the top-level modern context menu requires the signed `sparse\MultiRarShell.msix` Sparse Package and importing `sparse\MultiRarShell.cer` into `LocalMachine\TrustedPeople` (confirm **Yes** when `MultiRar-Setup.exe` or **Settings -> Windows Integration -> Register** shows the UAC certificate prompt). Without confirming that UAC prompt, only the per-user `HKCU` cascading **Multi Rar** menu under **Show more options** is active.

## 2. OCR Engine Reports Missing Models
- Ensure `assets\models\text-detection.rten` and `assets\models\text-recognition.rten` exist alongside `MultiRar.exe` (installed by selecting the "Neural OCR Models" component in `MultiRar-Setup.exe`).

## 3. RAR Extraction or Lossy Audio Output Reports Missing Tool
- `.rar` extraction uses `C:\Program Files\WinRAR\UnRAR.exe` or `Rar.exe` when installed on the host.
- Lossy audio transcoding (`MP3`, `OGG`, `M4A`) requires `ffmpeg.exe` on `PATH`. Native PCM decoding to `WAV` and `AIFF` works offline without FFmpeg.

## 4. Wrong Password or Corrupted `.gfn` Archive
- Use **Compression -> Extract Archive -> Diagnose Damaged .gfn** to check header magic (`GFN!`), footer magic (`!NFG`), truncation bounds, and chunk/AEAD integrity without risking data overwrite.

## 5. WebView2 Shows `localhost refused to connect` (`ERR_CONNECTION_REFUSED`)
- This occurs if `MultiRar.exe` is compiled without the `custom-protocol` feature, which falls back to `devUrl` (`http://localhost:1420`). Ensure `[features] default = ["custom-protocol"]` is set in `src-tauri/Cargo.toml` and rebuild `MultiRar.exe`, `dist\MultiRar-Portable-x64.zip`, and `dist\MultiRar-Setup.exe`.

## 6. Multiple Windows or Portable + Installed Running Simultaneously (`0x800700AA`)
- `MultiRar.exe` isolates WebView2 user-data folders per executable path (`%LOCALAPPDATA%\MultiRar\wv2_<hash>`) and falls back to `%TEMP%\MultiRar\wv2_session_<pid>` when a second instance opens concurrently so Explorer menu launches and portable copies do not collide.
