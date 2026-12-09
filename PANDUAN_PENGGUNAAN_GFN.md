# Panduan Lengkap Penggunaan Format Arsip `.gfn` (Multi Rar v2 — NIST Post-Quantum Edition)

Dokumen ini menjelaskan cara membuat, membuka, mengekstrak, memverifikasi, membagi (multi-volume), dan mengamankan file arsip **`.gfn`** menggunakan aplikasi desktop **Multi Rar**, menu klik kanan **Windows 11 File Explorer**, maupun antarmuka baris perintah (**`multirar-cli.exe`**).

---

## 1. Apa Itu `.gfn` dan Keunggulannya?

**`.gfn`** adalah format arsip generasi baru milik Multi Rar yang dirancang agar **lebih aman daripada `.zip`, `.rar`, dan `.7z`**, **lebih kecil/compact**, dan **bebas korupsi metadata** saat diarsipkan maupun diekstrak di Windows NTFS.

| Fitur | Implementasi pada `.gfn` v2 |
|---|---|
| **Kriptografi Pasca-Kuantum (NIST PQC)** | **NIST FIPS 203 `ML-KEM-1024`** (Category 5 Key Encapsulation) + **NIST FIPS 204 `ML-DSA-87`** (Category 5 Digital Signature) + **NIST FIPS 202 `HMAC-SHA3-512`** |
| **Enkripsi Berlapis (Dual-AEAD Cascade)** | `XChaCha20-Poly1305(AES-256-GCM(chunk))` + **Argon2id v0x13 (64 MiB)** + **HKDF-SHA512** + per-chunk **HKDF-SHA256 ratchet** |
| **Anti-Tamper & Anti-Truncate** | AAD 33-byte per chunk, hash `ciphertext_blake3` & `plaintext_blake3`, **Binary Merkle Tree**, keyed `BLAKE3` MAC, dan footer `!NFG` |
| **Nama File Tersembunyi** | Seluruh nama file, struktur folder, ukuran, dan metadata terenkripsi penuh di dalam manifest biner `GFM2` (tidak terbaca dari luar) |
| **Ukuran Lebih Compact** | Blok solid **4 MiB** (aktif default), **Zstd Level 9–19** + `long_distance_matching`, filter bijektif **x86 BCJ (`E8`/`E9`)**, deduplikasi blok **BLAKE3**, dan manifest biner `bincode` terkompresi Zstd-19 |
| **Metadata NTFS Zero-Corruption** | Menyimpan & memulihkan timestamp (`Creation`, `Accessed`, `Modified` presisi 100 ns), atribut Windows (`ReadOnly`, `Hidden`, `Archive`), NTFS Alternate Data Streams (ADS), serta urutan pemulihan folder 2-fase bottom-up yang diverifikasi via `metadata_blake3` per entri |
| **Kompatibilitas Mundur** | Arsip `.gfn` v1 lama tetap bisa dibuka, diverifikasi, dan diekstrak, serta otomatis ter-upgrade ke v2 NIST PQC saat rotasi password |

---

## 2. Dua Mode Kunci Keamanan `.gfn`

Saat membuat arsip `.gfn` terenkripsi, Anda dapat memilih salah satu dari 2 mode berikut:

1. **Mode A — Password + Embedded NIST PQC *(Default / Paling Praktis)***
   - Anda **cukup memasukkan Password yang kuat**.
   - Di balik layar, Multi Rar tetap membangkitkan kunci kuantum `ML-KEM-1024` + tanda tangan `ML-DSA-87` secara otomatis, lalu membungkus seed kuantumnya dengan Dual-AEAD menggunakan turunan Argon2id dari password Anda.
   - Cocok untuk pemakaian sehari-hari: cukup ingat 1 password untuk membuka/ekstrak di perangkat mana pun.

2. **Mode B — 2-Factor External NIST PQC Keypair (`.pqc.pub` / `.pqc.key`) *(Keamanan Tertinggi)***
   - Menggunakan pasangan file kunci eksternal **`.pqc.pub`** (Kunci Publik, boleh dibagikan ke siapa saja) dan **`.pqc.key`** (Kunci Privat, **WAJIB DIRAHASIAKAN**).
   - Seed dekapsulasi **tidak pernah disimpan** di dalam file `.gfn`.
   - Saat ingin membuka atau mengekstrak arsip, pengguna **wajib memiliki file `.pqc.key`** (+ password jika keduanya digabungkan sebagai 2-Factor Authentication).

---

