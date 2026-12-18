use crate::capture::CaptureError;
use crate::capture_pipeline::{
    CaptureDiagnosisReport, DetectionPipelineInfo, DetectionStageInfo, diagnose_capture_bundle,
    inspect_pipeline_for_detection,
};
use crate::experiment_contract::{JsonValue, canonicalize_json_value, parse_json_value};
use crate::experiment_verify::{equivalent_path, store_sidecars};
use crate::hashing::{
    DetectionInputHasher, detection_backend_config_hash, detection_backend_executable_hash,
    detection_experiment_hash, detection_experiment_id, detection_outcome_hash,
    detection_outcome_id, detection_ruleset_hash, is_valid_blake3_hash,
};
use crate::publication::AtomicNewFile;
use crate::reconstruct::Phase4Error;
use crate::replay::ReplaySource;
use crate::validation::{
    EXIT_DETECTION_EXECUTION_FAILED, EXIT_DETECTION_EXPERIMENT_INVALID,
    EXIT_DETECTION_OUTCOME_INVALID, EXIT_IO,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DETECTION_EXPERIMENT_CONTRACT: &str = "aegis.detection.experiment/v1";
pub const DETECTION_OUTCOME_CONTRACT: &str = "aegis.detection.outcome/v1";
pub const DETECTION_COMPARISON_REPORT_CONTRACT: &str = "aegis.detection.comparison-report/v1";
pub const DETECTION_BACKEND_NAME: &str = "zircolite";
pub const DETECTION_BACKEND_VERSION: &str = "4.11.0";
pub const DETECTION_BACKEND_CONFIG: &str = "zircolite-jsonl-native-sigma-v1";
pub const MAX_DETECTION_EXPERIMENT_BYTES: usize = 64 * 1024;
pub const MAX_DETECTION_RULESET_BYTES: usize = 1024 * 1024;
pub const MAX_DETECTION_OUTCOME_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_DETECTION_INPUT_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_DETECTION_OUTPUT_FILE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_DETECTION_PERFORMANCE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_DETECTION_BACKEND_OUTPUT_BYTES: usize = 1024 * 1024;
pub const MAX_DETECTION_RULES: usize = 1024;
pub const MAX_DETECTION_MATCHES: usize = 10_000;
pub const MAX_DETECTION_RECORDS: u64 = 100_000;
pub const MAX_DETECTION_EMPTY_LINES: u64 = 1_000_000;
pub const MAX_DETECTION_RULE_CHANGES: usize = 500;
pub const MAX_DETECTION_REPORT_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_DETECTION_TIMEOUT_SECONDS: u64 = 120;

const EXPERIMENT_FIELDS: &[&str] = &[
    "experiment_contract",
    "experiment_id",
    "pipeline_bundle",
    "pipeline_bundle_id",
    "pipeline_bundle_hash",
    "ruleset_file",
    "ruleset_hash",
    "backend_name",
    "backend_version",
    "backend_config",
];

const OUTCOME_FIELDS: &[&str] = &[
    "outcome_contract",
    "outcome_id",
    "status",
    "backend_name",
    "backend_version",
    "backend_config_hash",
    "backend_executable_hash",
    "backend_scan_status",
    "backend_exit_code",
    "experiment_id",
    "experiment_hash",
    "pipeline_bundle_id",
    "pipeline_bundle_hash",
    "ruleset_hash",
    "stage_id",
    "ingestion_id",
    "input_evidence_hash",
    "verification_level",
    "input_projection_hash",
    "input_projection_bytes",
    "record_count",
    "empty_line_count",
    "backend_reported_events",
    "matched_rule_count",
    "total_matches",
    "rule_error_count",
    "rules",
    "diagnostics",
    "limitations",
];

const DETECTION_LIMITATIONS: &[&str] = &[
    "Detection outcome manifests describe the external backend's observed output for the tested rule set and projected stage records; they do not prove detection correctness or absence of false negatives.",
    "Stage input projection emits each non-empty verified record payload followed by LF and omits empty-line frames; the exact capture evidence hash and projection hash are recorded separately.",
    "Correspondence uses only explicit opaque link keys from the pipeline bundle; ambiguity and missing links are never resolved by content or position.",
    "Coincident telemetry observations and detection-outcome changes are correlation, not causal attribution or incident proof.",
    "Backend version, executable hash and rule-set hashes are consistency identities, not signatures, provenance authentication or proof of trustworthiness.",
    "Zircolite is a trusted local executable selected by the operator; AEGISRANGE does not sandbox arbitrary backend processes.",
    "No raw event payloads, backend paths, logs or diagnostics are copied into manifests or comparison reports.",
];

#[derive(Debug)]
pub enum DetectionError {
    Io { message: String },
    PathConflict { message: String },
    ExperimentInvalid { message: String },
    ExecutionFailed { message: String },
    OutcomeInvalid { message: String },
    Evidence(Phase4Error),
    Capture(Box<CaptureError>),
}

impl DetectionError {
    fn io(message: impl Into<String>) -> Self {
        Self::Io {
            message: message.into(),
        }
    }
    fn conflict(message: impl Into<String>) -> Self {
        Self::PathConflict {
            message: message.into(),
        }
    }
    fn experiment(message: impl Into<String>) -> Self {
        Self::ExperimentInvalid {
            message: message.into(),
        }
    }
    fn execution(message: impl Into<String>) -> Self {
        Self::ExecutionFailed {
            message: message.into(),
        }
    }
    fn outcome(message: impl Into<String>) -> Self {
        Self::OutcomeInvalid {
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "DETECTION_IO_ERROR",
            Self::PathConflict { .. } => "DETECTION_PATH_CONFLICT",
            Self::ExperimentInvalid { .. } => "DETECTION_EXPERIMENT_INVALID",
            Self::ExecutionFailed { .. } => "DETECTION_EXECUTION_FAILED",
            Self::OutcomeInvalid { .. } => "DETECTION_OUTCOME_INVALID",
            Self::Evidence(error) => error.code(),
            Self::Capture(error) => error.code(),
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Io { .. } | Self::PathConflict { .. } => EXIT_IO,
            Self::ExperimentInvalid { .. } => EXIT_DETECTION_EXPERIMENT_INVALID,
            Self::ExecutionFailed { .. } => EXIT_DETECTION_EXECUTION_FAILED,
            Self::OutcomeInvalid { .. } => EXIT_DETECTION_OUTCOME_INVALID,
            Self::Evidence(error) => error.exit_code(),
            Self::Capture(error) => error.exit_code(),
        }
    }
}

impl std::fmt::Display for DetectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { message }
            | Self::PathConflict { message }
            | Self::ExperimentInvalid { message }
            | Self::ExecutionFailed { message }
            | Self::OutcomeInvalid { message } => formatter.write_str(message),
            Self::Evidence(error) => error.fmt(formatter),
            Self::Capture(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for DetectionError {}

impl From<Phase4Error> for DetectionError {
    fn from(error: Phase4Error) -> Self {
        Self::Evidence(error)
    }
}

impl From<CaptureError> for DetectionError {
    fn from(error: CaptureError) -> Self {
        Self::Capture(Box::new(error))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionStageSummary {
    pub stage_id: String,
    pub ingestion_id: String,
    pub verification_level: String,
    pub ingestion_state: String,
    pub input_evidence_hash: String,
    pub record_count: u64,
    pub empty_line_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionExperimentSummary {
    pub experiment_contract: String,
    pub status: String,
    pub experiment_id: String,
    pub experiment_hash: String,
    pub pipeline_id: String,
    pub pipeline_bundle_id: String,
    pub pipeline_bundle_hash: String,
    pub ruleset_hash: String,
    pub backend_name: String,
    pub backend_version: String,
    pub backend_config: String,
    pub backend_config_hash: String,
    pub stages: Vec<DetectionStageSummary>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionRuleOutcome {
    pub rule_id: String,
    pub match_count: u64,
    pub matched_record_indices: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionOutcome {
    pub outcome_contract: String,
    pub outcome_id: String,
    pub status: String,
    pub backend_name: String,
    pub backend_version: String,
    pub backend_config_hash: String,
    pub backend_executable_hash: String,
    pub backend_scan_status: String,
    pub backend_exit_code: i64,
    pub experiment_id: String,
    pub experiment_hash: String,
    pub pipeline_bundle_id: String,
    pub pipeline_bundle_hash: String,
    pub ruleset_hash: String,
    pub stage_id: String,
    pub ingestion_id: String,
    pub input_evidence_hash: String,
    pub verification_level: String,
    pub input_projection_hash: String,
    pub input_projection_bytes: u64,
    pub record_count: u64,
    pub empty_line_count: u64,
    pub backend_reported_events: Option<u64>,
    pub matched_rule_count: u64,
    pub total_matches: u64,
    pub rule_error_count: u64,
    pub rules: Vec<DetectionRuleOutcome>,
    pub diagnostics: Vec<String>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionComparisonStage {
    pub stage_id: String,
    pub outcome_id: String,
    pub status: String,
    pub matched_rule_count: u64,
    pub total_matches: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DetectionChangeSummary {
    pub boundary_count: u64,
    pub rule_change_entries: u64,
    pub changed_rule_boundaries: u64,
    pub preserved_matches: u64,
    pub lost_matches: u64,
    pub gained_matches: u64,
    pub lost_without_correspondence: u64,
    pub gained_without_correspondence: u64,
    pub ambiguous_correspondence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionRuleBoundaryChange {
    pub boundary_id: String,
    pub from_stage_id: String,
    pub to_stage_id: String,
    pub rule_id: String,
    pub from_match_count: u64,
    pub to_match_count: u64,
    pub preserved_matches: u64,
    pub lost_matches: u64,
    pub gained_matches: u64,
    pub lost_without_correspondence: u64,
    pub gained_without_correspondence: u64,
    pub ambiguous_correspondence: u64,
    pub changed: bool,
    pub telemetry_observation_codes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionBoundaryTelemetry {
    pub boundary_id: String,
    pub from_stage_id: String,
    pub to_stage_id: String,
    pub unexpected_change_observed: bool,
    pub unknown_evaluation_observed: bool,
    pub unsupported_evaluation_observed: bool,
    pub disappearance_observed: bool,
    pub appearance_without_continuity_observed: bool,
    pub ambiguity_observed: bool,
    pub duplication_observed: bool,
    pub earliest_observed_divergence_here: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionTelemetryContext {
    pub pipeline_id: String,
    pub earliest_observed_divergence_boundary_id: Option<String>,
    pub first_expected_boundary_id: Option<String>,
    pub first_unexpected_boundary_id: Option<String>,
    pub first_disappearance_boundary_id: Option<String>,
    pub first_duplication_boundary_id: Option<String>,
    pub first_ambiguity_boundary_id: Option<String>,
    pub first_unsupported_boundary_id: Option<String>,
    pub first_unevaluable_boundary_id: Option<String>,
    pub first_appearance_without_continuity_boundary_id: Option<String>,
    pub boundaries: Vec<DetectionBoundaryTelemetry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionComparisonReport {
    pub report_contract: String,
    pub status: String,
    pub experiment_id: String,
    pub experiment_hash: String,
    pub pipeline_id: String,
    pub pipeline_bundle_id: String,
    pub pipeline_bundle_hash: String,
    pub ruleset_hash: String,
    pub backend_name: String,
    pub backend_version: String,
    pub backend_config_hash: String,
    pub stages: Vec<DetectionComparisonStage>,
    pub summary: DetectionChangeSummary,
    pub rule_changes: Vec<DetectionRuleBoundaryChange>,
    pub rule_changes_truncated: bool,
    pub telemetry_context: DetectionTelemetryContext,
    pub limitations: Vec<String>,
}

struct LoadedExperiment {
    summary: DetectionExperimentSummary,
    pipeline: DetectionPipelineInfo,
    experiment_path: PathBuf,
    pipeline_path: PathBuf,
    ruleset_path: PathBuf,
    ruleset_bytes: Vec<u8>,
}

fn expect_object<'a>(
    value: &'a JsonValue,
    context: &str,
) -> Result<&'a BTreeMap<String, JsonValue>, DetectionError> {
    match value {
        JsonValue::Object(object) => Ok(object),
        _ => Err(DetectionError::experiment(format!(
            "{context} must be a JSON object"
        ))),
    }
}

fn reject_unknown(
    object: &BTreeMap<String, JsonValue>,
    allowed: &[&str],
    context: &str,
) -> Result<(), DetectionError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(DetectionError::experiment(format!(
                "unknown field in {context}: {}",
                bounded_text(key, 64)
            )));
        }
    }
    Ok(())
}

fn require_field<'a>(
    object: &'a BTreeMap<String, JsonValue>,
    key: &str,
    context: &str,
) -> Result<&'a JsonValue, DetectionError> {
    object
        .get(key)
        .ok_or_else(|| DetectionError::experiment(format!("missing field {key} in {context}")))
}

fn expect_string<'a>(
    object: &'a BTreeMap<String, JsonValue>,
    key: &str,
    context: &str,
) -> Result<&'a str, DetectionError> {
    require_field(object, key, context)?
        .as_str()
        .ok_or_else(|| DetectionError::experiment(format!("{context}.{key} must be a string")))
}

fn bounded_text(text: &str, max_chars: usize) -> String {
    let mut output: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        output.push_str("...");
    }
    for character in output.chars() {
        if character.is_control() {
            output = output
                .chars()
                .map(|c| if c.is_control() { '?' } else { c })
                .collect();
            break;
        }
    }
    output
}

fn is_ascii_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-'))
}

fn is_rule_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

fn is_prefixed_id(value: &str, prefix: &str) -> bool {
    let Some(hex) = value.strip_prefix(prefix) else {
        return false;
    };
    hex.len() == 32
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_ingestion_id(value: &str) -> bool {
    is_prefixed_id(value, "ing_")
}

fn path_text(value: &str, context: &str) -> Result<String, DetectionError> {
    if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err(DetectionError::experiment(format!(
            "{context} must be 1..=4096 bytes without control characters"
        )));
    }
    Ok(value.to_owned())
}

fn resolve_artifact_path(
    experiment_path: &Path,
    raw: &str,
    context: &str,
) -> Result<PathBuf, DetectionError> {
    let raw = path_text(raw, context)?;
    let path = Path::new(&raw);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let parent = experiment_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(parent.join(path))
}

fn read_regular_bounded_result(
    path: &Path,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("cannot access {label}: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{label} is not a regular file"));
    }
    if metadata.len() > max_bytes as u64 {
        return Err(format!("{label} exceeds maximum size of {max_bytes} bytes"));
    }
    let file = open_nonblocking(path).map_err(|error| format!("cannot open {label}: {error}"))?;
    let opened = file
        .metadata()
        .map_err(|error| format!("cannot inspect opened {label}: {error}"))?;
    if !opened.is_file() {
        return Err(format!("{label} is not a regular file"));
    }
    if opened.len() > max_bytes as u64 {
        return Err(format!("{label} exceeds maximum size of {max_bytes} bytes"));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {label}: {error}"))?;
    if bytes.len() > max_bytes {
        return Err(format!("{label} exceeds maximum size of {max_bytes} bytes"));
    }
    Ok(bytes)
}

fn open_nonblocking(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, open};
        let fd = open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(File::from(fd))
    }
    #[cfg(not(unix))]
    {
        File::open(path)
    }
}

