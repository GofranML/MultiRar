# Dependency & License Inventory

All Rust crates, frontend npm packages, and offline OCR models used in Multi Rar use permissive open-source or dual-permissive licenses compatible with standalone desktop redistribution:

## 1. Rust Workspace Dependencies
- `tauri` / `tauri-build` / `tauri-plugin-dialog`: Apache-2.0 OR MIT
- `tokio`, `serde`, `serde_json`, `anyhow`, `thiserror`, `uuid`, `chrono`, `rayon`, `walkdir`, `tempfile`, `sysinfo`, `filetime`, `regex`, `similar`: MIT / Apache-2.0
- `zstd`: MIT (`zstd` C library: BSD-3-Clause)
- `lzma-rust2`, `sevenz-rust2`: Apache-2.0
- `flate2`, `bzip2`, `brotli`: MIT / Apache-2.0
- `zip`, `tar`: MIT / Apache-2.0
- `aes-gcm`, `chacha20poly1305`, `argon2`, `hkdf`, `sha2`, `zeroize`, `rand`, `getrandom`: MIT / Apache-2.0
- `blake3`: CC0-1.0 OR Apache-2.0
- `image`, `resvg`, `pulldown-cmark`, `calamine`, `rust_xlsxwriter`, `lopdf`, `printpdf`, `quick-xml`, `hound`, `symphonia`: MIT / Apache-2.0 / MPL-2.0
- `rusqlite` (bundled SQLite): MIT (SQLite itself is Public Domain)
- `ocrs`, `rten`, `rten-tensor`: MIT OR Apache-2.0
- `windows`: MIT OR Apache-2.0

## 2. Offline OCR Pretrained Models (`assets/models/`)
- `text-detection.rten` & `text-recognition.rten` from `robertknight/ocrs` (`ocrs-models`): Code MIT/Apache-2.0; weights trained on open datasets (HierText, CC-BY-SA-4.0).

## 3. Frontend Packages (`frontend/package.json`)
- `animejs` v4: MIT
- `daisyui` v5: MIT
- `tailwindcss` v4 / `@tailwindcss/vite`: MIT
- `vite`, `typescript`, `@tauri-apps/api`: MIT
- `pdfjs-dist`: Apache-2.0

## 4. Excluded Proprietary / Viral Components
- No GPL FFmpeg binaries or proprietary RAR creation SDKs are bundled in `MultiRar-Setup.exe`.
- No paid external logo/AI API keys are used.