## 3. Cara Membuat Arsip `.gfn` lewat Aplikasi Desktop (GUI)

### A. Membuat `.gfn` dengan Mode Default (Password + Embedded NIST PQC)
1. Buka aplikasi **Multi Rar**.
2. Di sidebar kiri, pilih **Compression -> GFN Vault** (berlabel `PQC`).
3. Klik **Select Files** atau **Select Folder** (atau drag-and-drop file/folder langsung ke jendela aplikasi).
4. Atur profil kompresi sesuai kebutuhan:
   - **Balanced (Zstd L9 Solid + BCJ x86)** *(Rekomendasi)*: Cepat sekaligus sangat compact.
   - **Maximum (Zstd L19 Solid + LDM)**: Lebih kecil lagi untuk koleksi dokumen/kode besar.
   - **Ultra (LZMA2 L9 Solid)**: Rasio kompresi terdalam (waktu kompresi lebih lama).
5. Pastikan opsi berikut sesuai kebutuhan Anda:
   - `[x] Solid Archive (Compact)` — menyatukan blok kompresi lintas file sejenis agar ukuran jauh lebih kecil.
   - `[x] BLAKE3 Dedup` — menghapus duplikasi chunk data identik secara otomatis.
   - `[x] Zero-Loss NTFS Meta` — menjaga timestamp, atribut Windows, dan NTFS ADS tanpa korup.
   - `[ ] Privacy Strip Meta` — centang **hanya** jika Anda sengaja ingin menghapus timestamp/EXIF demi privasi.
6. Pada bagian **GFN v2 NIST Post-Quantum Cryptography**:
   - Biarkan pilihan cipher pada **`NIST PQC Hybrid: ML-KEM-1024 + ML-DSA-87 + Dual-AEAD (AES-256-GCM + XChaCha20-Poly1305) + Argon2id`**.
   - Pilih radio **`Password + Embedded NIST PQC (Default)`**.
   - Ketik password yang kuat di kolom password.
7. *(Opsional)* Isi **Multi-Volume Split (MiB)** misalnya `100` jika ingin memecah arsip menjadi `.gfn.001`, `.gfn.002`, dst. Biarkan `0` untuk 1 file tunggal.
8. Klik **Seal NIST PQC .gfn Archive**, pilih lokasi simpan file `.gfn`, dan tunggu hingga proses selesai.

### B. Membuat `.gfn` dengan Mode 2-Factor External Keypair (`.pqc.pub` & `.pqc.key`)
1. Pada halaman **GFN Vault**, pilih radio **`2-Factor External NIST PQC Keypair (.pqc.pub / .pqc.key)`**.
2. Jika belum punya keypair:
   - Klik **Generate NIST PQC Keypair**.
   - Simpan file kunci publik (misal `vault_saya.pqc.pub`) dan file kunci privat (misal `vault_saya.pqc.key`).
   - **Penting:** Pindahkan salinan `.pqc.key` ke media aman (USB terenkripsi / password manager) dan jangan dibagikan ke orang lain.
3. Jika sudah punya kunci publik penerima, klik **Browse .pqc.pub** dan pilih file `.pqc.pub`.
4. Isi password tambahan jika ingin keamanan **2-Factor (Password + `.pqc.key`)**, atau kosongkan jika ingin mode kunci publik murni.
5. Klik **Seal NIST PQC .gfn Archive**.

---

## 4. Cara Membuka Isi `.gfn` & Membuka PDF/Dokumen Langsung di Dalamnya

Anda tidak harus mengekstrak seluruh isi arsip terlebih dahulu hanya untuk membaca satu file PDF atau dokumen di dalamnya:

1. **Double-click** file `.gfn` dari Dashboard, Recent Files, atau Windows Explorer — aplikasi akan otomatis membuka tab **Archive Explorer**.
   - Atau buka manual lewat sidebar **Compression -> Archive Explorer** -> **Open Archive**.
2. Jika arsip terenkripsi, masukkan **Password** (dan klik **Load .pqc.key** jika memakai Mode 2-Factor), lalu tekan **Enter** atau klik **Load Archive Tree**.
3. Daftar seluruh file di dalam arsip beserta ukuran dan hash BLAKE3 akan tampil.
4. **Double-click** pada file mana saja (misalnya file `.pdf`, `.docx`, `.xlsx`, `.png`, `.mp4`, `.txt`) atau klik tombol **Open** di barisnya:
   - File tersebut langsung diekstrak sementara secara aman dan **seketika dibuka di PDF Reader / Viewer bawaan Multi Rar**!