fn read_contract_input(
    path: &Path,
    max_bytes: usize,
    label: &str,
    bad: fn(String) -> DetectionError,
) -> Result<Vec<u8>, DetectionError> {
    let metadata = fs::metadata(path).map_err(|error| {
        let message = format!("cannot access {label}: {error}");
        let _ = bad; // keep schema-vs-IO classification explicit
        DetectionError::io(message)
    })?;
    if !metadata.is_file() {
        return Err(DetectionError::io(format!("{label} is not a regular file")));
    }
    if metadata.len() > max_bytes as u64 {
        return Err(bad(format!(
            "{label} exceeds maximum size of {max_bytes} bytes"
        )));
    }
    let file = open_nonblocking(path)
        .map_err(|error| DetectionError::io(format!("cannot open {label}: {error}")))?;
    let opened = file
        .metadata()
        .map_err(|error| DetectionError::io(format!("cannot inspect opened {label}: {error}")))?;
    if !opened.is_file() {
        return Err(DetectionError::io(format!("{label} is not a regular file")));
    }
    if opened.len() > max_bytes as u64 {
        return Err(bad(format!(
            "{label} exceeds maximum size of {max_bytes} bytes"
        )));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| DetectionError::io(format!("cannot read {label}: {error}")))?;
    if bytes.len() > max_bytes {
        return Err(bad(format!(
            "{label} exceeds maximum size of {max_bytes} bytes"
        )));
    }
    Ok(bytes)
}

fn parse_strict(
    bytes: &[u8],
    context: &str,
    invalid: fn(String) -> DetectionError,
) -> Result<JsonValue, DetectionError> {
    parse_json_value(bytes).map_err(|error| invalid(format!("{context}: {error}")))
}

