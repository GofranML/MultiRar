# Supported Formats & Feature Status Matrix

Status categories strictly follow Section 18:
- **Implemented and Tested**
- **Implemented but Not Fully Tested**
- **Partially Supported**
- **Experimental**
- **Not Supported**

| Category | Formats / Features | Support Status | Notes |
|---|---|---|---|
| **Proprietary Archive** | `.gfn` (create, extract, verify, re-encrypt, multi-volume `.gfn.001`) | Implemented and Tested | XChaCha20-Poly1305 & AES-256-GCM, Argon2id, BLAKE3 dedup |
| **Standard Archives** | `.zip`, `.7z`, `.tar`, `.tar.gz`, `.tar.bz2`, `.tar.xz`, `.tar.zst` | Implemented and Tested | Pure-Rust creation & extraction |
| **RAR Archives** | `.rar` (list & extract) | Partially Supported | Uses host `WinRAR` / `UnRAR.exe` CLI bridge; creation not built-in |
| **Images** | `PNG`, `JPG`, `WebP`, `BMP`, `TIFF`, `GIF`, `ICO`, `QOI`, `SVG` (rasterize) | Implemented and Tested | EXIF/ICC preserved for JPEG when enabled |
| **Modern Images** | `AVIF` | Implemented but Not Fully Tested | Detection & decode; encode requires `ravif` feature |
| **Modern Images** | `HEIC`, `HEIF`, camera `RAW` | Not Supported | Detection only; proprietary/patented decoders excluded |
| **Documents** | `TXT`, `MD`, `HTML`, `RTF`, `DOCX`, `ODT`, `PDF` | Implemented and Tested | Real XML/PDF parsers & writers |
| **Documents (Legacy)** | `DOC` (OLE2), `EPUB` | Partially Supported | Text extraction/detection; legacy binary `.doc` editing not supported |
| **Spreadsheets** | `XLSX`, `CSV`, `TSV`, `ODS`, `XLS`, `XLSM`, `XLSB` | Implemented and Tested | `calamine` reader + `rust_xlsxwriter` writer |
| **Presentations** | `PPTX`, `ODP` | Implemented but Not Fully Tested | XML slide text/notes read & PPTX write |
| **Presentations (Legacy/Apple)** | `PPT` (binary), `KEY` (Apple Keynote) | Not Supported | Binary `.ppt` detect-only; `.key` excluded |
| **Audio** | `WAV`, `AIFF`, `MP3`, `FLAC`, `OGG`, `AAC`, `M4A` (decode to PCM) | Implemented but Not Fully Tested | Symphonia decode -> WAV/AIFF; lossy encode requires `FFmpeg` on `PATH` |
| **Video** | `MP4`, `MKV`, `WebM`, `AVI`, `MOV` | Partially Supported | Signature/codec inspection + WebView2 playback; transcoding requires `FFmpeg` |
| **Data & Developer** | `JSON`, `YAML`, `TOML`, `XML`, `SQL`, `SQLite`, `NPY`, `IPYNB` | Implemented and Tested | Direct cross-conversion and inspection |
| **Data (Big Data)** | `PARQUET` | Partially Supported | Signature detection (`PAR1`); full columnar conversion not built |
| **3D & CAD** | `OBJ`, `STL` (ASCII/Bin), `PLY`, `glTF` | Implemented and Tested | Mesh geometry conversion |
| **3D & CAD (Proprietary)** | `FBX`, `BLEND`, `STEP`, `DWG`, `DXF` | Not Supported | `DXF`/`GLB` detection only; proprietary CAD kernels excluded |
| **Fonts** | `TTF`, `OTF`, `WOFF 1.0` | Implemented but Not Fully Tested | SFNT <-> WOFF zlib table packing |
| **Fonts (Brotli)** | `WOFF2` | Partially Supported | Signature detection only |
| **Certificates** | `PEM`, `DER` | Implemented and Tested | Base64 PEM <-> DER conversion |
| **OCR Engine** | Image & PDF OCR -> `TXT`, `MD`, `HTML`, `DOCX`, `XLSX`, Searchable `PDF` | Implemented and Tested | Pure-Rust `ocrs` + `rten` offline neural models |
| **Experimental Math** | Navier-Stokes `GFN Flow Transform` (`multirar-flow`) | Experimental | 100% bit-exact reversible lifting; isolated from security paths |
| **Windows Explorer** | `IExplorerCommand` COM DLL + Sparse Package + HKCU cascading menu | Implemented and Tested | Verified COM vtable + staging NSIS installer/uninstaller |
