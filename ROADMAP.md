# Multi Rar Roadmap

## Delivered in v1.0.0
- Modular 12-crate Rust architecture + Tauri v2 Windows 11 desktop application.
- Proprietary `.gfn` v1 format with XChaCha20-Poly1305 / AES-256-GCM + Argon2id + HKDF-SHA256 + BLAKE3 deduplication.
- 85+ format signature registry with extension-mismatch warnings.
- Universal conversion, Office/Text/Image/PDF studio with true PDF stream redaction, and 11-stage offline neural OCR.
- Native `multirar_shell_ext.dll` COM `IExplorerCommand` + NSIS installer (`MultiRar-Setup.exe`).

## Planned Post-v1.0.0 Milestones
- **Code Signing & MSIX Store Packaging**: Sign `MultiRar.exe`, `multirar_shell_ext.dll`, and `MultiRar-Setup.exe` with an Authenticode certificate for zero-prompt Sparse Package activation.
- **DirectML / ONNX GPU Acceleration**: Optional DirectML execution provider for Intel UHD / NVIDIA / AMD GPUs in `multirar-ocr`.
- **ARM64 Windows Build**: Cross-verify `aarch64-pc-windows-msvc` builds once all third-party crates support ARM64 intrinsics.
- **Native FFmpeg / AV1 Codec Plugin**: Optional downloadable signed codec bundle for full video transcoding inside the UI.
- **Extended CAD & Legacy Office Parsers**: Optional plugin adapters for `DWG`/`STEP` and legacy binary `.doc`/`.ppt` rendering.