fn load_experiment(path: &Path) -> Result<LoadedExperiment, DetectionError> {
    let bytes = read_contract_input(
        path,
        MAX_DETECTION_EXPERIMENT_BYTES,
        "experiment",
        DetectionError::experiment,
    )?;
    let root = parse_strict(&bytes, "experiment JSON", DetectionError::experiment)?;
    let object = expect_object(&root, "experiment")?;
    reject_unknown(object, EXPERIMENT_FIELDS, "experiment")?;
    let contract = expect_string(object, "experiment_contract", "experiment")?;
    if contract != DETECTION_EXPERIMENT_CONTRACT {
        return Err(DetectionError::experiment(format!(
            "unsupported experiment_contract; expected {DETECTION_EXPERIMENT_CONTRACT}"
        )));
    }
    let declared_id = expect_string(object, "experiment_id", "experiment")?.to_owned();
    if !is_prefixed_id(&declared_id, "det_") {
        return Err(DetectionError::experiment(
            "experiment_id must be det_ followed by 32 lowercase hex characters",
        ));
    }
    let pipeline_raw = expect_string(object, "pipeline_bundle", "experiment")?;
    let pipeline_path = resolve_artifact_path(path, pipeline_raw, "experiment.pipeline_bundle")?;
    let pipeline = inspect_pipeline_for_detection(&pipeline_path)?;
    let declared_pipeline_id = expect_string(object, "pipeline_bundle_id", "experiment")?;
    let declared_pipeline_hash = expect_string(object, "pipeline_bundle_hash", "experiment")?;
    if declared_pipeline_id != pipeline.bundle_id {
        return Err(DetectionError::experiment(
            "pipeline_bundle_id does not match the validated pipeline bundle",
        ));
    }
    if declared_pipeline_hash != pipeline.bundle_hash {
        return Err(DetectionError::experiment(
            "pipeline_bundle_hash does not match the validated pipeline bundle",
        ));
    }
    let ruleset_raw = expect_string(object, "ruleset_file", "experiment")?;
    let ruleset_path = resolve_artifact_path(path, ruleset_raw, "experiment.ruleset_file")?;
    let ruleset_bytes = read_contract_input(
        &ruleset_path,
        MAX_DETECTION_RULESET_BYTES,
        "ruleset",
        DetectionError::experiment,
    )?;
    if ruleset_bytes.is_empty() {
        return Err(DetectionError::experiment("ruleset file must not be empty"));
    }
    let declared_ruleset_hash = expect_string(object, "ruleset_hash", "experiment")?;
    let computed_ruleset_hash = detection_ruleset_hash(&ruleset_bytes);
    if !is_valid_blake3_hash(declared_ruleset_hash)
        || declared_ruleset_hash != computed_ruleset_hash
    {
        return Err(DetectionError::experiment(
            "ruleset_hash does not match the exact ruleset file bytes",
        ));
    }
    let backend_name = expect_string(object, "backend_name", "experiment")?;
    if backend_name != DETECTION_BACKEND_NAME {
        return Err(DetectionError::experiment(format!(
            "unsupported backend_name; expected {DETECTION_BACKEND_NAME}"
        )));
    }
    let backend_version = expect_string(object, "backend_version", "experiment")?;
    if backend_version != DETECTION_BACKEND_VERSION {
        return Err(DetectionError::experiment(format!(
            "unsupported backend_version; expected {DETECTION_BACKEND_VERSION}"
        )));
    }
    let backend_config = expect_string(object, "backend_config", "experiment")?;
    if backend_config != DETECTION_BACKEND_CONFIG {
        return Err(DetectionError::experiment(format!(
            "unsupported backend_config; expected {DETECTION_BACKEND_CONFIG}"
        )));
    }
    let backend_config_hash = detection_backend_config_hash(backend_config);
    let mut body = object.clone();
    body.remove("experiment_id");
    let canonical_body = canonicalize_json_value(&JsonValue::Object(body)).map_err(|error| {
        DetectionError::experiment(format!("cannot canonicalize experiment: {error}"))
    })?;
    if canonical_body.len() > MAX_DETECTION_EXPERIMENT_BYTES {
        return Err(DetectionError::experiment(
            "canonical experiment body exceeds maximum size",
        ));
    }
    let experiment_hash = detection_experiment_hash(&canonical_body);
    let expected_id = detection_experiment_id(&experiment_hash);
    if declared_id != expected_id {
        return Err(DetectionError::experiment(format!(
            "experiment_id mismatch; recomputed {expected_id}"
        )));
    }
    let stages = pipeline
        .stages
        .iter()
        .map(|stage| DetectionStageSummary {
            stage_id: stage.stage_id.clone(),
            ingestion_id: stage.ingestion_id.clone(),
            verification_level: stage.summary.verification_level.clone(),
            ingestion_state: stage.summary.ingestion_state.clone(),
            input_evidence_hash: stage.summary.input_evidence_hash.clone(),
            record_count: stage.summary.record_count,
            empty_line_count: stage.summary.empty_line_count,
        })
        .collect();
    let summary = DetectionExperimentSummary {
        experiment_contract: DETECTION_EXPERIMENT_CONTRACT.to_owned(),
        status: "valid".to_owned(),
        experiment_id: declared_id,
        experiment_hash,
        pipeline_id: pipeline.pipeline_id.clone(),
        pipeline_bundle_id: pipeline.bundle_id.clone(),
        pipeline_bundle_hash: pipeline.bundle_hash.clone(),
        ruleset_hash: computed_ruleset_hash,
        backend_name: backend_name.to_owned(),
        backend_version: backend_version.to_owned(),
        backend_config: backend_config.to_owned(),
        backend_config_hash,
        stages,
        limitations: DETECTION_LIMITATIONS
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
    };
    Ok(LoadedExperiment {
        summary,
        pipeline,
        experiment_path: path.to_path_buf(),
        pipeline_path,
        ruleset_path,
        ruleset_bytes,
    })
}

pub fn detection_validate_experiment(
    path: &Path,
) -> Result<DetectionExperimentSummary, DetectionError> {
    Ok(load_experiment(path)?.summary)
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create() -> Result<Self, DetectionError> {
        let base = std::env::temp_dir();
        let random = random_bytes();
        for attempt in 0..1000u64 {
            let nonce = u64::from_le_bytes(random) ^ attempt ^ std::process::id() as u64;
            let path = base.join(format!("aegis-detection-{nonce:016x}-{attempt}"));
            match create_private_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(DetectionError::io(format!(
                        "cannot create private detection temp directory: {error}"
                    )));
                }
            }
        }
        Err(DetectionError::io(
            "cannot allocate unique private detection temp directory",
        ))
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(path)
    }
    #[cfg(not(unix))]
    {
        fs::DirBuilder::new().create(path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn random_bytes() -> [u8; 8] {
    let mut bytes = [0u8; 8];
    if let Ok(mut file) = File::open("/dev/urandom")
        && file.read_exact(&mut bytes).is_ok()
    {
        return bytes;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    nanos.to_le_bytes()
}

struct Projection {
    hash: String,
    bytes: u64,
    record_count: u64,
    empty_line_count: u64,
    input_evidence_hash: String,
    verification_level: String,
}

fn project_stage(
    stage: &DetectionStageInfo,
    input_path: Option<&Path>,
) -> Result<Projection, DetectionError> {
    let (mut source, summary, input_evidence_hash) =
        ReplaySource::open_with_summary_no_sidecars(&stage.store_path, &stage.ingestion_id)?;
    if summary.record_count != stage.summary.record_count
        || summary.empty_line_count != stage.summary.empty_line_count
        || summary.total_bytes != stage.summary.total_bytes
        || input_evidence_hash != stage.summary.input_evidence_hash
        || summary.verification_level.as_str() != stage.summary.verification_level
        || summary.ingestion_state != stage.summary.ingestion_state
        || summary.source_contract != stage.summary.source_contract
        || summary.full_source_hash != stage.summary.full_source_hash
    {
        return Err(DetectionError::outcome(
            "verified stage snapshot differs from the inspected pipeline stage summary",
        ));
    }
    if summary.record_count > MAX_DETECTION_RECORDS
        || summary.empty_line_count > MAX_DETECTION_EMPTY_LINES
    {
        return Err(DetectionError::execution(
            "stage evidence exceeds detection adapter record limits",
        ));
    }
    let mut hasher = DetectionInputHasher::new();
    let mut file = match input_path {
        Some(path) => Some(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|error| {
                    DetectionError::io(format!("cannot create projected input: {error}"))
                })?,
        ),
        None => None,
    };
    let mut projected_bytes = 0u64;
    let mut expected_index = 0u64;
    let mut empty_lines = 0u64;
    for record in &mut source {
        let record = record?;
        if let Some(index) = record.record_index {
            if index != expected_index {
                return Err(DetectionError::outcome(
                    "verified stage record indices are not contiguous",
                ));
            }
            expected_index = expected_index
                .checked_add(1)
                .ok_or_else(|| DetectionError::outcome("record index overflow"))?;
            hasher.update(&record.payload);
            hasher.update(b"\n");
            projected_bytes = projected_bytes
                .checked_add(record.payload.len() as u64 + 1)
                .ok_or_else(|| DetectionError::outcome("projected input byte overflow"))?;
            if projected_bytes > MAX_DETECTION_INPUT_BYTES {
                return Err(DetectionError::execution(
                    "projected detection input exceeds maximum allowed bytes",
                ));
            }
            if let Some(file) = file.as_mut() {
                file.write_all(&record.payload)
                    .and_then(|()| file.write_all(b"\n"))
                    .map_err(|error| {
                        DetectionError::io(format!("cannot write projected input: {error}"))
                    })?;
            }
        } else {
            // Empty-line frames are counted but omitted from the backend input
            // projection; record frames are always projected as payload + LF.
            empty_lines += 1;
        }
    }
    if expected_index != summary.record_count || empty_lines != summary.empty_line_count {
        return Err(DetectionError::outcome(
            "projected input counts do not match verified stage evidence",
        ));
    }
    if let Some(file) = file.as_mut() {
        file.flush()
            .and_then(|()| file.sync_all())
            .map_err(|error| DetectionError::io(format!("cannot sync projected input: {error}")))?;
    }
    Ok(Projection {
        hash: hasher.finalize(),
        bytes: projected_bytes,
        record_count: expected_index,
        empty_line_count: empty_lines,
        input_evidence_hash,
        verification_level: summary.verification_level.as_str().to_owned(),
    })
}

fn validate_backend_executable(path: &Path) -> Result<(PathBuf, String), DetectionError> {
    let canonical = fs::canonicalize(path).map_err(|error| {
        DetectionError::execution(format!("cannot resolve backend executable: {error}"))
    })?;
    let metadata = fs::metadata(&canonical).map_err(|error| {
        DetectionError::execution(format!("cannot inspect backend executable: {error}"))
    })?;
    if !metadata.is_file() {
        return Err(DetectionError::execution(
            "backend executable is not a regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(DetectionError::execution(
                "backend executable is not executable",
            ));
        }
    }
    let bytes = read_regular_bounded_result(
        &canonical,
        MAX_DETECTION_OUTPUT_FILE_BYTES,
        "backend executable",
    )
    .map_err(DetectionError::execution)?;
    Ok((canonical, detection_backend_executable_hash(&bytes)))
}

fn create_temp_file(path: &Path) -> Result<File, DetectionError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| DetectionError::io(format!("cannot create temp file: {error}")))
}

