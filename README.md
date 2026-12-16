<div align="center">
  <img src="frontend/src/assets/brand/sable-avatar.png" alt="Logo Multi Rar SABLE" width="148" />
  <br />
  <img src="frontend/src/assets/brand/sable-gfn.png" alt="Emblem .GFN SABLE" width="44" />

  <h1>Multi Rar</h1>

  <p>
    <strong>Suite Manajemen File, Kompresi Post-Quantum <code>.gfn</code>, Konversi, Hapus Latar, &amp; OCR Desktop untuk Windows 11 (64-bit) · Edisi Tema SABLE</strong>
  </p>

  <p>
    <a href="https://github.com/GofranML/MultiRar/releases/latest/download/MultiRar-Setup.exe"><img src="https://img.shields.io/badge/Unduh%20Installer-MultiRar--Setup.exe-4E5CE6.svg?style=for-the-badge&logo=windows11&logoColor=FFFFFF" alt="Unduh Installer MultiRar-Setup.exe" /></a>
    <a href="https://github.com/GofranML/MultiRar/releases/latest/download/MultiRar-Portable-x64.zip"><img src="https://img.shields.io/badge/Unduh%20Portable-MultiRar--Portable--x64.zip-181B22.svg?style=for-the-badge&logo=windows11&logoColor=5CE1FF" alt="Unduh Portable ZIP" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/Lisensi-MIT-4E5CE6.svg?style=for-the-badge" alt="Lisensi MIT" /></a>
    <img src="https://img.shields.io/badge/Platform-Windows%2011%20(64--bit)-181B22.svg?style=for-the-badge&logo=windows11&logoColor=5CE1FF" alt="Windows 11 64-bit" />
    <img src="https://img.shields.io/badge/Dibangun%20dengan-Rust%20%2B%20Tauri%20v2-E84A27.svg?style=for-the-badge&logo=rust&logoColor=F2F4F8" alt="Rust + Tauri v2" />
    <img src="https://img.shields.io/badge/Tema-SABLE%20Mica-5CE1FF.svg?style=for-the-badge&labelColor=14161C" alt="Tema SABLE" />
  </p>
</div>

---

**Multi Rar** adalah aplikasi desktop Windows 11 64-bit yang dibangun dengan **Rust** dan **Tauri v2**, mengusung sistem desain tunggal **SABLE** (*The Polymorphic Sovereign*). Aplikasi ini menyatukan kompresi multi-algoritma, brankas arsip terenkripsi Post-Quantum `.gfn`, deteksi format file berbasis signature, konversi file universal, penampil dan editor dokumen/PDF/gambar/media, penghapus latar gambar offline, OCR neural offline, avatar pet SABLE interaktif di layar, serta integrasi Windows File Explorer dalam satu workstation yang berjalan sepenuhnya secara offline.

## Unduh Aplikasi (Windows 11 64-bit)

Paket instalasi dan arsip portabel **Multi Rar** tersedia melalui halaman **GitHub Releases** (tidak disertakan langsung di repositori Git karena berukuran besar):

