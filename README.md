<div align="center">
  <img src="assets/brand/multirar-mark.svg" alt="Logo Multi Rar" width="112" />
  <br />
  <img src="assets/brand/multirar-logo.svg" alt="Multi Rar Banner" width="460" />

  <p>
    <strong>Suite Manajemen File, Kompresi, Konversi, &amp; OCR Desktop untuk Windows 11 (64-bit)</strong>
  </p>

  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/Lisensi-MIT-blue.svg" alt="Lisensi MIT" /></a>
    <img src="https://img.shields.io/badge/Platform-Windows%2011%20(64--bit)-0078D6.svg" alt="Windows 11 64-bit" />
    <img src="https://img.shields.io/badge/Dibangun%20dengan-Rust%20%2B%20Tauri%20v2-orange.svg" alt="Rust + Tauri v2" />
  </p>
</div>

---

**Multi Rar** adalah aplikasi desktop Windows 11 64-bit yang dibangun dengan **Rust** dan **Tauri v2**. Aplikasi ini menyatukan kompresi multi-algoritma, format arsip terenkripsi proprietary `.gfn`, deteksi format file berbasis signature, konversi file universal, penampil dan editor dokumen/PDF/gambar/media, OCR neural offline, serta integrasi Windows File Explorer dalam satu workstation yang dapat berjalan sepenuhnya secara offline.

## Tampilan Aplikasi

| Dasbor Utama (Mode Terang) | Studio Arsip Terenkripsi `.gfn` (Mode Gelap) |
| :---: | :---: |
| ![Dasbor Multi Rar Mode Terang](.playwright-mcp/multirar_dashboard_light.png) | ![Multi Rar GFN Mode Gelap](.playwright-mcp/multirar_gfn_dark.png) |

## Kemampuan Utama

- **Deteksi File Berbasis Signature** (`multirar-detect`): Mengenali lebih dari 85 format melalui *magic bytes*, inspeksi kontainer (ZIP/OOXML, OLE2, RIFF, ISOBMFF, EBML, PE), serta menandai ketidaksesuaian ekstensi file.
- **Format Arsip Aman GFN (`.gfn`)** (`multirar-gfn`): Kontainer biner proprietary (`GFN!`) dengan enkripsi terautentikasi XChaCha20-Poly1305 atau AES-256-GCM, KDF Argon2id, pemisahan kunci HKDF-SHA256, manifest terenkripsi, *solid blocks*, deduplikasi chunk BLAKE3, pemecahan multi-volume `.gfn.001`, serta perlindungan terhadap *path traversal* dan *decompression bomb*.
- **Mesin Kompresi Multi-Algoritma** (`multirar-compress`): Mendukung Zstandard (`zstdmt` + pelatihan kamus), LZMA2/XZ, Brotli, Deflate, BZip2, Store, serta ZIP, 7Z, TAR/GZ/BZ2/XZ/ZST, dan jembatan ekstraksi WinRAR CLI.
- **Pelestarian Metadata & Mode Privasi** (`multirar-metadata`): Mempertahankan stempel waktu pembuatan/modifikasi/akses, atribut file Windows, NTFS Alternate Data Streams, profil EXIF/ICC JPEG, dan properti OpenXML/PDF, lengkap dengan pembersih privasi (*privacy scrubber*) opsional.
- **Konversi File Universal** (`multirar-convert`): Pipeline encoder/decoder untuk gambar Raster/SVG, dokumen Office/Markdown/HTML/EPUB/PDF, Spreadsheet (`XLSX`/`XLS`/`ODS`/`CSV`/`SQL`/`JSON`), Presentasi (`PPTX`/`ODP`), Data Terstruktur (`JSON`/`YAML`/`TOML`/`XML`/`SQLite`/`NPY`), Audio (`WAV`/`AIFF` via Symphonia), Mesh 3D (`OBJ`/`STL`/`PLY`), Font (`TTF`/`OTF` <-> `WOFF`), Sertifikat (`PEM` <-> `DER`), dan Arsip.
- **Suite Penampil & Editor** (`multirar-viewer-editor`): Editor teks/kode dengan deteksi encoding & Myers diff, editor gambar, editor DOCX/XLSX/PPTX, pemutar media, serta PDF Studio dengan fitur redaksi *content-stream* dan peringatan tanda tangan digital.
- **Mesin OCR Neural 11-Tahap** (`multirar-ocr`): Inferensi `ocrs` + `rten` murni Rust dengan normalisasi kontras, *denoising* median 3x3, *deskew* profil proyeksi, *tiling* tumpang tindih dinamis, rekonstruksi urutan baca & tabel XY-cut, serta ekspor ke TXT, Markdown, HTML, DOCX, XLSX, dan PDF yang dapat dicari (*Searchable PDF*).
- **Modul Riset Eksperimental** (`multirar-flow`): *Reversible integer lifting* yang terinspirasi dari adveksi-difusi Navier-Stokes 1D/2D, terisolasi secara ketat dari jalur kriptografi.
- **Integrasi Windows 11 File Explorer** (`multirar-shell-ext`): COM DLL Rust native `IExplorerCommand` (`multirar_shell_ext.dll`), manifest Sparse Package, asosiasi file `.gfn`, dan installer NSIS (`MultiRar-Setup.exe`).

## Dokumentasi & Mulai Cepat

- **Panduan Build & Instalasi:** [BUILD_AND_INSTALL.md](BUILD_AND_INSTALL.md)
- **Daftar Format yang Didukung:** [SUPPORTED_FORMATS.md](SUPPORTED_FORMATS.md)
- **Panduan Penggunaan `.gfn`:** [PANDUAN_PENGGUNAAN_GFN.md](PANDUAN_PENGGUNAAN_GFN.md)
- **Arsitektur Sistem:** [ARCHITECTURE.md](ARCHITECTURE.md)
- **Spesifikasi Format & Kriptografi GFN:** [GFN_FORMAT_SPECIFICATION.md](GFN_FORMAT_SPECIFICATION.md) & [GFN_CRYPTOGRAPHY.md](GFN_CRYPTOGRAPHY.md)
- **Inventaris Lisensi Dependensi:** [DEPENDENCY_LICENSES.md](DEPENDENCY_LICENSES.md)

## Lisensi

Aplikasi ini dilisensikan di bawah **Lisensi MIT** — lihat file [LICENSE](LICENSE) untuk detail lengkap.
