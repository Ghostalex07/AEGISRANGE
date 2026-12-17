use crate::experiment_contract::{
    CANONICAL_JSON_CONTRACT, ExperimentDefinition, JsonNumber, JsonValue, Selector,
    TRANSFORM_CONTRACT, Transformation, canonicalize_json_value, parse_experiment_definition,
    parse_json_value,
};
use crate::experiment_manifest::{EXPERIMENT_MANIFEST_CONTRACT, MAX_EXPERIMENT_MANIFEST_BYTES};
use crate::hashing::{
    ExperimentStreamHasher, experiment_definition_hash, experiment_id, experiment_manifest_hash,
    experiment_run_id, is_valid_blake3_hash,
};
use crate::reconstruct::Phase4Error;
use crate::replay::ReplaySource;
use crate::replay_manifest::push_json_string;
use crate::transform::{InputFrame, TransformError, execute_experiment_definition};
use crate::validation::{EXIT_EXPERIMENT_MANIFEST_INVALID, EXIT_IO};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

const MANIFEST_KEYS: [&str; 23] = [
    "canonical_json_contract",
    "definition",
    "definition_hash",
    "experiment_id",
    "full_source_hash",
    "ingestion_id",
    "ingestion_state",
    "input_byte_count",
    "input_empty_line_count",
    "input_evidence_hash",
    "input_record_count",
    "manifest_contract",
    "manifest_hash",
    "output_byte_count",
    "output_empty_line_count",
    "output_record_count",
    "output_stream_hash",
    "run_id",
    "source_contract",
    "status",
    "steps",
    "transform_contract",
    "verification_level",
];

