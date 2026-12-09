# Multi Rar

Multi Rar is a Windows 11 64-bit desktop file suite built in Rust and Tauri v2. It unifies compression, the proprietary encrypted `.gfn` archive format, file format detection, universal file conversion, document/PDF/image/media viewing and editing, neural OCR, and Windows File Explorer integration into a single offline-capable workstation.

## Key Capabilities
- **Signature-Based File Detection** (`multirar-detect`): Identifies 85+ formats via magic bytes, container inspection (ZIP/OOXML, OLE2, RIFF, ISOBMFF, EBML, PE), and flags extension mismatches.
- **GFN Secure Archive Format (`.gfn`)** (`multirar-gfn`): Proprietary binary container (`GFN!`) with XChaCha20-Poly1305 or AES-256-GCM authenticated encryption, Argon2id KDF, HKDF-SHA256 key separation, encrypted manifests, solid blocks, BLAKE3 chunk deduplication, multi-volume `.gfn.001` splitting, and path-traversal / decompression-bomb hardening.
- **Multi-Algorithm Compression Engine** (`multirar-compress`): Zstandard (`zstdmt` + dictionary training), LZMA2/XZ, Brotli, Deflate, BZip2, Store, plus ZIP, 7Z, TAR/GZ/BZ2/XZ/ZST, and WinRAR CLI extraction bridge.
- **Metadata Preservation & Privacy Mode** (`multirar-metadata`): Preserves creation/modification/access timestamps, Windows file attributes, NTFS Alternate Data Streams, JPEG EXIF/ICC profiles, and OpenXML/PDF properties, with an explicit opt-in privacy scrubber.
- **Universal File Conversion** (`multirar-convert`): Real encoder/decoder pipelines for Raster/SVG images, Office/Markdown/HTML/EPUB/PDF documents, Spreadsheets (`XLSX`/`XLS`/`ODS`/`CSV`/`SQL`/`JSON`), Presentations (`PPTX`/`ODP`), Structured Data (`JSON`/`YAML`/`TOML`/`XML`/`SQLite`/`NPY`), Audio (`WAV`/`AIFF` via Symphonia), 3D Meshes (`OBJ`/`STL`/`PLY`), Fonts (`TTF`/`OTF` <-> `WOFF`), Certificates (`PEM` <-> `DER`), and Archives.
- **Viewer & Editor Suite** (`multirar-viewer-editor`): Text/Code editor with encoding detection & Myers diff, Image editor, DOCX/XLSX/PPTX editors, Media player, and PDF Studio featuring true content-stream redaction and digital signature warnings.
- **11-Stage Neural OCR Engine** (`multirar-ocr`): Pure-Rust `ocrs` + `rten` inference with contrast normalization, 3x3 median denoising, projection-profile deskew, dynamic overlapping tiling, XY-cut reading-order & table reconstruction, and export to TXT, Markdown, HTML, DOCX, XLSX, and Searchable PDF.
- **Experimental Research Module** (`multirar-flow`): Reversible integer lifting inspired by 1D/2D Navier-Stokes advection-diffusion, strictly isolated from cryptographic paths.
- **Windows 11 File Explorer Integration** (`multirar-shell-ext`): Native Rust COM `IExplorerCommand` DLL (`multirar_shell_ext.dll`), Sparse Package manifest, `.gfn` association, and NSIS installer (`MultiRar-Setup.exe`).

## Quick Start
See [BUILD_AND_INSTALL.md](BUILD_AND_INSTALL.md) for workspace build instructions and [SUPPORTED_FORMATS.md](SUPPORTED_FORMATS.md) for exact per-format support tiers.
