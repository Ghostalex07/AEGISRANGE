use crate::jsonl::{JsonlLimits, Terminator};

pub const HASH_ALGORITHM: &str = "blake3-256";
pub const HASH_CONTRACT: &str = "aegis.raw.v1";
pub const STORE_SCHEMA_VERSION: &str = "aegis.store/v1";
pub const SOURCE_CONTRACT: &str = "aegis.source.v1";
pub const JSON_DEPTH_CONTRACT: &str = "json-depth-containers-127";
pub const REPLAY_CONTRACT: &str = "aegis.replay.v1";
pub const MANIFEST_CONTRACT: &str = "aegis.replay.manifest.v1";

const DOMAIN_PAYLOAD: &[u8] = b"aegis.raw.payload.v1\0";
const DOMAIN_RECORD: &[u8] = b"aegis.raw.evidence.v1\0";
const DOMAIN_PREFIX: &[u8] = b"aegis.raw.prefix.v1\0";
const DOMAIN_SOURCE: &[u8] = b"aegis.raw.source.v1\0";
const DOMAIN_CONFIG: &[u8] = b"aegis.config.v1\0";
const DOMAIN_INGESTION: &[u8] = b"aegis.ingestion.v1\0";
const DOMAIN_REPLAY_CONFIG: &[u8] = b"aegis.replay.config.v1\0";
const DOMAIN_MANIFEST_HASH: &[u8] = b"aegis.replay.manifest-hash.v1\0";
const DOMAIN_REPLAY_ID: &[u8] = b"aegis.replay.id.v1\0";
const DOMAIN_EXPERIMENT_DEFINITION_HASH: &[u8] = b"aegis.experiment.definition-hash.v1\0";
const DOMAIN_EXPERIMENT_ID: &[u8] = b"aegis.experiment.id.v1\0";
const DOMAIN_EXPERIMENT_SELECT: &[u8] = b"aegis.experiment.select.v1\0";
const DOMAIN_EXPERIMENT_STREAM: &[u8] = b"aegis.experiment.stream.v1\0";
const DOMAIN_EXPERIMENT_MANIFEST_HASH: &[u8] = b"aegis.experiment.manifest-hash.v1\0";
const DOMAIN_EXPERIMENT_RUN_ID: &[u8] = b"aegis.experiment.run-id.v1\0";
const DOMAIN_CAPTURE_BUNDLE_HASH: &[u8] = b"aegis.capture.bundle-hash.v1\0";
const DOMAIN_CAPTURE_BUNDLE_ID: &[u8] = b"aegis.capture.bundle-id.v1\0";
const DOMAIN_CAPTURE_PIPELINE_BUNDLE_HASH: &[u8] = b"aegis.capture.bundle-hash.v2\0";
const DOMAIN_CAPTURE_PIPELINE_BUNDLE_ID: &[u8] = b"aegis.capture.bundle-id.v2\0";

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

/// Fingerprint binding the exact-byte replay contract and its fixed mode.
pub fn replay_config_fingerprint() -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_REPLAY_CONFIG);
    update_length_prefixed(&mut hasher, REPLAY_CONTRACT.as_bytes());
    update_length_prefixed(&mut hasher, b"exact_bytes");
    prefixed_hex(&hasher.finalize())
}

/// Canonical manifest body hash, excluding `manifest_hash` and `replay_id`.
pub fn manifest_hash(canonical_body_bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_MANIFEST_HASH);
    hasher.update(canonical_body_bytes);
    prefixed_hex(&hasher.finalize())
}

/// Deterministic replay identifier derived from the manifest body hash string.
pub fn replay_id(manifest_hash_value: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_REPLAY_ID);
    update_length_prefixed(&mut hasher, manifest_hash_value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("rep_{}", &hex.as_str()[..32])
}

/// Canonical experiment-definition body hash, using the Phase 5 definition domain.
pub fn experiment_definition_hash(canonical_definition_bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_EXPERIMENT_DEFINITION_HASH);
    hasher.update(canonical_definition_bytes);
    prefixed_hex(&hasher.finalize())
}

/// Deterministic experiment identifier derived from the definition hash string.
pub fn experiment_id(definition_hash_value: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_EXPERIMENT_ID);
    update_length_prefixed(&mut hasher, definition_hash_value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("exp_{}", &hex.as_str()[..32])
}

/// Deterministic ranking key for seeded record selection in the experiment engine.
pub fn experiment_selector_rank(seed: u64, step_index: u64, working_index: u64) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_EXPERIMENT_SELECT);
    hasher.update(&seed.to_be_bytes());
    hasher.update(&step_index.to_be_bytes());
    hasher.update(&working_index.to_be_bytes());
    *hasher.finalize().as_bytes()
}

/// Incremental hash for a derived experiment stream using the Phase 5 stream domain.
#[derive(Clone)]
pub struct ExperimentStreamHasher {
    inner: blake3::Hasher,
}

impl ExperimentStreamHasher {
    pub fn new() -> Self {
        let mut inner = blake3::Hasher::new();
        inner.update(DOMAIN_EXPERIMENT_STREAM);
        Self { inner }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.inner.update(bytes);
    }