fn output_too_large(paths: &[(&Path, usize)]) -> bool {
    paths.iter().any(|(path, max)| {
        fs::metadata(path)
            .map(|metadata| metadata.len() > *max as u64)
            .unwrap_or(false)
    })
}

fn terminate_process_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let pid = child.id();
        let kill = Path::new("/bin/kill");
        if kill.is_file() {
            let _ = Command::new(kill)
                .arg("-KILL")
                .arg(format!("-{pid}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[allow(clippy::too_many_arguments)]
fn run_process(
    executable: &Path,
    args: &[OsString],
    cwd: &Path,
    stdout_path: &Path,
    stderr_path: &Path,
    timeout_seconds: u64,
    watched_outputs: &[(&Path, usize)],
) -> Result<i32, DetectionError> {
    let stdout_file = create_temp_file(stdout_path)?;
    let stderr_file = create_temp_file(stderr_path)?;
    let mut command = Command::new(executable);
    command
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .stdin(Stdio::null());
    #[cfg(unix)]
    command.process_group(0);
    command.env_clear();
    command.env("PATH", "/usr/bin:/bin");
    command.env("HOME", cwd);
    command.env("TMPDIR", cwd);
    command.env("TZ", "UTC");
    command.env("LANG", "C");
    command.env("LC_ALL", "C");
    command.env("PYTHONHASHSEED", "0");
    command.env("PYTHONDONTWRITEBYTECODE", "1");
    let mut child = command
        .spawn()
        .map_err(|error| DetectionError::execution(format!("cannot spawn backend: {error}")))?;
    let deadline = Instant::now() + Duration::from_secs(timeout_seconds.max(1));
    loop {
        if output_too_large(watched_outputs) {
            terminate_process_tree(&mut child);
            return Err(DetectionError::execution(
                "backend exceeded bounded output size limit",
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                return status
                    .code()
                    .ok_or_else(|| DetectionError::execution("backend terminated by signal"));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    terminate_process_tree(&mut child);
                    return Err(DetectionError::execution("backend execution timed out"));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                terminate_process_tree(&mut child);
                return Err(DetectionError::execution(format!(
                    "cannot wait for backend: {error}"
                )));
            }
        }
    }
}

fn read_output_file(
    path: &Path,
    max: usize,
    label: &str,
    execution_error: bool,
) -> Result<Vec<u8>, DetectionError> {
    match read_regular_bounded_result(path, max, label) {
        Ok(bytes) => Ok(bytes),
        Err(message) => Err(if execution_error {
            DetectionError::execution(message)
        } else {
            DetectionError::outcome(message)
        }),
    }
}

#[derive(Debug, Clone)]
struct ParsedPerformance {
    status: String,
    rule_error_count: u64,
    reported_events: Option<u64>,
    all_files_complete: bool,
}

fn parse_performance(bytes: &[u8]) -> Result<ParsedPerformance, DetectionError> {
    let root = parse_strict(bytes, "backend performance JSON", DetectionError::outcome)?;
    let object = match &root {
        JsonValue::Object(object) => object,
        _ => {
            return Err(DetectionError::outcome(
                "backend performance JSON must be an object",
            ));
        }
    };
    let status = object
        .get("status")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| DetectionError::outcome("backend performance JSON missing status"))?
        .to_owned();
    if !matches!(
        status.as_str(),
        "complete" | "partial" | "failed" | "interrupted"
    ) {
        return Err(DetectionError::outcome(
            "backend performance JSON has unknown status",
        ));
    }
    let reported_events = match object.get("events") {
        None | Some(JsonValue::Null) => None,
        Some(value) => Some(
            value
                .as_number()
                .and_then(|number| number.as_u64())
                .ok_or_else(|| {
                    DetectionError::outcome(
                        "backend performance events must be an unsigned integer",
                    )
                })?,
        ),
    };
    let files = object
        .get("files")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| DetectionError::outcome("backend performance JSON missing files array"))?;
    let mut rule_error_count = 0u64;
    let mut all_files_complete = true;
    for file in files {
        let file = match file {
            JsonValue::Object(file) => file,
            _ => {
                return Err(DetectionError::outcome(
                    "backend performance file entry must be an object",
                ));
            }
        };
        let file_status = file
            .get("status")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| DetectionError::outcome("backend performance file missing status"))?;
        match file_status {
            "complete" => {}
            "partial" => all_files_complete = false,
            "failed" | "interrupted" => {
                return Err(DetectionError::execution(
                    "backend reported a failed or interrupted file scan",
                ));
            }
            _ => {
                return Err(DetectionError::outcome(
                    "backend performance file has unknown status",
                ));
            }
        }
        if let Some(errors) = file.get("rule_errors") {
            let errors = errors
                .as_object()
                .ok_or_else(|| DetectionError::outcome("backend rule_errors must be an object"))?;
            rule_error_count = rule_error_count
                .checked_add(errors.len() as u64)
                .ok_or_else(|| DetectionError::outcome("rule error count overflow"))?;
        }
    }
    Ok(ParsedPerformance {
        status,
        rule_error_count,
        reported_events,
        all_files_complete,
    })
}

fn parse_detections(
    bytes: &[u8],
    record_count: u64,
) -> Result<(Vec<DetectionRuleOutcome>, u64, u64), DetectionError> {
    let root = parse_strict(bytes, "backend detection JSON", DetectionError::outcome)?;
    let array = root
        .as_array()
        .ok_or_else(|| DetectionError::outcome("backend detection JSON must be an array"))?;
    if array.len() > MAX_DETECTION_RULES {
        return Err(DetectionError::outcome(
            "backend reported too many rule entries",
        ));
    }
    let mut rules = Vec::with_capacity(array.len());
    let mut seen_ids = BTreeSet::new();
    let mut total_matches = 0u64;
    for entry in array {
        let object = match entry {
            JsonValue::Object(object) => object,
            _ => {
                return Err(DetectionError::outcome(
                    "backend detection rule entry must be an object",
                ));
            }
        };
        let rule_id = object
            .get("id")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| DetectionError::outcome("backend detection rule entry missing id"))?
            .to_owned();
        if !is_rule_id(&rule_id) {
            return Err(DetectionError::outcome(
                "backend detection rule id is empty or invalid",
            ));
        }
        if !seen_ids.insert(rule_id.clone()) {
            return Err(DetectionError::outcome(
                "backend detection output contains duplicate rule ids",
            ));
        }
        let matches = object
            .get("matches")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| {
                DetectionError::outcome("backend detection rule entry missing matches array")
            })?;
        if let Some(count_value) = object.get("count") {
            let count = count_value
                .as_number()
                .and_then(|number| number.as_u64())
                .ok_or_else(|| {
                    DetectionError::outcome("backend detection count must be an unsigned integer")
                })?;
            if count != matches.len() as u64 {
                return Err(DetectionError::outcome(
                    "backend detection count does not match matches array length",
                ));
            }
        }
        if matches.len() > MAX_DETECTION_MATCHES {
            return Err(DetectionError::outcome(
                "backend detection rule matches exceed limit",
            ));
        }
        if total_matches
            .checked_add(matches.len() as u64)
            .is_none_or(|count| count as usize > MAX_DETECTION_MATCHES)
        {
            return Err(DetectionError::outcome(
                "backend detection matches exceed limit",
            ));
        }
        let mut indices = Vec::with_capacity(matches.len());
        for match_entry in matches {
            let match_object = match match_entry {
                JsonValue::Object(object) => object,
                _ => {
                    return Err(DetectionError::outcome(
                        "backend detection match must be an object",
                    ));
                }
            };
            let row_id = match_object
                .get("row_id")
                .and_then(JsonValue::as_number)
                .and_then(|number| number.as_u64())
                .ok_or_else(|| DetectionError::outcome("backend detection match missing row_id"))?;
            if row_id == 0 {
                return Err(DetectionError::outcome(
                    "backend detection row_id must be >= 1",
                ));
            }
            let index = row_id - 1;
            if index >= record_count {
                return Err(DetectionError::outcome(
                    "backend detection row_id references a record outside the input",
                ));
            }
            indices.push(index);
        }
        indices.sort_unstable();
        indices.dedup();
        if indices.len() != matches.len() {
            return Err(DetectionError::outcome(
                "backend detection output contains duplicate row_id within a rule",
            ));
        }
        total_matches = total_matches
            .checked_add(indices.len() as u64)
            .ok_or_else(|| DetectionError::outcome("match count overflow"))?;
        if total_matches as usize > MAX_DETECTION_MATCHES {
            return Err(DetectionError::outcome(
                "backend detection matches exceed limit",
            ));
        }
        if !indices.is_empty() {
            rules.push(DetectionRuleOutcome {
                rule_id,
                match_count: indices.len() as u64,
                matched_record_indices: indices,
            });
        }
    }
    rules.sort_by(|left, right| left.rule_id.cmp(&right.rule_id));
    let matched_rule_count = rules.len() as u64;
    Ok((rules, total_matches, matched_rule_count))
}

