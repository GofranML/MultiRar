# GFN Cryptography & Security Architecture (Version 2 — NIST Post-Quantum Edition)

## 1. Security Principle
The `.gfn` extension provides format identity, not security. Confidentiality, post-quantum resistance, authenticity, and tamper resistance derive exclusively from NIST-standardized Post-Quantum Cryptography (PQC) and audited modern symmetric primitives implemented in `crates/multirar-gfn/src/lib.rs`.

## 2. NIST Post-Quantum + Classical Hybrid Key Architecture
GFN v2 pairs **NIST Category-5 Post-Quantum Cryptography** with all existing classical defenses (defense-in-depth):

1. **Key Encapsulation — NIST FIPS 203 `ML-KEM-1024`** (`fips203` pure-Rust crate, Category 5 / 256-bit post-quantum security):
   - **Self-Contained Password + Embedded NIST PQC Mode (Default)**: Generates an ephemeral `ML-KEM-1024` keypair from a 64-byte `(d, z)` CSPRNG seed, encapsulates a 256-bit quantum shared secret (`1,568 B` ciphertext), and wraps `(d, z)` using Dual-AEAD (`XChaCha20-Poly1305(AES-256-GCM)`) under keys derived from the user's Argon2id password master.
   - **2-Factor External NIST PQC Keypair Mode (`.pqc.pub` / `.pqc.key`)**: Encapsulates directly to the recipient's external `ML-KEM-1024` public key; the decapsulation seed is **never** stored in the archive. Extraction strictly requires the external `.pqc.key` private key (+ password if combined).
2. **Password KDF**: **Argon2id v0x13** (`argon2` crate) with a 256-bit `OsRng` salt (`64 MiB` memory, `3` iterations, `2` lanes; bounds-checked on decode `4 MiB..1 GiB`, `1..20` iterations, `1..16` lanes).
3. **Hybrid Key Schedule (`HKDF-SHA512`)**: Fuses the Argon2id master secret (`32 B`) with the `ML-KEM-1024` shared secret (`32 B`) and `archive_uuid` (`16 B`) into six domain-separated keys:
   - `GFN-v2-pqc-chunk-aes256gcm-key` (32 B)
   - `GFN-v2-pqc-chunk-xchacha20-key` (32 B)
   - `GFN-v2-pqc-manifest-aes256gcm-key` (32 B)
   - `GFN-v2-pqc-manifest-xchacha20-key` (32 B)
   - `GFN-v2-pqc-structure-blake3-mac-key` (32 B)
   - `GFN-v2-pqc-structure-hmac-sha3-512-key` (64 B)
4. **Per-Chunk Forward Ratchet (`HKDF-SHA256`)**: Every chunk derives unique inner (`AES-256-GCM`) and outer (`XChaCha20-Poly1305`) subkeys bound to `archive_uuid || chunk_index || chunk_nonce`.

## 3. Dual-AEAD Cascade Encryption & Quantum Signatures
- **Default Cipher (`CascadeNistPqc`)**: `XChaCha20-Poly1305(AES-256-GCM(compressed_chunk))` — two independent AEAD algorithms with distinct keys and 128-bit authentication tags per chunk.
- **Single-AEAD Modes**: `XChaCha20-Poly1305` and `AES-256-GCM` remain supported and also benefit from NIST `ML-KEM-1024` + `ML-DSA-87` + `HMAC-SHA3-512` in GFN v2.
- **Digital Signature — NIST FIPS 204 `ML-DSA-87`** (`fips204` pure-Rust crate, Category 5, `2,592 B` PK / `4,627 B` signature): Signs the domain-separated digest binding `archive_uuid`, `manifest_offset`, `manifest_len`, Binary Merkle Root, `stream_digest`, and `HMAC-SHA3-512` MAC.
- **Zero-Tamper Integrity Controls**:
  - 33-byte chunk AAD: `archive_uuid (16B) || chunk_index (8B LE) || uncompressed_len (8B LE) || is_final (1B)`.
  - Per-chunk `ciphertext_blake3` (verified before decryption) and `plaintext_blake3` (verified after decompression).
  - Binary Merkle Tree root covering every chunk's digests and every entry's canonical `metadata_blake3`.
  - Keyed `HMAC-SHA3-512` (NIST FIPS 202) + keyed `BLAKE3` footer `archive_mac` + `!NFG` trailer magic.
  - **In-Memory Credential Rotation (`change_gfn_credentials`)**: Re-encrypts chunks and upgrades v1 archives to v2 NIST PQC in memory (`Zeroizing`) without writing plaintext to disk.

## 4. Application-Level NIST PQC Protection
- **Ephemeral PQC Session Vault (`establish_ephemeral_pqc_session_key`)**: At desktop startup, Multi Rar executes a live `ML-KEM-1024` encapsulation/decapsulation roundtrip to establish an in-memory 256-bit `Zeroizing` session key protecting autosave drafts (`encrypt_session_blob` -> `.pqc.draft`).
- **Detached File Signing (`sign_file_detached_pqc` / `verify_file_detached_pqc`)**: Any file on disk can be signed with NIST FIPS 204 `ML-DSA-87` + `SHA3-512` + `BLAKE3` into a compact Zstd-compressed `.pqc.sig` file and verified offline.
- **Live Self-Test (`run_nist_pqc_selftest`)**: Exercises FIPS 203 `ML-KEM-1024`, FIPS 204 `ML-DSA-87` (+ tamper rejection), and Dual-AEAD cascade live from Settings -> Security or CLI (`multirar-cli pqc-selftest`).

## 5. Explicit Exclusion of Experimental Modules
`multirar-flow` (Navier-Stokes Flow Transform) is strictly a non-cryptographic reversible compression pre-filter and is **never** used for encryption, authentication, signing, or key derivation.
