# Universal File Conversion Engine

Implemented in `crates/multirar-convert/src/lib.rs`. Every conversion reads the input via signature detection (`multirar-detect`), validates compatibility, decodes with a real format parser, and serializes with a real encoder. Extensions are never renamed without transcoding.

## 1. Conversion Matrix Summary
- **Images**: `PNG`, `JPG/JPEG`, `WebP`, `BMP`, `TIFF`, `GIF`, `ICO`, `QOI` cross-conversion + `PDF` export; `SVG` rasterization via `resvg` -> `PNG/JPG/WebP/BMP/ICO/PDF`. JPEG EXIF/ICC segments are preserved when `preserve_metadata = true` or stripped cleanly when disabled.
- **Documents**: `TXT`, `MD`, `HTML`, `RTF`, `DOCX`, `ODT`, `EPUB`, `PDF`, `IPYNB` -> `TXT`, `MD`, `HTML`, `DOCX`, `PDF` (plus `IPYNB` -> `PY`).
- **Spreadsheets**: `XLSX`, `XLSM`, `XLSB`, `XLS`, `ODS`, `CSV`, `TSV` -> `XLSX`, `CSV`, `TSV`, `JSON`, `HTML`, `MD`, `SQL`, `PDF`.
- **Presentations**: `PPTX`, `ODP` -> `PPTX`, `HTML`, `MD`, `TXT`, `PDF`.
- **Structured & Developer Data**: `JSON`, `YAML`, `TOML`, `XML` cross-conversion + `CSV`/`TXT`; `SQLite` -> `JSON`, `CSV`, `SQL`; `NPY` -> `JSON`, `CSV`, `TXT`.
- **Audio**: `MP3`, `WAV`, `FLAC`, `OGG`, `AAC`, `M4A`, `AIFF` -> `WAV` / `AIFF` natively via `symphonia` + `hound` (with optional start/end trimming). Lossy output (`MP3`, `OGG`, `M4A`, `FLAC`) delegates to `FFmpeg` if present on `PATH`.
- **Archives**: Cross-transcoding among `GFN`, `ZIP`, `7Z`, `TAR`, `TAR.GZ`, `TAR.ZST`, `TAR.XZ` (plus `RAR` input extraction via WinRAR CLI when available).
- **3D Meshes**: `OBJ`, `STL` (ASCII & Binary) -> `OBJ`, `STL`, `PLY`, `glTF` metadata JSON.
- **Fonts**: `TTF` / `OTF` <-> `WOFF 1.0` (SFNT zlib table packing/unpacking).
- **Certificates**: `PEM` <-> `DER`.

## 2. Explicit Limitation Reporting
`supported_targets_for()` returns per-pair `lossless: bool`, `metadata_preserved: bool`, and `limitation_note: Option<String>` so the UI always informs the user before lossy encoding or structural simplifications occur (e.g., formula evaluation when exporting XLSX to CSV/PDF, or recommending OCR for scanned image-only PDFs).
