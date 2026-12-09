# Security Audit & Threat Model (NIST Post-Quantum Edition)

## 1. Threat Model & Mitigations
| Threat Vector | Mitigation Implemented | Crate / File |
|---|---|---|
| **Harvest-Now, Decrypt-Later (Quantum Attacks)** | NIST FIPS 203 `ML-KEM-1024` (Category 5) key encapsulation fused with Argon2id via `HKDF-SHA512`; NIST FIPS 204 `ML-DSA-87` (Category 5) archive & detached file digital signatures | `multirar-gfn/src/lib.rs` |
| **Single-Cipher Cryptanalytic Break** | Default `CascadeNistPqc` applies Dual-AEAD `XChaCha20-Poly1305(AES-256-GCM(chunk))` with independent per-chunk ratcheted keys (`HKDF-SHA256`) | `multirar-gfn/src/lib.rs` |
| **Metadata Tampering / Silent Corruption** | Canonical per-entry `metadata_blake3` included in Binary Merkle Tree root signed by `ML-DSA-87` + ordered NTFS restore (ADS -> atomic `SetFileTime` -> `SetFileAttributesW` + bottom-up directory pass) | `multirar-metadata/src/lib.rs`, `multirar-gfn/src/lib.rs` |
| **Ciphertext Tampering / Reordering / Splicing / Truncation** | 33-byte chunk AAD (`archive_uuid \|\| chunk_index \|\| uncompressed_len \|\| is_final`), per-chunk `ciphertext_blake3` + `plaintext_blake3`, `HMAC-SHA3-512` (FIPS 202), keyed `BLAKE3` footer MAC, and `!NFG` magic | `multirar-gfn/src/lib.rs` |
| **Weak Key Derivation / Password Guessing** | Argon2id v0x13 (`64 MiB`, `t=3`, `p=2`, 256-bit CSPRNG salt) + optional 2-Factor external `.pqc.key` private key requirement | `multirar-gfn/src/lib.rs` |
| **Plaintext Temp Autosave Draft Exposure** | Startup ephemeral `ML-KEM-1024` session vault encrypts editor autosave drafts (`encrypt_session_blob` -> `.pqc.draft`) before writing to `%TEMP%\multirar_recovery` | `src-tauri/src/main.rs`, `multirar-gfn/src/lib.rs` |
| **Zip-Slip / Path Traversal** | `sanitize_archive_relative_path()` rejects `..`, drive prefixes, leading `/`, and Windows device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..4`, `LPT1..2`) | `multirar-compress/src/lib.rs`, `multirar-gfn/src/lib.rs` |
| **Decompression Bombs** | `read_bounded()` ceiling per stream + `max_extract_bytes` (default 32 GiB archive, 8 GiB entry, 64 MiB chunk) | `multirar-compress/src/lib.rs`, `multirar-gfn/src/lib.rs` |
| **Credential Leakage in RAM / Logs** | `SecretString(Zeroizing<String>)` with `[REDACTED]` `Debug`/`Display` + `Zeroizing` key buffers + `redact_secrets()` in `DiagnosticLogger` | `multirar-core/src/lib.rs`, `multirar-gfn/src/lib.rs` |
| **Extension Spoofing** | Magic-byte & container detection flags `extension_mismatch` and warns before trusting filename extensions | `multirar-detect/src/lib.rs` |
| **Partial / Corrupted Outputs on Crash or Cancel** | `AtomicFileWriter` stages on target volume and unlinks temp file on drop | `multirar-core/src/lib.rs` |
| **Visual-Only PDF Redaction** | `pdf_true_redact_text()` strips matching strings from PDF `Tj`/`TJ` content-stream operators and re-encodes streams | `multirar-viewer-editor/src/lib.rs` |
| **Auto-Execution of Extracted Files** | Multi Rar never executes extracted binaries or shell scripts automatically | `multirar-gfn`, `src-tauri` |

## 2. Cryptographic Separation of Navier-Stokes Research
`multirar-flow` is strictly a non-cryptographic reversible byte predictor (`forward_1d`/`inverse_1d`) and is completely isolated from key derivation, PQC encapsulation, signing, and AEAD encryption.

## 3. Agentic Bug Hunter Audit & Remediations
| Finding | Severity | Root Cause | Remediation |
|---|---|---|---|
| **Offline Protocol Disabled** | Critical | `custom-protocol` feature absent on `multirar-desktop`, falling back to `devUrl` (`localhost:1420`) | Enabled `default = ["custom-protocol"]` (`tauri/custom-protocol`) and hardened Tauri v2 CSP for offline `tauri://localhost` + IPC |
| **Shell / PowerShell Injection & Missing Folder `MUIVerb`** | High | `cmd /C` command-line interpolation and single-quoted PowerShell paths in `register_shell_integration`; missing `MUIVerb` on `Directory` subcommands | Replaced with `CREATE_NO_WINDOW` direct `reg.exe` argv execution, `env:` variable passing into PowerShell, and added `MUIVerb` labels for `Directory` context menu items (`multirar-shell-ext/src/lib.rs`) |
| **UnRAR & FFmpeg Switch Injection / Hang** | High | Missing `--` end-of-options and `-p-` / `-nostdin` flags allowed leading `-` filenames to act as CLI flags or hang waiting on stdin | Added `-p-` + `--` + `CREATE_NO_WINDOW` + null stdin in `multirar-compress/src/lib.rs`, and `-nostdin` + `./` prefix guard + `CREATE_NO_WINDOW` in `multirar-convert/src/lib.rs` |
| **Explorer Drag-and-Drop Disconnected** | High | Dropzone UI did not listen to Tauri v2 `onDragDropEvent` | Subscribed to `getCurrentWebview().onDragDropEvent(...)` in `frontend/src/bridge.ts` and wired global workspace queueing + instant single-PDF open in `frontend/src/main.ts` |
| **XSS Quote Escaping & Fragile Image MIME** | Medium | `escapeHtml` did not escape `'`, and data-URI image preview assumed extension directly as MIME subtype | Added `&#39;` escaping and normalized `imageMime()` lookup (`svg+xml`, `jpeg`, `x-icon`, `tiff`, `webp`, `gif`, `bmp`, `png`) |
| **Browser Chrome / Reload Leakage** | Medium | Raw Chromium context menu and `F5`/`Ctrl+R` active inside WebView2 | Suppressed non-editable context menu and reload keys while keeping selectable code/pre blocks and native desktop shortcuts (`Ctrl+O`, `Ctrl+B`, `Ctrl+1..5`) |
| **WebView2 `0x800700AA` Multi-Instance & Portable Lock Collision** | High | Portable and installed builds (or 2nd Explorer-launched instances) shared `%LOCALAPPDATA%\com.multirar.desktop\EBWebView`, causing startup panic (`HRESULT 0x800700AA`) | Isolated WebView2 `data_directory` per executable path hash (`wv2_<fnv1a64>`) with per-PID fallback (`wv2_session_<pid>`) on WebView2 lock contention (`src-tauri/src/main.rs`) |
