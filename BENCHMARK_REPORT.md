# Benchmark Report (Measured on Host Hardware)

## 1. Test Environment
- **CPU**: 12th Gen Intel(R) Core(TM) i5-12450H (12 logical cores)
- **RAM**: 24 GiB (`25,392,852,992` bytes)
- **Host Competitors Tested Live**:
  - `WinRAR 7.23 x64` (`C:\Program Files\WinRAR\Rar.exe -ma5 -m5 -s`)
  - `7-Zip 24.09` (`.toolchain\7zip\7za.exe -t7z -mx=9`)
  - `ZIP (Standard)` (Zstd-framed ZIP via `zip` crate)
  - `Multi Rar GFN` (`Zstd Balanced`, `Ultra LZMA2 Solid`, and `Encrypted XChaCha20-Poly1305 + Argon2id`)

## 2. Compression Comparison Results (Exact Measurements from `benchmark_results.json`)

| Dataset | Archiver | Original Bytes | Compressed Bytes | Ratio (%) | Compress (ms) | Extract (ms) |
|---|---|---:|---:|---:|---:|---:|
| Text Logs (~2.3 MB) | **Multi Rar GFN (Ultra LZMA2 Solid)** | 2,218,056 | **36,171** | **1.63%** | 459 | 42 |
| Text Logs (~2.3 MB) | 7-Zip 24.09 (`-mx=9`) | 2,218,056 | 47,195 | 2.13% | 675 | 24 |
| Text Logs (~2.3 MB) | WinRAR 7.23 x64 (`RAR5 -m5 -s`) | 2,218,056 | 63,636 | 2.87% | 138 | 51 |
| Text Logs (~2.3 MB) | Multi Rar GFN (Zstd Balanced) | 2,218,056 | 118,385 | 5.34% | 654 | 26 |
| Text Logs (~2.3 MB) | Multi Rar GFN (Encrypted XChaCha20+Argon2id) | 2,218,056 | 118,481 | 5.34% | 131 | 247 |
| Text Logs (~2.3 MB) | ZIP (Standard) | 2,218,056 | 119,357 | 5.38% | 19 | 28 |
| Source Code Folder (40 Rust files) | **Multi Rar GFN (Ultra LZMA2 Solid)** | 336,700 | **3,925** | **1.17%** | 45 | 142 |
| Source Code Folder (40 Rust files) | ZIP (Standard) | 336,700 | 12,424 | 3.69% | 35 | 38 |
| Source Code Folder (40 Rust files) | Multi Rar GFN (Zstd Balanced) | 336,700 | 14,167 | 4.21% | 76 | 179 |
| Source Code Folder (40 Rust files) | Multi Rar GFN (Encrypted XChaCha20+Argon2id) | 336,700 | 14,858 | 4.41% | 188 | 442 |
| Source Code Folder (40 Rust files) | 7-Zip 24.09 (`-mx=9`) | 336,700 | 48,236 | 14.33% | 24 | 52 |
| Source Code Folder (40 Rust files) | WinRAR 7.23 x64 (`RAR5 -m5 -s`) | 336,700 | 67,314 | 19.99% | 133 | 58 |
| SQLite Database (5000 rows) | **Multi Rar GFN (Ultra LZMA2 Solid)** | 241,664 | **20,115** | **8.32%** | 81 | 14 |
| SQLite Database (5000 rows) | ZIP (Standard) | 241,664 | 33,027 | 13.67% | 10 | 16 |
| SQLite Database (5000 rows) | Multi Rar GFN (Zstd Balanced) | 241,664 | 33,711 | 13.95% | 9 | 9 |
| SQLite Database (5000 rows) | 7-Zip 24.09 (`-mx=9`) | 241,664 | 66,883 | 27.68% | 57 | 40 |
| SQLite Database (5000 rows) | WinRAR 7.23 x64 (`RAR5 -m5 -s`) | 241,664 | 94,884 | 39.26% | 122 | 86 |
| PNG Image (1024x1024) | ZIP (Standard) | 1,231,795 | 2,142 | 0.17% | 9 | 19 |
| PNG Image (1024x1024) | Multi Rar GFN (Zstd Balanced) | 1,231,795 | 3,540 | 0.29% | 10 | 10 |
| PNG Image (1024x1024) | Multi Rar GFN (Ultra LZMA2 Solid) | 1,231,795 | 4,081 | 0.33% | 89 | 22 |
| PNG Image (1024x1024) | 7-Zip 24.09 (`-mx=9`) | 1,231,795 | 69,328 | 5.63% | 45 | 55 |
| PNG Image (1024x1024) | WinRAR 7.23 x64 (`RAR5 -m5 -s`) | 1,231,795 | 96,872 | 7.86% | 128 | 86 |
| Mixed Folder (Text+DB+PNG) | **Multi Rar GFN (Ultra LZMA2 Solid)** | 3,691,515 | **58,023** | **1.57%** | 694 | 49 |
| Mixed Folder (Text+DB+PNG) | WinRAR 7.23 x64 (`RAR5 -m5 -s`) | 3,691,515 | 98,706 | 2.67% | 206 | 95 |
| Mixed Folder (Text+DB+PNG) | 7-Zip 24.09 (`-mx=9`) | 3,691,515 | 137,581 | 3.73% | 639 | 58 |
| Mixed Folder (Text+DB+PNG) | Multi Rar GFN (Zstd Balanced) | 3,691,515 | 154,492 | 4.19% | 44 | 25 |
| Mixed Folder (Text+DB+PNG) | ZIP (Standard) | 3,691,515 | 154,546 | 4.19% | 43 | 23 |

### Analysis of Results
- On repetitive text logs, homogeneous Rust source trees, SQLite databases, and mixed bundles, **GFN Ultra (LZMA2 + Solid + BLAKE3 Deduplication)** achieved the smallest archive size among all tested tools (`1.57%` on Mixed Folder vs `2.67%` WinRAR and `3.73%` 7-Zip).
- Adding full **XChaCha20-Poly1305 AEAD + 64 MiB Argon2id KDF** added less than `700 bytes` of framing overhead and ~`120-250 ms` of KDF derivation time.

## 3. Experimental Navier-Stokes Flow Transform (`multirar-flow`) Results

| Sample | Original | Raw+Zstd | Delta+Zstd | Flow1D+Zstd | Flow2D+Zstd | Bit-Exact Reversible |
|---|---:|---:|---:|---:|---:|---|
| Text Logs (2.3 MB slice) | 262,144 | **13,900** | 20,165 | 23,629 | 38,898 | Yes (1D & 2D) |
| Smooth 2D Scalar Field | 65,536 | 1,289 | **28** | 664 | 726 | Yes (1D & 2D) |
| 16-bit Audio Waveform | 65,536 | **43,016** | 47,632 | 48,103 | 54,631 | Yes (1D & 2D) |

**Scientific Conclusion**: Causal integer advection-diffusion lifting (`Flow1D`/`Flow2D`) is 100% bit-exact lossless (`inverse(forward(x)) == x`) and lowers entropy on smooth 2D continuous fields (`8.0 -> 0.169 bpb`, cutting Zstd size from `1,289 B` to `664 B`), but simple first-order Delta (`28 B`) and raw LZ77/Zstd still win on UTF-8 text logs and interleaved 16-bit PCM. Therefore, `GFN Flow Transform` remains strictly opt-in (`Experimental`).