5. Untuk mengekstrak satu file saja ke folder permanen, klik tombol **Extract** di baris file tersebut.

---

## 5. Cara Ekstrak Penuh & Verifikasi Integritas Kuantum

1. Buka sidebar **Compression -> Extract Archive** (atau tab **Extract & Verify**).
2. Pilih file `.gfn` (untuk arsip terpecah/multi-volume, cukup pilih bagian pertama **`.gfn.001`** — bagian `.002`, `.003`, dst. di folder yang sama akan digabung otomatis).
3. Pilih **Destination folder**.
4. Masukkan **Password** dan (jika Mode 2-Factor) muat file **`.pqc.key`** lewat tombol **Load .pqc.key**.
5. Pilih aksi:
   - **Verify NIST PQC & Integrity**: Memeriksa tanda tangan **ML-DSA-87**, **HMAC-SHA3-512**, **Binary Merkle Root**, semua tag **Dual-AEAD**, dan hash **`metadata_blake3`** tiap file tanpa menulis file ke disk. Jika 1 bit saja diubah/rusak, verifikasi langsung mendeteksi dan menolak arsip.
   - **Extract All**: Memverifikasi segel kuantum terlebih dahulu, lalu mengekstrak seluruh file dan memulihkan seluruh metadata NTFS (ADS -> timestamp atomik -> atribut -> pass folder bottom-up) secara utuh.
   - **Diagnose Damaged .gfn**: Menganalisis header, footer `!NFG`, offset manifest, dan blok `GSEC` apabila file `.gfn` mengalami korupsi media penyimpanan atau terpotong saat transfer.

---

## 6. Rotasi Password / Re-Enkripsi `.gfn` Tanpa Menulis Plaintext ke Disk

Jika Anda ingin mengganti password atau meng-upgrade arsip `.gfn` v1 lama ke `.gfn` v2 NIST PQC:
1. Buka **Compression -> Archive Explorer**.
2. Pilih file `.gfn` dan masukkan password lama (serta `.pqc.key` lama jika 2FA).
3. Klik **Rotate GFN Credentials**.
4. Masukkan **New strong password**, pilih cipher **`NIST PQC Hybrid Cascade (ML-KEM-1024 + Dual-AEAD)`**, lalu klik **Re-Encrypt Archive**.
5. Multi Rar mendekripsi dan mengenkripsi ulang setiap chunk langsung di dalam RAM yang ter-zeroize (`Zeroizing`) dan mengganti file secara atomik — **tidak ada file plaintext yang pernah ditulis ke disk**.

---

## 7. Security Center: Self-Test NIST PQC & Tanda Tangan File Lepas (`.pqc.sig`)

Buka **Settings -> Security** untuk menggunakan fitur keamanan tingkat aplikasi:
- **Run NIST PQC Self-Test**: Menjalankan uji langsung `ML-KEM-1024` (encaps/decaps), `ML-DSA-87` (sign/verify + uji penolakan tamper), dan Dual-AEAD Cascade secara real-time.
- **Generate PQC Keypair**: Membuat pasangan kunci `.pqc.pub` / `.pqc.key` kapan saja.
- **Sign Any File (`.pqc.sig`)**: Menandatangani file apa pun (PDF, installer `.exe`, kontrak, arsip) dengan **NIST FIPS 204 `ML-DSA-87` + `SHA3-512` + `BLAKE3`**.
- **Verify File Against `.pqc.sig`**: Memastikan keaslian file terhadap tanda tangan `.pqc.sig` secara 100% offline.

---

## 8. Cara Cepat lewat Klik Kanan Windows 11 File Explorer

Setelah menginstal lewat `MultiRar-Setup.exe` (atau klik **Register Explorer Context Menu, .gfn & PDF Open-With** di **Settings -> Windows Integration**):
- **Klik kanan file/folder biasa -> Multi Rar**:
  - `Quick Compress to .gfn` — langsung mengemas ke `.gfn` v2.
  - `Encrypt with GFN Vault` — langsung membuka panel enkripsi NIST PQC.
- **Klik kanan file `.gfn` -> Multi Rar**:
  - `Open Archive in Multi Rar`
  - `Extract Here` / `Extract to Folder`
  - `Verify Archive Integrity`
- **Double-click file `.gfn`** di Windows Explorer otomatis membuka arsip di Multi Rar.

---

## 9. Panduan Baris Perintah (`multirar-cli.exe`)