- **Installer Windows (`.exe`)**: [Unduh MultiRar-Setup.exe](https://github.com/GofranML/MultiRar/releases/latest/download/MultiRar-Setup.exe)
- **Versi Portabel (`.zip`)**: [Unduh MultiRar-Portable-x64.zip](https://github.com/GofranML/MultiRar/releases/latest/download/MultiRar-Portable-x64.zip)
- **Semua Rilis & Catatan Versi**: [GitHub Releases MultiRar](https://github.com/GofranML/MultiRar/releases/latest)

## Sistem Desain & Tema SABLE

Seluruh antarmuka **Multi Rar**—mulai dari efek visual (*Sakuga VFX*), animasi, ikon Windows 11/system tray, menu, submenu, hingga avatar pendamping di layar—dirancang mengikuti pedoman **SABLE (Windows 11 Fluent Mica + Mecha Armor)** dalam dua varian kecerahan: **SABLE Mica Light** dan **SABLE Dark Mica**.

| Token Material SABLE | Kode Hex | Peran Visual |
| :--- | :--- | :--- |
| **PBT Matte White** | `#F2F4F8` | Permukaan terang utama, highlight armor & tipografi mode gelap |
| **Planar Cool Shade** | `#C8D1DF` | Shading bevel & teks sekunder lembut |
| **Deep Carbon** | `#14161C` | Visor, kontur struktural & teks utama mode terang |
| **Graphite Frame** | `#2B303D` | Rangka panel & batas komponen anodized |
| **Mica Indigo** | `#4E5CE6` | Aksen primer, fokus navigasi & prism kristal `.gfn` |
| **Optic Ice Cyan** | `#5CE1FF` | Sorotan optik visor OCR, indikator aktif & efek burst |
| **Forge Vermilion** | `#E84A27` | Aksen energi Rust, status aktif & lencana file `.gfn` |

### Avatar Pet SABLE di Layar
- **Pendamping Interaktif**: Avatar **SABLE** hadir mengambang di layar aplikasi dengan animasi *idle* ringan dan aura energi.
- **Kontrol Penuh**: Dapat digeser (*drag*) ke posisi mana saja, diklik untuk memunculkan balon tips & efek *prism burst*, dilipat ke *dock* mini (`−`), otomatis meredup tenang saat membaca PDF, dan dapat diaktifkan/disembunyikan lewat **Pengaturan → Tampilan**.

## Tampilan Aplikasi

| Dasbor Utama (Mode Terang) | Studio Arsip Terenkripsi `.gfn` (Mode Gelap) |
| :---: | :---: |
| ![Dasbor Multi Rar Mode Terang](assets/screenshots/multirar_dashboard_light.png) | ![Multi Rar GFN Mode Gelap](assets/screenshots/multirar_gfn_dark.png) |

## Kemampuan Utama

- **Deteksi File Berbasis Signature** (`multirar-detect`): Mengenali lebih dari 85 format melalui *magic bytes*, inspeksi kontainer (ZIP/OOXML, OLE2, RIFF, ISOBMFF, EBML, PE), serta menandai ketidaksesuaian ekstensi file.
- **Format Arsip Aman GFN (`.gfn`)** (`multirar-gfn`): Kontainer biner proprietary (`GFN!`) dengan enkripsi terautentikasi XChaCha20-Poly1305 + AES-256-GCM, kriptografi Post-Quantum NIST (ML-KEM-1024 & ML-DSA-87), KDF Argon2id, pemisahan kunci HKDF-SHA256, manifest terenkripsi, *solid blocks*, deduplikasi chunk BLAKE3, pemecahan multi-volume `.gfn.001`, serta perlindungan terhadap *path traversal* dan *decompression bomb*.
- **Mesin Kompresi Multi-Algoritma** (`multirar-compress`): Mendukung Zstandard (`zstdmt` + pelatihan kamus), LZMA2/XZ, Brotli, Deflate, BZip2, Store, serta ZIP, 7Z, TAR/GZ/BZ2/XZ/ZST, dan jembatan ekstraksi WinRAR CLI.
- **Pelestarian Metadata & Mode Privasi** (`multirar-metadata`): Mempertahankan stempel waktu pembuatan/modifikasi/akses, atribut file Windows, NTFS Alternate Data Streams, profil EXIF/ICC JPEG, dan properti OpenXML/PDF, lengkap dengan pembersih privasi (*privacy scrubber*) opsional.
- **Konversi File Universal** (`multirar-convert`): Pipeline encoder/decoder untuk gambar Raster/SVG, dokumen Office/Markdown/HTML/EPUB/PDF, Spreadsheet (`XLSX`/`XLS`/`ODS`/`CSV`/`SQL`/`JSON`), Presentasi (`PPTX`/`ODP`), Data Terstruktur (`JSON`/`YAML`/`TOML`/`XML`/`SQLite`/`NPY`), Audio (`WAV`/`AIFF` via Symphonia), Mesh 3D (`OBJ`/`STL`/`PLY`), Font (`TTF`/`OTF` <-> `WOFF`), Sertifikat (`PEM` <-> `DER`), dan Arsip.
- **Suite Penampil, Editor & Penghapus Latar** (`multirar-viewer-editor`): Editor teks/kode dengan deteksi encoding & Myers diff, editor gambar, penghapus latar gambar offline (*Background Remover* dengan *compare slider*), editor DOCX/XLSX/PPTX, pemutar media, serta PDF Studio dengan fitur redaksi *content-stream* dan peringatan tanda tangan digital.
- **Mesin OCR Neural 11-Tahap** (`multirar-ocr`): Inferensi `ocrs` + `rten` murni Rust dengan normalisasi kontras, *denoising* median 3x3, *deskew* profil proyeksi, *tiling* tumpang tindih dinamis, rekonstruksi urutan baca & tabel XY-cut, serta ekspor ke TXT, Markdown, HTML, DOCX, XLSX, dan PDF yang dapat dicari (*Searchable PDF*).
- **Modul Riset Eksperimental** (`multirar-flow`): *Reversible integer lifting* yang terinspirasi dari adveksi-difusi Navier-Stokes 1D/2D, terisolasi secara ketat dari jalur kriptografi.
- **Integrasi Windows 11 File Explorer** (`multirar-shell-ext`): COM DLL Rust native `IExplorerCommand` (`multirar_shell_ext.dll`), manifest Sparse Package, asosiasi file `.gfn` dengan ikon SABLE, dan installer NSIS (`MultiRar-Setup.exe`).

## Dokumentasi & Mulai Cepat

- **Panduan Build & Instalasi:** [BUILD_AND_INSTALL.md](BUILD_AND_INSTALL.md)
- **Daftar Format yang Didukung:** [SUPPORTED_FORMATS.md](SUPPORTED_FORMATS.md)
- **Panduan Penggunaan `.gfn`:** [PANDUAN_PENGGUNAAN_GFN.md](PANDUAN_PENGGUNAAN_GFN.md)
- **Arsitektur Sistem:** [ARCHITECTURE.md](ARCHITECTURE.md)
- **Spesifikasi Format & Kriptografi GFN:** [GFN_FORMAT_SPECIFICATION.md](GFN_FORMAT_SPECIFICATION.md) & [GFN_CRYPTOGRAPHY.md](GFN_CRYPTOGRAPHY.md)
- **Inventaris Lisensi Dependensi:** [DEPENDENCY_LICENSES.md](DEPENDENCY_LICENSES.md)

## Lisensi

Aplikasi ini dilisensikan di bawah **Lisensi MIT** — lihat file [LICENSE](LICENSE) untuk detail lengkap.