const STEP_KEYS: [&str; 9] = [
    "affected_record_count",
    "after_stream_hash",
    "before_stream_hash",
    "op",
    "output_byte_count",
    "output_empty_line_count",
    "output_record_count",
    "step_index",
    "transform_id",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifyIssue {
    pub code: String,
    pub message: String,
}

impl VerifyIssue {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExperimentVerifyReport {
    pub verified: bool,
    pub status: String,
    pub scope: String,
    pub canonical_format: Option<bool>,
    pub experiment_id: Option<String>,
    pub definition_hash: Option<String>,
    pub run_id: Option<String>,
    pub manifest_hash: Option<String>,
    pub ingestion_id: Option<String>,
    pub ingestion_state: Option<String>,
    pub verification_level: Option<String>,
    pub source_contract: Option<String>,
    pub full_source_hash: Option<String>,
    pub input_evidence_hash: Option<String>,
    pub input_byte_count: Option<u64>,
    pub input_record_count: Option<u64>,
    pub input_empty_line_count: Option<u64>,
    pub output_stream_hash: Option<String>,
    pub output_byte_count: Option<u64>,
    pub output_record_count: Option<u64>,
    pub output_empty_line_count: Option<u64>,
    pub actual_output_stream_hash: Option<String>,
    pub actual_output_byte_count: Option<u64>,
    pub actual_output_record_count: Option<u64>,
    pub actual_output_empty_line_count: Option<u64>,
    pub output_status: Option<String>,
    pub output_first_difference_offset: Option<u64>,
    pub output_expected_byte: Option<u8>,
    pub output_actual_byte: Option<u8>,
    pub steps_consistent: bool,
    pub steps_verified: bool,
    pub source_evidence_verified: bool,
    pub reexecution_verified: bool,
    pub output_verified: bool,
    pub issues: Vec<VerifyIssue>,
    pub limitations: Vec<String>,
}

impl ExperimentVerifyReport {
    fn failed_error(error: &ExperimentVerifyError, store_requested: bool) -> Self {
        let mut report = Self {
            verified: false,
            status: "failed".to_owned(),
            scope: if store_requested {
                "store_verified".to_owned()
            } else {
                "self_contained".to_owned()
            },
            canonical_format: None,
            experiment_id: None,
            definition_hash: None,
            run_id: None,
            manifest_hash: None,
            ingestion_id: None,
            ingestion_state: None,
            verification_level: None,
            source_contract: None,
            full_source_hash: None,
            input_evidence_hash: None,
            input_byte_count: None,
            input_record_count: None,
            input_empty_line_count: None,
            output_stream_hash: None,
            output_byte_count: None,
            output_record_count: None,
            output_empty_line_count: None,
            actual_output_stream_hash: None,
            actual_output_byte_count: None,
            actual_output_record_count: None,
            actual_output_empty_line_count: None,
            output_status: error.output_status().map(str::to_owned),
            output_first_difference_offset: None,
            output_expected_byte: None,
            output_actual_byte: None,
            steps_consistent: false,
            steps_verified: false,
            source_evidence_verified: false,
            reexecution_verified: false,
            output_verified: false,
            issues: vec![VerifyIssue::new(error.code(), error.to_string())],
            limitations: vec![
                "unkeyed BLAKE3 hashes provide integrity/consistency, not authenticity against a consistent rewrite".to_owned(),
            ],
        };
        if !store_requested {
            report.limitations.push(
                "source evidence was not verified because --store was not provided".to_owned(),
            );
        }
        report
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ExperimentVerifyError {
    #[error("manifest access error: {message}")]
    ManifestAccess { message: String },
    #[error("{message}")]
    ManifestInvalid { message: String },
    #[error("output access error ({status}): {message}")]
    OutputAccess {
        status: &'static str,
        message: String,
    },
    #[error("path conflict: {message}")]
    PathConflict { message: String },
    #[error(transparent)]
    Evidence(#[from] Phase4Error),
    #[error("verification I/O error: {message}")]
    VerificationIo { message: String },
    #[error("evidence stream error ({code}): {message}")]
    StreamEvidence {
        code: &'static str,
        exit_code: u8,
        message: String,
    },
}

impl ExperimentVerifyError {
    pub fn code(&self) -> &str {
        match self {
            Self::ManifestAccess { .. } => "MANIFEST_ACCESS_ERROR",
            Self::ManifestInvalid { .. } => "EXPERIMENT_MANIFEST_INVALID",
            Self::OutputAccess { .. } => "OUTPUT_ACCESS_ERROR",
            Self::PathConflict { .. } => "OUTPUT_CONFLICT",
            Self::Evidence(error) => error.code(),
            Self::VerificationIo { .. } => "VERIFICATION_IO_ERROR",
            Self::StreamEvidence { code, .. } => code,
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::ManifestAccess { .. }
            | Self::OutputAccess { .. }
            | Self::PathConflict { .. }
            | Self::VerificationIo { .. } => EXIT_IO,
            Self::ManifestInvalid { .. } => EXIT_EXPERIMENT_MANIFEST_INVALID,
            Self::Evidence(error) => error.exit_code(),
            Self::StreamEvidence { exit_code, .. } => *exit_code,
        }
    }

    fn output_status(&self) -> Option<&'static str> {
        match self {
            Self::OutputAccess { status, .. } => Some(status),
            _ => None,
        }
    }

    pub fn to_report(&self, store_requested: bool) -> ExperimentVerifyReport {
        ExperimentVerifyReport::failed_error(self, store_requested)
    }
}

impl From<io::Error> for ExperimentVerifyError {
    fn from(error: io::Error) -> Self {
        Self::VerificationIo {
            message: error.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ManifestStep {
    pub(crate) step_index: u64,
    pub(crate) transform_id: String,
    pub(crate) op: String,
    pub(crate) affected_record_count: u64,
    pub(crate) before_stream_hash: String,
    pub(crate) after_stream_hash: String,
    pub(crate) output_byte_count: u64,
    pub(crate) output_record_count: u64,
    pub(crate) output_empty_line_count: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedManifest {
    pub(crate) manifest_contract: String,
    pub(crate) transform_contract: String,
    pub(crate) canonical_json_contract: String,
    pub(crate) definition_hash: String,
    pub(crate) experiment_id: String,
    pub(crate) definition: ExperimentDefinition,
    pub(crate) definition_canonical_bytes: Vec<u8>,
    pub(crate) ingestion_id: String,
    pub(crate) ingestion_state: String,
    pub(crate) verification_level: String,
    pub(crate) source_contract: Option<String>,
    pub(crate) full_source_hash: Option<String>,
    pub(crate) input_evidence_hash: String,
    pub(crate) input_byte_count: u64,
    pub(crate) input_record_count: u64,
    pub(crate) input_empty_line_count: u64,
    pub(crate) output_stream_hash: String,
    pub(crate) output_byte_count: u64,
    pub(crate) output_record_count: u64,
    pub(crate) output_empty_line_count: u64,
    pub(crate) steps: Vec<ManifestStep>,
    pub(crate) status: String,
    pub(crate) manifest_hash: String,
    pub(crate) run_id: String,
    pub(crate) canonical_format: bool,
}

fn manifest_invalid(message: impl Into<String>) -> ExperimentVerifyError {
    ExperimentVerifyError::ManifestInvalid {
        message: message.into(),
    }
}

fn is_hex_id(value: &str, prefix: &str, hex_chars: usize) -> bool {
    let Some(rest) = value.strip_prefix(prefix) else {
        return false;
    };
    rest.len() == hex_chars
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn check_keys(
    object: &BTreeMap<String, JsonValue>,
    expected: &[&str],
    label: &str,
) -> Result<(), ExperimentVerifyError> {
    if object.len() != expected.len() {
        return Err(manifest_invalid(format!(
            "manifest {label} has {} fields; expected {}",
            object.len(),
            expected.len()
        )));
    }
    for key in expected {
        if !object.contains_key(*key) {
            return Err(manifest_invalid(format!(
                "manifest {label} is missing required field '{key}'"
            )));
        }
    }
    Ok(())
}

fn take_string(
    object: &mut BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<String, ExperimentVerifyError> {
    match object.remove(key) {
        Some(JsonValue::String(value)) => Ok(value),
        _ => Err(manifest_invalid(format!(
            "manifest field '{key}' must be a string"
        ))),
    }
}

fn take_optional_string(
    object: &mut BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<Option<String>, ExperimentVerifyError> {
    match object.remove(key) {
        Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(value)) => Ok(Some(value)),
        _ => Err(manifest_invalid(format!(
            "manifest field '{key}' must be a string or null"
        ))),
    }
}

fn take_u64(
    object: &mut BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<u64, ExperimentVerifyError> {
    match object.remove(key) {
        Some(JsonValue::Number(JsonNumber::Unsigned(value))) => Ok(value),
        Some(JsonValue::Number(JsonNumber::Signed(value))) if value >= 0 => Ok(value as u64),
        _ => Err(manifest_invalid(format!(
            "manifest field '{key}' must be a non-negative exact integer"
        ))),
    }
}

fn validate_common_strings(parsed: &ParsedManifest) -> Result<(), ExperimentVerifyError> {
    if parsed.manifest_contract != EXPERIMENT_MANIFEST_CONTRACT {
        return Err(manifest_invalid("unsupported manifest contract"));
    }
    if parsed.transform_contract != TRANSFORM_CONTRACT {
        return Err(manifest_invalid("unsupported transform contract"));
    }
    if parsed.canonical_json_contract != CANONICAL_JSON_CONTRACT {
        return Err(manifest_invalid("unsupported canonical JSON contract"));
    }
    if parsed.status != "complete" {
        return Err(manifest_invalid("manifest status must be complete"));
    }
    if !matches!(
        parsed.ingestion_state.as_str(),
        "complete" | "in_progress_at_eof"
    ) {
        return Err(manifest_invalid("unsupported ingestion_state"));
    }
    if !is_valid_blake3_hash(&parsed.definition_hash)
        || !is_hex_id(&parsed.experiment_id, "exp_", 32)
        || !is_hex_id(&parsed.ingestion_id, "ing_", 32)
        || !is_valid_blake3_hash(&parsed.input_evidence_hash)
        || !is_valid_blake3_hash(&parsed.output_stream_hash)
        || !is_valid_blake3_hash(&parsed.manifest_hash)
        || !is_hex_id(&parsed.run_id, "run_", 32)
    {
        return Err(manifest_invalid(
            "invalid hash or identifier format in manifest",
        ));
    }
    if parsed.verification_level == "legacy_migrated_internal_only"
        && parsed.ingestion_state == "in_progress_at_eof"
    {
        return Err(manifest_invalid(
            "legacy_migrated_internal_only requires complete evidence, not in_progress_at_eof",
        ));
    }
    match parsed.verification_level.as_str() {
        "modern_source_verified" => {
            if parsed.source_contract.as_deref() != Some("aegis.source.v1")
                || !parsed
                    .full_source_hash
                    .as_deref()
                    .is_some_and(is_valid_blake3_hash)
            {
                return Err(manifest_invalid(
                    "modern_source_verified requires aegis.source.v1 and a valid full_source_hash",
                ));
            }
        }
        "legacy_migrated_internal_only" => {
            if parsed.source_contract.is_some() || parsed.full_source_hash.is_some() {
                return Err(manifest_invalid(
                    "legacy_migrated_internal_only requires null source_contract and full_source_hash",
                ));
            }
        }
        _ => return Err(manifest_invalid("unsupported verification_level")),
    }
    Ok(())
}

fn parse_manifest_steps(value: JsonValue) -> Result<Vec<ManifestStep>, ExperimentVerifyError> {
    let JsonValue::Array(values) = value else {
        return Err(manifest_invalid("manifest field 'steps' must be an array"));
    };
    if values.len() > 64 {
        return Err(manifest_invalid("manifest has more than 64 steps"));
    }
    let mut steps = Vec::with_capacity(values.len());
    for (index, value) in values.into_iter().enumerate() {
        let JsonValue::Object(mut object) = value else {
            return Err(manifest_invalid(format!(
                "manifest step {index} must be an object"
            )));
        };
        check_keys(&object, &STEP_KEYS, &format!("step {index}"))?;
        let step = ManifestStep {
            affected_record_count: take_u64(&mut object, "affected_record_count")?,
            after_stream_hash: take_string(&mut object, "after_stream_hash")?,
            before_stream_hash: take_string(&mut object, "before_stream_hash")?,
            op: take_string(&mut object, "op")?,
            output_byte_count: take_u64(&mut object, "output_byte_count")?,
            output_empty_line_count: take_u64(&mut object, "output_empty_line_count")?,
            output_record_count: take_u64(&mut object, "output_record_count")?,
            step_index: take_u64(&mut object, "step_index")?,
            transform_id: take_string(&mut object, "transform_id")?,
        };
        if step.transform_id.is_empty()
            || step.op.is_empty()
            || !is_valid_blake3_hash(&step.before_stream_hash)
            || !is_valid_blake3_hash(&step.after_stream_hash)
        {
            return Err(manifest_invalid(format!(
                "manifest step {index} has invalid identifiers or hashes"
            )));
        }
        steps.push(step);
    }
    Ok(steps)
}

fn push_key(output: &mut String, key: &str) {
    push_json_string(output, key);
    output.push(':');
}

fn push_u64(output: &mut String, value: u64) {
    let _ = write!(output, "{value}");
}

fn push_nullable(output: &mut String, value: Option<&str>) {
    match value {
        Some(value) => push_json_string(output, value),
        None => output.push_str("null"),
    }
}

fn push_step(output: &mut String, step: &ManifestStep) {
    output.push('{');
    push_key(output, "affected_record_count");
    push_u64(output, step.affected_record_count);
    output.push(',');
    push_key(output, "after_stream_hash");
    push_json_string(output, &step.after_stream_hash);
    output.push(',');
    push_key(output, "before_stream_hash");
    push_json_string(output, &step.before_stream_hash);
    output.push(',');
    push_key(output, "op");
    push_json_string(output, &step.op);
    output.push(',');
    push_key(output, "output_byte_count");
    push_u64(output, step.output_byte_count);
    output.push(',');
    push_key(output, "output_empty_line_count");
    push_u64(output, step.output_empty_line_count);
    output.push(',');
    push_key(output, "output_record_count");
    push_u64(output, step.output_record_count);
    output.push(',');
    push_key(output, "step_index");
    push_u64(output, step.step_index);
    output.push(',');
    push_key(output, "transform_id");
    push_json_string(output, &step.transform_id);
    output.push('}');
}

fn serialize_manifest(
    parsed: &ParsedManifest,
    manifest_hash: Option<&str>,
    run_id: Option<&str>,
) -> Vec<u8> {
    let definition_text = std::str::from_utf8(&parsed.definition_canonical_bytes)
        .expect("validated canonical definition is UTF-8");
    let mut output = String::new();
    output.push('{');
    push_key(&mut output, "canonical_json_contract");
    push_json_string(&mut output, &parsed.canonical_json_contract);
    output.push(',');
    push_key(&mut output, "definition");
    output.push_str(definition_text);
    output.push(',');
    push_key(&mut output, "definition_hash");
    push_json_string(&mut output, &parsed.definition_hash);
    output.push(',');
    push_key(&mut output, "experiment_id");
    push_json_string(&mut output, &parsed.experiment_id);
    output.push(',');
    push_key(&mut output, "full_source_hash");
    push_nullable(&mut output, parsed.full_source_hash.as_deref());
    output.push(',');
    push_key(&mut output, "ingestion_id");
    push_json_string(&mut output, &parsed.ingestion_id);
    output.push(',');
    push_key(&mut output, "ingestion_state");
    push_json_string(&mut output, &parsed.ingestion_state);
    output.push(',');
    push_key(&mut output, "input_byte_count");
    push_u64(&mut output, parsed.input_byte_count);
    output.push(',');
    push_key(&mut output, "input_empty_line_count");
    push_u64(&mut output, parsed.input_empty_line_count);
    output.push(',');
    push_key(&mut output, "input_evidence_hash");
    push_json_string(&mut output, &parsed.input_evidence_hash);
    output.push(',');
    push_key(&mut output, "input_record_count");
    push_u64(&mut output, parsed.input_record_count);
    output.push(',');
    push_key(&mut output, "manifest_contract");
    push_json_string(&mut output, &parsed.manifest_contract);
    output.push(',');
    if let Some(hash) = manifest_hash {
        push_key(&mut output, "manifest_hash");
        push_json_string(&mut output, hash);
        output.push(',');
    }
    push_key(&mut output, "output_byte_count");
    push_u64(&mut output, parsed.output_byte_count);
    output.push(',');
    push_key(&mut output, "output_empty_line_count");
    push_u64(&mut output, parsed.output_empty_line_count);
    output.push(',');
    push_key(&mut output, "output_record_count");
    push_u64(&mut output, parsed.output_record_count);
    output.push(',');
    push_key(&mut output, "output_stream_hash");
    push_json_string(&mut output, &parsed.output_stream_hash);
    output.push(',');
    if let Some(run_id) = run_id {
        push_key(&mut output, "run_id");
        push_json_string(&mut output, run_id);
        output.push(',');
    }
    push_key(&mut output, "source_contract");
    push_nullable(&mut output, parsed.source_contract.as_deref());
    output.push(',');
    push_key(&mut output, "status");
    push_json_string(&mut output, &parsed.status);
    output.push(',');
    push_key(&mut output, "steps");
    output.push('[');
    for (index, step) in parsed.steps.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        push_step(&mut output, step);
    }
    output.push(']');
    output.push(',');
    push_key(&mut output, "transform_contract");
    push_json_string(&mut output, &parsed.transform_contract);
    output.push(',');
    push_key(&mut output, "verification_level");
    push_json_string(&mut output, &parsed.verification_level);
    output.push('}');
    output.into_bytes()
}

pub(crate) fn parse_manifest_bytes(bytes: &[u8]) -> Result<ParsedManifest, ExperimentVerifyError> {
    if bytes.len() > MAX_EXPERIMENT_MANIFEST_BYTES {
        return Err(manifest_invalid(format!(
            "manifest exceeds maximum size of {MAX_EXPERIMENT_MANIFEST_BYTES} bytes"
        )));
    }
    let value = parse_json_value(bytes)
        .map_err(|error| manifest_invalid(format!("manifest JSON rejected: {error}")))?;
    let JsonValue::Object(mut object) = value else {
        return Err(manifest_invalid("manifest root must be an object"));
    };
    check_keys(&object, &MANIFEST_KEYS, "root")?;
    let definition_value = object
        .remove("definition")
        .ok_or_else(|| manifest_invalid("missing definition"))?;
    if definition_value.as_object().is_none() {
        return Err(manifest_invalid(
            "manifest field 'definition' must be an object",
        ));
    }
    let definition_canonical_bytes = canonicalize_json_value(&definition_value)
        .map_err(|error| manifest_invalid(format!("embedded definition encoding: {error}")))?;
    let definition = parse_experiment_definition(&definition_canonical_bytes)
        .map_err(|error| manifest_invalid(format!("embedded definition invalid: {error}")))?;
    let mut parsed = ParsedManifest {
        manifest_contract: take_string(&mut object, "manifest_contract")?,
        transform_contract: take_string(&mut object, "transform_contract")?,
        canonical_json_contract: take_string(&mut object, "canonical_json_contract")?,
        definition_hash: take_string(&mut object, "definition_hash")?,
        experiment_id: take_string(&mut object, "experiment_id")?,
        definition,
        definition_canonical_bytes,
        ingestion_id: take_string(&mut object, "ingestion_id")?,
        ingestion_state: take_string(&mut object, "ingestion_state")?,
        verification_level: take_string(&mut object, "verification_level")?,
        source_contract: take_optional_string(&mut object, "source_contract")?,
        full_source_hash: take_optional_string(&mut object, "full_source_hash")?,
        input_evidence_hash: take_string(&mut object, "input_evidence_hash")?,
        input_byte_count: take_u64(&mut object, "input_byte_count")?,
        input_record_count: take_u64(&mut object, "input_record_count")?,
        input_empty_line_count: take_u64(&mut object, "input_empty_line_count")?,
        output_stream_hash: take_string(&mut object, "output_stream_hash")?,
        output_byte_count: take_u64(&mut object, "output_byte_count")?,
        output_record_count: take_u64(&mut object, "output_record_count")?,
        output_empty_line_count: take_u64(&mut object, "output_empty_line_count")?,
        steps: parse_manifest_steps(
            object
                .remove("steps")
                .ok_or_else(|| manifest_invalid("missing steps"))?,
        )?,
        status: take_string(&mut object, "status")?,
        manifest_hash: take_string(&mut object, "manifest_hash")?,
        run_id: take_string(&mut object, "run_id")?,
        canonical_format: false,
    };
    validate_common_strings(&parsed)?;
    let canonical_full =
        serialize_manifest(&parsed, Some(&parsed.manifest_hash), Some(&parsed.run_id));
    parsed.canonical_format = canonical_full == bytes;
    Ok(parsed)
}

fn open_readonly_nonblocking(path: &Path) -> io::Result<File> {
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

pub(crate) fn read_manifest_file(path: &Path) -> Result<Vec<u8>, ExperimentVerifyError> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        let status = if error.kind() == io::ErrorKind::NotFound {
            "missing"
        } else {
            "inaccessible"
        };
        ExperimentVerifyError::ManifestAccess {
            message: format!(
                "cannot access manifest '{}' ({status}): {error}",
                path.display()
            ),
        }
    })?;
    if !metadata.is_file() {
        return Err(ExperimentVerifyError::ManifestAccess {
            message: format!("manifest is not a regular file: {}", path.display()),
        });
    }
    if metadata.len() > MAX_EXPERIMENT_MANIFEST_BYTES as u64 {
        return Err(manifest_invalid(format!(
            "manifest exceeds maximum size of {MAX_EXPERIMENT_MANIFEST_BYTES} bytes"
        )));
    }
    let file =
        open_readonly_nonblocking(path).map_err(|error| ExperimentVerifyError::ManifestAccess {
            message: format!("cannot open manifest '{}': {error}", path.display()),
        })?;
    let opened_metadata =
        file.metadata()
            .map_err(|error| ExperimentVerifyError::ManifestAccess {
                message: format!("cannot inspect manifest '{}': {error}", path.display()),
            })?;
    if !opened_metadata.is_file() {
        return Err(ExperimentVerifyError::ManifestAccess {
            message: format!("manifest is not a regular file: {}", path.display()),
        });
    }
    let mut bytes = Vec::new();
    file.take((MAX_EXPERIMENT_MANIFEST_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| ExperimentVerifyError::ManifestAccess {
            message: format!("cannot read manifest '{}': {error}", path.display()),
        })?;
    if bytes.len() > MAX_EXPERIMENT_MANIFEST_BYTES {
        return Err(manifest_invalid(format!(
            "manifest exceeds maximum size of {MAX_EXPERIMENT_MANIFEST_BYTES} bytes"
        )));
    }
    Ok(bytes)
}

fn open_output_file(path: &Path) -> Result<(File, u64), ExperimentVerifyError> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        let status = if error.kind() == io::ErrorKind::NotFound {
            "missing"
        } else {
            "inaccessible"
        };
        ExperimentVerifyError::OutputAccess {
            status,
            message: format!(
                "cannot access output '{}' ({status}): {error}",
                path.display()
            ),
        }
    })?;
    if !metadata.is_file() {
        return Err(ExperimentVerifyError::OutputAccess {
            status: "not_regular",
            message: format!("output is not a regular file: {}", path.display()),
        });
    }
    let file =
        open_readonly_nonblocking(path).map_err(|error| ExperimentVerifyError::OutputAccess {
            status: "inaccessible",
            message: format!("cannot open output '{}': {error}", path.display()),
        })?;
    let opened_metadata = file
        .metadata()
        .map_err(|error| ExperimentVerifyError::OutputAccess {
            status: "inaccessible",
            message: format!("cannot inspect output '{}': {error}", path.display()),
        })?;
    if !opened_metadata.is_file() {
        return Err(ExperimentVerifyError::OutputAccess {
            status: "not_regular",
            message: format!("output is not a regular file: {}", path.display()),
        });
    }
    Ok((file, opened_metadata.len()))
}

fn same_physical_path(first: &Path, second: &Path) -> bool {
    if first == second {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(left), Ok(right)) = (std::fs::metadata(first), std::fs::metadata(second)) {
            return left.dev() == right.dev() && left.ino() == right.ino();
        }
    }
    match (std::fs::canonicalize(first), std::fs::canonicalize(second)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub(crate) fn equivalent_path(first: &Path, second: &Path) -> bool {
    if same_physical_path(first, second) {
        return true;
    }
    let normalize = |path: &Path| -> Option<PathBuf> {
        let name = path.file_name()?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent = std::fs::canonicalize(parent).ok()?;
        Some(parent.join(name))
    };
    match (normalize(first), normalize(second)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

pub(crate) fn store_sidecars(store: &Path) -> [PathBuf; 3] {
    ["-wal", "-shm", "-journal"].map(|suffix| {
        let mut path = store.as_os_str().to_os_string();
        path.push(suffix);
        PathBuf::from(path)
    })
}

fn check_path_conflicts(
    manifest_path: &Path,
    output_path: &Path,
    store_path: Option<&Path>,
) -> Result<(), ExperimentVerifyError> {
    if equivalent_path(manifest_path, output_path) {
        return Err(ExperimentVerifyError::PathConflict {
            message: "manifest and output paths must be distinct".to_owned(),
        });
    }
    if let Some(store) = store_path {
        let sidecars = store_sidecars(store);
        for (label, target) in [("manifest", manifest_path), ("output", output_path)] {
            if equivalent_path(target, store)
                || sidecars
                    .iter()
                    .any(|sidecar| equivalent_path(target, sidecar))
            {
                return Err(ExperimentVerifyError::PathConflict {
                    message: format!(
                        "{label} path must not resolve to the evidence store or its SQLite sidecars"
                    ),
                });
            }
        }
    }
    Ok(())
}

fn push_issue(issues: &mut Vec<VerifyIssue>, code: &str, message: impl Into<String>) {
    issues.push(VerifyIssue::new(code, message));
}

fn push_issue_once(issues: &mut Vec<VerifyIssue>, code: &str, message: impl Into<String>) {
    if !issues.iter().any(|issue| issue.code == code) {
        issues.push(VerifyIssue::new(code, message));
    }
}

pub(crate) fn self_consistency_issues(parsed: &ParsedManifest) -> Vec<VerifyIssue> {
    let mut issues = Vec::new();
    let recomputed_definition_hash = experiment_definition_hash(&parsed.definition_canonical_bytes);
    let recomputed_experiment_id = experiment_id(&recomputed_definition_hash);
    if recomputed_definition_hash != parsed.definition_hash {
        push_issue(
            &mut issues,
            "DEFINITION_HASH_MISMATCH",
            format!(
                "declared definition_hash {} does not match recomputed {}",
                parsed.definition_hash, recomputed_definition_hash
            ),
        );
    }
    if recomputed_experiment_id != parsed.experiment_id {
        push_issue(
            &mut issues,
            "EXPERIMENT_ID_MISMATCH",
            format!(
                "declared experiment_id {} does not match recomputed {}",
                parsed.experiment_id, recomputed_experiment_id
            ),
        );
    }
    let body_bytes = serialize_manifest(parsed, None, None);
    let recomputed_manifest_hash = experiment_manifest_hash(&body_bytes);
    let recomputed_run_id = experiment_run_id(&recomputed_manifest_hash);
    if recomputed_manifest_hash != parsed.manifest_hash {
        push_issue(
            &mut issues,
            "MANIFEST_HASH_MISMATCH",
            format!(
                "declared manifest_hash {} does not match recomputed {}",
                parsed.manifest_hash, recomputed_manifest_hash
            ),
        );
    }
    if recomputed_run_id != parsed.run_id {
        push_issue(
            &mut issues,
            "RUN_ID_MISMATCH",
            format!(
                "declared run_id {} does not match recomputed {}",
                parsed.run_id, recomputed_run_id
            ),
        );
    }
    if parsed.ingestion_id != parsed.definition.source_ingestion_id() {
        push_issue(
            &mut issues,
            "INGESTION_ID_MISMATCH",
            "manifest ingestion_id does not match embedded definition source.ingestion_id",
        );
    }
    if parsed.transform_contract != parsed.definition.transform_contract() {
        push_issue(
            &mut issues,
            "TRANSFORM_CONTRACT_MISMATCH",
            "manifest transform_contract does not match embedded definition",
        );
    }
    if parsed.verification_level == "modern_source_verified"
        && parsed.full_source_hash.as_deref() != Some(parsed.input_evidence_hash.as_str())
    {
        push_issue(
            &mut issues,
            "SOURCE_HASH_MISMATCH",
            "modern manifest input_evidence_hash must equal full_source_hash",
        );
    }
    if parsed.output_empty_line_count != parsed.input_empty_line_count {
        push_issue(
            &mut issues,
            "EMPTY_LINE_INVARIANT_MISMATCH",
            "v1 transformations must preserve the input empty-line count",
        );
    }
    if parsed.steps.is_empty()
        && (parsed.output_byte_count != parsed.input_byte_count
            || parsed.output_record_count != parsed.input_record_count)
    {
        push_issue(
            &mut issues,
            "ZERO_STEP_COUNT_MISMATCH",
            "zero-transformation output counts must equal input counts",
        );
    }
    let limits = parsed.definition.limits();
    if parsed.output_byte_count > limits.max_output_bytes
        || parsed.output_record_count > limits.max_output_records
    {
        push_issue(
            &mut issues,
            "OUTPUT_LIMIT_VIOLATION",
            "manifest output counts exceed embedded definition limits",
        );
    }
    for step in &parsed.steps {
        if step.output_byte_count > limits.max_output_bytes
            || step.output_record_count > limits.max_output_records
        {
            push_issue(
                &mut issues,
                "STEP_OUTPUT_LIMIT_VIOLATION",
                "manifest step output counts exceed embedded definition limits",
            );
            break;
        }
    }
    let transformations = parsed.definition.transformations();
    if parsed.steps.len() != transformations.len() {
        push_issue(
            &mut issues,
            "STEP_COUNT_MISMATCH",
            format!(
                "manifest has {} steps but definition has {} transformations",
                parsed.steps.len(),
                transformations.len()
            ),
        );
    }
    let mut expected_record_count = parsed.input_record_count;
    for (index, step) in parsed.steps.iter().enumerate() {
        if step.step_index != index as u64 {
            push_issue(
                &mut issues,
                "STEP_INDEX_MISMATCH",
                format!(
                    "step at array index {index} declares step_index {}",
                    step.step_index
                ),
            );
        }
        if let Some(transformation) = transformations.get(index) {
            if step.transform_id != transformation.id() || step.op != transformation.op() {
                push_issue(
                    &mut issues,
                    "STEP_TRANSFORM_MISMATCH",
                    format!(
                        "step {index} declares {}/{} but definition expects {}/{}",
                        step.transform_id,
                        step.op,
                        transformation.id(),
                        transformation.op()
                    ),
                );
            }
            let selector_count = |selector: &Selector| -> Option<u64> {
                match selector {
                    Selector::All if expected_record_count > 0 => Some(expected_record_count),
                    Selector::Indices(indices)
                        if !indices.is_empty()
                            && indices
                                .last()
                                .is_some_and(|last| *last < expected_record_count) =>
                    {
                        Some(indices.len() as u64)
                    }
                    Selector::Sample { count }
                        if *count >= 1 && *count <= expected_record_count =>
                    {
                        Some(*count)
                    }
                    _ => None,
                }
            };
            let (expected_affected, expected_next_count) = match transformation {
                Transformation::ReorderRecords { order, .. } => {
                    let valid = order.len() >= 2
                        && order.len() as u64 <= expected_record_count
                        && order.iter().all(|index| *index < expected_record_count);
                    if valid {
                        (order.len() as u64, expected_record_count)
                    } else {
                        push_issue(
                            &mut issues,
                            "STEP_SELECTOR_MISMATCH",
                            format!(
                                "step {index} reorder order is incompatible with current record count"
                            ),
                        );
                        (step.affected_record_count, step.output_record_count)
                    }
                }
                Transformation::RemoveField { selector, .. }
                | Transformation::AddField { selector, .. }
                | Transformation::RenameField { selector, .. }
                | Transformation::ReplaceValue { selector, .. }
                | Transformation::TruncateString { selector, .. }
                | Transformation::ShiftTimestamp { selector, .. } => {
                    match selector_count(selector) {
                        Some(count) => (count, expected_record_count),
                        None => {
                            push_issue(
                                &mut issues,
                                "STEP_SELECTOR_MISMATCH",
                                format!(
                                    "step {index} selector is incompatible with current record count"
                                ),
                            );
                            (step.affected_record_count, step.output_record_count)
                        }
                    }
                }
                Transformation::DropRecord { selector, .. } => match selector_count(selector) {
                    Some(count) => (count, expected_record_count.saturating_sub(count)),
                    None => {
                        push_issue(
                            &mut issues,
                            "STEP_SELECTOR_MISMATCH",
                            format!(
                                "step {index} selector is incompatible with current record count"
                            ),
                        );
                        (step.affected_record_count, step.output_record_count)
                    }
                },
                Transformation::DuplicateRecord { selector, .. } => {
                    match selector_count(selector) {
                        Some(count) => (count, expected_record_count.saturating_add(count)),
                        None => {
                            push_issue(
                                &mut issues,
                                "STEP_SELECTOR_MISMATCH",
                                format!(
                                    "step {index} selector is incompatible with current record count"
                                ),
                            );
                            (step.affected_record_count, step.output_record_count)
                        }
                    }
                }
            };
            if step.affected_record_count != expected_affected {
                push_issue(
                    &mut issues,
                    "STEP_AFFECTED_COUNT_MISMATCH",
                    format!(
                        "step {index} declares affected_record_count {} but expected {}",
                        step.affected_record_count, expected_affected
                    ),
                );
            }
            if step.output_record_count != expected_next_count {
                push_issue(
                    &mut issues,
                    "STEP_OUTPUT_MISMATCH",
                    format!(
                        "step {index} declares output_record_count {} but expected {}",
                        step.output_record_count, expected_next_count
                    ),
                );
            }
            expected_record_count = expected_next_count;
        }
        if step.output_empty_line_count != parsed.input_empty_line_count {
            push_issue(
                &mut issues,
                "STEP_EMPTY_LINE_INVARIANT_MISMATCH",
                format!(
                    "step {index} output_empty_line_count {} does not equal input empty-line count {}",
                    step.output_empty_line_count, parsed.input_empty_line_count
                ),
            );
        }
        if index > 0 && step.before_stream_hash != parsed.steps[index - 1].after_stream_hash {
            push_issue(
                &mut issues,
                "STEP_HASH_CHAIN_MISMATCH",
                format!(
                    "step {index} before_stream_hash does not equal previous after_stream_hash"
                ),
            );
        }
    }
    if let Some(last) = parsed.steps.last() {
        if last.after_stream_hash != parsed.output_stream_hash {
            push_issue(
                &mut issues,
                "STEP_HASH_CHAIN_MISMATCH",
                "final step after_stream_hash does not equal output_stream_hash",
            );
        }
        if last.output_byte_count != parsed.output_byte_count
            || last.output_record_count != parsed.output_record_count
            || last.output_empty_line_count != parsed.output_empty_line_count
        {
            push_issue(
                &mut issues,
                "STEP_OUTPUT_MISMATCH",
                "final step output counts do not match manifest output counts",
            );
        }
    }
    issues
}

#[derive(Debug, Clone, Copy)]
struct FirstDifference {
    offset: u64,
    expected: Option<u8>,
    actual: Option<u8>,
}

struct OutputComparator {
    reader: BufReader<File>,
    matched_offset: u64,
    written_bytes: u64,
    first_difference: Option<FirstDifference>,
    eof: bool,
}

impl OutputComparator {
    fn new(file: File) -> Self {
        Self {
            reader: BufReader::new(file),
            matched_offset: 0,
            written_bytes: 0,
            first_difference: None,
            eof: false,
        }
    }

    fn finish(&mut self) -> io::Result<Option<FirstDifference>> {
        if self.first_difference.is_some() {
            return Ok(self.first_difference);
        }
        let available = self.reader.fill_buf()?;
        if let Some(&byte) = available.first() {
            self.first_difference = Some(FirstDifference {
                offset: self.written_bytes,
                expected: None,
                actual: Some(byte),
            });
        }
        Ok(self.first_difference)
    }
}

impl Write for OutputComparator {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.written_bytes = self.written_bytes.saturating_add(buffer.len() as u64);
        if self.first_difference.is_some() || self.eof {
            return Ok(buffer.len());
        }
        let mut index = 0usize;
        while index < buffer.len() {
            let available = self.reader.fill_buf()?;
            if available.is_empty() {
                self.eof = true;
                self.first_difference = Some(FirstDifference {
                    offset: self.matched_offset,
                    expected: Some(buffer[index]),
                    actual: None,
                });
                break;
            }
            let count = available.len().min(buffer.len() - index);
            if let Some(relative) = available[..count]
                .iter()
                .zip(&buffer[index..index + count])
                .position(|(actual, expected)| actual != expected)
            {
                self.first_difference = Some(FirstDifference {
                    offset: self.matched_offset + relative as u64,
                    expected: Some(buffer[index + relative]),
                    actual: Some(available[relative]),
                });
                break;
            }
            self.reader.consume(count);
            self.matched_offset = self.matched_offset.saturating_add(count as u64);
            index += count;
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn valid_output_record_json(payload: &[u8]) -> bool {
    if payload.starts_with(&[0xEF, 0xBB, 0xBF]) || std::str::from_utf8(payload).is_err() {
        return false;
    }
    crate::validation::parse_unique_json(payload).is_ok()
}

struct OutputScan {
    actual_byte_count: u64,
    actual_record_count: u64,
    actual_empty_line_count: u64,
    actual_stream_hash: String,
    issues: Vec<VerifyIssue>,
    invalid_framing_or_json: bool,
}

fn scan_output(
    file: &mut File,
    declared_byte_count: u64,
    definition_limits: crate::experiment_contract::ExperimentLimits,
) -> Result<OutputScan, io::Error> {
    file.seek(SeekFrom::Start(0))?;
    let limit_bytes = definition_limits.max_output_bytes;
    let max_read = declared_byte_count.min(limit_bytes).saturating_add(1);
    let max_record =
        usize::try_from(definition_limits.max_output_record_bytes).unwrap_or(usize::MAX);
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut hasher = ExperimentStreamHasher::new();
    let mut actual_byte_count = 0u64;
    let mut actual_record_count = 0u64;
    let mut actual_empty_line_count = 0u64;
    let mut payload = Vec::new();
    let mut pending_cr = false;
    let mut too_large = false;
    let mut issues = Vec::new();
    let mut invalid = false;
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let remaining = max_read.saturating_sub(actual_byte_count);
        if remaining == 0 {
            break;
        }
        let count = read.min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let chunk = &buffer[..count];
        let mut consumed = count;
        for (offset, &byte) in chunk.iter().enumerate() {
            if byte == b'\r' {
                if pending_cr {
                    push_issue_once(
                        &mut issues,
                        "OUTPUT_FRAMING_INVALID",
                        "output contains a raw CR byte not followed by LF",
                    );
                    invalid = true;
                    consumed = offset + 1;
                    break;
                }
                pending_cr = true;
                continue;
            }
            if byte == b'\n' {
                pending_cr = false;
                finish_frame(
                    &mut payload,
                    &mut too_large,
                    max_record,
                    false,
                    &mut actual_record_count,
                    &mut actual_empty_line_count,
                    &mut issues,
                    &mut invalid,
                );
                if invalid {
                    consumed = offset + 1;
                    break;
                }
                continue;
            }
            if pending_cr {
                push_issue_once(
                    &mut issues,
                    "OUTPUT_FRAMING_INVALID",
                    "output contains a raw CR byte not followed by LF",
                );
                invalid = true;
                consumed = offset + 1;
                break;
            }
            if payload.len() <= max_record {
                payload.push(byte);
            } else {
                too_large = true;
            }
        }
        hasher.update(&chunk[..consumed]);
        actual_byte_count = actual_byte_count.saturating_add(consumed as u64);
        if invalid || consumed < count || count < read {
            break;
        }
    }
    if !invalid {
        if pending_cr {
            push_issue_once(
                &mut issues,
                "OUTPUT_FRAMING_INVALID",
                "output ends with an incomplete CRLF sequence",
            );
            invalid = true;
        } else if !payload.is_empty() {
            finish_frame(
                &mut payload,
                &mut too_large,
                max_record,
                true,
                &mut actual_record_count,
                &mut actual_empty_line_count,
                &mut issues,
                &mut invalid,
            );
        }
    }
    Ok(OutputScan {
        actual_byte_count,
        actual_record_count,
        actual_empty_line_count,
        actual_stream_hash: hasher.finalize(),
        issues,
        invalid_framing_or_json: invalid,
    })
}

#[allow(clippy::too_many_arguments)]
fn finish_frame(
    payload: &mut Vec<u8>,
    too_large: &mut bool,
    max_record: usize,
    final_none: bool,
    record_count: &mut u64,
    empty_line_count: &mut u64,
    issues: &mut Vec<VerifyIssue>,
    invalid: &mut bool,
) {
    if payload.is_empty() {
        if final_none {
            return;
        }
        *empty_line_count = empty_line_count.saturating_add(1);
        return;
    }
    *record_count = record_count.saturating_add(1);
    if *too_large || payload.len() > max_record {
        push_issue_once(
            issues,
            "OUTPUT_RECORD_TOO_LARGE",
            "output record exceeds max_output_record_bytes",
        );
        *invalid = true;
    } else if !valid_output_record_json(payload) {
        push_issue_once(
            issues,
            "OUTPUT_RECORD_JSON_INVALID",
            "output record payload is not valid strict JSON",
        );
        *invalid = true;
    }
    payload.clear();
    *too_large = false;
}

fn report_from_parsed(parsed: &ParsedManifest, scope: &str) -> ExperimentVerifyReport {
    let mut limitations = vec![
        "unkeyed BLAKE3 hashes provide integrity/consistency, not authenticity against a consistent rewrite"
            .to_owned(),
        "verification reuses shared Phase 5.3 transformation primitives for deterministic re-execution"
            .to_owned(),
    ];
    if scope == "self_contained" {
        limitations.extend([
            "source evidence was not verified because --store was not provided".to_owned(),
            "deterministic re-execution of transformations was not performed because --store was not provided".to_owned(),
            "original input counts/evidence hash, intermediate cumulative byte counts and input-driven step stream hashes cannot be independently verified without source evidence".to_owned(),
        ]);
    } else {
        limitations.push(
            "verification uses temporary spool files (exclusive 0600) inside a private 0700 directory under system temp with best-effort cleanup; crash residue may contain derived plaintext".to_owned(),
        );
        if parsed.verification_level == "legacy_migrated_internal_only" {
            limitations.push(
                "legacy_migrated_internal_only provides internal evidence compatibility verification only; source_contract/full_source_hash are null and original source identity is not verified".to_owned(),
            );
        }
    }
    ExperimentVerifyReport {
        verified: false,
        status: "failed".to_owned(),
        scope: scope.to_owned(),
        canonical_format: Some(parsed.canonical_format),
        experiment_id: Some(parsed.experiment_id.clone()),
        definition_hash: Some(parsed.definition_hash.clone()),
        run_id: Some(parsed.run_id.clone()),
        manifest_hash: Some(parsed.manifest_hash.clone()),
        ingestion_id: Some(parsed.ingestion_id.clone()),
        ingestion_state: Some(parsed.ingestion_state.clone()),
        verification_level: Some(parsed.verification_level.clone()),
        source_contract: parsed.source_contract.clone(),
        full_source_hash: parsed.full_source_hash.clone(),
        input_evidence_hash: Some(parsed.input_evidence_hash.clone()),
        input_byte_count: Some(parsed.input_byte_count),
        input_record_count: Some(parsed.input_record_count),
        input_empty_line_count: Some(parsed.input_empty_line_count),
        output_stream_hash: Some(parsed.output_stream_hash.clone()),
        output_byte_count: Some(parsed.output_byte_count),
        output_record_count: Some(parsed.output_record_count),
        output_empty_line_count: Some(parsed.output_empty_line_count),
        actual_output_stream_hash: None,
        actual_output_byte_count: None,
        actual_output_record_count: None,
        actual_output_empty_line_count: None,
        output_status: None,
        output_first_difference_offset: None,
        output_expected_byte: None,
        output_actual_byte: None,
        steps_consistent: false,
        steps_verified: false,
        source_evidence_verified: false,
        reexecution_verified: false,
        output_verified: false,
        issues: Vec::new(),
        limitations,
    }
}

fn verify_with_store(
    parsed: &ParsedManifest,
    output_path: &Path,
    store_path: &Path,
    report: &mut ExperimentVerifyReport,
) -> Result<(), ExperimentVerifyError> {
    let (source, summary, input_evidence_hash) =
        ReplaySource::open_with_summary(store_path, &parsed.ingestion_id)?;
    if summary.ingestion_state != parsed.ingestion_state {
        push_issue(
            &mut report.issues,
            "INGESTION_STATE_MISMATCH",
            format!(
                "manifest declares ingestion_state {} but store has {}",
                parsed.ingestion_state, summary.ingestion_state
            ),
        );
    }
    if summary.verification_level.as_str() != parsed.verification_level {
        push_issue(
            &mut report.issues,
            "VERIFICATION_LEVEL_MISMATCH",
            format!(
                "manifest declares verification_level {} but store has {}",
                parsed.verification_level,
                summary.verification_level.as_str()
            ),
        );
    }
    if summary.source_contract != parsed.source_contract {
        push_issue(
            &mut report.issues,
            "SOURCE_CONTRACT_MISMATCH",
            "manifest source_contract does not match verified source identity",
        );
    }
    if summary.full_source_hash != parsed.full_source_hash {
        push_issue(
            &mut report.issues,
            "FULL_SOURCE_HASH_MISMATCH",
            "manifest full_source_hash does not match verified source identity",
        );
    }
    if input_evidence_hash != parsed.input_evidence_hash {
        push_issue(
            &mut report.issues,
            "INPUT_EVIDENCE_HASH_MISMATCH",
            format!(
                "manifest input_evidence_hash {} does not match reconstructed {}",
                parsed.input_evidence_hash, input_evidence_hash
            ),
        );
    }
    if summary.total_bytes != parsed.input_byte_count
        || summary.record_count != parsed.input_record_count
        || summary.empty_line_count != parsed.input_empty_line_count
    {
        push_issue(
            &mut report.issues,
            "INPUT_COUNT_MISMATCH",
            "manifest input counts do not match verified evidence summary",
        );
    }
    if !report.issues.is_empty() {
        return Ok(());
    }
    report.source_evidence_verified = parsed.verification_level == "modern_source_verified";

    let (mut output_file, _metadata_len) = open_output_file(output_path)?;
    let scan = match scan_output(
        &mut output_file,
        parsed.output_byte_count,
        parsed.definition.limits(),
    ) {
        Ok(scan) => scan,
        Err(error) => {
            return Err(ExperimentVerifyError::OutputAccess {
                status: "inaccessible",
                message: format!("cannot read output '{}': {error}", output_path.display()),
            });
        }
    };
    let mut output_issues = scan.issues.clone();
    compare_output_scan(parsed, &scan, &mut output_issues, &mut report.issues);
    report.actual_output_stream_hash = Some(scan.actual_stream_hash.clone());
    report.actual_output_byte_count = Some(scan.actual_byte_count);
    report.actual_output_record_count = Some(scan.actual_record_count);
    report.actual_output_empty_line_count = Some(scan.actual_empty_line_count);
    report.output_status = Some(scan_output_status(parsed, &scan).to_owned());

    output_file.seek(SeekFrom::Start(0))?;
    let mut comparator = OutputComparator::new(output_file);
    let stream_hasher = RefCell::new(ExperimentStreamHasher::new());
    let frames = source.map(|item| {
        let record = item.map_err(|error| TransformError::Evidence {
            code: error.code(),
            exit_code: error.exit_code(),
            message: format!("verified evidence stream failed: {error}").into_boxed_str(),
        })?;
        stream_hasher.borrow_mut().update(&record.payload);
        stream_hasher
            .borrow_mut()
            .update(record.terminator.as_bytes());
        InputFrame::from_replay_record(record)
    });
    let spool_dir = PrivateSpoolDir::create()?;
    let pipeline = match execute_experiment_definition(
        &parsed.definition,
        frames,
        spool_dir.path(),
        &mut comparator,
    ) {
        Ok(pipeline) => pipeline,
        Err(error) => match error {
            TransformError::Evidence {
                code,
                exit_code,
                message,
            } => {
                return Err(ExperimentVerifyError::StreamEvidence {
                    code,
                    exit_code,
                    message: message.to_string(),
                });
            }
            TransformError::Write { source } => {
                return Err(ExperimentVerifyError::OutputAccess {
                    status: "inaccessible",
                    message: format!("output read/write comparison failed: {source}"),
                });
            }
            TransformError::SpoolIo { message } => {
                return Err(ExperimentVerifyError::VerificationIo { message });
            }
            other if other.exit_code() == EXIT_IO => {
                return Err(ExperimentVerifyError::VerificationIo {
                    message: other.to_string(),
                });
            }
            other => {
                push_issue(
                    &mut report.issues,
                    "REEXECUTION_FAILED",
                    format!("deterministic re-execution failed: {other}"),
                );
                report.steps_verified = false;
                report.reexecution_verified = false;
                report.output_verified = false;
                return Ok(());
            }
        },
    };
    let difference = comparator
        .finish()
        .map_err(|error| ExperimentVerifyError::OutputAccess {
            status: "inaccessible",
            message: format!("cannot read output '{}': {error}", output_path.display()),
        })?;
    let input_ok = pipeline.initial.byte_count == parsed.input_byte_count
        && pipeline.initial.record_count == parsed.input_record_count
        && pipeline.initial.empty_line_count == parsed.input_empty_line_count
        && pipeline.initial.stream_hash == stream_hasher.borrow().finalize();
    if !input_ok {
        push_issue(
            &mut report.issues,
            "INPUT_STREAM_MISMATCH",
            "reconstructed pipeline input stream does not match verified evidence summary",
        );
    }
    let mut steps_ok = true;
    if pipeline.steps.len() != parsed.steps.len() {
        steps_ok = false;
        push_issue(
            &mut report.issues,
            "STEP_COUNT_MISMATCH",
            "reconstructed step count does not match manifest steps",
        );
    }
    for (index, (expected, declared)) in pipeline.steps.iter().zip(parsed.steps.iter()).enumerate()
    {
        if expected.step_index != declared.step_index
            || expected.transform_id != declared.transform_id
            || expected.op != declared.op
            || expected.affected_record_count != declared.affected_record_count
            || expected.before_stream_hash != declared.before_stream_hash
            || expected.after_stream_hash != declared.after_stream_hash
            || expected.output_byte_count != declared.output_byte_count
            || expected.output_record_count != declared.output_record_count
            || expected.output_empty_line_count != declared.output_empty_line_count
        {
            steps_ok = false;
            push_issue(
                &mut report.issues,
                "STEP_SUMMARY_MISMATCH",
                format!("manifest step {index} does not match deterministic re-execution"),
            );
        }
    }
    let mut pipeline_output_matches = true;
    if pipeline.output.stream_hash != parsed.output_stream_hash {
        pipeline_output_matches = false;
        push_issue(
            &mut report.issues,
            "OUTPUT_STREAM_HASH_MISMATCH",
            "manifest output_stream_hash does not match deterministic re-execution",
        );
    }
    if pipeline.output.byte_count != parsed.output_byte_count
        || pipeline.output.record_count != parsed.output_record_count
        || pipeline.output.empty_line_count != parsed.output_empty_line_count
    {
        pipeline_output_matches = false;
        push_issue(
            &mut report.issues,
            "OUTPUT_COUNT_MISMATCH",
            "manifest output counts do not match deterministic re-execution",
        );
    }
    if pipeline.output.stream_hash != scan.actual_stream_hash
        || pipeline.output.byte_count != scan.actual_byte_count
        || pipeline.output.record_count != scan.actual_record_count
        || pipeline.output.empty_line_count != scan.actual_empty_line_count
    {
        push_issue(
            &mut report.issues,
            "OUTPUT_MISMATCH",
            "actual output stream does not match deterministic re-execution",
        );
        output_issues.push(VerifyIssue::new(
            "OUTPUT_MISMATCH",
            "actual output stream does not match deterministic re-execution",
        ));
    }
    if let Some(diff) = difference {
        let status = if diff.expected.is_none() {
            "extended"
        } else if diff.actual.is_none() {
            "truncated"
        } else {
            "modified"
        };
        let expected_text = diff
            .expected
            .map(|byte| format!("0x{byte:02x}"))
            .unwrap_or_else(|| "none".to_owned());
        let actual_text = diff
            .actual
            .map(|byte| format!("0x{byte:02x}"))
            .unwrap_or_else(|| "none".to_owned());
        let message = format!(
            "output first differs at byte offset {} (expected {expected_text}, actual {actual_text})",
            diff.offset
        );
        push_issue(&mut report.issues, "OUTPUT_MISMATCH", message.clone());
        output_issues.push(VerifyIssue::new("OUTPUT_MISMATCH", message));
        report.output_first_difference_offset = Some(diff.offset);
        report.output_expected_byte = diff.expected;
        report.output_actual_byte = diff.actual;
        if !scan.invalid_framing_or_json {
            report.output_status = Some(status.to_owned());
        }
    }
    report.steps_consistent = steps_ok;
    report.steps_verified = input_ok && steps_ok;
    report.reexecution_verified = input_ok && steps_ok && pipeline_output_matches;
    report.output_verified = input_ok
        && output_issues.is_empty()
        && difference.is_none()
        && pipeline_output_matches
        && scan.actual_stream_hash == parsed.output_stream_hash;
    Ok(())
}

pub(crate) struct PrivateSpoolDir {
    path: PathBuf,
}

impl PrivateSpoolDir {
    pub(crate) fn create() -> Result<Self, ExperimentVerifyError> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        let random = std::fs::File::open("/dev/urandom")
            .ok()
            .and_then(|mut file| {
                let mut bytes = [0u8; 8];
                file.read_exact(&mut bytes).ok()?;
                Some(u64::from_ne_bytes(bytes))
            });
        for _ in 0..64 {
            let id = NEXT_ID.fetch_add(1, AtomicOrdering::Relaxed);
            let path = match random {
                Some(random) => base.join(format!(
                    ".aegis-verify-{}-{id}-{random:016x}.tmp",
                    std::process::id()
                )),
                None => base.join(format!(".aegis-verify-{}-{id}.tmp", std::process::id())),
            };
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(ExperimentVerifyError::VerificationIo {
                        message: format!(
                            "cannot create private verification spool directory '{}': {error}",
                            path.display()
                        ),
                    });
                }
            }
        }
        Err(ExperimentVerifyError::VerificationIo {
            message: "cannot allocate private verification spool directory".to_owned(),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateSpoolDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn compare_output_scan(
    parsed: &ParsedManifest,
    scan: &OutputScan,
    output_issues: &mut Vec<VerifyIssue>,
    report_issues: &mut Vec<VerifyIssue>,
) {
    if scan.actual_byte_count != parsed.output_byte_count {
        let message = format!(
            "actual output byte count {} does not match manifest {}",
            scan.actual_byte_count, parsed.output_byte_count
        );
        output_issues.push(VerifyIssue::new("OUTPUT_SIZE_MISMATCH", message.clone()));
        report_issues.push(VerifyIssue::new("OUTPUT_SIZE_MISMATCH", message));
    }
    if scan.actual_stream_hash != parsed.output_stream_hash {
        let message = format!(
            "actual output hash {} does not match manifest {}",
            scan.actual_stream_hash, parsed.output_stream_hash
        );
        output_issues.push(VerifyIssue::new("OUTPUT_HASH_MISMATCH", message.clone()));
        report_issues.push(VerifyIssue::new("OUTPUT_HASH_MISMATCH", message));
    }
    if scan.actual_record_count != parsed.output_record_count {
        let message = format!(
            "actual output record count {} does not match manifest {}",
            scan.actual_record_count, parsed.output_record_count
        );
        output_issues.push(VerifyIssue::new(
            "OUTPUT_RECORD_COUNT_MISMATCH",
            message.clone(),
        ));
        report_issues.push(VerifyIssue::new("OUTPUT_RECORD_COUNT_MISMATCH", message));
    }
    if scan.actual_empty_line_count != parsed.output_empty_line_count {
        let message = format!(
            "actual output empty-line count {} does not match manifest {}",
            scan.actual_empty_line_count, parsed.output_empty_line_count
        );
        output_issues.push(VerifyIssue::new(
            "OUTPUT_EMPTY_LINE_COUNT_MISMATCH",
            message.clone(),
        ));
        report_issues.push(VerifyIssue::new(
            "OUTPUT_EMPTY_LINE_COUNT_MISMATCH",
            message,
        ));
    }
    for issue in &scan.issues {
        report_issues.push(issue.clone());
    }
}

fn scan_output_status(parsed: &ParsedManifest, scan: &OutputScan) -> &'static str {
    if scan.invalid_framing_or_json || !scan.issues.is_empty() {
        return "invalid";
    }
    if scan.actual_byte_count < parsed.output_byte_count {
        return "truncated";
    }
    if scan.actual_byte_count > parsed.output_byte_count {
        return "extended";
    }
    if scan.actual_stream_hash != parsed.output_stream_hash
        || scan.actual_record_count != parsed.output_record_count
        || scan.actual_empty_line_count != parsed.output_empty_line_count
    {
        return "modified";
    }
    "valid"
}

pub fn verify_experiment(
    manifest_path: &Path,
    output_path: &Path,
    store_path: Option<&Path>,
) -> Result<ExperimentVerifyReport, ExperimentVerifyError> {
    check_path_conflicts(manifest_path, output_path, store_path)?;
    let manifest_bytes = read_manifest_file(manifest_path)?;
    let parsed = parse_manifest_bytes(&manifest_bytes)?;
    verify_experiment_parsed(&parsed, output_path, store_path)
}

pub(crate) fn verify_experiment_parsed(
    parsed: &ParsedManifest,
    output_path: &Path,
    store_path: Option<&Path>,
) -> Result<ExperimentVerifyReport, ExperimentVerifyError> {
    if let Some(store) = store_path {
        let sidecars = store_sidecars(store);
        if equivalent_path(output_path, store)
            || sidecars
                .iter()
                .any(|sidecar| equivalent_path(output_path, sidecar))
        {
            return Err(ExperimentVerifyError::PathConflict {
                message:
                    "output path must not resolve to the evidence store or its SQLite sidecars"
                        .to_owned(),
            });
        }
    }
    let scope = if store_path.is_some() {
        "store_verified"
    } else {
        "self_contained"
    };
    let mut report = report_from_parsed(parsed, scope);
    let self_issues = self_consistency_issues(parsed);
    if !self_issues.is_empty() {
        report.issues = self_issues;
        report.steps_consistent = false;
        return Ok(report);
    }
    report.steps_consistent = true;
    if let Some(store) = store_path {
        verify_with_store(parsed, output_path, store, &mut report)?;
    } else {
        let (mut output_file, _) = open_output_file(output_path)?;
        let scan = match scan_output(
            &mut output_file,
            parsed.output_byte_count,
            parsed.definition.limits(),
        ) {
            Ok(scan) => scan,
            Err(error) => {
                return Err(ExperimentVerifyError::OutputAccess {
                    status: "inaccessible",
                    message: format!("cannot read output '{}': {error}", output_path.display()),
                });
            }
        };
        let mut output_issues = scan.issues.clone();
        compare_output_scan(parsed, &scan, &mut output_issues, &mut report.issues);
        report.actual_output_stream_hash = Some(scan.actual_stream_hash.clone());
        report.actual_output_byte_count = Some(scan.actual_byte_count);
        report.actual_output_record_count = Some(scan.actual_record_count);
        report.actual_output_empty_line_count = Some(scan.actual_empty_line_count);
        report.output_status = Some(scan_output_status(parsed, &scan).to_owned());
        report.output_verified = output_issues.is_empty();
        report.source_evidence_verified = false;
        report.reexecution_verified = false;
        report.steps_verified = false;
    }
    report.verified = report.issues.is_empty();
    report.status = if report.verified {
        "verified".to_owned()
    } else {
        "failed".to_owned()
    };
    Ok(report)
}
