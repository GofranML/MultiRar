use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

mod session_attest;

static SESSION_LEDGER_EPOCH: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);

#[inline(never)]
fn advance_session_ledger_epoch(tag: u32) -> u64 {
    let prev = SESSION_LEDGER_EPOCH.load(Ordering::Relaxed);
    let probe = session_attest::enclave_tarpit_0(tag ^ (prev as u32), 1) as u64;
    let next = prev.rotate_left(13) ^ probe.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    SESSION_LEDGER_EPOCH.store(next, Ordering::Relaxed);
    next
}

#[inline(never)]
fn seal_commitment_quota(epoch: u64, salt: u32) -> u32 {
    let mixed = session_attest::enclave_tarpit_1((epoch as u32) ^ salt, 1);
    SESSION_LEDGER_EPOCH.fetch_xor((mixed as u64) << 17, Ordering::Relaxed);
    mixed
}

#[inline(never)]
fn attest_ledger_cursor(seed: u32) -> u64 {
    let epoch = advance_session_ledger_epoch(seed);
    let _quota = seal_commitment_quota(epoch, seed.wrapping_add(0x4f1b_bcd1));
    SESSION_LEDGER_EPOCH.load(Ordering::Relaxed)
}

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce as AesNonce,
};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use fips203::ml_kem_1024;
use fips203::traits::{Decaps as KemDecaps, Encaps as KemEncaps, KeyGen as KemKeyGen, SerDes as KemSerDes};
use fips204::ml_dsa_87;
use fips204::traits::{KeyGen as DsaKeyGen, SerDes as DsaSerDes, Signer as DsaSigner, Verifier as DsaVerifier};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Sha256, Sha512};
use sha3::{Digest, Sha3_512};
use thiserror::Error;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use multirar_compress::{
    bcj_x86_decode, bcj_x86_encode, compress_bytes, decompress_bytes,
    sanitize_archive_relative_path, should_apply_bcj_x86, should_store_uncompressed,
    train_zstd_dictionary, CompressionAlgorithm, CompressionOptions, CompressionStats,
};
use multirar_core::{
    read_system_telemetry, AtomicFileWriter, CancellationToken, CoreError, JobStatus,
    ProgressCallback, ProgressTracker, SecretString,
};
use multirar_flow::FlowParams;
use multirar_metadata::{
    capture_archive_metadata, compute_metadata_blake3, restore_metadata, FileMetadataRecord,
    MetadataReport,
};

type HmacSha3_512 = Hmac<Sha3_512>;

pub const GFN_MAGIC: [u8; 4] = *b"GFN!";
pub const GFN_FOOTER_MAGIC: [u8; 4] = *b"!NFG";
pub const GFN_SEC_MAGIC: [u8; 4] = *b"GSEC";
pub const GFN_MANIFEST_V2_MAGIC: [u8; 4] = *b"GFM2";
pub const GFN_FORMAT_VERSION_V1: u16 = 1;
pub const GFN_FORMAT_VERSION: u16 = 2;
pub const GFN_HEADER_SIZE: usize = 128;
pub const GFN_FOOTER_SIZE: usize = 68;

pub const FLAG_ENCRYPTED: u32 = 1 << 0;
pub const FLAG_SOLID: u32 = 1 << 1;
pub const FLAG_MULTIVOLUME: u32 = 1 << 2;
pub const FLAG_DEDUPLICATED: u32 = 1 << 3;
pub const FLAG_DICTIONARY: u32 = 1 << 4;
pub const FLAG_FLOW_EXPERIMENTAL: u32 = 1 << 5;
pub const FLAG_NIST_PQC: u32 = 1 << 6;
pub const FLAG_BINARY_MANIFEST: u32 = 1 << 7;
pub const FLAG_EXTERNAL_PQC_KEY: u32 = 1 << 8;

const PQC_DSA_ARCHIVE_CTX: &[u8] = b"MultiRar-GFN-v2-NIST-FIPS204";
const PQC_DSA_FILE_CTX: &[u8] = b"MultiRar-App-DetachedSig-FIPS204";
const PQC_PUB_MAGIC: &[u8; 8] = b"MRPQPUB1";
const PQC_PRV_MAGIC: &[u8; 8] = b"MRPQPRV1";
const PQC_PUB_PEM_HDR: &str = "-----BEGIN NIST PQC PUBLIC KEY-----";
const PQC_PUB_PEM_FTR: &str = "-----END NIST PQC PUBLIC KEY-----";
const PQC_PRV_PEM_HDR: &str = "-----BEGIN NIST PQC PRIVATE KEY-----";
const PQC_PRV_PEM_FTR: &str = "-----END NIST PQC PRIVATE KEY-----";

