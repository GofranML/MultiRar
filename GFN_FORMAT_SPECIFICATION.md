# GFN Archive Format Specification (Version 2 — NIST PQC & Compact Binary Manifest)

Extension: `.gfn`  
Multi-volume extensions: `.gfn.001`, `.gfn.002`, ...  
Backward compatibility: GFN v1 archives (`version = 1`) remain fully readable, verifiable, and extractable; credential rotation automatically upgrades them to GFN v2.

## 1. Design Goals
- Post-quantum confidentiality and authenticity via NIST FIPS 203 (`ML-KEM-1024`), FIPS 204 (`ML-DSA-87`), FIPS 202 (`HMAC-SHA3-512`), Argon2id, and Dual-AEAD Cascade (`XChaCha20-Poly1305(AES-256-GCM)`).
- Smaller, more compact archive sizes via `4 MiB` solid blocks (enabled by default in `Balanced`), extension-grouped sorting, Zstd L9 + `long_distance_matching`, bijective x86 BCJ (`E8`/`E9`) pre-filtering, BLAKE3 chunk deduplication, Zstd-19 compressed `GSEC` security block, and compact `GFM2` binary `bincode` manifest.
- Zero-corruption metadata preservation verified by per-entry canonical `metadata_blake3` digests and Merkle tree inclusion.

## 2. Binary Container Layout (GFN v2)

```
+-----------------------------------------------------------------------+
| Fixed Header (128 bytes, little-endian, BLAKE3-protected prefix)      |
+-----------------------------------------------------------------------+
| Chunk 0 (Compressed [+ BCJ x86] + Dual-AEAD Ciphertext + Auth Tags)   |
| Chunk 1 ... Chunk N-1                                                 |
+-----------------------------------------------------------------------+
| Encrypted Compact Manifest: [24B Nonce] + AEAD(Zstd-19("GFM2"+bincode))|
+-----------------------------------------------------------------------+
| GSEC Security Block: "GSEC" + u32 len + Zstd-19(bincode(GfnSecurity)) |
|   (ML-KEM-1024 CT, ML-DSA-87 PK & Sig, Merkle Root, HMAC-SHA3-512)    |
+-----------------------------------------------------------------------+
| Fixed Footer (68 bytes, keyed archive BLAKE3 MAC + "!NFG" magic)      |
+-----------------------------------------------------------------------+
```

### 2.1 Fixed Header (128 bytes, little-endian)
| Offset | Size | Field | Description |
|---|---:|---|---|
| `0x00` | 4 | `magic` | ASCII `GFN!` (`47 46 4E 21`) |
| `0x04` | 2 | `version` | Format version (`2`; v1 = `1` still supported for reads) |
| `0x06` | 4 | `flags` | Bitmask: `1=ENCRYPTED`, `2=SOLID`, `4=MULTIVOLUME`, `8=DEDUP`, `16=DICT`, `32=FLOW_EXP`, `64=NIST_PQC_V2`, `128=EXTERNAL_PQC_KEY`, `256=COMPACT_BINCODE` |
| `0x0A` | 1 | `compression_id` | `0=Store, 1=Zstd, 2=LZMA2, 3=Brotli, 4=Deflate, 5=BZip2` |
| `0x0B` | 1 | `cipher_id` | `0=None, 1=XChaCha20-Poly1305, 2=AES-256-GCM, 3=CascadeNistPqc` |
| `0x0C` | 1 | `kdf_id` | `0=None, 1=Argon2id, 2=Argon2id+ML-KEM-1024` |
| `0x0D` | 16 | `archive_uuid` | CSPRNG UUIDv4 binding all AAD and PQC signature contexts |
| `0x1D` | 4 | `volume_index` | Zero-based volume index |
| `0x21` | 4 | `volume_count` | Total volume count |
| `0x25` | 4 | `kdf_memory_kib` | Argon2id memory parameter (default `65536` KiB) |
| `0x29` | 4 | `kdf_iterations` | Argon2id time cost (default `3`) |
| `0x2D` | 4 | `kdf_parallelism` | Argon2id lanes (default `2`) |
| `0x31` | 32 | `master_salt` | CSPRNG 256-bit salt |
| `0x51` | 8 | `manifest_offset` | Byte offset of manifest blob |
| `0x59` | 8 | `manifest_len` | Byte length of manifest blob |
| `0x61` | 31 | `header_blake3_prefix` | First 31 bytes of `BLAKE3(header[0..97])` |

### 2.2 Compact Encrypted Manifest (`GFM2`)
- Encoded as `"GFM2" || bincode::serialize(GfnManifest)` and compressed with Zstandard Level 19 before AEAD encryption (`Dual-AEAD` under `CascadeNistPqc`) using `archive_uuid` as AAD.
- Omits redundant copies of raw JPEG EXIF/ICC bytes already preserved verbatim inside the compressed file payload (`capture_archive_metadata`).
- Stores per-entry `metadata_blake3` (`[u8; 32]`) and per-chunk `ciphertext_blake3` + `plaintext_blake3` + `bcj_x86_applied` flag.
- **No filenames, sizes, or directory structures appear in plaintext anywhere in the header, `GSEC` block, or footer.**

### 2.3 `GSEC` Post-Quantum Security Block
- Starts immediately at `manifest_offset + manifest_len`: magic `"GSEC"` (4B) + `u32` compressed length + Zstd-19 compressed `bincode(GfnSecurityBlock)`:
  - `signing_public_key`: NIST FIPS 204 `ML-DSA-87` public key (`2,592` B)
  - `kem_key_fingerprint`: BLAKE3 fingerprint of `ML-KEM-1024` encapsulation key (`32` B)
  - `ml_kem_1024_ciphertext`: NIST FIPS 203 `ML-KEM-1024` ciphertext (`1,568` B)
  - `wrapped_kem_seed`: `24B nonce || DualAEAD(d || z)` (`120` B) in self-contained mode; empty in 2-factor external `.pqc.key` mode
  - `password_mixed`: boolean indicating Argon2id password fusion
  - `merkle_root`: 32-byte Binary Merkle root over chunks & entry metadata digests
  - `sha3_512_mac`: 64-byte keyed `HMAC-SHA3-512`
  - `ml_dsa_87_signature`: NIST FIPS 204 `ML-DSA-87` signature (`4,627` B)

### 2.4 Fixed Footer (68 bytes, little-endian)
| Offset | Size | Field | Description |
|---|---:|---|---|
| `0x00` | 8 | `chunk_count` | Number of data chunks |
| `0x08` | 8 | `total_uncompressed_bytes` | Sum of uncompressed entry sizes |
| `0x10` | 8 | `manifest_offset` | Must match header |
| `0x18` | 8 | `manifest_len` | Must match header |
| `0x20` | 32 | `archive_mac` | Keyed BLAKE3 over UUID, manifest bounds, and stored body stream |
| `0x40` | 4 | `footer_magic` | ASCII `!NFG` (`21 4E 46 47`) |
