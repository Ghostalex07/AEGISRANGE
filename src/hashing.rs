use crate::jsonl::{JsonlLimits, Terminator};

pub const HASH_ALGORITHM: &str = "blake3-256";
pub const HASH_CONTRACT: &str = "aegis.raw.v1";
pub const STORE_SCHEMA_VERSION: &str = "aegis.store/v1";
pub const SOURCE_CONTRACT: &str = "aegis.source.v1";
pub const JSON_DEPTH_CONTRACT: &str = "json-depth-containers-127";

const DOMAIN_PAYLOAD: &[u8] = b"aegis.raw.payload.v1\0";
const DOMAIN_RECORD: &[u8] = b"aegis.raw.evidence.v1\0";
const DOMAIN_PREFIX: &[u8] = b"aegis.raw.prefix.v1\0";
const DOMAIN_SOURCE: &[u8] = b"aegis.raw.source.v1\0";
const DOMAIN_CONFIG: &[u8] = b"aegis.config.v1\0";
const DOMAIN_INGESTION: &[u8] = b"aegis.ingestion.v1\0";

fn prefixed_hex(hash: &blake3::Hash) -> String {
    format!("blake3:{}", hash.to_hex())
}

fn update_length_prefixed(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

/// BLAKE3-256 over the exact payload bytes, with a versioned domain.
pub fn payload_hash(payload: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_PAYLOAD);
    hasher.update(payload);
    prefixed_hex(&hasher.finalize())
}

/// BLAKE3-256 over length-prefixed payload bytes plus the framing terminator.
pub fn record_hash(payload: &[u8], terminator: Terminator) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_RECORD);
    hasher.update(&(payload.len() as u64).to_be_bytes());
    hasher.update(payload);
    hasher.update(&[terminator.code()]);
    prefixed_hex(&hasher.finalize())
}

/// BLAKE3-256 over an exact raw byte prefix.
pub fn prefix_hash(bytes: &[u8]) -> String {
    let mut hasher = PrefixHasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

/// BLAKE3-256 over a complete dataset version, with its own versioned domain.
pub fn source_hash(bytes: &[u8]) -> String {
    let mut hasher = SourceHasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

/// Incremental full-source identity hasher used before and during ingestion.
#[derive(Clone)]
pub struct SourceHasher {
    inner: blake3::Hasher,
}

impl SourceHasher {
    pub fn new() -> Self {
        let mut inner = blake3::Hasher::new();
        inner.update(DOMAIN_SOURCE);
        Self { inner }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.inner.update(bytes);
    }

    pub fn finalize(&self) -> String {
        prefixed_hex(&self.inner.finalize())
    }
}

impl Default for SourceHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Incremental prefix hasher used for checkpointing and resume verification.
#[derive(Clone)]
pub struct PrefixHasher {
    inner: blake3::Hasher,
}

impl PrefixHasher {
    pub fn new() -> Self {
        let mut inner = blake3::Hasher::new();
        inner.update(DOMAIN_PREFIX);
        Self { inner }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.inner.update(bytes);
    }

    pub fn finalize(&self) -> String {
        prefixed_hex(&self.inner.finalize())
    }
}

impl Default for PrefixHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Deterministic semantic configuration fingerprint. `read_buffer_bytes` is
/// deliberately excluded because it does not change stored evidence.
pub fn config_fingerprint(limits: &JsonlLimits) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_CONFIG);
    hasher.update(&limits.max_file_bytes.to_be_bytes());
    hasher.update(&limits.max_record_bytes.to_be_bytes());
    hasher.update(&limits.max_records.to_be_bytes());
    update_length_prefixed(&mut hasher, STORE_SCHEMA_VERSION.as_bytes());
    update_length_prefixed(&mut hasher, HASH_CONTRACT.as_bytes());
    update_length_prefixed(&mut hasher, HASH_ALGORITHM.as_bytes());
    update_length_prefixed(&mut hasher, JSON_DEPTH_CONTRACT.as_bytes());
    prefixed_hex(&hasher.finalize())
}

/// Deterministic 128-bit ingestion identifier derived from the logical dataset
/// path and semantic configuration fingerprint.
pub fn ingestion_id(dataset_path: &str, config_fingerprint: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_INGESTION);
    update_length_prefixed(&mut hasher, dataset_path.as_bytes());
    update_length_prefixed(&mut hasher, config_fingerprint.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("ing_{}", &hex.as_str()[..32])
}