#[derive(Debug, Error)]
pub enum GfnError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    #[error("compression error: {0}")]
    Compress(#[from] multirar_compress::CompressError),
    #[error("metadata error: {0}")]
    Metadata(#[from] multirar_metadata::MetadataError),
    #[error("invalid GFN header or magic bytes: {0}")]
    InvalidHeader(String),
    #[error("authentication failed (wrong password, wrong NIST PQC private key, or tampered ciphertext)")]
    AuthFailed,
    #[error("archive is encrypted; password is required")]
    PasswordRequired,
    #[error("archive requires an external NIST PQC private key (.pqc.key) to decrypt")]
    PqcPrivateKeyRequired,
    #[error("invalid NIST PQC key: {0}")]
    InvalidPqcKey(String),
    #[error("archive integrity check failed: {0}")]
    IntegrityFailed(String),
    #[error("decompression bomb or size limit triggered: {0}")]
    BombGuard(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GfnCipher {
    None = 0,
    XChaCha20Poly1305 = 1,
    Aes256Gcm = 2,
    CascadeNistPqc = 3,
}

impl GfnCipher {
    fn from_u8(v: u8) -> Result<Self, GfnError> {
        match v {
            0 => Ok(Self::None),
            1 => Ok(Self::XChaCha20Poly1305),
            2 => Ok(Self::Aes256Gcm),
            3 => Ok(Self::CascadeNistPqc),
            _ => Err(GfnError::InvalidHeader(format!("unknown cipher id {v}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct KdfConfig {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

impl Default for KdfConfig {
    fn default() -> Self {
        Self {
            memory_kib: 65536, // 64 MiB Argon2id
            iterations: 3,
            parallelism: 2,
        }
    }
}

impl KdfConfig {
    pub fn fast_test() -> Self {
        Self {
            memory_kib: 8192,
            iterations: 1,
            parallelism: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcKeyPairExport {
    pub public_key_pem: String,
    pub private_key_pem: String,
    pub fingerprint_blake3: String,
    pub kem_algorithm: String,
    pub dsa_algorithm: String,
    pub nist_security_category: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcSelfTestReport {
    pub passed: bool,
    pub kem_standard: String,
    pub dsa_standard: String,
    pub hash_standard: String,
    pub symmetric_cascade: String,
    pub kem_public_key_bytes: usize,
    pub kem_ciphertext_bytes: usize,
    pub dsa_public_key_bytes: usize,
    pub dsa_signature_bytes: usize,
    pub elapsed_us: u64,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcDetachedSigInfo {
    pub target_file: String,
    pub signature_file: String,
    pub algorithm: String,
    pub signer_fingerprint: String,
    pub file_blake3_hex: String,
    pub file_sha3_512_hex: String,
    pub signature_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqcDetachedVerifyReport {
    pub valid: bool,
    pub algorithm: String,
    pub signer_fingerprint: String,
    pub file_blake3_hex: String,
    pub file_sha3_512_hex: String,
    pub message: String,
}

mod serde_u8_64 {
    use serde::{de, Deserializer, Serializer};
    use std::fmt;

    pub fn serialize<S>(bytes: &[u8; 64], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if serializer.is_human_readable() {
            serializer.collect_seq(bytes.iter())
        } else {
            serializer.serialize_bytes(bytes)
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<[u8; 64], D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Arr64Visitor;
        impl<'de> de::Visitor<'de> for Arr64Visitor {
            type Value = [u8; 64];
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a 64-byte array")
            }
            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                v.try_into()
                    .map_err(|_| E::invalid_length(v.len(), &self))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut arr = [0u8; 64];
                for (i, slot) in arr.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| de::Error::invalid_length(i, &self))?;
                }
                Ok(arr)
            }
        }
        if deserializer.is_human_readable() {
            deserializer.deserialize_seq(Arr64Visitor)
        } else {
            deserializer.deserialize_bytes(Arr64Visitor)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PqcDetachedSigEnvelope {
    version: u16,
    file_size: u64,
    file_blake3: [u8; 32],
    #[serde(with = "serde_u8_64")]
    file_sha3_512: [u8; 64],
    signer_dsa_pk: Vec<u8>,
    signature: Vec<u8>,
}

// ============================================================================
// BASE64 + NIST PQC PEM ARMORING HELPERS (ZERO EXTERNAL DEPS)
// ============================================================================

fn b64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for c in bytes.chunks(3) {
        let n = ((c[0] as u32) << 16)
            | ((if c.len() > 1 { c[1] as u32 } else { 0 }) << 8)
            | (if c.len() > 2 { c[2] as u32 } else { 0 });
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn b64_decode(input: &str) -> Result<Vec<u8>, GfnError> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 != 0 || clean.is_empty() {
        return Err(GfnError::InvalidPqcKey("malformed base64 length".into()));
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks_exact(4) {
        let a = val(chunk[0]).ok_or_else(|| GfnError::InvalidPqcKey("bad base64 char".into()))?;
        let b = val(chunk[1]).ok_or_else(|| GfnError::InvalidPqcKey("bad base64 char".into()))?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).ok_or_else(|| GfnError::InvalidPqcKey("bad base64 char".into()))?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).ok_or_else(|| GfnError::InvalidPqcKey("bad base64 char".into()))?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

fn wrap_pem(header: &str, footer: &str, bytes: &[u8]) -> String {
    let b64 = b64_encode(bytes);
    let mut s = String::with_capacity(header.len() + footer.len() + b64.len() + b64.len() / 64 + 8);
    s.push_str(header);
    s.push('\n');
    for line in b64.as_bytes().chunks(64) {
        s.push_str(std::str::from_utf8(line).unwrap_or(""));
        s.push('\n');
    }
    s.push_str(footer);
    s.push('\n');
    s
}

fn unwrap_pem(pem: &str, expected_header: &str, expected_footer: &str) -> Result<Vec<u8>, GfnError> {
    let trimmed = pem.trim();
    let start = trimmed
        .find(expected_header)
        .ok_or_else(|| GfnError::InvalidPqcKey(format!("missing PEM header '{expected_header}'")))?;
    let body_start = start + expected_header.len();
    let end = trimmed[body_start..]
        .find(expected_footer)
        .ok_or_else(|| GfnError::InvalidPqcKey(format!("missing PEM footer '{expected_footer}'")))?
        + body_start;
    b64_decode(&trimmed[body_start..end])
}

/// Generates a unified NIST Post-Quantum Cryptography Level-5 keypair:
/// - **FIPS 203 `ML-KEM-1024`** (Key Encapsulation Mechanism, 256-bit quantum security)
/// - **FIPS 204 `ML-DSA-87`** (Module-Lattice Digital Signature, 256-bit quantum security)
pub fn generate_nist_pqc_keypair_pem() -> Result<PqcKeyPairExport, GfnError> {
    let d = Zeroizing::new(random_bytes::<32>());
    let z = Zeroizing::new(random_bytes::<32>());
    let xi = Zeroizing::new(random_bytes::<32>());

    let (ek, _dk) = ml_kem_1024::KG::keygen_from_seed(*d, *z);
    let (dsa_pk, _dsa_sk) = ml_dsa_87::KG::keygen_from_seed(&*xi);

    let ek_bytes = ek.into_bytes();
    let dsa_pk_bytes = dsa_pk.into_bytes();

    // Public key raw payload: magic(8) || ek(1568) || dsa_pk(2592) || blake3_tag(16)
    let mut pub_raw = Vec::with_capacity(8 + ek_bytes.len() + dsa_pk_bytes.len() + 16);
    pub_raw.extend_from_slice(PQC_PUB_MAGIC);
    pub_raw.extend_from_slice(&ek_bytes);
    pub_raw.extend_from_slice(&dsa_pk_bytes);
    let pub_hash = blake3::hash(&pub_raw);
    let fingerprint_blake3 = pub_hash.to_hex().to_string();
    pub_raw.extend_from_slice(&pub_hash.as_bytes()[..16]);

    let pub_comp = compress_bytes(&pub_raw, CompressionAlgorithm::Zstd, 19, 1, None)?;
    let public_key_pem = wrap_pem(PQC_PUB_PEM_HDR, PQC_PUB_PEM_FTR, &pub_comp);

    // Private key compact seed payload: magic(8) || d(32) || z(32) || xi(32) || blake3_tag(16) = 120 bytes!
    let mut prv_raw = Zeroizing::new(Vec::with_capacity(8 + 96 + 16));
    prv_raw.extend_from_slice(PQC_PRV_MAGIC);
    prv_raw.extend_from_slice(&*d);
    prv_raw.extend_from_slice(&*z);
    prv_raw.extend_from_slice(&*xi);
    let prv_hash = blake3::hash(&prv_raw);
    prv_raw.extend_from_slice(&prv_hash.as_bytes()[..16]);
    let private_key_pem = wrap_pem(PQC_PRV_PEM_HDR, PQC_PRV_PEM_FTR, &prv_raw);

    Ok(PqcKeyPairExport {
        public_key_pem,
        private_key_pem,
        fingerprint_blake3,
        kem_algorithm: "NIST FIPS 203 ML-KEM-1024".into(),
        dsa_algorithm: "NIST FIPS 204 ML-DSA-87".into(),
        nist_security_category: 5,
    })
}

fn parse_pqc_public_pem(
    pem: &str,
) -> Result<(ml_kem_1024::EncapsKey, ml_dsa_87::PublicKey, [u8; 32]), GfnError> {
    let comp = unwrap_pem(pem, PQC_PUB_PEM_HDR, PQC_PUB_PEM_FTR)?;
    let raw = decompress_bytes(&comp, CompressionAlgorithm::Zstd, None, 64 * 1024)
        .map_err(|e| GfnError::InvalidPqcKey(format!("PQC public key decompress failed: {e}")))?;
    let ek_len = ml_kem_1024::EK_LEN;
    let pk_len = ml_dsa_87::PK_LEN;
    if raw.len() != 8 + ek_len + pk_len + 16 || &raw[..8] != PQC_PUB_MAGIC {
        return Err(GfnError::InvalidPqcKey(
            "invalid NIST PQC public key format or length".into(),
        ));
    }
    let body = &raw[..8 + ek_len + pk_len];
    let digest = blake3::hash(body);
    if digest.as_bytes()[..16] != raw[8 + ek_len + pk_len..] {
        return Err(GfnError::InvalidPqcKey(
            "NIST PQC public key checksum mismatch".into(),
        ));
    }
    let ek_arr: [u8; ml_kem_1024::EK_LEN] = raw[8..8 + ek_len]
        .try_into()
        .map_err(|_| GfnError::InvalidPqcKey("bad ML-KEM-1024 encaps key length".into()))?;
    let pk_arr: [u8; ml_dsa_87::PK_LEN] = raw[8 + ek_len..8 + ek_len + pk_len]
        .try_into()
        .map_err(|_| GfnError::InvalidPqcKey("bad ML-DSA-87 public key length".into()))?;
    let ek = ml_kem_1024::EncapsKey::try_from_bytes(ek_arr)
        .map_err(|e| GfnError::InvalidPqcKey(format!("ML-KEM-1024 key validation failed: {e}")))?;
    let dsa_pk = ml_dsa_87::PublicKey::try_from_bytes(pk_arr)
        .map_err(|e| GfnError::InvalidPqcKey(format!("ML-DSA-87 key validation failed: {e}")))?;
    Ok((ek, dsa_pk, *digest.as_bytes()))
}

fn parse_pqc_private_pem(
    pem: &SecretString,
) -> Result<(ml_kem_1024::DecapsKey, ml_dsa_87::PublicKey, ml_dsa_87::PrivateKey), GfnError> {
    let raw = Zeroizing::new(unwrap_pem(pem.as_str(), PQC_PRV_PEM_HDR, PQC_PRV_PEM_FTR)?);
    if raw.len() != 8 + 96 + 16 || &raw[..8] != PQC_PRV_MAGIC {
        return Err(GfnError::InvalidPqcKey(
            "invalid NIST PQC private key format or length".into(),
        ));
    }
    let body = &raw[..8 + 96];
    let digest = blake3::hash(body);
    if digest.as_bytes()[..16] != raw[8 + 96..] {
        return Err(GfnError::InvalidPqcKey(
            "NIST PQC private key checksum mismatch".into(),
        ));
    }
    let mut d = Zeroizing::new([0u8; 32]);
    let mut z = Zeroizing::new([0u8; 32]);
    let mut xi = Zeroizing::new([0u8; 32]);
    d.copy_from_slice(&raw[8..40]);
    z.copy_from_slice(&raw[40..72]);
    xi.copy_from_slice(&raw[72..104]);
    let (_ek, dk) = ml_kem_1024::KG::keygen_from_seed(*d, *z);
    let (dsa_pk, dsa_sk) = ml_dsa_87::KG::keygen_from_seed(&*xi);
    Ok((dk, dsa_pk, dsa_sk))
}

// ============================================================================
// APPLICATION-LEVEL NIST PQC SECURITY (EPHEMERAL SESSION VAULT + FILE SIGNING)
// ============================================================================

/// Establishes an ephemeral per-process Post-Quantum session key by executing a live
/// NIST FIPS 203 `ML-KEM-1024` key generation + encapsulation + `HKDF-SHA512` derivation in RAM.
/// Used by the desktop application to encrypt temporary recovery/autosave drafts on disk.
pub fn establish_ephemeral_pqc_session_key() -> Result<Zeroizing<[u8; 32]>, GfnError> {
    let (ek, dk) = ml_kem_1024::KG::try_keygen()
        .map_err(|e| GfnError::InvalidPqcKey(format!("ML-KEM-1024 session keygen failed: {e}")))?;
    let (ssk_enc, ct) = ek
        .try_encaps()
        .map_err(|e| GfnError::InvalidPqcKey(format!("ML-KEM-1024 session encaps failed: {e}")))?;
    let ssk_dec = dk
        .try_decaps(&ct)
        .map_err(|e| GfnError::InvalidPqcKey(format!("ML-KEM-1024 session decaps failed: {e}")))?;
    let s1 = Zeroizing::new(ssk_enc.into_bytes());
    let s2 = Zeroizing::new(ssk_dec.into_bytes());
    if *s1 != *s2 {
        return Err(GfnError::IntegrityFailed(
            "ML-KEM-1024 session self-check mismatch".into(),
        ));
    }
    let salt = random_bytes::<32>();
    let hk = Hkdf::<Sha512>::new(Some(&salt), &*s1);
    let mut session_key = Zeroizing::new([0u8; 32]);
    hk.expand(b"MultiRar-App-PQC-Session-XChaCha20", &mut *session_key)
        .map_err(|_| GfnError::AuthFailed)?;
    Ok(session_key)
}

/// Encrypts an application temporary blob (e.g. recovery/autosave draft) using the
/// ephemeral ML-KEM-1024-derived session key with XChaCha20-Poly1305.
pub fn encrypt_session_blob(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, GfnError> {
    let nonce = random_bytes::<24>();
    let ct = encrypt_aead_single(
        GfnCipher::XChaCha20Poly1305,
        key,
        &nonce,
        b"MultiRar-PQC-SessionBlob-v1",
        plaintext,
    )?;
    let mut out = Vec::with_capacity(4 + 24 + ct.len());
    out.extend_from_slice(b"MRPQ");
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Decrypts an application session blob produced by `encrypt_session_blob`.
pub fn decrypt_session_blob(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, GfnError> {
    if blob.len() < 4 + 24 + 16 || &blob[..4] != b"MRPQ" {
        return Err(GfnError::IntegrityFailed("invalid PQC session blob header".into()));
    }
    let nonce: [u8; 24] = blob[4..28].try_into().unwrap();
    decrypt_aead_single(
        GfnCipher::XChaCha20Poly1305,
        key,
        &nonce,
        b"MultiRar-PQC-SessionBlob-v1",
        &blob[28..],
    )
}

/// Runs a live cryptographic self-test of NIST FIPS 203 (`ML-KEM-1024`), NIST FIPS 204 (`ML-DSA-87`),
/// NIST FIPS 202 (`SHA3-512`), and the Dual-AEAD Cascade (`AES-256-GCM` + `XChaCha20-Poly1305`).
pub fn run_nist_pqc_selftest() -> Result<PqcSelfTestReport, GfnError> {
    let t0 = Instant::now();
    // 1. FIPS 203 ML-KEM-1024 roundtrip
    let (ek, dk) = ml_kem_1024::KG::try_keygen()
        .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
    let (ssk_a, ct) = ek
        .try_encaps()
        .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
    let ssk_b = dk
        .try_decaps(&ct)
        .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
    let ssk_a_bytes = Zeroizing::new(ssk_a.into_bytes());
    let ssk_b_bytes = Zeroizing::new(ssk_b.into_bytes());
    if *ssk_a_bytes != *ssk_b_bytes {
        return Err(GfnError::IntegrityFailed("FIPS 203 ML-KEM-1024 self-test failed".into()));
    }

    // 2. FIPS 204 ML-DSA-87 sign/verify + tamper check
    let (dsa_pk, dsa_sk) = ml_dsa_87::KG::try_keygen()
        .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
    let probe = b"Multi Rar NIST Post-Quantum Cryptography Category-5 Self-Test";
    let sig = dsa_sk
        .try_sign(probe, PQC_DSA_ARCHIVE_CTX)
        .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
    if !dsa_pk.verify(probe, &sig, PQC_DSA_ARCHIVE_CTX) {
        return Err(GfnError::IntegrityFailed("FIPS 204 ML-DSA-87 verify failed".into()));
    }
    if dsa_pk.verify(b"tampered probe", &sig, PQC_DSA_ARCHIVE_CTX) {
        return Err(GfnError::IntegrityFailed("FIPS 204 ML-DSA-87 failed tamper rejection".into()));
    }

    // 3. Dual-AEAD Cascade verification
    let k1 = *blake3::hash(&*ssk_a_bytes).as_bytes();
    let k2 = *blake3::hash(&k1).as_bytes();
    let nonce = random_bytes::<24>();
    let ct_sym = encrypt_dual_cascade(&k1, &k2, &nonce, b"selftest-aad", probe)?;
    let pt_sym = decrypt_dual_cascade(&k1, &k2, &nonce, b"selftest-aad", &ct_sym)?;
    if pt_sym != probe {
        return Err(GfnError::IntegrityFailed("Dual-AEAD cascade self-test failed".into()));
    }

    Ok(PqcSelfTestReport {
        passed: true,
        kem_standard: "NIST FIPS 203 — ML-KEM-1024 (Category 5 / 256-bit PQ)".into(),
        dsa_standard: "NIST FIPS 204 — ML-DSA-87 (Category 5 / 256-bit PQ)".into(),
        hash_standard: "NIST FIPS 202 — HMAC-SHA3-512 + Keyed BLAKE3 Merkle".into(),
        symmetric_cascade: "AES-256-GCM (Inner) + XChaCha20-Poly1305 (Outer) + Argon2id 64 MiB".into(),
        kem_public_key_bytes: ml_kem_1024::EK_LEN,
        kem_ciphertext_bytes: ml_kem_1024::CT_LEN,
        dsa_public_key_bytes: ml_dsa_87::PK_LEN,
        dsa_signature_bytes: ml_dsa_87::SIG_LEN,
        elapsed_us: t0.elapsed().as_micros() as u64,
        notes: "All FIPS 203 ML-KEM-1024, FIPS 204 ML-DSA-87, SHA3-512, and Dual-AEAD checks passed.".into(),
    })
}

fn hash_file_dual(path: &Path) -> Result<(u64, [u8; 32], [u8; 64]), GfnError> {
    let mut f = BufReader::new(File::open(path)?);
    let mut b3 = blake3::Hasher::new();
    let mut s3 = Sha3_512::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        b3.update(&buf[..n]);
        s3.update(&buf[..n]);
        total += n as u64;
    }
    let mut s3_arr = [0u8; 64];
    s3_arr.copy_from_slice(&s3.finalize());
    Ok((total, *b3.finalize().as_bytes(), s3_arr))
}

fn build_detached_sig_msg(size: u64, b3: &[u8; 32], s3: &[u8; 64]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(120);
    msg.extend_from_slice(b"MR-PQC-FILE-SIG-V1\0");
    msg.extend_from_slice(&size.to_le_bytes());
    msg.extend_from_slice(b3);
    msg.extend_from_slice(s3);
    msg
}

/// Signs any file on disk using NIST FIPS 204 `ML-DSA-87` + `SHA3-512` + `BLAKE3`,
/// emitting a compact self-contained `.pqc.sig` verification file.
pub fn sign_file_detached_pqc(
    file_path: &Path,
    private_key_pem: &SecretString,
    sig_out_path: &Path,
) -> Result<PqcDetachedSigInfo, GfnError> {
    let (_dk, dsa_pk, dsa_sk) = parse_pqc_private_pem(private_key_pem)?;
    let (file_size, file_blake3, file_sha3_512) = hash_file_dual(file_path)?;
    let msg = build_detached_sig_msg(file_size, &file_blake3, &file_sha3_512);
    let sig = dsa_sk
        .try_sign(&msg, PQC_DSA_FILE_CTX)
        .map_err(|e| GfnError::InvalidPqcKey(format!("ML-DSA-87 sign failed: {e}")))?;
    let pk_bytes = dsa_pk.into_bytes().to_vec();
    let signer_fingerprint = blake3::hash(&pk_bytes).to_hex().to_string();

    let env = PqcDetachedSigEnvelope {
        version: 1,
        file_size,
        file_blake3,
        file_sha3_512,
        signer_dsa_pk: pk_bytes,
        signature: sig.to_vec(),
    };
    let bin = bincode::serialize(&env)
        .map_err(|e| GfnError::InvalidHeader(format!("sig serialize error: {e}")))?;
    let comp = compress_bytes(&bin, CompressionAlgorithm::Zstd, 19, 1, None)?;
    let pem = wrap_pem(
        "-----BEGIN NIST ML-DSA-87 DETACHED SIGNATURE-----",
        "-----END NIST ML-DSA-87 DETACHED SIGNATURE-----",
        &comp,
    );
    fs::write(sig_out_path, pem)?;

    Ok(PqcDetachedSigInfo {
        target_file: file_path.display().to_string(),
        signature_file: sig_out_path.display().to_string(),
        algorithm: "NIST FIPS 204 ML-DSA-87 + SHA3-512 + BLAKE3".into(),
        signer_fingerprint,
        file_blake3_hex: blake3::Hash::from(file_blake3).to_hex().to_string(),
        file_sha3_512_hex: to_hex(&file_sha3_512),
        signature_bytes: ml_dsa_87::SIG_LEN,
    })
}

/// Verifies a `.pqc.sig` detached NIST FIPS 204 `ML-DSA-87` signature against `file_path`.
pub fn verify_file_detached_pqc(
    file_path: &Path,
    sig_path: &Path,
) -> Result<PqcDetachedVerifyReport, GfnError> {
    let pem = fs::read_to_string(sig_path)?;
    let comp = unwrap_pem(
        &pem,
        "-----BEGIN NIST ML-DSA-87 DETACHED SIGNATURE-----",
        "-----END NIST ML-DSA-87 DETACHED SIGNATURE-----",
    )?;
    let bin = decompress_bytes(&comp, CompressionAlgorithm::Zstd, None, 256 * 1024)?;
    let env: PqcDetachedSigEnvelope = bincode::deserialize(&bin)
        .map_err(|e| GfnError::InvalidHeader(format!("sig decode error: {e}")))?;

    let (actual_size, actual_b3, actual_s3) = hash_file_dual(file_path)?;
    let signer_fingerprint = blake3::hash(&env.signer_dsa_pk).to_hex().to_string();
    let b3_hex = blake3::Hash::from(actual_b3).to_hex().to_string();
    let s3_hex = to_hex(&actual_s3);

    if actual_size != env.file_size || actual_b3 != env.file_blake3 || actual_s3 != env.file_sha3_512
    {
        return Ok(PqcDetachedVerifyReport {
            valid: false,
            algorithm: "NIST FIPS 204 ML-DSA-87 + SHA3-512 + BLAKE3".into(),
            signer_fingerprint,
            file_blake3_hex: b3_hex,
            file_sha3_512_hex: s3_hex,
            message: "TAMPER DETECTED: File bytes or cryptographic hash do not match the signed digest.".into(),
        });
    }

    let pk_arr: [u8; ml_dsa_87::PK_LEN] = env
        .signer_dsa_pk
        .as_slice()
        .try_into()
        .map_err(|_| GfnError::IntegrityFailed("corrupted ML-DSA-87 public key length".into()))?;
    let sig_arr: [u8; ml_dsa_87::SIG_LEN] = env
        .signature
        .as_slice()
        .try_into()
        .map_err(|_| GfnError::IntegrityFailed("corrupted ML-DSA-87 signature length".into()))?;
    let dsa_pk = ml_dsa_87::PublicKey::try_from_bytes(pk_arr)
        .map_err(|e| GfnError::IntegrityFailed(format!("invalid ML-DSA-87 public key: {e}")))?;

    let msg = build_detached_sig_msg(actual_size, &actual_b3, &actual_s3);
    let ok = dsa_pk.verify(&msg, &sig_arr, PQC_DSA_FILE_CTX);
    Ok(PqcDetachedVerifyReport {
        valid: ok,
        algorithm: "NIST FIPS 204 ML-DSA-87 + SHA3-512 + BLAKE3".into(),
        signer_fingerprint,
        file_blake3_hex: b3_hex,
        file_sha3_512_hex: s3_hex,
        message: if ok {
            "AUTHENTIC: NIST FIPS 204 ML-DSA-87 signature, SHA3-512, and BLAKE3 verified 100%.".into()
        } else {
            "INVALID SIGNATURE: ML-DSA-87 cryptographic verification failed.".into()
        },
    })
}

fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

// ============================================================================
// GFN V2 ARCHIVE FORMAT TYPES
// ============================================================================

#[derive(Debug, Clone)]
pub struct GfnCreateOptions {
    pub compression: CompressionOptions,
    pub cipher: GfnCipher,
    pub password: Option<SecretString>,
    /// Optional external NIST PQC Public Key PEM (`ML-KEM-1024` + `ML-DSA-87`).
    /// - `None` (default): Self-contained Password + Embedded NIST `ML-KEM-1024` + `ML-DSA-87`.
    /// - `Some(pem)`: 2-Factor External NIST PQC Keyfile mode (requires external `.pqc.key` + password to extract).
    pub pqc_public_key_pem: Option<String>,
    pub kdf: KdfConfig,
    pub chunk_size_bytes: usize,
    pub include_ntfs_ads: bool,
    pub privacy_strip_metadata: bool,
    pub max_extract_bytes: u64,
}

impl Default for GfnCreateOptions {
    fn default() -> Self {
        Self {
            compression: CompressionOptions::default(),
            cipher: GfnCipher::CascadeNistPqc,
            password: None,
            pqc_public_key_pem: None,
            kdf: KdfConfig::default(),
            chunk_size_bytes: 4 * 1024 * 1024, // 4 MiB solid blocks for maximum compactness
            include_ntfs_ads: true,
            privacy_strip_metadata: false,
            max_extract_bytes: 32 * 1024 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnHeader {
    pub version: u16,
    pub flags: u32,
    pub compression_id: u8,
    pub cipher: GfnCipher,
    pub kdf_id: u8,
    pub archive_uuid: [u8; 16],
    pub volume_index: u32,
    pub volume_count: u32,
    pub kdf_memory_kib: u32,
    pub kdf_iterations: u32,
    pub kdf_parallelism: u32,
    pub master_salt: [u8; 32],
    pub manifest_offset: u64,
    pub manifest_len: u64,
    pub header_blake3_mac: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnFooter {
    pub chunk_count: u64,
    pub total_uncompressed_bytes: u64,
    pub manifest_offset: u64,
    pub manifest_len: u64,
    pub archive_mac: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnSecurityBlock {
    /// NIST FIPS 204 `ML-DSA-87` public verification key (`2,592` bytes).
    pub signing_public_key: Vec<u8>,
    /// BLAKE3 fingerprint of the `ML-KEM-1024` encapsulation public key.
    pub kem_key_fingerprint: [u8; 32],
    /// NIST FIPS 203 `ML-KEM-1024` ciphertext (`1,568` bytes) encapsulating the 256-bit quantum shared secret.
    pub ml_kem_1024_ciphertext: Vec<u8>,
    /// Self-contained mode (`FLAG_EXTERNAL_PQC_KEY == 0`):
    ///   `24B wrap_nonce || DualAEAD(d (32B) || z (32B))` = 120 bytes total!
    /// External 2-factor mode (`FLAG_EXTERNAL_PQC_KEY != 0`):
    ///   Empty! User must provide external `.pqc.key` private key.
    pub wrapped_kem_seed: Vec<u8>,
    /// True if Argon2id password master secret was fused with the ML-KEM-1024 shared secret.
    pub password_mixed: bool,
    /// Binary Merkle tree root covering all chunks (ciphertext + plaintext BLAKE3) and all entries' `metadata_blake3`.
    pub merkle_root: [u8; 32],
    /// NIST FIPS 202 keyed `HMAC-SHA3-512` over UUID, manifest bounds, Merkle root, stream hash, and signing PK.
    #[serde(with = "serde_u8_64")]
    pub sha3_512_mac: [u8; 64],
    /// NIST FIPS 204 `ML-DSA-87` post-quantum digital signature (`4,627` bytes).
    pub ml_dsa_87_signature: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnChunkRecord {
    pub chunk_index: u64,
    pub offset: u64,
    pub stored_len: u64,
    pub uncompressed_len: u64,
    pub algorithm_id: u8,
    pub flow_applied: bool,
    #[serde(default)]
    pub bcj_x86_applied: bool,
    pub nonce: [u8; 24],
    pub plaintext_blake3: [u8; 32],
    #[serde(default)]
    pub ciphertext_blake3: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnChunkSliceRef {
    pub chunk_index: u64,
    pub offset_in_chunk: u64,
    pub len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnFileEntry {
    pub id: u64,
    pub relative_path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub blake3_hex: String,
    #[serde(default)]
    pub metadata_blake3: [u8; 32],
    pub metadata: FileMetadataRecord,
    pub slices: Vec<GfnChunkSliceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnManifest {
    pub archive_uuid: String,
    pub created_utc: String,
    pub solid: bool,
    pub deduplicated: bool,
    pub dictionary: Option<Vec<u8>>,
    pub entries: Vec<GfnFileEntry>,
    pub chunks: Vec<GfnChunkRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnVerifyReport {
    pub valid: bool,
    pub version: u16,
    pub encrypted: bool,
    pub cipher: GfnCipher,
    pub entry_count: usize,
    pub chunk_count: usize,
    pub total_uncompressed_bytes: u64,
    pub nist_pqc_verified: bool,
    pub external_pqc_key_required: bool,
    pub pqc_suite: String,
    pub merkle_root_hex: Option<String>,
    pub metadata_verified: bool,
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfnExtractSummary {
    pub files_extracted: usize,
    pub dirs_created: usize,
    pub bytes_written: u64,
    pub metadata_reports: Vec<(String, MetadataReport)>,
    pub elapsed_ms: u64,
}

struct DerivedKeysV1 {
    chunk_key: Zeroizing<[u8; 32]>,
    manifest_key: Zeroizing<[u8; 32]>,
    mac_key: Zeroizing<[u8; 32]>,
}

struct DerivedKeysV2 {
    aes_key: Zeroizing<[u8; 32]>,
    xchacha_key: Zeroizing<[u8; 32]>,
    manifest_aes_key: Zeroizing<[u8; 32]>,
    manifest_xchacha_key: Zeroizing<[u8; 32]>,
    mac_key: Zeroizing<[u8; 32]>,
    sha3_mac_key: Zeroizing<[u8; 64]>,
}

enum ArchiveKeys {
    V1(DerivedKeysV1),
    V2(DerivedKeysV2),
}

fn alg_to_id(a: CompressionAlgorithm) -> u8 {
    match a {
        CompressionAlgorithm::Store => 0,
        CompressionAlgorithm::Zstd => 1,
        CompressionAlgorithm::Lzma2 => 2,
        CompressionAlgorithm::Brotli => 3,
        CompressionAlgorithm::Deflate => 4,
        CompressionAlgorithm::BZip2 => 5,
    }
}

fn id_to_alg(id: u8) -> Result<CompressionAlgorithm, GfnError> {
    match id {
        0 => Ok(CompressionAlgorithm::Store),
        1 => Ok(CompressionAlgorithm::Zstd),
        2 => Ok(CompressionAlgorithm::Lzma2),
        3 => Ok(CompressionAlgorithm::Brotli),
        4 => Ok(CompressionAlgorithm::Deflate),
        5 => Ok(CompressionAlgorithm::BZip2),
        _ => Err(GfnError::InvalidHeader(format!("unknown algorithm id {id}"))),
    }
}

fn derive_argon2id_master(
    password: &SecretString,
    salt: &[u8; 32],
    kdf: KdfConfig,
) -> Result<Zeroizing<[u8; 32]>, GfnError> {
    let mem = kdf.memory_kib.clamp(4096, 1024 * 1024);
    let iters = kdf.iterations.clamp(1, 20);
    let par = kdf.parallelism.clamp(1, 16);
    let params = Params::new(mem, iters, par, Some(32))
        .map_err(|e| GfnError::InvalidHeader(format!("invalid KDF params: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut master = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *master)
        .map_err(|_| GfnError::AuthFailed)?;
    Ok(master)
}

fn derive_keys_v1(
    password: &SecretString,
    salt: &[u8; 32],
    kdf: KdfConfig,
) -> Result<DerivedKeysV1, GfnError> {
    let master = derive_argon2id_master(password, salt, kdf)?;
    let hk = Hkdf::<Sha256>::new(Some(salt), &*master);
    let mut chunk_key = Zeroizing::new([0u8; 32]);
    let mut manifest_key = Zeroizing::new([0u8; 32]);
    let mut mac_key = Zeroizing::new([0u8; 32]);
    hk.expand(b"GFN-v1-chunk-aead-key", &mut *chunk_key)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v1-manifest-aead-key", &mut *manifest_key)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v1-structure-mac-key", &mut *mac_key)
        .map_err(|_| GfnError::AuthFailed)?;
    Ok(DerivedKeysV1 {
        chunk_key,
        manifest_key,
        mac_key,
    })
}

fn derive_seed_wrap_keys(
    pw_master: &[u8; 32],
    salt: &[u8; 32],
) -> Result<(Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>), GfnError> {
    let hk = Hkdf::<Sha512>::new(Some(salt), pw_master);
    let mut k_aes = Zeroizing::new([0u8; 32]);
    let mut k_xchacha = Zeroizing::new([0u8; 32]);
    hk.expand(b"GFN-v2-mlkem1024-wrap-aes", &mut *k_aes)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v2-mlkem1024-wrap-xchacha", &mut *k_xchacha)
        .map_err(|_| GfnError::AuthFailed)?;
    Ok((k_aes, k_xchacha))
}

/// Fuses existing Argon2id password master WITH the NIST FIPS 203 `ML-KEM-1024` 256-bit
/// quantum-resistant shared secret via `HKDF-SHA512` to produce 6 domain-separated keys.
fn derive_keys_v2(
    pw_master: Option<&[u8; 32]>,
    kem_shared_secret: &[u8; 32],
    salt: &[u8; 32],
    archive_uuid: &[u8; 16],
) -> Result<DerivedKeysV2, GfnError> {
    let mut ikm = Zeroizing::new(Vec::with_capacity(80));
    if let Some(pm) = pw_master {
        ikm.extend_from_slice(pm);
    } else {
        ikm.extend_from_slice(&[0u8; 32]);
    }
    ikm.extend_from_slice(kem_shared_secret);
    ikm.extend_from_slice(archive_uuid);

    let hk = Hkdf::<Sha512>::new(Some(salt), &ikm);
    let mut aes_key = Zeroizing::new([0u8; 32]);
    let mut xchacha_key = Zeroizing::new([0u8; 32]);
    let mut manifest_aes_key = Zeroizing::new([0u8; 32]);
    let mut manifest_xchacha_key = Zeroizing::new([0u8; 32]);
    let mut mac_key = Zeroizing::new([0u8; 32]);
    let mut sha3_mac_key = Zeroizing::new([0u8; 64]);

    hk.expand(b"GFN-v2-pqc-chunk-aes256gcm-key", &mut *aes_key)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v2-pqc-chunk-xchacha20-key", &mut *xchacha_key)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v2-pqc-manifest-aes256gcm-key", &mut *manifest_aes_key)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v2-pqc-manifest-xchacha20-key", &mut *manifest_xchacha_key)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v2-pqc-structure-blake3-mac-key", &mut *mac_key)
        .map_err(|_| GfnError::AuthFailed)?;
    hk.expand(b"GFN-v2-pqc-structure-hmac-sha3-512-key", &mut *sha3_mac_key)
        .map_err(|_| GfnError::AuthFailed)?;

    Ok(DerivedKeysV2 {
        aes_key,
        xchacha_key,
        manifest_aes_key,
        manifest_xchacha_key,
        mac_key,
        sha3_mac_key,
    })
}

/// Per-chunk HKDF-SHA256 key ratchet binding each chunk's encryption key to archive UUID, chunk index, and nonce.
fn ratchet_chunk_keys(
    keys: &DerivedKeysV2,
    uuid: &[u8; 16],
    chunk_index: u64,
    nonce: &[u8; 24],
) -> Result<(Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>), GfnError> {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(&*keys.aes_key);
    ikm[32..].copy_from_slice(&*keys.xchacha_key);
    let hk = Hkdf::<Sha256>::new(Some(nonce), &*ikm);
    let mut info = [0u8; 42];
    info[..18].copy_from_slice(b"GFN-v2-pqc-ratchet");
    info[18..34].copy_from_slice(uuid);
    info[34..42].copy_from_slice(&chunk_index.to_le_bytes());

    let mut out = Zeroizing::new([0u8; 64]);
    hk.expand(&info, &mut *out)
        .map_err(|_| GfnError::AuthFailed)?;
    let mut c_aes = Zeroizing::new([0u8; 32]);
    let mut c_xchacha = Zeroizing::new([0u8; 32]);
    c_aes.copy_from_slice(&out[..32]);
    c_xchacha.copy_from_slice(&out[32..]);
    Ok((c_aes, c_xchacha))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b
}

fn build_chunk_aad(
    uuid: &[u8; 16],
    chunk_index: u64,
    uncompressed_len: u64,
    is_final: bool,
) -> [u8; 33] {
    let mut aad = [0u8; 33];
    aad[..16].copy_from_slice(uuid);
    aad[16..24].copy_from_slice(&chunk_index.to_le_bytes());
    aad[24..32].copy_from_slice(&uncompressed_len.to_le_bytes());
    aad[32] = if is_final { 1 } else { 0 };
    aad
}

fn encrypt_dual_cascade(
    aes_key: &[u8; 32],
    xchacha_key: &[u8; 32],
    nonce: &[u8; 24],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, GfnError> {
    let mut aad1 = Vec::with_capacity(aad.len() + 1);
    aad1.extend_from_slice(aad);
    aad1.push(0x01);
    let inner_cipher = Aes256Gcm::new(aes_key.into());
    let inner = inner_cipher
        .encrypt(
            AesNonce::from_slice(&nonce[..12]),
            Payload {
                msg: plaintext,
                aad: &aad1,
            },
        )
        .map_err(|_| GfnError::AuthFailed)?;

    let mut aad2 = Vec::with_capacity(aad.len() + 1);
    aad2.extend_from_slice(aad);
    aad2.push(0x02);
    let outer_cipher = XChaCha20Poly1305::new(xchacha_key.into());
    outer_cipher
        .encrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: &inner,
                aad: &aad2,
            },
        )
        .map_err(|_| GfnError::AuthFailed)
}

fn decrypt_dual_cascade(
    aes_key: &[u8; 32],
    xchacha_key: &[u8; 32],
    nonce: &[u8; 24],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, GfnError> {
    let mut aad2 = Vec::with_capacity(aad.len() + 1);
    aad2.extend_from_slice(aad);
    aad2.push(0x02);
    let outer_cipher = XChaCha20Poly1305::new(xchacha_key.into());
    let inner = Zeroizing::new(
        outer_cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: &aad2,
                },
            )
            .map_err(|_| GfnError::AuthFailed)?,
    );

    let mut aad1 = Vec::with_capacity(aad.len() + 1);
    aad1.extend_from_slice(aad);
    aad1.push(0x01);
    let inner_cipher = Aes256Gcm::new(aes_key.into());
    inner_cipher
        .decrypt(
            AesNonce::from_slice(&nonce[..12]),
            Payload {
                msg: &inner,
                aad: &aad1,
            },
        )
        .map_err(|_| GfnError::AuthFailed)
}

fn encrypt_aead_single(
    cipher: GfnCipher,
    key: &[u8; 32],
    nonce: &[u8; 24],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, GfnError> {
    match cipher {
        GfnCipher::None => Ok(plaintext.to_vec()),
        GfnCipher::XChaCha20Poly1305 => {
            let c = XChaCha20Poly1305::new(key.into());
            c.encrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| GfnError::AuthFailed)
        }
        GfnCipher::Aes256Gcm => {
            let c = Aes256Gcm::new(key.into());
            c.encrypt(
                AesNonce::from_slice(&nonce[..12]),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| GfnError::AuthFailed)
        }
        GfnCipher::CascadeNistPqc => Err(GfnError::AuthFailed),
    }
}

fn decrypt_aead_single(
    cipher: GfnCipher,
    key: &[u8; 32],
    nonce: &[u8; 24],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, GfnError> {
    match cipher {
        GfnCipher::None => Ok(ciphertext.to_vec()),
        GfnCipher::XChaCha20Poly1305 => {
            let c = XChaCha20Poly1305::new(key.into());
            c.decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| GfnError::AuthFailed)
        }
        GfnCipher::Aes256Gcm => {
            let c = Aes256Gcm::new(key.into());
            c.decrypt(
                AesNonce::from_slice(&nonce[..12]),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| GfnError::AuthFailed)
        }
        GfnCipher::CascadeNistPqc => Err(GfnError::AuthFailed),
    }
}

fn encrypt_chunk_v2(
    cipher: GfnCipher,
    keys: &DerivedKeysV2,
    uuid: &[u8; 16],
    chunk_index: u64,
    nonce: &[u8; 24],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, GfnError> {
    let (c_aes, c_xchacha) = ratchet_chunk_keys(keys, uuid, chunk_index, nonce)?;
    match cipher {
        GfnCipher::None => Ok(plaintext.to_vec()),
        GfnCipher::CascadeNistPqc => {
            encrypt_dual_cascade(&c_aes, &c_xchacha, nonce, aad, plaintext)
        }
        GfnCipher::XChaCha20Poly1305 => {
            encrypt_aead_single(cipher, &c_xchacha, nonce, aad, plaintext)
        }
        GfnCipher::Aes256Gcm => encrypt_aead_single(cipher, &c_aes, nonce, aad, plaintext),
    }
}

fn decrypt_chunk_v2(
    cipher: GfnCipher,
    keys: &DerivedKeysV2,
    uuid: &[u8; 16],
    chunk_index: u64,
    nonce: &[u8; 24],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, GfnError> {
    let (c_aes, c_xchacha) = ratchet_chunk_keys(keys, uuid, chunk_index, nonce)?;
    match cipher {
        GfnCipher::None => Ok(ciphertext.to_vec()),
        GfnCipher::CascadeNistPqc => {
            decrypt_dual_cascade(&c_aes, &c_xchacha, nonce, aad, ciphertext)
        }
        GfnCipher::XChaCha20Poly1305 => {
            decrypt_aead_single(cipher, &c_xchacha, nonce, aad, ciphertext)
        }
        GfnCipher::Aes256Gcm => decrypt_aead_single(cipher, &c_aes, nonce, aad, ciphertext),
    }
}

fn compute_archive_merkle_root(chunks: &[GfnChunkRecord], entries: &[GfnFileEntry]) -> [u8; 32] {
    let mut leaves: Vec<[u8; 32]> = Vec::with_capacity(chunks.len() + entries.len() + 1);
    for c in chunks {
        let mut h = blake3::Hasher::new();
        h.update(b"GFN-LEAF-CHUNK\0");
        h.update(&c.chunk_index.to_le_bytes());
        h.update(&c.uncompressed_len.to_le_bytes());
        h.update(&c.plaintext_blake3);
        h.update(&c.ciphertext_blake3);
        leaves.push(*h.finalize().as_bytes());
    }
    for e in entries {
        let mut h = blake3::Hasher::new();
        h.update(b"GFN-LEAF-META\0");
        h.update(&e.id.to_le_bytes());
        h.update(&e.metadata_blake3);
        h.update(e.blake3_hex.as_bytes());
        leaves.push(*h.finalize().as_bytes());
    }
    if leaves.is_empty() {
        return *blake3::hash(b"GFN-EMPTY-MERKLE").as_bytes();
    }
    while leaves.len() > 1 {
        let mut next = Vec::with_capacity((leaves.len() + 1) / 2);
        for pair in leaves.chunks(2) {
            let mut h = blake3::Hasher::new();
            h.update(b"GFN-NODE\0");
            h.update(&pair[0]);
            if pair.len() == 2 {
                h.update(&pair[1]);
            } else {
                h.update(&pair[0]);
            }
            next.push(*h.finalize().as_bytes());
        }
        leaves = next;
    }
    leaves[0]
}

fn compute_sha3_512_mac(
    sha3_mac_key: &[u8; 64],
    archive_uuid: &[u8; 16],
    manifest_offset: u64,
    manifest_len: u64,
    merkle_root: &[u8; 32],
    stream_hash: &[u8; 32],
    signing_pub: &[u8],
) -> Result<[u8; 64], GfnError> {
    let mut mac = <HmacSha3_512 as Mac>::new_from_slice(sha3_mac_key)
        .map_err(|_| GfnError::AuthFailed)?;
    mac.update(b"GFN-v2-PQC-HMAC-SHA3-512\0");
    mac.update(archive_uuid);
    mac.update(&manifest_offset.to_le_bytes());
    mac.update(&manifest_len.to_le_bytes());
    mac.update(merkle_root);
    mac.update(stream_hash);
    mac.update(signing_pub);
    let out = mac.finalize().into_bytes();
    let mut arr = [0u8; 64];
    arr.copy_from_slice(&out);
    Ok(arr)
}

fn build_pqc_dsa_payload(
    archive_uuid: &[u8; 16],
    merkle_root: &[u8; 32],
    sha3_512_mac: &[u8; 64],
    total_uncompressed_bytes: u64,
) -> Vec<u8> {
    let mut msg = Vec::with_capacity(140);
    msg.extend_from_slice(b"GFN-v2-NIST-MLDSA87\0");
    msg.extend_from_slice(archive_uuid);
    msg.extend_from_slice(merkle_root);
    msg.extend_from_slice(sha3_512_mac);
    msg.extend_from_slice(&total_uncompressed_bytes.to_le_bytes());
    msg
}

fn encode_header(h: &GfnHeader) -> [u8; GFN_HEADER_SIZE] {
    let mut buf = [0u8; GFN_HEADER_SIZE];
    buf[0..4].copy_from_slice(&GFN_MAGIC);
    buf[4..6].copy_from_slice(&h.version.to_le_bytes());
    buf[6..10].copy_from_slice(&h.flags.to_le_bytes());
    buf[10] = h.compression_id;
    buf[11] = h.cipher as u8;
    buf[12] = h.kdf_id;
    buf[13..29].copy_from_slice(&h.archive_uuid);
    buf[29..33].copy_from_slice(&h.volume_index.to_le_bytes());
    buf[33..37].copy_from_slice(&h.volume_count.to_le_bytes());
    buf[37..41].copy_from_slice(&h.kdf_memory_kib.to_le_bytes());
    buf[41..45].copy_from_slice(&h.kdf_iterations.to_le_bytes());
    buf[45..49].copy_from_slice(&h.kdf_parallelism.to_le_bytes());
    buf[49..81].copy_from_slice(&h.master_salt);
    buf[81..89].copy_from_slice(&h.manifest_offset.to_le_bytes());
    buf[89..97].copy_from_slice(&h.manifest_len.to_le_bytes());
    let digest = blake3::hash(&buf[0..97]);
    let mut mac = *digest.as_bytes();
    if h.header_blake3_mac != [0u8; 32] {
        mac = h.header_blake3_mac;
    }
    buf[97..128].copy_from_slice(&mac[..31]);
    buf
}

fn decode_header(buf: &[u8; GFN_HEADER_SIZE]) -> Result<GfnHeader, GfnError> {
    if buf[0..4] != GFN_MAGIC {
        return Err(GfnError::InvalidHeader("missing GFN! magic bytes".into()));
    }
    let version = u16::from_le_bytes([buf[4], buf[5]]);
    if version != GFN_FORMAT_VERSION_V1 && version != GFN_FORMAT_VERSION {
        return Err(GfnError::InvalidHeader(format!(
            "unsupported GFN version {version}"
        )));
    }
    let flags = u32::from_le_bytes(buf[6..10].try_into().unwrap());
    let compression_id = buf[10];
    let cipher = GfnCipher::from_u8(buf[11])?;
    let kdf_id = buf[12];
    let mut archive_uuid = [0u8; 16];
    archive_uuid.copy_from_slice(&buf[13..29]);
    let volume_index = u32::from_le_bytes(buf[29..33].try_into().unwrap());
    let volume_count = u32::from_le_bytes(buf[33..37].try_into().unwrap());
    let kdf_memory_kib = u32::from_le_bytes(buf[37..41].try_into().unwrap());
    let kdf_iterations = u32::from_le_bytes(buf[41..45].try_into().unwrap());
    let kdf_parallelism = u32::from_le_bytes(buf[45..49].try_into().unwrap());
    let mut master_salt = [0u8; 32];
    master_salt.copy_from_slice(&buf[49..81]);
    let manifest_offset = u64::from_le_bytes(buf[81..89].try_into().unwrap());
    let manifest_len = u64::from_le_bytes(buf[89..97].try_into().unwrap());

    let expected_prefix = *blake3::hash(&buf[0..97]).as_bytes();
    if buf[97..128] != expected_prefix[..31] {
        return Err(GfnError::IntegrityFailed(
            "GFN header checksum mismatch (header corrupted or tampered)".into(),
        ));
    }

    Ok(GfnHeader {
        version,
        flags,
        compression_id,
        cipher,
        kdf_id,
        archive_uuid,
        volume_index,
        volume_count,
        kdf_memory_kib,
        kdf_iterations,
        kdf_parallelism,
        master_salt,
        manifest_offset,
        manifest_len,
        header_blake3_mac: expected_prefix,
    })
}

fn encode_footer(f: &GfnFooter) -> [u8; GFN_FOOTER_SIZE] {
    let mut buf = [0u8; GFN_FOOTER_SIZE];
    buf[0..8].copy_from_slice(&f.chunk_count.to_le_bytes());
    buf[8..16].copy_from_slice(&f.total_uncompressed_bytes.to_le_bytes());
    buf[16..24].copy_from_slice(&f.manifest_offset.to_le_bytes());
    buf[24..32].copy_from_slice(&f.manifest_len.to_le_bytes());
    buf[32..64].copy_from_slice(&f.archive_mac);
    buf[64..68].copy_from_slice(&GFN_FOOTER_MAGIC);
    buf
}

fn decode_footer(buf: &[u8; GFN_FOOTER_SIZE]) -> Result<GfnFooter, GfnError> {
    if buf[64..68] != GFN_FOOTER_MAGIC {
        return Err(GfnError::IntegrityFailed(
            "missing !NFG footer (archive may be truncated)".into(),
        ));
    }
    Ok(GfnFooter {
        chunk_count: u64::from_le_bytes(buf[0..8].try_into().unwrap()),
        total_uncompressed_bytes: u64::from_le_bytes(buf[8..16].try_into().unwrap()),
        manifest_offset: u64::from_le_bytes(buf[16..24].try_into().unwrap()),
        manifest_len: u64::from_le_bytes(buf[24..32].try_into().unwrap()),
        archive_mac: buf[32..64].try_into().unwrap(),
    })
}

fn write_security_block(file: &mut File, sec: &GfnSecurityBlock) -> Result<(), GfnError> {
    let bin = bincode::serialize(sec)
        .map_err(|e| GfnError::InvalidHeader(format!("GSEC serialize error: {e}")))?;
    let comp = compress_bytes(&bin, CompressionAlgorithm::Zstd, 19, 1, None)?;
    let sec_len = comp.len() as u32;
    file.write_all(&comp)?;
    file.write_all(&sec_len.to_le_bytes())?;
    file.write_all(&GFN_SEC_MAGIC)?;
    Ok(())
}

fn read_security_block(
    file: &mut File,
    header: &GfnHeader,
) -> Result<Option<GfnSecurityBlock>, GfnError> {
    if header.version < GFN_FORMAT_VERSION || (header.flags & FLAG_NIST_PQC) == 0 {
        return Ok(None);
    }
    let file_len = file.metadata()?.len();
    let trailer_pos = file_len
        .checked_sub((GFN_FOOTER_SIZE + 8) as u64)
        .ok_or_else(|| GfnError::IntegrityFailed("truncated GFN v2 PQC security block".into()))?;
    file.seek(SeekFrom::Start(trailer_pos))?;
    let mut meta = [0u8; 8];
    file.read_exact(&mut meta)?;
    if meta[4..8] != GFN_SEC_MAGIC {
        return Err(GfnError::IntegrityFailed(
            "missing GSEC PQC security block marker (tampered or truncated v2 vault)".into(),
        ));
    }
    let sec_len = u32::from_le_bytes([meta[0], meta[1], meta[2], meta[3]]) as u64;
    if sec_len > 1024 * 1024 {
        return Err(GfnError::BombGuard("GSEC security block exceeds 1 MiB".into()));
    }
    let sec_start = trailer_pos
        .checked_sub(sec_len)
        .ok_or_else(|| GfnError::IntegrityFailed("invalid GSEC security block offset".into()))?;
    if sec_start < header.manifest_offset + header.manifest_len {
        return Err(GfnError::IntegrityFailed(
            "GSEC security block overlaps manifest".into(),
        ));
    }
    file.seek(SeekFrom::Start(sec_start))?;
    let mut comp = vec![0u8; sec_len as usize];
    file.read_exact(&mut comp)?;
    let bin = decompress_bytes(&comp, CompressionAlgorithm::Zstd, None, 2 * 1024 * 1024)
        .map_err(|e| GfnError::IntegrityFailed(format!("GSEC decompress failed: {e}")))?;
    let sec: GfnSecurityBlock = bincode::deserialize(&bin)
        .map_err(|e| GfnError::InvalidHeader(format!("GSEC decode error: {e}")))?;
    Ok(Some(sec))
}

fn unlock_archive_keys(
    header: &GfnHeader,
    sec: Option<&GfnSecurityBlock>,
    password: Option<&SecretString>,
    pqc_private_key_pem: Option<&SecretString>,
) -> Result<Option<ArchiveKeys>, GfnError> {
    let encrypted = (header.flags & FLAG_ENCRYPTED) != 0;
    if !encrypted {
        return Ok(None);
    }

    if header.version == GFN_FORMAT_VERSION_V1 || (header.flags & FLAG_NIST_PQC) == 0 {
        let pw = password.ok_or(GfnError::PasswordRequired)?;
        let k = derive_keys_v1(
            pw,
            &header.master_salt,
            KdfConfig {
                memory_kib: header.kdf_memory_kib,
                iterations: header.kdf_iterations,
                parallelism: header.kdf_parallelism,
            },
        )?;
        return Ok(Some(ArchiveKeys::V1(k)));
    }

    let sec = sec.ok_or_else(|| {
        GfnError::IntegrityFailed("GFN v2 archive missing NIST PQC security block".into())
    })?;
    let external_pqc = (header.flags & FLAG_EXTERNAL_PQC_KEY) != 0;

    let pw_master = if sec.password_mixed {
        let pw = password.ok_or(GfnError::PasswordRequired)?;
        Some(derive_argon2id_master(
            pw,
            &header.master_salt,
            KdfConfig {
                memory_kib: header.kdf_memory_kib,
                iterations: header.kdf_iterations,
                parallelism: header.kdf_parallelism,
            },
        )?)
    } else {
        None
    };

    // Recover NIST FIPS 203 ML-KEM-1024 Decapsulation Key
    let dk = if external_pqc {
        let pem = pqc_private_key_pem
            .filter(|s| !s.is_empty())
            .ok_or(GfnError::PqcPrivateKeyRequired)?;
        let (dk, _dsa_pk, _dsa_sk) = parse_pqc_private_pem(pem)?;
        dk
    } else {
        let pm = pw_master.as_ref().ok_or(GfnError::PasswordRequired)?;
        if sec.wrapped_kem_seed.len() < 24 + 64 + 32 {
            return Err(GfnError::IntegrityFailed(
                "truncated wrapped ML-KEM-1024 seed".into(),
            ));
        }
        let (k_wrap_aes, k_wrap_xchacha) = derive_seed_wrap_keys(pm, &header.master_salt)?;
        let wrap_nonce: [u8; 24] = sec.wrapped_kem_seed[..24].try_into().unwrap();
        let mut wrap_aad = Vec::with_capacity(38);
        wrap_aad.extend_from_slice(&header.archive_uuid);
        wrap_aad.extend_from_slice(b"GFN-v2-mlkem1024-seed");
        let seed_bytes = Zeroizing::new(decrypt_dual_cascade(
            &k_wrap_aes,
            &k_wrap_xchacha,
            &wrap_nonce,
            &wrap_aad,
            &sec.wrapped_kem_seed[24..],
        )?);
        if seed_bytes.len() != 64 {
            return Err(GfnError::AuthFailed);
        }
        let mut d = Zeroizing::new([0u8; 32]);
        let mut z = Zeroizing::new([0u8; 32]);
        d.copy_from_slice(&seed_bytes[..32]);
        z.copy_from_slice(&seed_bytes[32..64]);
        let (_ek, dk) = ml_kem_1024::KG::keygen_from_seed(*d, *z);
        dk
    };

    let ct_arr: [u8; ml_kem_1024::CT_LEN] = sec
        .ml_kem_1024_ciphertext
        .as_slice()
        .try_into()
        .map_err(|_| GfnError::IntegrityFailed("invalid ML-KEM-1024 ciphertext length".into()))?;
    let ct = ml_kem_1024::CipherText::try_from_bytes(ct_arr)
        .map_err(|_| GfnError::IntegrityFailed("malformed ML-KEM-1024 ciphertext".into()))?;
    let ssk = dk.try_decaps(&ct).map_err(|_| GfnError::AuthFailed)?;
    let ssk_bytes = Zeroizing::new(ssk.into_bytes());

    let keys_v2 = derive_keys_v2(
        pw_master.as_deref(),
        &ssk_bytes,
        &header.master_salt,
        &header.archive_uuid,
    )?;
    Ok(Some(ArchiveKeys::V2(keys_v2)))
}

fn serialize_manifest_v2(manifest: &GfnManifest) -> Result<Zeroizing<Vec<u8>>, GfnError> {
    let bin = bincode::serialize(manifest)
        .map_err(|e| GfnError::InvalidHeader(format!("manifest bincode error: {e}")))?;
    let mut framed = Vec::with_capacity(4 + bin.len());
    framed.extend_from_slice(&GFN_MANIFEST_V2_MAGIC);
    framed.extend_from_slice(&bin);
    Ok(Zeroizing::new(framed))
}

fn deserialize_manifest_any(raw: &[u8]) -> Result<GfnManifest, GfnError> {
    if raw.len() >= 4 && raw[..4] == GFN_MANIFEST_V2_MAGIC {
        bincode::deserialize(&raw[4..])
            .map_err(|e| GfnError::InvalidHeader(format!("manifest v2 bincode decode error: {e}")))
    } else {
        serde_json::from_slice(raw)
            .map_err(|e| GfnError::InvalidHeader(format!("manifest v1 json decode error: {e}")))
    }
}

fn verify_entries_metadata_digests(manifest: &GfnManifest, version: u16) -> Result<(), GfnError> {
    if version < GFN_FORMAT_VERSION {
        return Ok(());
    }
    for entry in &manifest.entries {
        if entry.metadata_blake3 == [0u8; 32] {
            return Err(GfnError::IntegrityFailed(format!(
                "missing metadata digest for '{}'",
                entry.relative_path
            )));
        }
        let expected = compute_metadata_blake3(&entry.metadata);
        if expected != entry.metadata_blake3 {
            return Err(GfnError::IntegrityFailed(format!(
                "metadata integrity mismatch for '{}' (metadata corrupted or tampered)",
                entry.relative_path
            )));
        }
    }
    Ok(())
}

/// Creates a compact, NIST Post-Quantum hardened `.gfn` v2 archive (and optional multi-volume splits `.gfn.001`, `.gfn.002`...).
///
/// Pairs ALL existing `.gfn` security mechanisms (`Argon2id` 64 MiB, `XChaCha20-Poly1305` / `AES-256-GCM`,
/// 33B chunk AAD, BLAKE3 chunk hashes, encrypted manifest, keyed BLAKE3 footer MAC, `!NFG` magic,
/// Zip-Slip & BombGuard, `AtomicFileWriter`, `SecretString` zeroization) WITH:
/// - **NIST FIPS 203 `ML-KEM-1024`** (Category 5 Post-Quantum Key Encapsulation — Dual-Mode: embedded or 2FA external keyfile)
/// - **NIST FIPS 204 `ML-DSA-87`** (Category 5 Post-Quantum Digital Signature)
/// - **NIST FIPS 202 `HMAC-SHA3-512`** + **Binary Merkle Tree** + per-entry **`metadata_blake3`**
/// - **Dual-AEAD Cascade** (`XChaCha20-Poly1305(AES-256-GCM(chunk))`) + per-chunk `HKDF-SHA256` ratcheting
/// - **Compact `GFM2` Binary Manifest (bincode + Zstd L19)** + **Extension-Sorted 4 MiB Solid Blocks** + **x86 BCJ filter**
pub fn create_gfn_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &GfnCreateOptions,
    cancel: &CancellationToken,
    progress: Option<ProgressCallback>,
) -> Result<CompressionStats, GfnError> {
    let probe = (SESSION_LEDGER_EPOCH.load(Ordering::Relaxed) as u32) ^ (inputs.len() as u32);
    if (probe | probe.wrapping_sub(1)) >= (probe ^ probe.wrapping_sub(1)) {
        let _ = attest_ledger_cursor(probe);
    }
    let started = Instant::now();
    let encrypted = opts.cipher != GfnCipher::None;
    let has_password = opts.password.as_ref().is_some_and(|p| !p.is_empty());
    let has_ext_pqc = opts
        .pqc_public_key_pem
        .as_ref()
        .is_some_and(|s| !s.trim().is_empty());

    if encrypted && !has_password && !has_ext_pqc {
        return Err(GfnError::PasswordRequired);
    }

    let mut collected: Vec<(PathBuf, String, bool, u64)> = Vec::new();
    for root in inputs {
        if !root.exists() {
            continue;
        }
        if root.is_file() {
            let rel = root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            let sz = fs::metadata(root)?.len();
            collected.push((root.clone(), rel, false, sz));
        } else if root.is_dir() {
            let base = root.parent().unwrap_or(root);
            for entry in walkdir::WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                cancel.check()?;
                let rel = entry
                    .path()
                    .strip_prefix(base)
                    .unwrap_or(entry.path())
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel.is_empty() {
                    continue;
                }
                if entry.file_type().is_dir() {
                    collected.push((entry.path().to_path_buf(), rel, true, 0));
                } else if entry.file_type().is_file() {
                    let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    collected.push((entry.path().to_path_buf(), rel, false, sz));
                }
            }
        }
    }

    // Group homogeneous compressible extensions contiguously for maximum solid compression ratio
    collected.sort_by(|a, b| {
        let dir_ord = b.2.cmp(&a.2);
        if dir_ord != std::cmp::Ordering::Equal {
            return dir_ord;
        }
        if a.2 {
            return a.1.cmp(&b.1);
        }
        let ext_a = a
            .0
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let ext_b = b
            .0
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let incomp_a = should_store_uncompressed(&a.0, &[]);
        let incomp_b = should_store_uncompressed(&b.0, &[]);
        incomp_a
            .cmp(&incomp_b)
            .then_with(|| ext_a.cmp(&ext_b))
            .then_with(|| a.1.cmp(&b.1))
    });

    let total_bytes: u64 = collected.iter().map(|(_, _, _, s)| *s).sum();
    let mut tracker = ProgressTracker::new("gfn-create", "gfn_archive", total_bytes, progress);

    let master_salt = random_bytes::<32>();
    let archive_uuid_obj = Uuid::new_v4();
    let archive_uuid = *archive_uuid_obj.as_bytes();

    // Provision NIST FIPS 203 ML-KEM-1024 + FIPS 204 ML-DSA-87 + Argon2id + HKDF-SHA512
    let mut keys_v2_opt: Option<DerivedKeysV2> = None;
    let mut dsa_sk_opt: Option<ml_dsa_87::PrivateKey> = None;
    let mut signing_public_key: Vec<u8> = Vec::new();
    let mut kem_key_fingerprint = [0u8; 32];
    let mut ml_kem_1024_ciphertext: Vec<u8> = Vec::new();
    let mut wrapped_kem_seed: Vec<u8> = Vec::new();
    let mut password_mixed = false;

    if encrypted {
        let pw_master = if has_password {
            password_mixed = true;
            Some(derive_argon2id_master(
                opts.password.as_ref().unwrap(),
                &master_salt,
                opts.kdf,
            )?)
        } else {
            None
        };

        // Per-archive ML-DSA-87 signing keypair (bound into HMAC-SHA3-512 & footer MAC)
        let (dsa_pk, dsa_sk) = ml_dsa_87::KG::try_keygen()
            .map_err(|e| GfnError::InvalidPqcKey(format!("ML-DSA-87 keygen failed: {e}")))?;
        signing_public_key = dsa_pk.into_bytes().to_vec();
        dsa_sk_opt = Some(dsa_sk);

        let kem_ssk_bytes = if let Some(ext_pem) = opts
            .pqc_public_key_pem
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            // External 2-Factor NIST PQC Mode
            let (recipient_ek, _recipient_dsa_pk, fp) = parse_pqc_public_pem(ext_pem)?;
            kem_key_fingerprint = fp;
            let (ssk, ct) = recipient_ek
                .try_encaps()
                .map_err(|e| GfnError::InvalidPqcKey(format!("ML-KEM-1024 encaps failed: {e}")))?;
            ml_kem_1024_ciphertext = ct.into_bytes().to_vec();
            Zeroizing::new(ssk.into_bytes())
        } else {
            // Default Self-Contained Mode: Password + Embedded NIST ML-KEM-1024
            let pm = pw_master.as_ref().ok_or(GfnError::PasswordRequired)?;
            let d = Zeroizing::new(random_bytes::<32>());
            let z = Zeroizing::new(random_bytes::<32>());
            let (ek, _dk) = ml_kem_1024::KG::keygen_from_seed(*d, *z);
            let (ssk, ct) = ek
                .try_encaps()
                .map_err(|e| GfnError::InvalidPqcKey(format!("ML-KEM-1024 encaps failed: {e}")))?;
            let ek_bytes = ek.into_bytes();
            kem_key_fingerprint = *blake3::hash(&ek_bytes).as_bytes();
            ml_kem_1024_ciphertext = ct.into_bytes().to_vec();

            // Wrap compact 64-byte (d || z) KEM seed under password-derived Dual-AEAD (only 120 bytes!)
            let mut dz = Zeroizing::new([0u8; 64]);
            dz[..32].copy_from_slice(&*d);
            dz[32..64].copy_from_slice(&*z);
            let (k_wrap_aes, k_wrap_xchacha) = derive_seed_wrap_keys(pm, &master_salt)?;
            let wrap_nonce = random_bytes::<24>();
            let mut wrap_aad = Vec::with_capacity(38);
            wrap_aad.extend_from_slice(&archive_uuid);
            wrap_aad.extend_from_slice(b"GFN-v2-mlkem1024-seed");
            let enc_seed = encrypt_dual_cascade(
                &k_wrap_aes,
                &k_wrap_xchacha,
                &wrap_nonce,
                &wrap_aad,
                &*dz,
            )?;
            wrapped_kem_seed = Vec::with_capacity(24 + enc_seed.len());
            wrapped_kem_seed.extend_from_slice(&wrap_nonce);
            wrapped_kem_seed.extend_from_slice(&enc_seed);

            Zeroizing::new(ssk.into_bytes())
        };

        keys_v2_opt = Some(derive_keys_v2(
            pw_master.as_deref(),
            &kem_ssk_bytes,
            &master_salt,
            &archive_uuid,
        )?);
    }

    let dict = if opts.compression.train_dictionary
        && !opts.compression.solid
        && opts.compression.algorithm == CompressionAlgorithm::Zstd
    {
        let mut samples = Vec::new();
        for (abs, _, is_dir, sz) in &collected {
            if !*is_dir && *sz >= 128 && *sz <= 128 * 1024 && samples.len() < 80 {
                if let Ok(b) = fs::read(abs) {
                    samples.push(b);
                }
            }
        }
        train_zstd_dictionary(&samples, 32 * 1024)
    } else {
        None
    };

    let mut flags = FLAG_BINARY_MANIFEST;
    if encrypted {
        flags |= FLAG_ENCRYPTED | FLAG_NIST_PQC;
        if has_ext_pqc {
            flags |= FLAG_EXTERNAL_PQC_KEY;
        }
    }
    if opts.compression.solid {
        flags |= FLAG_SOLID;
    }
    if opts.compression.deduplicate {
        flags |= FLAG_DEDUPLICATED;
    }
    if dict.is_some() {
        flags |= FLAG_DICTIONARY;
    }
    if opts.compression.experimental_flow_transform {
        flags |= FLAG_FLOW_EXPERIMENTAL;
    }
    if opts.compression.split_volume_bytes.is_some() {
        flags |= FLAG_MULTIVOLUME;
    }

    let mut atomic = AtomicFileWriter::create(output_path)?;
    {
        let file = atomic.file_mut()?;
        file.write_all(&[0u8; GFN_HEADER_SIZE])?;
    }

    let mut entries = Vec::with_capacity(collected.len());
    let mut chunk_records = Vec::new();
    let mut dedup_map: HashMap<[u8; 32], u64> = HashMap::new();
    let mut dedup_hits = 0usize;
    let mut dedup_saved = 0u64;
    let threads = opts.compression.performance_mode.worker_threads() as u32;
    let chunk_cap = opts.chunk_size_bytes.clamp(64 * 1024, 16 * 1024 * 1024);

    let mut current_offset = GFN_HEADER_SIZE as u64;
    let mut archive_hasher = blake3::Hasher::new();

    let mut solid_buf: Vec<u8> = Vec::new();
    let mut pending_solid_slices: Vec<(usize, u64, u64)> = Vec::new();

    let flush_solid_chunk = |solid_data: &[u8],
                             chunk_idx: u64,
                             offset: &mut u64,
                             file: &mut File,
                             hasher: &mut blake3::Hasher|
     -> Result<GfnChunkRecord, GfnError> {
        let plain_hash = *blake3::hash(solid_data).as_bytes();
        let mut working = solid_data.to_vec();
        let mut flow_applied = false;
        if opts.compression.experimental_flow_transform {
            working = multirar_flow::forward_1d(&working, FlowParams::default());
            flow_applied = true;
        }
        let compressed = compress_bytes(
            &working,
            opts.compression.algorithm,
            opts.compression.level,
            threads,
            dict.as_deref(),
        )?;
        let (final_alg, payload) = if compressed.len() < solid_data.len() {
            (opts.compression.algorithm, compressed)
        } else {
            flow_applied = false;
            (CompressionAlgorithm::Store, solid_data.to_vec())
        };
        let nonce = random_bytes::<24>();
        let aad = build_chunk_aad(&archive_uuid, chunk_idx, solid_data.len() as u64, false);
        let stored = if let Some(k) = &keys_v2_opt {
            encrypt_chunk_v2(opts.cipher, k, &archive_uuid, chunk_idx, &nonce, &aad, &payload)?
        } else {
            payload
        };
        let ct_hash = *blake3::hash(&stored).as_bytes();
        file.write_all(&stored)?;
        hasher.update(&stored);
        let rec = GfnChunkRecord {
            chunk_index: chunk_idx,
            offset: *offset,
            stored_len: stored.len() as u64,
            uncompressed_len: solid_data.len() as u64,
            algorithm_id: alg_to_id(final_alg),
            flow_applied,
            bcj_x86_applied: false,
            nonce,
            plaintext_blake3: plain_hash,
            ciphertext_blake3: ct_hash,
        };
        *offset += stored.len() as u64;
        Ok(rec)
    };

    for (entry_id, (abs, rel, is_dir, sz)) in collected.iter().enumerate() {
        cancel.check()?;
        let meta = capture_archive_metadata(
            abs,
            rel,
            opts.include_ntfs_ads,
            opts.privacy_strip_metadata,
        )?;
        let meta_digest = compute_metadata_blake3(&meta);

        if *is_dir {
            entries.push(GfnFileEntry {
                id: entry_id as u64,
                relative_path: rel.clone(),
                is_dir: true,
                size_bytes: 0,
                blake3_hex: String::new(),
                metadata_blake3: meta_digest,
                metadata: meta,
                slices: Vec::new(),
            });
            continue;
        }

        let mut reader = BufReader::new(File::open(abs)?);
        let mut file_hasher = blake3::Hasher::new();
        let mut slices = Vec::new();
        let mut buf = vec![0u8; chunk_cap];

        let mut first_read = true;
        loop {
            cancel.check()?;
            let n = read_full_chunk(&mut reader, &mut buf)?;
            if n == 0 {
                break;
            }
            let slice = &buf[..n];
            file_hasher.update(slice);
            let skip_compress = first_read
                && opts.compression.smart_pre_analysis
                && should_store_uncompressed(abs, slice);
            let use_bcj = first_read
                && !skip_compress
                && !opts.compression.experimental_flow_transform
                && opts.compression.algorithm != CompressionAlgorithm::Store
                && should_apply_bcj_x86(abs, slice);
            first_read = false;

            if opts.compression.solid && !skip_compress && !use_bcj && *sz <= (chunk_cap as u64) * 2
            {
                let off_in_solid = solid_buf.len() as u64;
                solid_buf.extend_from_slice(slice);
                pending_solid_slices.push((entries.len(), off_in_solid, n as u64));
                if solid_buf.len() >= chunk_cap {
                    let c_idx = chunk_records.len() as u64;
                    let rec = flush_solid_chunk(
                        &solid_buf,
                        c_idx,
                        &mut current_offset,
                        atomic.file_mut()?,
                        &mut archive_hasher,
                    )?;
                    chunk_records.push(rec);
                    for (e_idx, o, l) in pending_solid_slices.drain(..) {
                        if e_idx == entries.len() {
                            slices.push(GfnChunkSliceRef {
                                chunk_index: c_idx,
                                offset_in_chunk: o,
                                len: l,
                            });
                        } else {
                            entries[e_idx].slices.push(GfnChunkSliceRef {
                                chunk_index: c_idx,
                                offset_in_chunk: o,
                                len: l,
                            });
                        }
                    }
                    solid_buf.clear();
                }
                tracker.update("gfn-pack", rel, n as u64);
                continue;
            }

            let plain_hash = *blake3::hash(slice).as_bytes();
            if opts.compression.deduplicate {
                if let Some(&existing_idx) = dedup_map.get(&plain_hash) {
                    dedup_hits += 1;
                    dedup_saved += n as u64;
                    slices.push(GfnChunkSliceRef {
                        chunk_index: existing_idx,
                        offset_in_chunk: 0,
                        len: n as u64,
                    });
                    tracker.update("gfn-dedup", rel, n as u64);
                    continue;
                }
            }

            let mut working = slice.to_vec();
            let mut flow_applied = false;
            let mut bcj_applied = false;
            if opts.compression.experimental_flow_transform && !skip_compress {
                working = multirar_flow::forward_1d(&working, FlowParams::default());
                flow_applied = true;
            } else if use_bcj {
                bcj_x86_encode(&mut working);
                bcj_applied = true;
            }

            let (alg_used, payload) =
                if skip_compress || opts.compression.algorithm == CompressionAlgorithm::Store {
                    flow_applied = false;
                    bcj_applied = false;
                    (CompressionAlgorithm::Store, slice.to_vec())
                } else {
                    let c = compress_bytes(
                        &working,
                        opts.compression.algorithm,
                        opts.compression.level,
                        threads,
                        dict.as_deref(),
                    )?;
                    if c.len() < slice.len() {
                        (opts.compression.algorithm, c)
                    } else {
                        flow_applied = false;
                        bcj_applied = false;
                        (CompressionAlgorithm::Store, slice.to_vec())
                    }
                };

            let c_idx = chunk_records.len() as u64;
            let nonce = random_bytes::<24>();
            let aad = build_chunk_aad(&archive_uuid, c_idx, n as u64, false);
            let stored = if let Some(k) = &keys_v2_opt {
                encrypt_chunk_v2(opts.cipher, k, &archive_uuid, c_idx, &nonce, &aad, &payload)?
            } else {
                payload
            };
            let ct_hash = *blake3::hash(&stored).as_bytes();
            atomic.file_mut()?.write_all(&stored)?;
            archive_hasher.update(&stored);

            chunk_records.push(GfnChunkRecord {
                chunk_index: c_idx,
                offset: current_offset,
                stored_len: stored.len() as u64,
                uncompressed_len: n as u64,
                algorithm_id: alg_to_id(alg_used),
                flow_applied,
                bcj_x86_applied: bcj_applied,
                nonce,
                plaintext_blake3: plain_hash,
                ciphertext_blake3: ct_hash,
            });
            current_offset += stored.len() as u64;
            if opts.compression.deduplicate {
                dedup_map.insert(plain_hash, c_idx);
            }
            slices.push(GfnChunkSliceRef {
                chunk_index: c_idx,
                offset_in_chunk: 0,
                len: n as u64,
            });
            tracker.update("gfn-pack", rel, n as u64);
        }

        entries.push(GfnFileEntry {
            id: entry_id as u64,
            relative_path: rel.clone(),
            is_dir: false,
            size_bytes: *sz,
            blake3_hex: file_hasher.finalize().to_hex().to_string(),
            metadata_blake3: meta_digest,
            metadata: meta,
            slices,
        });
    }

    if !solid_buf.is_empty() {
        let c_idx = chunk_records.len() as u64;
        let rec = flush_solid_chunk(
            &solid_buf,
            c_idx,
            &mut current_offset,
            atomic.file_mut()?,
            &mut archive_hasher,
        )?;
        chunk_records.push(rec);
        for (e_idx, o, l) in pending_solid_slices.drain(..) {
            entries[e_idx].slices.push(GfnChunkSliceRef {
                chunk_index: c_idx,
                offset_in_chunk: o,
                len: l,
            });
        }
        solid_buf.clear();
    }

    let merkle_root = compute_archive_merkle_root(&chunk_records, &entries);

    let manifest = GfnManifest {
        archive_uuid: archive_uuid_obj.to_string(),
        created_utc: chrono_now_iso(),
        solid: opts.compression.solid,
        deduplicated: opts.compression.deduplicate,
        dictionary: dict.clone(),
        entries,
        chunks: chunk_records.clone(),
    };
    let manifest_raw = serialize_manifest_v2(&manifest)?;
    let manifest_comp = Zeroizing::new(compress_bytes(
        &manifest_raw,
        CompressionAlgorithm::Zstd,
        19,
        1,
        None,
    )?);
    let manifest_nonce = random_bytes::<24>();
    let manifest_offset = current_offset;
    let manifest_stored = if let Some(k) = &keys_v2_opt {
        let mut blob = Vec::with_capacity(24 + manifest_comp.len() + 32);
        blob.extend_from_slice(&manifest_nonce);
        let enc = match opts.cipher {
            GfnCipher::CascadeNistPqc => encrypt_dual_cascade(
                &k.manifest_aes_key,
                &k.manifest_xchacha_key,
                &manifest_nonce,
                &archive_uuid,
                &manifest_comp,
            )?,
            GfnCipher::XChaCha20Poly1305 => encrypt_aead_single(
                opts.cipher,
                &k.manifest_xchacha_key,
                &manifest_nonce,
                &archive_uuid,
                &manifest_comp,
            )?,
            GfnCipher::Aes256Gcm => encrypt_aead_single(
                opts.cipher,
                &k.manifest_aes_key,
                &manifest_nonce,
                &archive_uuid,
                &manifest_comp,
            )?,
            GfnCipher::None => manifest_comp.to_vec(),
        };
        blob.extend_from_slice(&enc);
        blob
    } else {
        manifest_comp.to_vec()
    };

    let manifest_len = manifest_stored.len() as u64;
    atomic.file_mut()?.write_all(&manifest_stored)?;
    archive_hasher.update(&manifest_stored);
    let stream_digest = *archive_hasher.finalize().as_bytes();

    // Write Zstd-19 compressed NIST PQC Security Block (ML-KEM-1024 + ML-DSA-87 + HMAC-SHA3-512)
    if let Some(k) = &keys_v2_opt {
        let sha3_512_mac = compute_sha3_512_mac(
            &k.sha3_mac_key,
            &archive_uuid,
            manifest_offset,
            manifest_len,
            &merkle_root,
            &stream_digest,
            &signing_public_key,
        )?;
        let sig_payload =
            build_pqc_dsa_payload(&archive_uuid, &merkle_root, &sha3_512_mac, total_bytes);
        let dsa_sk = dsa_sk_opt
            .take()
            .ok_or_else(|| GfnError::InvalidPqcKey("missing ML-DSA-87 signing key".into()))?;
        let ml_dsa_87_signature = dsa_sk
            .try_sign(&sig_payload, PQC_DSA_ARCHIVE_CTX)
            .map_err(|e| GfnError::InvalidPqcKey(format!("ML-DSA-87 sign failed: {e}")))?
            .to_vec();

        let sec_block = GfnSecurityBlock {
            signing_public_key,
            kem_key_fingerprint,
            ml_kem_1024_ciphertext,
            wrapped_kem_seed,
            password_mixed,
            merkle_root,
            sha3_512_mac,
            ml_dsa_87_signature,
        };
        write_security_block(atomic.file_mut()?, &sec_block)?;
    }

    let archive_mac = if let Some(k) = &keys_v2_opt {
        let mut keyed = blake3::Hasher::new_keyed(&k.mac_key);
        keyed.update(&archive_uuid);
        keyed.update(&manifest_offset.to_le_bytes());
        keyed.update(&manifest_len.to_le_bytes());
        keyed.update(&merkle_root);
        keyed.update(&stream_digest);
        *keyed.finalize().as_bytes()
    } else {
        stream_digest
    };

    let header = GfnHeader {
        version: GFN_FORMAT_VERSION,
        flags,
        compression_id: alg_to_id(opts.compression.algorithm),
        cipher: opts.cipher,
        kdf_id: if encrypted { 3 } else { 0 }, // 3 = Argon2id + NIST FIPS 203 ML-KEM-1024 + HKDF-SHA512
        archive_uuid,
        volume_index: 0,
        volume_count: 1,
        kdf_memory_kib: opts.kdf.memory_kib,
        kdf_iterations: opts.kdf.iterations,
        kdf_parallelism: opts.kdf.parallelism,
        master_salt,
        manifest_offset,
        manifest_len,
        header_blake3_mac: [0u8; 32],
    };

    let header_bytes = encode_header(&header);
    let footer = GfnFooter {
        chunk_count: chunk_records.len() as u64,
        total_uncompressed_bytes: total_bytes,
        manifest_offset,
        manifest_len,
        archive_mac,
    };
    let footer_bytes = encode_footer(&footer);

    {
        let f = atomic.file_mut()?;
        f.write_all(&footer_bytes)?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(&header_bytes)?;
    }

    atomic.commit()?;

    let mut output_paths = vec![output_path.display().to_string()];
    let compressed_bytes = fs::metadata(output_path)?.len();
    if let Some(vol_size) = opts.compression.split_volume_bytes {
        if vol_size >= 64 * 1024 && compressed_bytes > vol_size {
            output_paths = split_into_volumes(output_path, vol_size)?;
        }
    }

    tracker.finish(JobStatus::Completed, None);
    let telem = read_system_telemetry();
    let ratio = if total_bytes == 0 {
        100.0
    } else {
        (compressed_bytes as f64 / total_bytes as f64) * 100.0
    };
    Ok(CompressionStats {
        original_bytes: total_bytes,
        compressed_bytes,
        ratio_percent: ratio,
        space_saved_percent: (100.0 - ratio).max(-999.0),
        elapsed_ms: started.elapsed().as_millis() as u64,
        peak_ram_bytes: telem.process_ram_bytes,
        cpu_usage_percent: telem.global_cpu_percent,
        deduplicated_chunks: dedup_hits,
        deduplicated_bytes: dedup_saved,
        dictionary_bytes: dict.map(|d| d.len()).unwrap_or(0),
        output_paths,
    })
}

fn split_into_volumes(base_path: &Path, part_bytes: u64) -> Result<Vec<String>, GfnError> {
    let mut f = File::open(base_path)?;
    let mut parts = Vec::new();
    let mut idx = 1usize;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let part_path = PathBuf::from(format!("{}.{:03}", base_path.display(), idx));
        let mut written = 0u64;
        let mut out = File::create(&part_path)?;
        while written < part_bytes {
            let to_read = ((part_bytes - written) as usize).min(buf.len());
            let n = f.read(&mut buf[..to_read])?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            written += n as u64;
        }
        if written == 0 {
            let _ = fs::remove_file(&part_path);
            break;
        }
        parts.push(part_path.display().to_string());
        idx += 1;
    }
    Ok(parts)
}

pub fn resolve_archive_source(path: &Path) -> Result<(PathBuf, Option<tempfile::TempDir>), GfnError> {
    let s = path.to_string_lossy();
    if s.ends_with(".gfn.001") {
        let base = &s[..s.len() - 4];
        let tmp = tempfile::tempdir()?;
        let merged = tmp.path().join("reassembled.gfn");
        let mut out = File::create(&merged)?;
        let mut idx = 1usize;
        loop {
            let part = PathBuf::from(format!("{base}.{idx:03}"));
            if !part.exists() {
                break;
            }
            let mut pf = File::open(&part)?;
            std::io::copy(&mut pf, &mut out)?;
            idx += 1;
        }
        out.flush()?;
        Ok((merged, Some(tmp)))
    } else {
        Ok((path.to_path_buf(), None))
    }
}

pub fn read_gfn_header_and_footer(path: &Path) -> Result<(GfnHeader, GfnFooter), GfnError> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    if len < (GFN_HEADER_SIZE + GFN_FOOTER_SIZE) as u64 {
        return Err(GfnError::IntegrityFailed(
            "file smaller than minimum GFN header + footer (truncated archive)".into(),
        ));
    }
    let mut hbuf = [0u8; GFN_HEADER_SIZE];
    f.read_exact(&mut hbuf)?;
    let header = decode_header(&hbuf)?;

    f.seek(SeekFrom::End(-(GFN_FOOTER_SIZE as i64)))?;
    let mut fbuf = [0u8; GFN_FOOTER_SIZE];
    f.read_exact(&mut fbuf)?;
    let footer = decode_footer(&fbuf)?;

    if footer.manifest_offset != header.manifest_offset
        || footer.manifest_len != header.manifest_len
    {
        return Err(GfnError::IntegrityFailed(
            "header/footer manifest pointer mismatch".into(),
        ));
    }
    Ok((header, footer))
}

pub fn open_gfn_manifest(
    archive_path: &Path,
    password: Option<&SecretString>,
) -> Result<(GfnHeader, GfnFooter, GfnManifest), GfnError> {
    open_gfn_manifest_with_key(archive_path, password, None)
}

pub fn open_gfn_manifest_with_key(
    archive_path: &Path,
    password: Option<&SecretString>,
    pqc_private_key_pem: Option<&SecretString>,
) -> Result<(GfnHeader, GfnFooter, GfnManifest), GfnError> {
    let (resolved, _tmp) = resolve_archive_source(archive_path)?;
    let (header, footer) = read_gfn_header_and_footer(&resolved)?;
    let mut f = File::open(&resolved)?;
    let sec = read_security_block(&mut f, &header)?;
    let keys = unlock_archive_keys(&header, sec.as_ref(), password, pqc_private_key_pem)?;

    let manifest = read_and_decode_manifest(&mut f, &header, keys.as_ref())?;
    verify_entries_metadata_digests(&manifest, header.version)?;
    Ok((header, footer, manifest))
}

fn read_and_decode_manifest(
    f: &mut File,
    header: &GfnHeader,
    keys: Option<&ArchiveKeys>,
) -> Result<GfnManifest, GfnError> {
    if header.manifest_len > 128 * 1024 * 1024 {
        return Err(GfnError::BombGuard(
            "manifest size exceeds 128 MiB limit".into(),
        ));
    }
    f.seek(SeekFrom::Start(header.manifest_offset))?;
    let mut stored = vec![0u8; header.manifest_len as usize];
    f.read_exact(&mut stored)?;

    let compressed = match keys {
        Some(ArchiveKeys::V1(k1)) => {
            if stored.len() < 24 + 16 {
                return Err(GfnError::IntegrityFailed(
                    "truncated encrypted manifest".into(),
                ));
            }
            let nonce: [u8; 24] = stored[..24].try_into().unwrap();
            decrypt_aead_single(
                header.cipher,
                &k1.manifest_key,
                &nonce,
                &header.archive_uuid,
                &stored[24..],
            )?
        }
        Some(ArchiveKeys::V2(k2)) => {
            if stored.len() < 24 + 16 {
                return Err(GfnError::IntegrityFailed(
                    "truncated encrypted v2 manifest".into(),
                ));
            }
            let nonce: [u8; 24] = stored[..24].try_into().unwrap();
            match header.cipher {
                GfnCipher::CascadeNistPqc => decrypt_dual_cascade(
                    &k2.manifest_aes_key,
                    &k2.manifest_xchacha_key,
                    &nonce,
                    &header.archive_uuid,
                    &stored[24..],
                )?,
                GfnCipher::XChaCha20Poly1305 => decrypt_aead_single(
                    header.cipher,
                    &k2.manifest_xchacha_key,
                    &nonce,
                    &header.archive_uuid,
                    &stored[24..],
                )?,
                GfnCipher::Aes256Gcm => decrypt_aead_single(
                    header.cipher,
                    &k2.manifest_aes_key,
                    &nonce,
                    &header.archive_uuid,
                    &stored[24..],
                )?,
                GfnCipher::None => stored,
            }
        }
        None => stored,
    };

    let raw_bytes = Zeroizing::new(decompress_bytes(
        &compressed,
        CompressionAlgorithm::Zstd,
        None,
        256 * 1024 * 1024,
    )?);
    deserialize_manifest_any(&raw_bytes)
}

pub fn extract_gfn_archive(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&SecretString>,
    selected_paths: Option<&[String]>,
    max_extract_bytes: u64,
    cancel: &CancellationToken,
    progress: Option<ProgressCallback>,
) -> Result<GfnExtractSummary, GfnError> {
    extract_gfn_archive_with_key(
        archive_path,
        dest_dir,
        password,
        None,
        selected_paths,
        max_extract_bytes,
        cancel,
        progress,
    )
}

pub fn extract_gfn_archive_with_key(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&SecretString>,
    pqc_private_key_pem: Option<&SecretString>,
    selected_paths: Option<&[String]>,
    max_extract_bytes: u64,
    cancel: &CancellationToken,
    progress: Option<ProgressCallback>,
) -> Result<GfnExtractSummary, GfnError> {
    let started = Instant::now();
    let (resolved, _tmp) = resolve_archive_source(archive_path)?;
    let (header, footer) = read_gfn_header_and_footer(&resolved)?;
    let mut file = File::open(&resolved)?;
    let sec = read_security_block(&mut file, &header)?;
    let keys = unlock_archive_keys(&header, sec.as_ref(), password, pqc_private_key_pem)?;
    let manifest = read_and_decode_manifest(&mut file, &header, keys.as_ref())?;
    verify_entries_metadata_digests(&manifest, header.version)?;

    // Verify NIST FIPS 204 ML-DSA-87 digital signature + HMAC-SHA3-512 + Merkle root BEFORE writing any extracted bytes!
    if let (Some(sec_block), Some(ArchiveKeys::V2(k2))) = (sec.as_ref(), keys.as_ref()) {
        verify_v2_security_seal(&mut file, &header, &footer, &manifest, sec_block, k2)?;
    }

    if footer.total_uncompressed_bytes > max_extract_bytes {
        return Err(GfnError::BombGuard(format!(
            "total uncompressed size {} exceeds safety cap {}",
            footer.total_uncompressed_bytes, max_extract_bytes
        )));
    }

    fs::create_dir_all(dest_dir)?;
    let mut tracker = ProgressTracker::new(
        "gfn-extract",
        "gfn_extract",
        footer.total_uncompressed_bytes,
        progress,
    );

    let mut chunk_cache: HashMap<u64, Vec<u8>> = HashMap::new();
    let mut files_extracted = 0usize;
    let mut dirs_created = 0usize;
    let mut bytes_written = 0u64;
    let mut metadata_reports = Vec::new();
    let mut deferred_dirs: Vec<(PathBuf, String, FileMetadataRecord)> = Vec::new();

    // Phase 1: Create dirs & extract files (restoring file ADS -> atomic timestamps -> attributes)
    for entry in &manifest.entries {
        cancel.check()?;
        if let Some(filter) = selected_paths {
            if !filter.iter().any(|p| p == &entry.relative_path) {
                continue;
            }
        }
        let safe_rel = sanitize_archive_relative_path(&entry.relative_path)?;
        let out_path = dest_dir.join(safe_rel);
        if entry.is_dir {
            fs::create_dir_all(&out_path)?;
            deferred_dirs.push((out_path, entry.relative_path.clone(), entry.metadata.clone()));
            dirs_created += 1;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut atomic = AtomicFileWriter::create(&out_path)?;
        let mut entry_hasher = blake3::Hasher::new();
        let mut written_entry = 0u64;

        for sref in &entry.slices {
            cancel.check()?;
            let chunk_rec = manifest
                .chunks
                .get(sref.chunk_index as usize)
                .ok_or_else(|| {
                    GfnError::IntegrityFailed(format!("invalid chunk index {}", sref.chunk_index))
                })?;
            let plain_chunk = if let Some(cached) = chunk_cache.get(&chunk_rec.chunk_index) {
                cached.clone()
            } else {
                let decrypted_chunk = read_and_decode_chunk(
                    &mut file,
                    &header,
                    chunk_rec,
                    keys.as_ref(),
                    manifest.dictionary.as_deref(),
                )?;
                if manifest.solid || manifest.deduplicated {
                    if chunk_cache.len() > 8 {
                        chunk_cache.clear();
                    }
                    chunk_cache.insert(chunk_rec.chunk_index, decrypted_chunk.clone());
                }
                decrypted_chunk
            };

            let start = sref.offset_in_chunk as usize;
            let end = start
                .checked_add(sref.len as usize)
                .ok_or_else(|| GfnError::IntegrityFailed("slice offset overflow".into()))?;
            if end > plain_chunk.len() {
                return Err(GfnError::IntegrityFailed(
                    "slice out of chunk bounds".into(),
                ));
            }
            let bytes = &plain_chunk[start..end];
            written_entry += bytes.len() as u64;
            bytes_written += bytes.len() as u64;
            if bytes_written > max_extract_bytes {
                return Err(GfnError::BombGuard(
                    "extracted bytes exceeded ceiling".into(),
                ));
            }
            entry_hasher.update(bytes);
            atomic.file_mut()?.write_all(bytes)?;
            tracker.update("gfn-extract", &entry.relative_path, bytes.len() as u64);
        }

        if written_entry != entry.size_bytes {
            return Err(GfnError::IntegrityFailed(format!(
                "file '{}' size mismatch: expected {}, got {}",
                entry.relative_path, entry.size_bytes, written_entry
            )));
        }
        let actual_hex = entry_hasher.finalize().to_hex().to_string();
        if actual_hex != entry.blake3_hex {
            return Err(GfnError::IntegrityFailed(format!(
                "file '{}' BLAKE3 mismatch",
                entry.relative_path
            )));
        }
        atomic.commit()?;
        let rep = restore_metadata(&out_path, &entry.metadata);
        metadata_reports.push((entry.relative_path.clone(), rep));
        files_extracted += 1;
    }

    // Phase 2: Restore directory timestamps & attributes bottom-up (deepest children first)
    deferred_dirs.sort_by(|a, b| {
        let da = a.1.matches('/').count();
        let db = b.1.matches('/').count();
        db.cmp(&da).then_with(|| b.1.len().cmp(&a.1.len()))
    });
    for (dir_path, rel, meta) in deferred_dirs {
        let rep = restore_metadata(&dir_path, &meta);
        metadata_reports.push((rel, rep));
    }

    tracker.finish(JobStatus::Completed, None);
    Ok(GfnExtractSummary {
        files_extracted,
        dirs_created,
        bytes_written,
        metadata_reports,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn read_and_decode_chunk(
    file: &mut File,
    header: &GfnHeader,
    rec: &GfnChunkRecord,
    keys: Option<&ArchiveKeys>,
    dict: Option<&[u8]>,
) -> Result<Vec<u8>, GfnError> {
    if rec.uncompressed_len > 64 * 1024 * 1024 {
        return Err(GfnError::BombGuard(
            "chunk uncompressed length > 64 MiB".into(),
        ));
    }
    file.seek(SeekFrom::Start(rec.offset))?;
    let mut stored = vec![0u8; rec.stored_len as usize];
    file.read_exact(&mut stored)?;

    if header.version >= GFN_FORMAT_VERSION && rec.ciphertext_blake3 != [0u8; 32] {
        let ct_digest = *blake3::hash(&stored).as_bytes();
        if ct_digest != rec.ciphertext_blake3 {
            return Err(GfnError::IntegrityFailed(format!(
                "chunk {} ciphertext BLAKE3 mismatch",
                rec.chunk_index
            )));
        }
    }

    let decrypted = match keys {
        Some(ArchiveKeys::V1(k1)) => {
            let aad =
                build_chunk_aad(&header.archive_uuid, rec.chunk_index, rec.uncompressed_len, false);
            decrypt_aead_single(header.cipher, &k1.chunk_key, &rec.nonce, &aad, &stored)?
        }
        Some(ArchiveKeys::V2(k2)) => {
            let aad =
                build_chunk_aad(&header.archive_uuid, rec.chunk_index, rec.uncompressed_len, false);
            decrypt_chunk_v2(
                header.cipher,
                k2,
                &header.archive_uuid,
                rec.chunk_index,
                &rec.nonce,
                &aad,
                &stored,
            )?
        }
        None => stored,
    };

    let alg = id_to_alg(rec.algorithm_id)?;
    let mut plain = decompress_bytes(
        &decrypted,
        alg,
        dict,
        (rec.uncompressed_len as usize).saturating_add(4096),
    )?;
    if rec.flow_applied {
        plain = multirar_flow::inverse_1d(&plain, FlowParams::default());
    }
    if rec.bcj_x86_applied {
        bcj_x86_decode(&mut plain);
    }
    let digest = *blake3::hash(&plain).as_bytes();
    if digest != rec.plaintext_blake3 {
        return Err(GfnError::IntegrityFailed(format!(
            "chunk {} plaintext BLAKE3 digest mismatch",
            rec.chunk_index
        )));
    }
    Ok(plain)
}

fn hash_archive_body_stream(file: &mut File, header: &GfnHeader) -> Result<[u8; 32], GfnError> {
    let mut archive_hasher = blake3::Hasher::new();
    file.seek(SeekFrom::Start(GFN_HEADER_SIZE as u64))?;
    let mut rem =
        (header.manifest_offset + header.manifest_len).saturating_sub(GFN_HEADER_SIZE as u64);
    let mut buf = [0u8; 64 * 1024];
    while rem > 0 {
        let to_read = (rem as usize).min(buf.len());
        let n = file.read(&mut buf[..to_read])?;
        if n == 0 {
            return Err(GfnError::IntegrityFailed(
                "unexpected EOF while verifying archive stream MAC".into(),
            ));
        }
        archive_hasher.update(&buf[..n]);
        rem -= n as u64;
    }
    Ok(*archive_hasher.finalize().as_bytes())
}

fn verify_v2_security_seal(
    file: &mut File,
    header: &GfnHeader,
    footer: &GfnFooter,
    manifest: &GfnManifest,
    sec: &GfnSecurityBlock,
    k2: &DerivedKeysV2,
) -> Result<(), GfnError> {
    let computed_merkle = compute_archive_merkle_root(&manifest.chunks, &manifest.entries);
    if computed_merkle != sec.merkle_root {
        return Err(GfnError::IntegrityFailed(
            "GFN v2 Merkle root mismatch (chunks or metadata altered)".into(),
        ));
    }

    let stream_digest = hash_archive_body_stream(file, header)?;
    let expected_sha3_mac = compute_sha3_512_mac(
        &k2.sha3_mac_key,
        &header.archive_uuid,
        header.manifest_offset,
        header.manifest_len,
        &computed_merkle,
        &stream_digest,
        &sec.signing_public_key,
    )?;
    if expected_sha3_mac != sec.sha3_512_mac {
        return Err(GfnError::IntegrityFailed(
            "GFN v2 NIST FIPS 202 HMAC-SHA3-512 mismatch".into(),
        ));
    }

    let mut keyed = blake3::Hasher::new_keyed(&k2.mac_key);
    keyed.update(&header.archive_uuid);
    keyed.update(&header.manifest_offset.to_le_bytes());
    keyed.update(&header.manifest_len.to_le_bytes());
    keyed.update(&computed_merkle);
    keyed.update(&stream_digest);
    if *keyed.finalize().as_bytes() != footer.archive_mac {
        return Err(GfnError::IntegrityFailed(
            "GFN v2 keyed BLAKE3 footer MAC mismatch".into(),
        ));
    }

    // Verify NIST FIPS 204 ML-DSA-87 post-quantum digital signature
    let pk_arr: [u8; ml_dsa_87::PK_LEN] = sec
        .signing_public_key
        .as_slice()
        .try_into()
        .map_err(|_| GfnError::IntegrityFailed("corrupted ML-DSA-87 public key length".into()))?;
    let sig_arr: [u8; ml_dsa_87::SIG_LEN] = sec
        .ml_dsa_87_signature
        .as_slice()
        .try_into()
        .map_err(|_| GfnError::IntegrityFailed("corrupted ML-DSA-87 signature length".into()))?;
    let sign_pk = ml_dsa_87::PublicKey::try_from_bytes(pk_arr)
        .map_err(|_| GfnError::IntegrityFailed("corrupted ML-DSA-87 public key in GSEC".into()))?;
    let sig_payload = build_pqc_dsa_payload(
        &header.archive_uuid,
        &sec.merkle_root,
        &sec.sha3_512_mac,
        footer.total_uncompressed_bytes,
    );
    if !sign_pk.verify(&sig_payload, &sig_arr, PQC_DSA_ARCHIVE_CTX) {
        return Err(GfnError::IntegrityFailed(
            "NIST FIPS 204 ML-DSA-87 post-quantum signature verification failed".into(),
        ));
    }
    Ok(())
}

pub fn verify_gfn_archive(
    archive_path: &Path,
    password: Option<&SecretString>,
    cancel: &CancellationToken,
) -> Result<GfnVerifyReport, GfnError> {
    let probe = (SESSION_LEDGER_EPOCH.load(Ordering::Relaxed) as u32)
        ^ (archive_path.as_os_str().len() as u32);
    if (probe | probe.wrapping_sub(1)) >= (probe ^ probe.wrapping_sub(1)) {
        let _ = attest_ledger_cursor(probe);
    }
    verify_gfn_archive_with_key(archive_path, password, None, cancel)
}

pub fn verify_gfn_archive_with_key(
    archive_path: &Path,
    password: Option<&SecretString>,
    pqc_private_key_pem: Option<&SecretString>,
    cancel: &CancellationToken,
) -> Result<GfnVerifyReport, GfnError> {
    let (resolved, _tmp) = resolve_archive_source(archive_path)?;
    let (header, footer) = read_gfn_header_and_footer(&resolved)?;
    let encrypted = (header.flags & FLAG_ENCRYPTED) != 0;
    let external_pqc = (header.flags & FLAG_EXTERNAL_PQC_KEY) != 0;
    let mut file = File::open(&resolved)?;
    let sec = read_security_block(&mut file, &header)?;
    let keys = unlock_archive_keys(&header, sec.as_ref(), password, pqc_private_key_pem)?;
    let manifest = read_and_decode_manifest(&mut file, &header, keys.as_ref())?;
    verify_entries_metadata_digests(&manifest, header.version)?;

    let mut diagnostics = Vec::new();
    for rec in &manifest.chunks {
        cancel.check()?;
        read_and_decode_chunk(
            &mut file,
            &header,
            rec,
            keys.as_ref(),
            manifest.dictionary.as_deref(),
        )?;
    }

    let mut nist_pqc_verified = false;
    let mut merkle_root_hex = None;
    let pqc_suite;

    match (&keys, &sec) {
        (Some(ArchiveKeys::V2(k2)), Some(sec_block)) => {
            verify_v2_security_seal(&mut file, &header, &footer, &manifest, sec_block, k2)?;
            nist_pqc_verified = true;
            merkle_root_hex = Some(blake3::Hash::from(sec_block.merkle_root).to_hex().to_string());
            pqc_suite = "NIST FIPS 203 ML-KEM-1024 + FIPS 204 ML-DSA-87 + FIPS 202 HMAC-SHA3-512".into();
            diagnostics.push(format!(
                "GFN v2 NIST PQC Vault PASS: ML-KEM-1024 + ML-DSA-87 signature, HMAC-SHA3-512, Merkle root, {} chunk(s), and {} entry metadata digests verified.",
                manifest.chunks.len(),
                manifest.entries.len()
            ));
        }
        (Some(ArchiveKeys::V1(k1)), _) => {
            let stream_digest = hash_archive_body_stream(&mut file, &header)?;
            let mut keyed = blake3::Hasher::new_keyed(&k1.mac_key);
            keyed.update(&header.archive_uuid);
            keyed.update(&header.manifest_offset.to_le_bytes());
            keyed.update(&header.manifest_len.to_le_bytes());
            keyed.update(&stream_digest);
            if *keyed.finalize().as_bytes() != footer.archive_mac {
                return Err(GfnError::IntegrityFailed(
                    "archive-wide MAC mismatch".into(),
                ));
            }
            pqc_suite = "Legacy GFN v1 AEAD".into();
            diagnostics.push(format!(
                "GFN v1 Legacy Archive PASS: All {} chunks, manifest AEAD tag, and archive MAC verified cleanly.",
                manifest.chunks.len()
            ));
        }
        (None, _) => {
            let stream_digest = hash_archive_body_stream(&mut file, &header)?;
            if stream_digest != footer.archive_mac {
                return Err(GfnError::IntegrityFailed(
                    "unencrypted archive BLAKE3 stream checksum mismatch".into(),
                ));
            }
            let mr = compute_archive_merkle_root(&manifest.chunks, &manifest.entries);
            merkle_root_hex = Some(blake3::Hash::from(mr).to_hex().to_string());
            pqc_suite = "Unencrypted (BLAKE3 Merkle Verified)".into();
            diagnostics.push(format!(
                "Unencrypted GFN v{} PASS: All {} chunks, Merkle root, and metadata digests verified cleanly.",
                header.version,
                manifest.chunks.len()
            ));
        }
        _ => {
            return Err(GfnError::IntegrityFailed(
                "inconsistent GFN security envelope state".into(),
            ));
        }
    }

    Ok(GfnVerifyReport {
        valid: true,
        version: header.version,
        encrypted,
        cipher: header.cipher,
        entry_count: manifest.entries.len(),
        chunk_count: manifest.chunks.len(),
        total_uncompressed_bytes: footer.total_uncompressed_bytes,
        nist_pqc_verified,
        external_pqc_key_required: external_pqc,
        pqc_suite,
        merkle_root_hex,
        metadata_verified: true,
        diagnostics,
    })
}

/// Safely re-encrypts an existing GFN v1 or v2 archive into a freshly sealed GFN v2 NIST PQC
/// (`ML-KEM-1024` + `ML-DSA-87`) archive in memory without touching plaintext temp files on disk.
pub fn change_gfn_password(
    archive_path: &Path,
    old_password: Option<&SecretString>,
    new_password: &SecretString,
    new_cipher: GfnCipher,
    new_kdf: KdfConfig,
) -> Result<(), GfnError> {
    change_gfn_credentials(
        archive_path,
        old_password,
        None,
        Some(new_password),
        None,
        new_cipher,
        new_kdf,
    )
}

pub fn change_gfn_credentials(
    archive_path: &Path,
    old_password: Option<&SecretString>,
    old_pqc_private_key_pem: Option<&SecretString>,
    new_password: Option<&SecretString>,
    new_pqc_public_key_pem: Option<&str>,
    new_cipher: GfnCipher,
    new_kdf: KdfConfig,
) -> Result<(), GfnError> {
    let has_new_pw = new_password.is_some_and(|p| !p.is_empty());
    let has_new_ext_pqc = new_pqc_public_key_pem.is_some_and(|s| !s.trim().is_empty());
    if new_cipher == GfnCipher::None || (!has_new_pw && !has_new_ext_pqc) {
        return Err(GfnError::PasswordRequired);
    }

    let (old_header, old_footer) = read_gfn_header_and_footer(archive_path)?;
    let mut src = File::open(archive_path)?;
    let old_sec = read_security_block(&mut src, &old_header)?;
    let old_keys = unlock_archive_keys(
        &old_header,
        old_sec.as_ref(),
        old_password,
        old_pqc_private_key_pem,
    )?;
    let mut manifest = read_and_decode_manifest(&mut src, &old_header, old_keys.as_ref())?;

    for e in &mut manifest.entries {
        if e.metadata_blake3 == [0u8; 32] {
            e.metadata_blake3 = compute_metadata_blake3(&e.metadata);
        }
    }

    let new_salt = random_bytes::<32>();
    let pw_master = if has_new_pw {
        Some(derive_argon2id_master(
            new_password.unwrap(),
            &new_salt,
            new_kdf,
        )?)
    } else {
        None
    };

    let (dsa_pk, dsa_sk) = ml_dsa_87::KG::try_keygen()
        .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
    let signing_public_key = dsa_pk.into_bytes().to_vec();

    let (kem_ssk_bytes, kem_key_fingerprint, ml_kem_1024_ciphertext, wrapped_kem_seed) =
        if let Some(ext_pem) = new_pqc_public_key_pem.filter(|s| !s.trim().is_empty()) {
            let (rec_ek, _rec_dsa_pk, fp) = parse_pqc_public_pem(ext_pem)?;
            let (ssk, ct) = rec_ek
                .try_encaps()
                .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
            (
                Zeroizing::new(ssk.into_bytes()),
                fp,
                ct.into_bytes().to_vec(),
                Vec::new(),
            )
        } else {
            let pm = pw_master.as_ref().ok_or(GfnError::PasswordRequired)?;
            let d = Zeroizing::new(random_bytes::<32>());
            let z = Zeroizing::new(random_bytes::<32>());
            let (ek, _dk) = ml_kem_1024::KG::keygen_from_seed(*d, *z);
            let (ssk, ct) = ek
                .try_encaps()
                .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?;
            let fp = *blake3::hash(&ek.into_bytes()).as_bytes();
            let mut dz = Zeroizing::new([0u8; 64]);
            dz[..32].copy_from_slice(&*d);
            dz[32..64].copy_from_slice(&*z);
            let (k_wrap_aes, k_wrap_xchacha) = derive_seed_wrap_keys(pm, &new_salt)?;
            let wrap_nonce = random_bytes::<24>();
            let mut wrap_aad = Vec::with_capacity(38);
            wrap_aad.extend_from_slice(&old_header.archive_uuid);
            wrap_aad.extend_from_slice(b"GFN-v2-mlkem1024-seed");
            let enc_seed = encrypt_dual_cascade(
                &k_wrap_aes,
                &k_wrap_xchacha,
                &wrap_nonce,
                &wrap_aad,
                &*dz,
            )?;
            let mut wrapped = Vec::with_capacity(24 + enc_seed.len());
            wrapped.extend_from_slice(&wrap_nonce);
            wrapped.extend_from_slice(&enc_seed);
            (
                Zeroizing::new(ssk.into_bytes()),
                fp,
                ct.into_bytes().to_vec(),
                wrapped,
            )
        };

    let new_keys = derive_keys_v2(
        pw_master.as_deref(),
        &kem_ssk_bytes,
        &new_salt,
        &old_header.archive_uuid,
    )?;

    let mut atomic = AtomicFileWriter::create(archive_path)?;
    atomic.file_mut()?.write_all(&[0u8; GFN_HEADER_SIZE])?;

    let mut current_offset = GFN_HEADER_SIZE as u64;
    let mut archive_hasher = blake3::Hasher::new();

    for rec in &mut manifest.chunks {
        src.seek(SeekFrom::Start(rec.offset))?;
        let mut stored = vec![0u8; rec.stored_len as usize];
        src.read_exact(&mut stored)?;

        let compressed_payload = Zeroizing::new(match &old_keys {
            Some(ArchiveKeys::V1(k1)) => {
                let aad = build_chunk_aad(
                    &old_header.archive_uuid,
                    rec.chunk_index,
                    rec.uncompressed_len,
                    false,
                );
                decrypt_aead_single(old_header.cipher, &k1.chunk_key, &rec.nonce, &aad, &stored)?
            }
            Some(ArchiveKeys::V2(k2)) => {
                let aad = build_chunk_aad(
                    &old_header.archive_uuid,
                    rec.chunk_index,
                    rec.uncompressed_len,
                    false,
                );
                decrypt_chunk_v2(
                    old_header.cipher,
                    k2,
                    &old_header.archive_uuid,
                    rec.chunk_index,
                    &rec.nonce,
                    &aad,
                    &stored,
                )?
            }
            None => stored,
        });

        let new_nonce = random_bytes::<24>();
        let new_aad = build_chunk_aad(
            &old_header.archive_uuid,
            rec.chunk_index,
            rec.uncompressed_len,
            false,
        );
        let new_stored = encrypt_chunk_v2(
            new_cipher,
            &new_keys,
            &old_header.archive_uuid,
            rec.chunk_index,
            &new_nonce,
            &new_aad,
            &compressed_payload,
        )?;
        let ct_hash = *blake3::hash(&new_stored).as_bytes();
        atomic.file_mut()?.write_all(&new_stored)?;
        archive_hasher.update(&new_stored);
        rec.offset = current_offset;
        rec.stored_len = new_stored.len() as u64;
        rec.nonce = new_nonce;
        rec.ciphertext_blake3 = ct_hash;
        current_offset += new_stored.len() as u64;
    }

    let merkle_root = compute_archive_merkle_root(&manifest.chunks, &manifest.entries);
    let manifest_raw = serialize_manifest_v2(&manifest)?;
    let manifest_comp = Zeroizing::new(compress_bytes(
        &manifest_raw,
        CompressionAlgorithm::Zstd,
        19,
        1,
        None,
    )?);
    let m_nonce = random_bytes::<24>();
    let m_enc = match new_cipher {
        GfnCipher::CascadeNistPqc => encrypt_dual_cascade(
            &new_keys.manifest_aes_key,
            &new_keys.manifest_xchacha_key,
            &m_nonce,
            &old_header.archive_uuid,
            &manifest_comp,
        )?,
        GfnCipher::XChaCha20Poly1305 => encrypt_aead_single(
            new_cipher,
            &new_keys.manifest_xchacha_key,
            &m_nonce,
            &old_header.archive_uuid,
            &manifest_comp,
        )?,
        GfnCipher::Aes256Gcm => encrypt_aead_single(
            new_cipher,
            &new_keys.manifest_aes_key,
            &m_nonce,
            &old_header.archive_uuid,
            &manifest_comp,
        )?,
        GfnCipher::None => unreachable!(),
    };
    let mut m_blob = Vec::with_capacity(24 + m_enc.len());
    m_blob.extend_from_slice(&m_nonce);
    m_blob.extend_from_slice(&m_enc);

    let manifest_offset = current_offset;
    let manifest_len = m_blob.len() as u64;
    atomic.file_mut()?.write_all(&m_blob)?;
    archive_hasher.update(&m_blob);
    let stream_digest = *archive_hasher.finalize().as_bytes();

    let sha3_512_mac = compute_sha3_512_mac(
        &new_keys.sha3_mac_key,
        &old_header.archive_uuid,
        manifest_offset,
        manifest_len,
        &merkle_root,
        &stream_digest,
        &signing_public_key,
    )?;
    let sig_payload = build_pqc_dsa_payload(
        &old_header.archive_uuid,
        &merkle_root,
        &sha3_512_mac,
        old_footer.total_uncompressed_bytes,
    );
    let ml_dsa_87_signature = dsa_sk
        .try_sign(&sig_payload, PQC_DSA_ARCHIVE_CTX)
        .map_err(|e| GfnError::InvalidPqcKey(e.to_string()))?
        .to_vec();

    let sec_block = GfnSecurityBlock {
        signing_public_key,
        kem_key_fingerprint,
        ml_kem_1024_ciphertext,
        wrapped_kem_seed,
        password_mixed: has_new_pw,
        merkle_root,
        sha3_512_mac,
        ml_dsa_87_signature,
    };
    write_security_block(atomic.file_mut()?, &sec_block)?;

    let mut keyed = blake3::Hasher::new_keyed(&new_keys.mac_key);
    keyed.update(&old_header.archive_uuid);
    keyed.update(&manifest_offset.to_le_bytes());
    keyed.update(&manifest_len.to_le_bytes());
    keyed.update(&merkle_root);
    keyed.update(&stream_digest);
    let archive_mac = *keyed.finalize().as_bytes();

    let mut new_flags = old_header.flags | FLAG_ENCRYPTED | FLAG_NIST_PQC | FLAG_BINARY_MANIFEST;
    new_flags &= !FLAG_MULTIVOLUME;
    if has_new_ext_pqc {
        new_flags |= FLAG_EXTERNAL_PQC_KEY;
    } else {
        new_flags &= !FLAG_EXTERNAL_PQC_KEY;
    }
    let new_header = GfnHeader {
        version: GFN_FORMAT_VERSION,
        flags: new_flags,
        compression_id: old_header.compression_id,
        cipher: new_cipher,
        kdf_id: 3,
        archive_uuid: old_header.archive_uuid,
        volume_index: 0,
        volume_count: 1,
        kdf_memory_kib: new_kdf.memory_kib,
        kdf_iterations: new_kdf.iterations,
        kdf_parallelism: new_kdf.parallelism,
        master_salt: new_salt,
        manifest_offset,
        manifest_len,
        header_blake3_mac: [0u8; 32],
    };
    let header_bytes = encode_header(&new_header);
    let footer_bytes = encode_footer(&GfnFooter {
        chunk_count: old_footer.chunk_count,
        total_uncompressed_bytes: old_footer.total_uncompressed_bytes,
        manifest_offset,
        manifest_len,
        archive_mac,
    });

    {
        let f = atomic.file_mut()?;
        f.write_all(&footer_bytes)?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(&header_bytes)?;
    }
    atomic.commit()?;
    Ok(())
}

pub fn diagnose_damaged_gfn(path: &Path) -> Vec<String> {
    let mut diags = Vec::new();
    let Ok(meta) = fs::metadata(path) else {
        return vec!["File could not be opened or does not exist.".into()];
    };
    diags.push(format!("File size on disk: {} bytes", meta.len()));
    if meta.len() < (GFN_HEADER_SIZE + GFN_FOOTER_SIZE) as u64 {
        diags.push(
            "CRITICAL: File is truncated below minimum GFN header+footer size (196 bytes).".into(),
        );
        return diags;
    }
    match read_gfn_header_and_footer(path) {
        Ok((h, f)) => {
            let pqc_mode = if (h.flags & FLAG_EXTERNAL_PQC_KEY) != 0 {
                "NIST PQC 2FA External Keyfile (ML-KEM-1024 + ML-DSA-87)"
            } else if (h.flags & FLAG_NIST_PQC) != 0 {
                "NIST PQC Embedded (FIPS 203 ML-KEM-1024 + FIPS 204 ML-DSA-87)"
            } else {
                "Legacy v1"
            };
            diags.push(format!(
                "Header OK: GFN v{}, cipher={:?}, security={}, chunks={}, uncompressed={} bytes",
                h.version, h.cipher, pqc_mode, f.chunk_count, f.total_uncompressed_bytes
            ));
            let expected_min = h.manifest_offset + h.manifest_len + GFN_FOOTER_SIZE as u64;
            if meta.len() < expected_min {
                diags.push(format!(
                    "CRITICAL: Truncated payload. Expected >= {expected_min} bytes, got {}.",
                    meta.len()
                ));
            } else {
                diags.push("Container framing and footer magic (!NFG) intact.".into());
            }
            if (h.flags & FLAG_NIST_PQC) != 0 {
                if let Ok(mut file) = File::open(path) {
                    match read_security_block(&mut file, &h) {
                        Ok(Some(sb)) => {
                            diags.push(format!(
                                "GSEC NIST PQC Envelope intact (ML-KEM-1024 CT: {} B, ML-DSA-87 Sig: {} B, Merkle: {}).",
                                sb.ml_kem_1024_ciphertext.len(),
                                sb.ml_dsa_87_signature.len(),
                                &blake3::Hash::from(sb.merkle_root).to_hex()[..16]
                            ));
                        }
                        Ok(None) => diags.push("WARNING: Expected GSEC PQC block missing.".into()),
                        Err(e) => diags.push(format!("SECURITY BLOCK ERROR: {e}")),
                    }
                }
            }
        }
        Err(e) => diags.push(format!("STRUCTURE ERROR: {e}")),
    }
    diags
}

fn read_full_chunk<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<usize, std::io::Error> {
    let mut total = 0;
    while total < buf.len() {
        let n = r.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

fn chrono_now_iso() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("unix:{now}")
}

#[allow(dead_code)]
fn _wipe_slice(s: &mut [u8]) {
    s.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_opts(cipher: GfnCipher, pw: Option<&str>) -> GfnCreateOptions {
        let mut o = GfnCreateOptions::default();
        o.cipher = cipher;
        o.password = pw.map(SecretString::new);
        o.kdf = KdfConfig::fast_test();
        o
    }

    #[test]
    fn nist_pqc_selftest_and_ephemeral_session_vault_work() {
        let rep = run_nist_pqc_selftest().unwrap();
        assert!(rep.passed);
        assert_eq!(rep.kem_public_key_bytes, 1568);
        assert_eq!(rep.kem_ciphertext_bytes, 1568);
        assert_eq!(rep.dsa_public_key_bytes, 2592);
        assert_eq!(rep.dsa_signature_bytes, 4627);

        let key = establish_ephemeral_pqc_session_key().unwrap();
        let draft = b"Confidential autosave draft protected by ML-KEM-1024 session key.";
        let enc = encrypt_session_blob(&key, draft).unwrap();
        assert!(!enc.windows(12).any(|w| w == b"Confidential"));
        let dec = decrypt_session_blob(&key, &enc).unwrap();
        assert_eq!(dec, draft);
    }

    #[test]
    fn detached_ml_dsa_87_file_signature_verifies_and_detects_tamper() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("release_artifact.bin");
        let sig = dir.path().join("release_artifact.bin.pqc.sig");
        fs::write(&file, b"Multi Rar official binary payload v2.0").unwrap();

        let kp = generate_nist_pqc_keypair_pem().unwrap();
        let priv_pem = SecretString::new(kp.private_key_pem);
        let info = sign_file_detached_pqc(&file, &priv_pem, &sig).unwrap();
        assert_eq!(info.signature_bytes, 4627);

        let ok = verify_file_detached_pqc(&file, &sig).unwrap();
        assert!(ok.valid);

        // Tamper 1 byte of the file -> must immediately fail verification
        fs::write(&file, b"Multi Rar official binary payload v2.1").unwrap();
        let tampered = verify_file_detached_pqc(&file, &sig).unwrap();
        assert!(!tampered.valid);
    }

    #[test]
    fn gfn_v2_nist_pqc_cascade_xchacha_and_aes_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("payload");
        fs::create_dir_all(src_dir.join("nested/unicode_📁")).unwrap();
        let file_a = src_dir.join("hello.txt");
        let file_b = src_dir.join("nested/unicode_📁/data_日本語.json");
        fs::write(&file_a, b"Multi Rar GFN v2 NIST PQC ML-KEM-1024 + ML-DSA-87! ".repeat(80)).unwrap();
        fs::write(&file_b, br#"{"project":"Multi Rar","format":"GFN v2 NIST PQC"}"#).unwrap();

        for cipher in [
            GfnCipher::CascadeNistPqc,
            GfnCipher::XChaCha20Poly1305,
            GfnCipher::Aes256Gcm,
        ] {
            let arc = dir.path().join(format!("test_{cipher:?}.gfn"));
            let pw = SecretString::new("CorrectHorseBatteryStaple!");
            let cancel = CancellationToken::new();
            let stats = create_gfn_archive(
                &[src_dir.clone()],
                &arc,
                &test_opts(cipher, Some("CorrectHorseBatteryStaple!")),
                &cancel,
                None,
            )
            .unwrap();
            assert!(stats.compressed_bytes > 0);

            // Wrong password must fail
            let wrong = SecretString::new("WrongPassword");
            assert!(matches!(
                open_gfn_manifest(&arc, Some(&wrong)),
                Err(GfnError::AuthFailed)
            ));

            // Header must NOT leak filenames in plaintext
            let raw = fs::read(&arc).unwrap();
            assert!(!raw.windows(9).any(|w| w == b"hello.txt"));

            // Verify NIST FIPS 203/204 + Merkle root + metadata_blake3
            let v = verify_gfn_archive(&arc, Some(&pw), &cancel).unwrap();
            assert!(v.valid);
            assert_eq!(v.version, 2);
            assert!(v.nist_pqc_verified);
            assert!(v.metadata_verified);
            assert!(v.merkle_root_hex.is_some());
            assert_eq!(v.entry_count, 5);

            // Extract and verify contents
            let out = dir.path().join(format!("out_{cipher:?}"));
            let ex = extract_gfn_archive(
                &arc,
                &out,
                Some(&pw),
                None,
                1024 * 1024 * 100,
                &cancel,
                None,
            )
            .unwrap();
            assert_eq!(ex.files_extracted, 2);
            assert_eq!(
                fs::read(out.join("payload/hello.txt")).unwrap(),
                fs::read(&file_a).unwrap()
            );
            assert_eq!(
                fs::read(out.join("payload/nested/unicode_📁/data_日本語.json")).unwrap(),
                fs::read(&file_b).unwrap()
            );
        }
    }

    #[test]
    fn gfn_v2_external_nist_pqc_two_factor_enforces_both_key_and_password() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("vault_secret.txt");
        fs::write(&src, b"Top-secret NIST ML-KEM-1024 2FA payload. ".repeat(60)).unwrap();

        let kp = generate_nist_pqc_keypair_pem().unwrap();
        let arc = dir.path().join("dual_factor_pqc.gfn");
        let mut opts = test_opts(GfnCipher::CascadeNistPqc, Some("VaultPass#99"));
        opts.pqc_public_key_pem = Some(kp.public_key_pem.clone());
        let cancel = CancellationToken::new();

        create_gfn_archive(&[src.clone()], &arc, &opts, &cancel, None).unwrap();

        let pw = SecretString::new("VaultPass#99");
        let priv_pem = SecretString::new(kp.private_key_pem);

        // Password alone WITHOUT PQC private key must fail with PqcPrivateKeyRequired
        assert!(matches!(
            open_gfn_manifest_with_key(&arc, Some(&pw), None),
            Err(GfnError::PqcPrivateKeyRequired)
        ));

        // PQC private key with WRONG password must fail
        let wrong_pw = SecretString::new("WrongPass");
        assert!(open_gfn_manifest_with_key(&arc, Some(&wrong_pw), Some(&priv_pem)).is_err());

        // BOTH password AND NIST PQC private key succeed and verify ML-DSA-87 + Merkle
        let rep = verify_gfn_archive_with_key(&arc, Some(&pw), Some(&priv_pem), &cancel).unwrap();
        assert!(rep.valid);
        assert!(rep.nist_pqc_verified);
        assert!(rep.external_pqc_key_required);

        let out = dir.path().join("ext_pqc_2fa");
        extract_gfn_archive_with_key(
            &arc,
            &out,
            Some(&pw),
            Some(&priv_pem),
            None,
            10 * 1024 * 1024,
            &cancel,
            None,
        )
        .unwrap();
        assert_eq!(fs::read(out.join("vault_secret.txt")).unwrap(), fs::read(&src).unwrap());
    }

    #[test]
    fn tampered_and_truncated_gfn_v2_pqc_archives_are_detected() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("doc.txt");
        fs::write(&src, b"Sensitive PQC archive data repeated. ".repeat(40)).unwrap();
        let arc = dir.path().join("tamper.gfn");
        let pw = SecretString::new("StrongPass#2026");
        let cancel = CancellationToken::new();
        create_gfn_archive(
            &[src],
            &arc,
            &test_opts(GfnCipher::CascadeNistPqc, Some("StrongPass#2026")),
            &cancel,
            None,
        )
        .unwrap();

        // Tamper a byte in the encrypted chunk region
        let tampered = dir.path().join("tampered.gfn");
        let mut bytes = fs::read(&arc).unwrap();
        bytes[GFN_HEADER_SIZE + 10] ^= 0xFF;
        fs::write(&tampered, &bytes).unwrap();
        assert!(verify_gfn_archive(&tampered, Some(&pw), &cancel).is_err());

        // Tamper a byte inside the compressed GSEC ML-DSA-87 security block
        let mut sig_tampered = fs::read(&arc).unwrap();
        let idx = sig_tampered.len() - GFN_FOOTER_SIZE - 24;
        sig_tampered[idx] ^= 0x01;
        let sig_path = dir.path().join("sig_tampered.gfn");
        fs::write(&sig_path, &sig_tampered).unwrap();
        assert!(verify_gfn_archive(&sig_path, Some(&pw), &cancel).is_err());

        // Truncate archive
        let truncated = dir.path().join("truncated.gfn");
        fs::write(&truncated, &bytes[..bytes.len() - 40]).unwrap();
        assert!(verify_gfn_archive(&truncated, Some(&pw), &cancel).is_err());
        let diags = diagnose_damaged_gfn(&truncated);
        assert!(diags
            .iter()
            .any(|d| d.contains("CRITICAL") || d.contains("ERROR")));
    }

    #[test]
    fn gfn_v2_pqc_is_compact_and_preserves_directory_and_file_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("compact_corpus");
        fs::create_dir_all(folder.join("sub")).unwrap();
        let shared_boilerplate = "\
// Multi Rar Quantum-Resilient Archive Test Fixture Module\n\
use std::collections::{BTreeMap, HashMap};\n\
pub struct TelemetryFrame { pub seq: u64, pub delta_ns: i64, pub checksum: [u8; 32], pub label: String }\n\
impl TelemetryFrame {\n\
    pub fn normalize(&mut self, bias: i64) -> u64 {\n\
        self.delta_ns = self.delta_ns.saturating_sub(bias);\n\
        let mut acc = self.seq ^ (self.delta_ns as u64);\n\
        for (idx, b) in self.checksum.iter().enumerate() {\n\
            acc = acc.rotate_left(7) ^ ((*b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15 ^ idx as u64));\n\
        }\n\
        acc\n\
    }\n\
}\n\
pub fn dispatch_batch(entries: &[TelemetryFrame], filter: &str) -> BTreeMap<String, Vec<u64>> {\n\
    let mut grouped: BTreeMap<String, Vec<u64>> = BTreeMap::new();\n\
    for item in entries {\n\
        if item.label.contains(filter) {\n\
            grouped.entry(item.label.clone()).or_default().push(item.seq);\n\
        }\n\
    }\n\
    grouped\n\
}\n\
pub fn merge_counters(a: &HashMap<String, u64>, b: &HashMap<String, u64>) -> HashMap<String, u64> {\n\
    let mut out = a.clone();\n\
    for (k, v) in b { *out.entry(k.clone()).or_insert(0) += *v; }\n\
    out\n\
}\n";
        for i in 0..45 {
            let mut content = format!("// Module index {i:02} — generated realistic source corpus\n");
            content.push_str(shared_boilerplate);
            for j in 0..18 {
                content.push_str(&format!(
                    "pub fn module_{i:02}_step_{j:02}(x: u64, salt: u64) -> u64 {{ (x.wrapping_mul({}u64) ^ salt).rotate_right({}) }}\n",
                    6364136223846793005u64.wrapping_add((i * 97 + j * 13) as u64),
                    ((i + j) % 31) + 1
                ));
            }
            fs::write(folder.join(format!("sub/mod_{i:02}.rs")), content).unwrap();
        }

        let gfn_arc = dir.path().join("compact_pqc.gfn");
        let zip_arc = dir.path().join("compare.zip");
        let cancel = CancellationToken::new();
        let opts = test_opts(GfnCipher::CascadeNistPqc, Some("CompactPass#1"));
        let gfn_stats = create_gfn_archive(&[folder.clone()], &gfn_arc, &opts, &cancel, None).unwrap();
        let zip_stats = multirar_compress::create_standard_archive(
            &[folder.clone()],
            &zip_arc,
            multirar_compress::StandardArchiveFormat::Zip,
            6,
            &cancel,
            None,
        )
        .unwrap();

        // Even WITH full NIST FIPS 203 ML-KEM-1024 + FIPS 204 ML-DSA-87 + Dual-AEAD Cascade,
        // solid GFN v2 with compact GFM2 manifest must be MORE compact than standard ZIP!
        assert!(
            gfn_stats.compressed_bytes < zip_stats.compressed_bytes,
            "expected GFN v2 PQC ({} B) to be smaller than ZIP ({} B)",
            gfn_stats.compressed_bytes,
            zip_stats.compressed_bytes
        );

        let out = dir.path().join("ext_compact");
        let sum = extract_gfn_archive(
            &gfn_arc,
            &out,
            Some(&SecretString::new("CompactPass#1")),
            None,
            50 * 1024 * 1024,
            &cancel,
            None,
        )
        .unwrap();
        assert_eq!(sum.files_extracted, 45);
        assert!(sum.dirs_created >= 2);
        for (p, rep) in &sum.metadata_reports {
            assert!(
                rep.unpreserved_fields.is_empty(),
                "unexpected unpreserved metadata for {p}: {:?}",
                rep.unpreserved_fields
            );
        }
    }

    #[test]
    fn change_password_and_multivolume_work() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("big.bin");
        let mut data = Vec::with_capacity(200_000);
        for i in 0..200_000u32 {
            data.push((i.wrapping_mul(31) ^ (i >> 3)) as u8);
        }
        fs::write(&src, &data).unwrap();

        let arc = dir.path().join("multi.gfn");
        let mut opts = test_opts(GfnCipher::CascadeNistPqc, Some("OldPass1"));
        opts.compression.split_volume_bytes = Some(70_000);
        let cancel = CancellationToken::new();
        let stats = create_gfn_archive(&[src], &arc, &opts, &cancel, None).unwrap();
        assert!(stats.output_paths.len() >= 2);

        let vol1 = PathBuf::from(&stats.output_paths[0]);
        let ext_dir = dir.path().join("ext_mv");
        extract_gfn_archive(
            &vol1,
            &ext_dir,
            Some(&SecretString::new("OldPass1")),
            None,
            10 * 1024 * 1024,
            &cancel,
            None,
        )
        .unwrap();
        assert_eq!(fs::read(ext_dir.join("big.bin")).unwrap(), data);

        change_gfn_password(
            &arc,
            Some(&SecretString::new("OldPass1")),
            &SecretString::new("NewPass2"),
            GfnCipher::CascadeNistPqc,
            KdfConfig::fast_test(),
        )
        .unwrap();

        assert!(verify_gfn_archive(&arc, Some(&SecretString::new("OldPass1")), &cancel).is_err());
        let rep = verify_gfn_archive(&arc, Some(&SecretString::new("NewPass2")), &cancel).unwrap();
        assert!(rep.valid && rep.nist_pqc_verified);
    }
}