Untuk otomasi, backup terjadwal, atau penggunaan di terminal PowerShell/CMD, gunakan `multirar-cli.exe` yang berada di folder instalasi atau `dist\multirar-cli.exe`.

### 9.1 Uji Mandiri Kriptografi NIST PQC
```powershell
.\multirar-cli.exe pqc-selftest
```

### 9.2 Membuat Keypair NIST PQC (`.pqc.pub` & `.pqc.key`)
```powershell
.\multirar-cli.exe gfn-pqc-keygen --pub-out .\kunci.pqc.pub --priv-out .\kunci.pqc.key
```

### 9.3 Membuat Arsip `.gfn` (Mode Password + Embedded NIST PQC)
```powershell
.\multirar-cli.exe gfn-create `
  --output .\backup_rahasia.gfn `
  --cipher cascade `
  --password "PasswordKuatAnda#2026" `
  --solid `
  --profile balanced `
  .\folder_dokumen .\laporan.pdf
```

### 9.4 Membuat Arsip `.gfn` (Mode 2-Factor: Password + External `.pqc.pub`)
```powershell
.\multirar-cli.exe gfn-create `
  --output .\vault_2fa.gfn `
  --cipher cascade `
  --password "PasswordKuatAnda#2026" `
  --pqc-pub .\kunci.pqc.pub `
  --solid `
  .\folder_penting
```

### 9.5 Membuat Arsip `.gfn` Multi-Volume (Pecah per 50 MiB)
```powershell
.\multirar-cli.exe gfn-create `
  --output .\backup_besar.gfn `
  --cipher cascade `
  --password "PasswordKuatAnda#2026" `
  --split-mb 50 `
  --solid `
  .\folder_besar
```

### 9.6 Melihat Daftar Isi Arsip `.gfn`
```powershell
.\multirar-cli.exe gfn-list .\backup_rahasia.gfn --password "PasswordKuatAnda#2026"
# Untuk arsip 2-Factor tambahkan: --pqc-priv .\kunci.pqc.key
```

### 9.7 Memverifikasi Integritas NIST PQC & Metadata
```powershell
.\multirar-cli.exe gfn-verify .\backup_rahasia.gfn --password "PasswordKuatAnda#2026"
# Untuk arsip 2-Factor:
.\multirar-cli.exe gfn-verify .\vault_2fa.gfn --password "PasswordKuatAnda#2026" --pqc-priv .\kunci.pqc.key
```

### 9.8 Mengekstrak Arsip `.gfn` (Termasuk Multi-Volume `.gfn.001`)
```powershell
.\multirar-cli.exe gfn-extract .\backup_rahasia.gfn --dest .\hasil_ekstrak --password "PasswordKuatAnda#2026"
# Untuk arsip 2-Factor:
.\multirar-cli.exe gfn-extract .\vault_2fa.gfn --dest .\hasil_ekstrak --password "PasswordKuatAnda#2026" --pqc-priv .\kunci.pqc.key
```

### 9.9 Diagnosa Arsip `.gfn` yang Rusak / Terpotong
```powershell
.\multirar-cli.exe gfn-diagnose .\arsip_rusak.gfn
```

---

## 10. Tips Keamanan & Troubleshooting

- **Tidak Ada Backdoor / Reset Password**: Karena enkripsi `.gfn` murni menggunakan **Argon2id + NIST `ML-KEM-1024` + Dual-AEAD**, password atau file `.pqc.key` yang hilang **tidak dapat dipulihkan** oleh siapa pun. Selalu simpan cadangan password dan `.pqc.key` di tempat terpisah yang aman.
- **Kapan Menggunakan `Solid Archive`?** Aktifkan `Solid Archive` (default) untuk kumpulan file dokumen, PDF, kode sumber, JSON, log, atau biner agar ukuran file jauh lebih kecil.
- **Peringatan NTFS ADS pada Flashdisk FAT32/exFAT**: Jika Anda mengekstrak arsip yang mengandung NTFS Alternate Data Streams ke flashdisk berformat FAT32/exFAT, isi file utama dan timestamp tetap pulih, dan laporan `MetadataReport` akan secara jujur mencatat bahwa stream ADS hanya didukung pada partisi NTFS.
- **Gagal Membuka Arsip Multi-Volume**: Pastikan seluruh potongan (`.gfn.001`, `.gfn.002`, ..., `.gfn.00N`) berada di satu folder yang sama dan tidak ada bagian yang berubah nama sebelum mengekstrak `.gfn.001`.