fn canonical_outcome_body_and_serialize(
    outcome: &DetectionOutcome,
) -> Result<(Vec<u8>, DetectionOutcome), DetectionError> {
    let raw = serde_json::to_vec(outcome)
        .map_err(|error| DetectionError::outcome(format!("cannot serialize outcome: {error}")))?;
    let parsed = parse_json_value(&raw).map_err(|error| {
        DetectionError::outcome(format!("cannot validate outcome JSON: {error}"))
    })?;
    let mut object = match parsed {
        JsonValue::Object(object) => object,
        _ => return Err(DetectionError::outcome("outcome JSON must be an object")),
    };
    object.remove("outcome_id");
    let canonical_body =
        canonicalize_json_value(&JsonValue::Object(object.clone())).map_err(|error| {
            DetectionError::outcome(format!("cannot canonicalize outcome: {error}"))
        })?;
    if canonical_body.len() > MAX_DETECTION_OUTCOME_BYTES {
        return Err(DetectionError::outcome(
            "canonical outcome body exceeds maximum manifest size",
        ));
    }
    let hash = detection_outcome_hash(&canonical_body);
    let id = detection_outcome_id(&hash);
    object.insert("outcome_id".to_owned(), JsonValue::String(id.clone()));
    let canonical = canonicalize_json_value(&JsonValue::Object(object)).map_err(|error| {
        DetectionError::outcome(format!("cannot canonicalize outcome: {error}"))
    })?;
    if canonical.len() > MAX_DETECTION_OUTCOME_BYTES {
        return Err(DetectionError::outcome(
            "outcome manifest exceeds maximum size",
        ));
    }
    let mut result = outcome.clone();
    result.outcome_id = id;
    Ok((canonical, result))
}

pub fn detection_read_outcome(path: &Path) -> Result<DetectionOutcome, DetectionError> {
    let bytes = read_contract_input(
        path,
        MAX_DETECTION_OUTCOME_BYTES,
        "outcome",
        DetectionError::outcome,
    )?;
    let root = parse_strict(&bytes, "outcome JSON", DetectionError::outcome)?;
    let object = match &root {
        JsonValue::Object(object) => object,
        _ => return Err(DetectionError::outcome("outcome must be a JSON object")),
    };
    reject_unknown_outcome(object)?;
    let outcome_contract = expect_string_out(object, "outcome_contract")?.to_owned();
    if outcome_contract != DETECTION_OUTCOME_CONTRACT {
        return Err(DetectionError::outcome(format!(
            "unsupported outcome_contract; expected {DETECTION_OUTCOME_CONTRACT}"
        )));
    }
    let declared_id = expect_string_out(object, "outcome_id")?.to_owned();
    if !is_prefixed_id(&declared_id, "out_") {
        return Err(DetectionError::outcome(
            "outcome_id must be out_ followed by 32 lowercase hex characters",
        ));
    }
    let mut body = object.clone();
    body.remove("outcome_id");
    let canonical_body = canonicalize_json_value(&JsonValue::Object(body)).map_err(|error| {
        DetectionError::outcome(format!("cannot canonicalize outcome: {error}"))
    })?;
    let expected_id = detection_outcome_id(&detection_outcome_hash(&canonical_body));
    if declared_id != expected_id {
        return Err(DetectionError::outcome(format!(
            "outcome_id mismatch; recomputed {expected_id}"
        )));
    }
    let status = expect_string_out(object, "status")?.to_owned();
    if !matches!(status.as_str(), "complete" | "partial" | "failed") {
        return Err(DetectionError::outcome("outcome status is not recognized"));
    }
    let backend_scan_status = expect_string_out(object, "backend_scan_status")?.to_owned();
    if !matches!(
        backend_scan_status.as_str(),
        "complete" | "partial" | "failed" | "interrupted"
    ) {
        return Err(DetectionError::outcome(
            "backend_scan_status is not recognized",
        ));
    }
    let backend_exit_code = object
        .get("backend_exit_code")
        .and_then(JsonValue::as_number)
        .and_then(|number| number.as_i64())
        .ok_or_else(|| DetectionError::outcome("backend_exit_code must be an integer"))?;
    if backend_exit_code != 0 || matches!(status.as_str(), "failed") {
        return Err(DetectionError::outcome(
            "failed backend execution cannot be represented as a valid outcome manifest",
        ));
    }
    let rule_error_count = expect_u64_out(object, "rule_error_count")?;
    if (status == "complete" && (backend_scan_status != "complete" || rule_error_count > 0))
        || (status == "partial" && backend_scan_status == "complete" && rule_error_count == 0)
    {
        return Err(DetectionError::outcome(
            "outcome status is inconsistent with backend completeness fields",
        ));
    }
    let record_count = expect_u64_out(object, "record_count")?;
    let empty_line_count = expect_u64_out(object, "empty_line_count")?;
    let input_projection_bytes = expect_u64_out(object, "input_projection_bytes")?;
    if record_count > MAX_DETECTION_RECORDS
        || empty_line_count > MAX_DETECTION_EMPTY_LINES
        || input_projection_bytes < record_count
        || input_projection_bytes > MAX_DETECTION_INPUT_BYTES
    {
        return Err(DetectionError::outcome(
            "outcome input counts exceed bounds or are inconsistent",
        ));
    }
    let backend_reported_events = match object.get("backend_reported_events") {
        None | Some(JsonValue::Null) => None,
        Some(value) => Some(
            value
                .as_number()
                .and_then(|number| number.as_u64())
                .ok_or_else(|| {
                    DetectionError::outcome(
                        "backend_reported_events must be null or an unsigned integer",
                    )
                })?,
        ),
    };
    let rules_value = object
        .get("rules")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| DetectionError::outcome("outcome rules must be an array"))?;
    if rules_value.len() > MAX_DETECTION_RULES {
        return Err(DetectionError::outcome(
            "outcome contains too many rule entries",
        ));
    }
    let mut rules = Vec::with_capacity(rules_value.len());
    let mut previous_id: Option<String> = None;
    let mut total_matches = 0u64;
    for rule_value in rules_value {
        let rule_object = match rule_value {
            JsonValue::Object(object) => object,
            _ => {
                return Err(DetectionError::outcome(
                    "outcome rule entry must be an object",
                ));
            }
        };
        reject_unknown_subset(
            rule_object,
            &["rule_id", "match_count", "matched_record_indices"],
            "outcome rule",
        )?;
        let rule_id = expect_string_out(rule_object, "rule_id")?.to_owned();
        if !is_rule_id(&rule_id) {
            return Err(DetectionError::outcome("outcome rule_id is invalid"));
        }
        if let Some(previous) = &previous_id
            && previous >= &rule_id
        {
            return Err(DetectionError::outcome(
                "outcome rules must be sorted by strictly ascending rule_id",
            ));
        }
        previous_id = Some(rule_id.clone());
        let match_count = expect_u64_out(rule_object, "match_count")?;
        let indices_value = rule_object
            .get("matched_record_indices")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| {
                DetectionError::outcome("outcome matched_record_indices must be an array")
            })?;
        if indices_value.len() as u64 != match_count
            || indices_value.len() as u64 > MAX_DETECTION_MATCHES as u64
        {
            return Err(DetectionError::outcome(
                "outcome rule match_count does not match matched_record_indices or exceeds limit",
            ));
        }
        let mut indices = Vec::with_capacity(indices_value.len());
        for value in indices_value {
            let index = value
                .as_number()
                .and_then(|number| number.as_u64())
                .ok_or_else(|| {
                    DetectionError::outcome(
                        "outcome matched_record_indices entries must be unsigned integers",
                    )
                })?;
            if index >= record_count {
                return Err(DetectionError::outcome(
                    "outcome matched record index is outside stage record count",
                ));
            }
            indices.push(index);
        }
        if indices.len() as u64 != match_count || match_count == 0 {
            return Err(DetectionError::outcome(
                "outcome rule match_count does not match matched_record_indices",
            ));
        }
        if indices.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(DetectionError::outcome(
                "outcome matched record indices must be strictly ascending",
            ));
        }
        total_matches = total_matches
            .checked_add(match_count)
            .ok_or_else(|| DetectionError::outcome("outcome total match count overflow"))?;
        if total_matches as usize > MAX_DETECTION_MATCHES {
            return Err(DetectionError::outcome("outcome matches exceed limit"));
        }
        rules.push(DetectionRuleOutcome {
            rule_id,
            match_count,
            matched_record_indices: indices,
        });
    }
    let matched_rule_count = expect_u64_out(object, "matched_rule_count")?;
    if matched_rule_count != rules.len() as u64 {
        return Err(DetectionError::outcome(
            "matched_rule_count does not match rules array",
        ));
    }
    let declared_total = expect_u64_out(object, "total_matches")?;
    if declared_total != total_matches {
        return Err(DetectionError::outcome(
            "total_matches does not match rules array",
        ));
    }
    let diagnostics = json_string_array_out(object, "diagnostics")?;
    let limitations = json_string_array_out(object, "limitations")?;
    let backend_name = expect_string_out(object, "backend_name")?.to_owned();
    let backend_version = expect_string_out(object, "backend_version")?.to_owned();
    let backend_config_hash = expect_string_out(object, "backend_config_hash")?.to_owned();
    let backend_executable_hash = expect_string_out(object, "backend_executable_hash")?.to_owned();
    let experiment_id = expect_string_out(object, "experiment_id")?.to_owned();
    let experiment_hash = expect_string_out(object, "experiment_hash")?.to_owned();
    let pipeline_bundle_id = expect_string_out(object, "pipeline_bundle_id")?.to_owned();
    let pipeline_bundle_hash = expect_string_out(object, "pipeline_bundle_hash")?.to_owned();
    let ruleset_hash = expect_string_out(object, "ruleset_hash")?.to_owned();
    let stage_id = expect_string_out(object, "stage_id")?.to_owned();
    let ingestion_id = expect_string_out(object, "ingestion_id")?.to_owned();
    let input_evidence_hash = expect_string_out(object, "input_evidence_hash")?.to_owned();
    let verification_level = expect_string_out(object, "verification_level")?.to_owned();
    let input_projection_hash = expect_string_out(object, "input_projection_hash")?.to_owned();
    for hash in [
        &backend_config_hash,
        &backend_executable_hash,
        &experiment_hash,
        &pipeline_bundle_hash,
        &ruleset_hash,
        &input_evidence_hash,
        &input_projection_hash,
    ] {
        if !is_valid_blake3_hash(hash) {
            return Err(DetectionError::outcome(
                "outcome contains an invalid BLAKE3 hash",
            ));
        }
    }
    if !is_prefixed_id(&experiment_id, "det_")
        || !is_prefixed_id(&pipeline_bundle_id, "bnd_")
        || !is_ascii_id(&stage_id)
        || !is_ingestion_id(&ingestion_id)
        || !matches!(
            verification_level.as_str(),
            "modern_source_verified" | "legacy_migrated_internal_only"
        )
        || !is_ascii_id(&backend_name)
        || !is_ascii_id(&backend_version)
    {
        return Err(DetectionError::outcome(
            "outcome contains an invalid identity field",
        ));
    }
    Ok(DetectionOutcome {
        outcome_contract,
        outcome_id: declared_id,
        status,
        backend_name,
        backend_version,
        backend_config_hash,
        backend_executable_hash,
        backend_scan_status,
        backend_exit_code,
        experiment_id,
        experiment_hash,
        pipeline_bundle_id,
        pipeline_bundle_hash,
        ruleset_hash,
        stage_id,
        ingestion_id,
        input_evidence_hash,
        verification_level,
        input_projection_hash,
        input_projection_bytes,
        record_count,
        empty_line_count,
        backend_reported_events,
        matched_rule_count,
        total_matches,
        rule_error_count,
        rules,
        diagnostics,
        limitations,
    })
}