    pub fn finalize(&self) -> String {
        prefixed_hex(&self.inner.finalize())
    }
}

impl Default for ExperimentStreamHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Hash a complete derived stream using the Phase 5 stream domain.
pub fn experiment_stream_hash(bytes: &[u8]) -> String {
    let mut hasher = ExperimentStreamHasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

/// Hash canonical experiment manifest body bytes (excluding manifest_hash/run_id).
pub fn experiment_manifest_hash(canonical_body_bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_EXPERIMENT_MANIFEST_HASH);
    hasher.update(canonical_body_bytes);
    prefixed_hex(&hasher.finalize())
}

/// Deterministic run identifier derived from the full manifest hash string.
pub fn experiment_run_id(manifest_hash_value: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_EXPERIMENT_RUN_ID);
    update_length_prefixed(&mut hasher, manifest_hash_value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("run_{}", &hex.as_str()[..32])
}

/// Canonical capture-bundle body hash using the Phase 6.1 bundle hash domain.
pub fn capture_bundle_hash(canonical_body_bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_CAPTURE_BUNDLE_HASH);
    hasher.update(canonical_body_bytes);
    prefixed_hex(&hasher.finalize())
}

/// Deterministic capture bundle identifier derived from the bundle hash string.
pub fn capture_bundle_id(bundle_hash_value: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_CAPTURE_BUNDLE_ID);
    update_length_prefixed(&mut hasher, bundle_hash_value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("bnd_{}", &hex.as_str()[..32])
}

/// Canonical multi-stage capture-bundle body hash using the Phase 6.2 bundle hash domain.
pub fn capture_pipeline_bundle_hash(canonical_body_bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_CAPTURE_PIPELINE_BUNDLE_HASH);
    hasher.update(canonical_body_bytes);
    prefixed_hex(&hasher.finalize())
}

/// Deterministic multi-stage capture-bundle identifier derived from the bundle hash string.
pub fn capture_pipeline_bundle_id(bundle_hash_value: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_CAPTURE_PIPELINE_BUNDLE_ID);
    update_length_prefixed(&mut hasher, bundle_hash_value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("bnd_{}", &hex.as_str()[..32])
}

pub(crate) fn is_valid_blake3_hash(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("blake3:") else {
        return false;
    };
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

const DOMAIN_DETECTION_EXPERIMENT_HASH: &[u8] = b"aegis.detection.experiment-hash.v1\0";
const DOMAIN_DETECTION_EXPERIMENT_ID: &[u8] = b"aegis.detection.experiment-id.v1\0";
const DOMAIN_DETECTION_BACKEND_CONFIG: &[u8] = b"aegis.detection.backend-config.v1\0";
const DOMAIN_DETECTION_RULESET: &[u8] = b"aegis.detection.ruleset.v1\0";
const DOMAIN_DETECTION_INPUT: &[u8] = b"aegis.detection.input.v1\0";
const DOMAIN_DETECTION_OUTCOME_HASH: &[u8] = b"aegis.detection.outcome-hash.v1\0";
const DOMAIN_DETECTION_OUTCOME_ID: &[u8] = b"aegis.detection.outcome-id.v1\0";
const DOMAIN_DETECTION_BACKEND_EXECUTABLE: &[u8] = b"aegis.detection.backend-executable.v1\0";

pub fn detection_experiment_hash(canonical_body_bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_DETECTION_EXPERIMENT_HASH);
    hasher.update(canonical_body_bytes);
    prefixed_hex(&hasher.finalize())
}

pub fn detection_experiment_id(experiment_hash_value: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_DETECTION_EXPERIMENT_ID);
    update_length_prefixed(&mut hasher, experiment_hash_value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("det_{}", &hex.as_str()[..32])
}

pub fn detection_backend_config_hash(config_id: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_DETECTION_BACKEND_CONFIG);
    update_length_prefixed(&mut hasher, config_id.as_bytes());
    prefixed_hex(&hasher.finalize())
}

pub fn detection_ruleset_hash(bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_DETECTION_RULESET);
    hasher.update(bytes);
    prefixed_hex(&hasher.finalize())
}

pub struct DetectionInputHasher {
    inner: blake3::Hasher,
}

impl DetectionInputHasher {
    pub fn new() -> Self {
        let mut inner = blake3::Hasher::new();
        inner.update(DOMAIN_DETECTION_INPUT);
        Self { inner }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.inner.update(bytes);
    }

    pub fn finalize(self) -> String {
        prefixed_hex(&self.inner.finalize())
    }
}

impl Default for DetectionInputHasher {
    fn default() -> Self {
        Self::new()
    }
}

pub fn detection_outcome_hash(canonical_body_bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_DETECTION_OUTCOME_HASH);
    hasher.update(canonical_body_bytes);
    prefixed_hex(&hasher.finalize())
}

pub fn detection_outcome_id(outcome_hash_value: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_DETECTION_OUTCOME_ID);
    update_length_prefixed(&mut hasher, outcome_hash_value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest.to_hex();
    format!("out_{}", &hex.as_str()[..32])
}

pub fn detection_backend_executable_hash(bytes: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN_DETECTION_BACKEND_EXECUTABLE);
    hasher.update(bytes);
    prefixed_hex(&hasher.finalize())
}
