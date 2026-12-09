# Compression Engine

Multi Rar's compression subsystem (`crates/multirar-compress`) integrates multiple lossless codecs, solid stream grouping, content deduplication, and pre-compression entropy analysis.

## 1. Supported Algorithms
| Algorithm | Crate / Implementation | Modes & Notes |
|---|---|---|
| `Store` | Direct copy | Zero-overhead framing for pre-compressed media |
| `Zstd` | `zstd` (`zstdmt`) | Levels 1..22, multithreaded, optional trained dictionary (`zstd::dict::from_samples`) |
| `LZMA2` | `lzma-rust2` | Pure-Rust XZ/LZMA2 presets 0..9 |
| `Brotli` | `brotli` | Quality 1..11 |
| `Deflate` | `flate2` | Levels 0..9 |
| `BZip2` | `bzip2` | Levels 1..9 |

## 2. Compression Profiles
1. **Store**: `Store` (level 0), no solid, no dedup.
2. **Fast**: `Zstd` (level 1), single-file framing.
3. **Balanced**: `Zstd` (level 6), chunk deduplication enabled.
4. **Maximum**: `Zstd` (level 19), solid grouping + deduplication.
5. **Ultra**: `LZMA2` (preset 9), solid grouping + deduplication.
6. **Custom**: User-configured algorithm, level, solid, dictionary training, split size, and experimental flow toggle.

## 3. Smart Pre-Compression Analysis
Before packing, `analyze_inputs()` and `should_store_uncompressed()` inspect file signatures and Shannon byte entropy:
- Formats that are already entropy-coded (`JPG`, `WebP`, `AVIF`, `HEIC`, `MP4`, `MKV`, `WebM`, `MP3`, `AAC`, `M4A`, `OGG`, `Opus`, `ZST`, `XZ`, `GZ`, `BZ2`, `7Z`, `RAR`, `ZIP`, `GFN`) or samples exceeding `7.88 bits/byte` are automatically routed to `Store` to avoid wasted CPU time and negative compression expansion.
- Text, logs, source code, and databases are routed to solid blocks and optional Zstd dictionary training.
- Lossy image compression (e.g., JPEG quality adjustment) is strictly separate in the Converter/Image Editor and never runs silently during lossless archiving.

## 4. Deduplication & Safety Guards
- **BLAKE3 Deduplication (`ChunkDeduplicator`)**: Identical chunks across files store a slice reference instead of duplicating compressed ciphertext.
- **Path Traversal & Bomb Guard**: `sanitize_archive_relative_path()` blocks `..`, drive prefixes, absolute paths, and Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..4`, `LPT1..2`). `read_bounded()` and `max_extract_bytes` stop decompression bombs.