fn reject_unknown_outcome(object: &BTreeMap<String, JsonValue>) -> Result<(), DetectionError> {
    for key in object.keys() {
        if !OUTCOME_FIELDS.contains(&key.as_str()) {
            return Err(DetectionError::outcome(format!(
                "unknown field in outcome: {}",
                bounded_text(key, 64)
            )));
        }
    }
    for field in OUTCOME_FIELDS {
        if !object.contains_key(*field) {
            return Err(DetectionError::outcome(format!(
                "missing field in outcome: {field}"
            )));
        }
    }
    Ok(())
}

fn reject_unknown_subset(
    object: &BTreeMap<String, JsonValue>,
    allowed: &[&str],
    context: &str,
) -> Result<(), DetectionError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(DetectionError::outcome(format!(
                "unknown field in {context}: {}",
                bounded_text(key, 64)
            )));
        }
    }
    Ok(())
}

fn expect_string_out<'a>(
    object: &'a BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<&'a str, DetectionError> {
    object
        .get(key)
        .and_then(JsonValue::as_str)
        .ok_or_else(|| DetectionError::outcome(format!("outcome field {key} must be a string")))
}

fn expect_u64_out(object: &BTreeMap<String, JsonValue>, key: &str) -> Result<u64, DetectionError> {
    object
        .get(key)
        .and_then(JsonValue::as_number)
        .and_then(|number| number.as_u64())
        .ok_or_else(|| {
            DetectionError::outcome(format!("outcome field {key} must be an unsigned integer"))
        })
}

fn json_string_array_out(
    object: &BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<Vec<String>, DetectionError> {
    let items = object
        .get(key)
        .and_then(JsonValue::as_array)
        .ok_or_else(|| DetectionError::outcome(format!("outcome field {key} must be an array")))?;
    if items.len() > 32 {
        return Err(DetectionError::outcome(
            "outcome diagnostics/limitations exceed limit",
        ));
    }
    let mut output = Vec::with_capacity(items.len());
    for item in items {
        let text = item.as_str().ok_or_else(|| {
            DetectionError::outcome("outcome string array entries must be strings")
        })?;
        if text.len() > 512 || text.chars().any(char::is_control) {
            return Err(DetectionError::outcome(
                "outcome diagnostic/limitation entry exceeds bounds",
            ));
        }
        output.push(text.to_owned());
    }
    Ok(output)
}

fn check_outcome_target_conflicts(
    loaded: &LoadedExperiment,
    backend_path: &Path,
    outcome_path: &Path,
) -> Result<(), DetectionError> {
    if fs::symlink_metadata(outcome_path).is_ok() {
        return Err(DetectionError::conflict(
            "outcome target already exists or is a symlink",
        ));
    }
    let mut protected: Vec<PathBuf> = vec![
        loaded.experiment_path.clone(),
        loaded.pipeline_path.clone(),
        loaded.ruleset_path.clone(),
        backend_path.to_path_buf(),
    ];
    for stage in &loaded.pipeline.stages {
        protected.push(stage.store_path.clone());
        for sidecar in store_sidecars(&stage.store_path) {
            protected.push(sidecar);
        }
    }
    for path in protected {
        if equivalent_path(outcome_path, &path) {
            return Err(DetectionError::conflict(
                "outcome target must not resolve to evidence, sidecar, experiment, ruleset, pipeline or backend path",
            ));
        }
    }
    Ok(())
}

pub fn detection_run(
    experiment_path: &Path,
    stage_id: &str,
    outcome_path: &Path,
    backend_path: &Path,
) -> Result<DetectionOutcome, DetectionError> {
    detection_run_with_timeout(
        experiment_path,
        stage_id,
        outcome_path,
        backend_path,
        DEFAULT_DETECTION_TIMEOUT_SECONDS,
    )
}

pub fn detection_run_with_timeout(
    experiment_path: &Path,
    stage_id: &str,
    outcome_path: &Path,
    backend_path: &Path,
    timeout_seconds: u64,
) -> Result<DetectionOutcome, DetectionError> {
    let loaded = load_experiment(experiment_path)?;
    let stage = loaded
        .pipeline
        .stages
        .iter()
        .find(|stage| stage.stage_id == stage_id)
        .ok_or_else(|| {
            DetectionError::outcome("requested stage is not present in the pipeline bundle")
        })?;
    if timeout_seconds == 0 {
        return Err(DetectionError::execution(
            "timeout must be at least one second",
        ));
    }
    let (backend, backend_hash) = validate_backend_executable(backend_path)?;
    check_outcome_target_conflicts(&loaded, &backend, outcome_path)?;
    let temp = TempDirGuard::create()?;
    let input_path = temp.path.join("input.jsonl");
    let projection = project_stage(stage, Some(&input_path))?;
    let rules_path = temp.path.join("rules.yml");
    {
        let mut rules_file = create_temp_file(&rules_path)?;
        rules_file
            .write_all(&loaded.ruleset_bytes)
            .and_then(|()| rules_file.flush())
            .and_then(|()| rules_file.sync_all())
            .map_err(|error| {
                DetectionError::io(format!("cannot write temp rules copy: {error}"))
            })?;
    }
    let version_stdout = temp.path.join("version.stdout");
    let version_stderr = temp.path.join("version.stderr");
    let version_exit = run_process(
        &backend,
        &[OsString::from("--version")],
        &temp.path,
        &version_stdout,
        &version_stderr,
        15,
        &[],
    )?;
    let _ = read_output_file(&version_stdout, 64 * 1024, "backend version stdout", true)?;
    let _ = read_output_file(&version_stderr, 64 * 1024, "backend version stderr", true)?;
    if version_exit != 0 {
        return Err(DetectionError::execution(
            "backend version check failed with non-zero exit",
        ));
    }
    let version_bytes =
        read_regular_bounded_result(&version_stdout, 64 * 1024, "backend version stdout")
            .map_err(DetectionError::execution)?;
    let version_text = String::from_utf8_lossy(&version_bytes);
    let expected_line = format!("v{DETECTION_BACKEND_VERSION}");
    if !version_text.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == expected_line
            || trimmed.split_once(" - ").is_some_and(|(left, right)| {
                left.eq_ignore_ascii_case(DETECTION_BACKEND_NAME) && right == expected_line
            })
    }) {
        return Err(DetectionError::execution(format!(
            "backend version does not match required {DETECTION_BACKEND_VERSION}"
        )));
    }
    let detections_path = temp.path.join("detections.json");
    let performance_path = temp.path.join("performance.json");
    let scan_stdout = temp.path.join("scan.stdout");
    let scan_stderr = temp.path.join("scan.stderr");
    let args = vec![
        OsString::from("-e"),
        input_path.as_os_str().to_os_string(),
        OsString::from("-j"),
        OsString::from("-r"),
        rules_path.as_os_str().to_os_string(),
        OsString::from("-o"),
        detections_path.as_os_str().to_os_string(),
        OsString::from("--performance-json"),
        performance_path.as_os_str().to_os_string(),
        OsString::from("-q"),
    ];
    let watched = [
        (scan_stdout.as_path(), MAX_DETECTION_BACKEND_OUTPUT_BYTES),
        (scan_stderr.as_path(), MAX_DETECTION_BACKEND_OUTPUT_BYTES),
        (detections_path.as_path(), MAX_DETECTION_OUTPUT_FILE_BYTES),
        (performance_path.as_path(), MAX_DETECTION_PERFORMANCE_BYTES),
    ];
    let exit_code = run_process(
        &backend,
        &args,
        &temp.path,
        &scan_stdout,
        &scan_stderr,
        timeout_seconds,
        &watched,
    )?;
    let _ = read_output_file(
        &scan_stdout,
        MAX_DETECTION_BACKEND_OUTPUT_BYTES,
        "backend stdout",
        true,
    )?;
    let _ = read_output_file(
        &scan_stderr,
        MAX_DETECTION_BACKEND_OUTPUT_BYTES,
        "backend stderr",
        true,
    )?;
    if exit_code != 0 {
        return Err(DetectionError::execution(format!(
            "backend exited with non-zero status {exit_code}"
        )));
    }
    let perf_bytes = read_output_file(
        &performance_path,
        MAX_DETECTION_PERFORMANCE_BYTES,
        "backend performance JSON",
        false,
    )?;
    let performance = parse_performance(&perf_bytes)?;
    if matches!(performance.status.as_str(), "failed" | "interrupted") {
        return Err(DetectionError::execution(
            "backend reported failed or interrupted execution",
        ));
    }
    let detection_bytes = read_output_file(
        &detections_path,
        MAX_DETECTION_OUTPUT_FILE_BYTES,
        "backend detection JSON",
        false,
    )?;
    let (rules, total_matches, matched_rule_count) =
        parse_detections(&detection_bytes, projection.record_count)?;
    let effective_scan_status =
        if performance.status == "complete" && !performance.all_files_complete {
            "partial".to_owned()
        } else {
            performance.status.clone()
        };
    let status = if effective_scan_status == "complete" && performance.rule_error_count == 0 {
        "complete"
    } else {
        "partial"
    };
    let mut diagnostics = Vec::new();
    if matched_rule_count == 0 {
        diagnostics.push("no_matches".to_owned());
    }
    if performance.status == "complete" && !performance.all_files_complete {
        diagnostics.push("backend_file_status_partial".to_owned());
    }
    if status == "partial" {
        diagnostics.push("backend_partial_or_rule_errors".to_owned());
    } else {
        diagnostics.push("backend_status_complete".to_owned());
    }
    if projection.empty_line_count > 0 {
        diagnostics.push("empty_line_frames_omitted_from_projection".to_owned());
    }
    let (_, rehashed_backend) = validate_backend_executable(&backend)?;
    if rehashed_backend != backend_hash {
        return Err(DetectionError::execution(
            "backend executable changed during execution",
        ));
    }
    let outcome = DetectionOutcome {
        outcome_contract: DETECTION_OUTCOME_CONTRACT.to_owned(),
        outcome_id: String::new(),
        status: status.to_owned(),
        backend_name: DETECTION_BACKEND_NAME.to_owned(),
        backend_version: DETECTION_BACKEND_VERSION.to_owned(),
        backend_config_hash: loaded.summary.backend_config_hash.clone(),
        backend_executable_hash: backend_hash,
        backend_scan_status: effective_scan_status,
        backend_exit_code: exit_code as i64,
        experiment_id: loaded.summary.experiment_id.clone(),
        experiment_hash: loaded.summary.experiment_hash.clone(),
        pipeline_bundle_id: loaded.summary.pipeline_bundle_id.clone(),
        pipeline_bundle_hash: loaded.summary.pipeline_bundle_hash.clone(),
        ruleset_hash: loaded.summary.ruleset_hash.clone(),
        stage_id: stage.stage_id.clone(),
        ingestion_id: stage.ingestion_id.clone(),
        input_evidence_hash: projection.input_evidence_hash.clone(),
        verification_level: projection.verification_level.clone(),
        input_projection_hash: projection.hash,
        input_projection_bytes: projection.bytes,
        record_count: projection.record_count,
        empty_line_count: projection.empty_line_count,
        backend_reported_events: performance.reported_events,
        matched_rule_count,
        total_matches,
        rule_error_count: performance.rule_error_count,
        rules,
        diagnostics,
        limitations: DETECTION_LIMITATIONS
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
    };
    let (canonical, outcome) = canonical_outcome_body_and_serialize(&outcome)?;
    let mut atomic =
        AtomicNewFile::create(outcome_path, &stage.store_path).map_err(|error| match error {
            Phase4Error::OutputConflict { message } => DetectionError::conflict(message),
            other => DetectionError::Evidence(other),
        })?;
    atomic
        .writer()
        .write_all(&canonical)
        .and_then(|()| atomic.writer().write_all(b"\n"))
        .map_err(|error| DetectionError::io(format!("cannot write outcome temp file: {error}")))?;
    atomic
        .prepare()
        .and_then(|()| atomic.publish())
        .and_then(|()| atomic.sync_parent())
        .map_err(|error| match error {
            Phase4Error::OutputConflict { message } => DetectionError::conflict(message),
            other => DetectionError::Evidence(other),
        })?;
    Ok(outcome)
}

fn map_outcome_contract(
    outcome: &DetectionOutcome,
    stage: &DetectionStageInfo,
    experiment: &DetectionExperimentSummary,
    projection: &Projection,
    expected_executable_hash: &str,
) -> Result<(), DetectionError> {
    if outcome.status != "complete" {
        return Err(DetectionError::outcome(
            "incomplete detection outcome cannot be compared",
        ));
    }
    if outcome.experiment_id != experiment.experiment_id
        || outcome.experiment_hash != experiment.experiment_hash
        || outcome.pipeline_bundle_id != experiment.pipeline_bundle_id
        || outcome.pipeline_bundle_hash != experiment.pipeline_bundle_hash
        || outcome.ruleset_hash != experiment.ruleset_hash
        || outcome.backend_name != experiment.backend_name
        || outcome.backend_version != experiment.backend_version
        || outcome.backend_config_hash != experiment.backend_config_hash
    {
        return Err(DetectionError::outcome(
            "outcome binding does not match the validated experiment",
        ));
    }
    if outcome.backend_executable_hash != expected_executable_hash {
        return Err(DetectionError::outcome(
            "outcome backend executable hash differs across stages",
        ));
    }
    if outcome.stage_id != stage.stage_id
        || outcome.ingestion_id != stage.ingestion_id
        || outcome.input_evidence_hash != projection.input_evidence_hash
        || outcome.verification_level != projection.verification_level
        || outcome.record_count != projection.record_count
        || outcome.empty_line_count != projection.empty_line_count
        || outcome.input_projection_hash != projection.hash
        || outcome.input_projection_bytes != projection.bytes
    {
        return Err(DetectionError::outcome(
            "outcome does not match the verified stage evidence projection",
        ));
    }
    Ok(())
}

fn boundary_telemetry(report: &CaptureDiagnosisReport) -> DetectionTelemetryContext {
    let earliest = report
        .earliest_observed_divergence
        .as_ref()
        .map(|observation| observation.boundary_id.clone());
    let boundaries = report
        .boundaries
        .iter()
        .map(|boundary| {
            let counts = &boundary.counts;
            DetectionBoundaryTelemetry {
                boundary_id: boundary.boundary_id.clone(),
                from_stage_id: boundary.from_stage_id.clone(),
                to_stage_id: boundary.to_stage_id.clone(),
                unexpected_change_observed: counts.from_statuses.matched_unexpected_change > 0
                    || counts.to_statuses.matched_unexpected_change > 0,
                unknown_evaluation_observed: counts.from_statuses.matched_unknown > 0
                    || counts.to_statuses.matched_unknown > 0,
                unsupported_evaluation_observed: counts.from_statuses.unsupported > 0
                    || counts.to_statuses.unsupported > 0,
                disappearance_observed: counts.from_statuses.unlinked > 0,
                appearance_without_continuity_observed: counts.to_statuses.unlinked > 0,
                ambiguity_observed: counts.from_statuses.ambiguous > 0
                    || counts.to_statuses.ambiguous > 0,
                duplication_observed: counts.explicit_duplication_groups > 0,
                earliest_observed_divergence_here: earliest.as_deref()
                    == Some(boundary.boundary_id.as_str()),
            }
        })
        .collect();
    DetectionTelemetryContext {
        pipeline_id: report.pipeline_id.clone(),
        earliest_observed_divergence_boundary_id: earliest,
        first_expected_boundary_id: report
            .first_observations
            .expected_transformation
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        first_unexpected_boundary_id: report
            .first_observations
            .unexpected_transformation
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        first_disappearance_boundary_id: report
            .first_observations
            .disappearance
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        first_duplication_boundary_id: report
            .first_observations
            .duplication
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        first_ambiguity_boundary_id: report
            .first_observations
            .ambiguity
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        first_unsupported_boundary_id: report
            .first_observations
            .unsupported_transformation
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        first_unevaluable_boundary_id: report
            .first_observations
            .unevaluable_boundary
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        first_appearance_without_continuity_boundary_id: report
            .first_observations
            .appearance_without_continuity
            .as_ref()
            .map(|o| o.boundary_id.clone()),
        boundaries,
    }
}

fn matched_rule_map(outcome: &DetectionOutcome) -> BTreeMap<String, BTreeSet<u64>> {
    outcome
        .rules
        .iter()
        .map(|rule| {
            (
                rule.rule_id.clone(),
                rule.matched_record_indices.iter().copied().collect(),
            )
        })
        .collect()
}

fn telemetry_codes(
    telemetry: &DetectionBoundaryTelemetry,
    changed: bool,
    lost_without: u64,
    gained_without: u64,
    preserved: u64,
) -> Vec<String> {
    let mut codes = Vec::new();
    if !changed {
        if preserved > 0 {
            codes.push("detection_matches_preserved".to_owned());
        }
        return codes;
    }
    if telemetry.unexpected_change_observed {
        codes.push("telemetry_unexpected_change_at_boundary".to_owned());
    }
    if telemetry.unknown_evaluation_observed {
        codes.push("telemetry_unknown_evaluation_at_boundary".to_owned());
    }
    if telemetry.unsupported_evaluation_observed {
        codes.push("telemetry_unsupported_evaluation_at_boundary".to_owned());
    }
    if telemetry.disappearance_observed {
        codes.push("telemetry_disappearance_at_boundary".to_owned());
    }
    if telemetry.appearance_without_continuity_observed {
        codes.push("telemetry_appearance_without_continuity_at_boundary".to_owned());
    }
    if telemetry.ambiguity_observed {
        codes.push("telemetry_ambiguity_at_boundary".to_owned());
    }
    if telemetry.duplication_observed {
        codes.push("telemetry_duplication_at_boundary".to_owned());
    }
    if telemetry.earliest_observed_divergence_here {
        codes.push("telemetry_earliest_observed_divergence_here".to_owned());
    }
    if lost_without > 0 || gained_without > 0 {
        codes.push("unlinked_matched_record_correspondence_missing".to_owned());
    }
    if codes.is_empty() {
        codes.push("no_coincident_boundary_telemetry_observation".to_owned());
    }
    codes
}

pub fn detection_compare(
    experiment_path: &Path,
    outcomes: &BTreeMap<String, PathBuf>,
) -> Result<DetectionComparisonReport, DetectionError> {
    let loaded = load_experiment(experiment_path)?;
    let stage_ids: BTreeSet<String> = loaded
        .pipeline
        .stages
        .iter()
        .map(|stage| stage.stage_id.clone())
        .collect();
    if outcomes.len() != stage_ids.len()
        || outcomes.keys().cloned().collect::<BTreeSet<_>>() != stage_ids
    {
        return Err(DetectionError::outcome(
            "compare requires exactly one outcome manifest for every pipeline stage",
        ));
    }
    let mut parsed_outcomes = BTreeMap::new();
    let mut executable_hash: Option<String> = None;
    let mut projections = BTreeMap::new();
    for stage in &loaded.pipeline.stages {
        let path = outcomes
            .get(&stage.stage_id)
            .ok_or_else(|| DetectionError::outcome("missing stage outcome manifest"))?;
        let outcome = detection_read_outcome(path)?;
        if outcome.stage_id != stage.stage_id {
            return Err(DetectionError::outcome(
                "outcome stage_id does not match the supplied stage key",
            ));
        }
        let projection = project_stage(stage, None)?;
        match &executable_hash {
            None => executable_hash = Some(outcome.backend_executable_hash.clone()),
            Some(expected) if expected != &outcome.backend_executable_hash => {
                return Err(DetectionError::outcome(
                    "outcome backend executable hash differs across stages",
                ));
            }
            _ => {}
        }
        map_outcome_contract(
            &outcome,
            stage,
            &loaded.summary,
            &projection,
            executable_hash
                .as_deref()
                .unwrap_or(&outcome.backend_executable_hash),
        )?;
        projections.insert(stage.stage_id.clone(), projection);
        parsed_outcomes.insert(stage.stage_id.clone(), outcome);
    }
    let _ = &projections;
    let diagnosis = diagnose_capture_bundle(&loaded.pipeline_path)?;
    let telemetry_context = boundary_telemetry(&diagnosis);
    let telemetry_by_boundary: BTreeMap<&str, &DetectionBoundaryTelemetry> = telemetry_context
        .boundaries
        .iter()
        .map(|boundary| (boundary.boundary_id.as_str(), boundary))
        .collect();
    let mut summary = DetectionChangeSummary {
        boundary_count: loaded.pipeline.boundaries.len() as u64,
        ..DetectionChangeSummary::default()
    };
    let mut rule_changes = Vec::new();
    let mut rule_changes_truncated = false;
    for (boundary_index, boundary) in loaded.pipeline.boundaries.iter().enumerate() {
        let from_outcome = parsed_outcomes
            .get(&boundary.from_stage_id)
            .ok_or_else(|| DetectionError::outcome("validated stage outcome missing"))?;
        let to_outcome = parsed_outcomes
            .get(&boundary.to_stage_id)
            .ok_or_else(|| DetectionError::outcome("validated stage outcome missing"))?;
        let from_rules = matched_rule_map(from_outcome);
        let to_rules = matched_rule_map(to_outcome);
        let mut rule_ids: BTreeSet<String> = from_rules.keys().cloned().collect();
        rule_ids.extend(to_rules.keys().cloned());
        let telemetry = telemetry_by_boundary
            .get(boundary.boundary_id.as_str())
            .ok_or_else(|| DetectionError::outcome("pipeline diagnosis boundary is missing"))?;
        let outgoing_any: BTreeSet<u64> =
            boundary.links.iter().map(|link| link.from_record).collect();
        let incoming_any: BTreeSet<u64> =
            boundary.links.iter().map(|link| link.to_record).collect();
        for rule_id in rule_ids {
            let from_set = from_rules.get(&rule_id).cloned().unwrap_or_default();
            let to_set = to_rules.get(&rule_id).cloned().unwrap_or_default();
            let mut preserved = 0u64;
            let mut lost = 0u64;
            let mut gained = 0u64;
            let mut ambiguous = 0u64;
            for link in &boundary.links {
                let from_matched = from_set.contains(&link.from_record);
                let to_matched = to_set.contains(&link.to_record);
                if link.ambiguous {
                    if from_matched || to_matched {
                        ambiguous += 1;
                    }
                } else {
                    match (from_matched, to_matched) {
                        (true, true) => preserved += 1,
                        (true, false) => lost += 1,
                        (false, true) => gained += 1,
                        (false, false) => {}
                    }
                }
            }
            let lost_without = from_set
                .iter()
                .filter(|index| !outgoing_any.contains(index))
                .count() as u64;
            let gained_without = to_set
                .iter()
                .filter(|index| !incoming_any.contains(index))
                .count() as u64;
            let changed =
                lost > 0 || gained > 0 || lost_without > 0 || gained_without > 0 || ambiguous > 0;
            summary.rule_change_entries = summary
                .rule_change_entries
                .checked_add(1)
                .ok_or_else(|| DetectionError::outcome("rule change entry count overflow"))?;
            if changed {
                summary.changed_rule_boundaries += 1;
            }
            summary.preserved_matches += preserved;
            summary.lost_matches += lost;
            summary.gained_matches += gained;
            summary.lost_without_correspondence += lost_without;
            summary.gained_without_correspondence += gained_without;
            summary.ambiguous_correspondence += ambiguous;
            let codes =
                telemetry_codes(telemetry, changed, lost_without, gained_without, preserved);
            if rule_changes.len() >= MAX_DETECTION_RULE_CHANGES {
                rule_changes_truncated = true;
            } else {
                rule_changes.push(DetectionRuleBoundaryChange {
                    boundary_id: boundary.boundary_id.clone(),
                    from_stage_id: boundary.from_stage_id.clone(),
                    to_stage_id: boundary.to_stage_id.clone(),
                    rule_id,
                    from_match_count: from_set.len() as u64,
                    to_match_count: to_set.len() as u64,
                    preserved_matches: preserved,
                    lost_matches: lost,
                    gained_matches: gained,
                    lost_without_correspondence: lost_without,
                    gained_without_correspondence: gained_without,
                    ambiguous_correspondence: ambiguous,
                    changed,
                    telemetry_observation_codes: codes,
                });
            }
        }
        let _ = boundary_index;
    }
    let mut stages = Vec::with_capacity(loaded.pipeline.stages.len());
    for stage in &loaded.pipeline.stages {
        let outcome = parsed_outcomes
            .get(&stage.stage_id)
            .ok_or_else(|| DetectionError::outcome("validated stage outcome missing"))?;
        stages.push(DetectionComparisonStage {
            stage_id: stage.stage_id.clone(),
            outcome_id: outcome.outcome_id.clone(),
            status: outcome.status.clone(),
            matched_rule_count: outcome.matched_rule_count,
            total_matches: outcome.total_matches,
        });
    }
    let report = DetectionComparisonReport {
        report_contract: DETECTION_COMPARISON_REPORT_CONTRACT.to_owned(),
        status: "compared".to_owned(),
        experiment_id: loaded.summary.experiment_id,
        experiment_hash: loaded.summary.experiment_hash,
        pipeline_id: loaded.summary.pipeline_id,
        pipeline_bundle_id: loaded.summary.pipeline_bundle_id,
        pipeline_bundle_hash: loaded.summary.pipeline_bundle_hash,
        ruleset_hash: loaded.summary.ruleset_hash,
        backend_name: loaded.summary.backend_name,
        backend_version: loaded.summary.backend_version,
        backend_config_hash: loaded.summary.backend_config_hash,
        stages,
        summary,
        rule_changes,
        rule_changes_truncated,
        telemetry_context,
        limitations: DETECTION_LIMITATIONS
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
    };
    let rendered = serde_json::to_vec(&report)
        .map_err(|error| DetectionError::outcome(format!("cannot serialize report: {error}")))?;
    if rendered.len() > MAX_DETECTION_REPORT_BYTES {
        return Err(DetectionError::outcome(
            "rendered detection comparison report exceeds maximum size",
        ));
    }
    Ok(report)
}
