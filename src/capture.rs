use crate::experiment_contract::{
    JsonNumber, JsonValue, canonicalize_json_value, parse_json_value,
};
use crate::experiment_verify::{equivalent_path, store_sidecars};
use crate::hashing::{capture_bundle_hash, capture_bundle_id, payload_hash};
use crate::reconstruct::Phase4Error;
use crate::replay::{ReplayRecord, ReplaySource};
use crate::validation::{EXIT_CAPTURE_BUNDLE_INVALID, EXIT_CAPTURE_COMPARISON_FAILED, EXIT_IO};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub use crate::capture_pipeline::{
    CAPTURE_DIAGNOSIS_REPORT_CONTRACT, CAPTURE_PIPELINE_BUNDLE_CONTRACT,
    CAPTURE_PIPELINE_VALIDATION_REPORT_CONTRACT, CaptureBoundaryCounts, CaptureBoundaryObservation,
    CaptureBoundaryReport, CaptureDiagnosisCounts, CaptureDiagnosisReport,
    CaptureFirstObservations, CapturePipelineFinding, CapturePipelineRecordDetail,
    CapturePipelineRecordStatusCounts, CapturePipelineValidationReport,
    CaptureRestorationObservation, CaptureStageCounts, CaptureValidationOutcome,
    MAX_PIPELINE_STAGES, diagnose_capture_bundle, validate_capture_bundle_any,
    validate_pipeline_bundle,
};

pub const CAPTURE_BUNDLE_CONTRACT: &str = "aegis.capture.bundle/v1";
pub const CAPTURE_CONTRACT_VERSION: &str = "aegis.capture.contract/v1";
pub const CAPTURE_REPORT_CONTRACT: &str = "aegis.capture.report/v1";
pub const CAPTURE_VALIDATION_REPORT_CONTRACT: &str = "aegis.capture.validation-report/v1";
pub const MAX_CAPTURE_BUNDLE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_CAPTURE_LINKS: usize = 100_000;
pub const MAX_LINK_KEY_BYTES: usize = 128;
pub const MAX_STAGE_ID_BYTES: usize = 64;
pub const MAX_STORE_PATH_BYTES: usize = 4096;
pub const MAX_CONTRACT_RULES: usize = 256;
pub const MAX_CONTRACT_POINTER_BYTES: usize = 1024;
pub const MAX_CONTRACT_LITERAL_BYTES: usize = 64 * 1024;
pub const MAX_TRUNCATE_BYTES: u64 = 1_048_576;
pub const MAX_CAPTURE_RECORD_DETAILS: usize = 500;
pub const MAX_CAPTURE_FINDING_DETAILS: usize = 500;
pub const MAX_CAPTURE_POINTER_BYTES: usize = 512;
pub const MAX_CAPTURE_REPORT_BYTES: usize = 4 * 1024 * 1024;

const LIMITATIONS: &[&str] = &[
    "unkeyed BLAKE3 hashes provide integrity/consistency, not authenticity",
    "link keys are operator-declared correspondence claims, not proof of event identity",
    "two captured endpoints reveal only the first observed boundary between stage_a and stage_b; internal transformations and causality are not inferred",
    "declared contract relations are endpoint expectations, not proof that an internal component performed a transformation",
    "empty-line frames and unmatched or ambiguous records are counted but not paired",
    "no detection correctness, Sigma execution or semantic loss intent is evaluated",
    "legacy_migrated_internal_only evidence has weaker source provenance and is never upgraded",
];

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("capture I/O error: {message}")]
    Io { message: String },
    #[error("capture path conflict: {message}")]
    PathConflict { message: String },
    #[error("{message}")]
    BundleInvalid { message: String },
    #[error(transparent)]
    Evidence(Phase4Error),
    #[error("capture comparison failed: {message}")]
    ComparisonFailed { message: String },
}

impl CaptureError {
    pub(crate) fn io(message: impl Into<String>) -> Self {
        Self::Io {
            message: message.into(),
        }
    }

    pub(crate) fn conflict(message: impl Into<String>) -> Self {
        Self::PathConflict {
            message: message.into(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::BundleInvalid {
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "CAPTURE_IO_ERROR",
            Self::PathConflict { .. } => "CAPTURE_PATH_CONFLICT",
            Self::BundleInvalid { .. } => "CAPTURE_BUNDLE_INVALID",
            Self::Evidence(error) => error.code(),
            Self::ComparisonFailed { .. } => "CAPTURE_COMPARISON_FAILED",
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Io { .. } | Self::PathConflict { .. } => EXIT_IO,
            Self::BundleInvalid { .. } => EXIT_CAPTURE_BUNDLE_INVALID,
            Self::Evidence(error) => error.exit_code(),
            Self::ComparisonFailed { .. } => EXIT_CAPTURE_COMPARISON_FAILED,
        }
    }
}

impl From<Phase4Error> for CaptureError {
    fn from(error: Phase4Error) -> Self {
        Self::Evidence(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureStageSummary {
    pub stage_id: String,
    pub ingestion_id: String,
    pub verification_level: String,
    pub ingestion_state: String,
    pub source_contract: Option<String>,
    pub full_source_hash: Option<String>,
    pub input_evidence_hash: String,
    pub total_bytes: u64,
    pub record_count: u64,
    pub empty_line_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct CaptureRecordStatusCounts {
    pub matched_unchanged: u64,
    pub matched_representation_only: u64,
    pub matched_expected_change: u64,
    pub matched_unexpected_change: u64,
    pub matched_unknown: u64,
    pub unsupported: u64,
    pub unlinked_stage_a: u64,
    pub unlinked_stage_b: u64,
    pub ambiguous: u64,
}

impl CaptureRecordStatusCounts {
    fn increment(&mut self, classification: &str) {
        match classification {
            "matched_unchanged" => self.matched_unchanged += 1,
            "matched_representation_only" => self.matched_representation_only += 1,
            "matched_expected_change" => self.matched_expected_change += 1,
            "matched_unexpected_change" => self.matched_unexpected_change += 1,
            "matched_unknown" => self.matched_unknown += 1,
            "unsupported" => self.unsupported += 1,
            "unlinked_stage_a" => self.unlinked_stage_a += 1,
            "unlinked_stage_b" => self.unlinked_stage_b += 1,
            "ambiguous" => self.ambiguous += 1,
            _ => unreachable!("closed classification vocabulary"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct CaptureByteSummary {
    pub linked_pairs_compared: u64,
    pub payload_byte_identical_pairs: u64,
    pub payload_byte_different_pairs: u64,
    pub payload_byte_difference_count: u64,
    pub terminator_identical_pairs: u64,
    pub terminator_different_pairs: u64,
    pub structural_equal_pairs: u64,
    pub structural_different_pairs: u64,
    pub representation_only_pairs: u64,
    pub structural_difference_count: u64,
    pub empty_line_count_equal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct CaptureContractStatusCounts {
    pub declared_and_satisfied: u64,
    pub declared_but_violated: u64,
    pub undeclared_change: u64,
    pub unknown: u64,
    pub unsupported: u64,
}

impl CaptureContractStatusCounts {
    pub(crate) fn increment(&mut self, status: &str) {
        match status {
            "declared_and_satisfied" => self.declared_and_satisfied += 1,
            "declared_but_violated" => self.declared_but_violated += 1,
            "undeclared_change" => self.undeclared_change += 1,
            "unknown" => self.unknown += 1,
            "unsupported" => self.unsupported += 1,
            _ => unreachable!("closed contract status vocabulary"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureCounts {
    pub link_declarations: u64,
    pub unique_link_keys: u64,
    pub unambiguous_links: u64,
    pub ambiguous_links: u64,
    pub stage_a_statuses: CaptureRecordStatusCounts,
    pub stage_b_statuses: CaptureRecordStatusCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureEarliestBoundary {
    pub boundary: String,
    pub stage_a_record_index: u64,
    pub stage_b_record_index: u64,
    pub classification: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureFinding {
    pub stage_a_record_index: u64,
    pub stage_b_record_index: u64,
    pub rule_id: Option<String>,
    pub op: String,
    pub status: String,
    pub reason_code: String,
    pub pointer: String,
    pub pointer_truncated: bool,
    pub related_pointer: Option<String>,
    pub related_pointer_truncated: Option<bool>,
    pub before_type: Option<String>,
    pub after_type: Option<String>,
    pub before_length: Option<u64>,
    pub after_length: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureRecordDetail {
    pub classification: String,
    pub stage_a_record_index: Option<u64>,
    pub stage_b_record_index: Option<u64>,
    pub stage_a_line_number: Option<u64>,
    pub stage_b_line_number: Option<u64>,
    pub reason_code: Option<String>,
    pub payload_bytes_equal: Option<bool>,
    pub payload_byte_difference_count: Option<u64>,
    pub stage_a_payload_hash: Option<String>,
    pub stage_b_payload_hash: Option<String>,
    pub stage_a_payload_bytes: Option<u64>,
    pub stage_b_payload_bytes: Option<u64>,
    pub stage_a_terminator: Option<String>,
    pub stage_b_terminator: Option<String>,
    pub terminator_equal: Option<bool>,
    pub structural_equal: Option<bool>,
    pub structural_difference_count: Option<u64>,
    pub representation_only: Option<bool>,
    pub rule_evaluations: Option<u64>,
    pub findings_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureCompareReport {
    pub report_contract: String,
    pub status: String,
    pub bundle_id: String,
    pub bundle_hash: String,
    pub contract_version: String,
    pub stage_a: CaptureStageSummary,
    pub stage_b: CaptureStageSummary,
    pub counts: CaptureCounts,
    pub byte_comparison: CaptureByteSummary,
    pub contract_statuses: CaptureContractStatusCounts,
    pub earliest_observed_boundary: Option<CaptureEarliestBoundary>,
    pub findings: Vec<CaptureFinding>,
    pub findings_truncated: bool,
    pub record_details: Vec<CaptureRecordDetail>,
    pub record_details_truncated: bool,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureValidationReport {
    pub report_contract: String,
    pub status: String,
    pub bundle_id: String,
    pub bundle_hash: String,
    pub contract_version: String,
    pub stage_a: CaptureStageSummary,
    pub stage_b: CaptureStageSummary,
    pub link_declarations: u64,
    pub unique_link_keys: u64,
    pub unambiguous_links: u64,
    pub ambiguous_links: u64,
    pub rule_count: u64,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct StageSpec {
    pub(crate) stage_id: String,
    pub(crate) store_path: String,
    pub(crate) ingestion_id: String,
}

#[derive(Debug, Clone)]
struct LinkSpec {
    key: String,
    stage_a_record: u64,
    stage_b_record: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeConversion {
    IntegerToString,
    StringToInteger,
}

#[derive(Debug, Clone)]
pub(crate) enum ContractOp {
    Preserve {
        pointer: String,
        tokens: Vec<String>,
    },
    Rename {
        from: String,
        from_tokens: Vec<String>,
        to: String,
        to_tokens: Vec<String>,
    },
    Remove {
        pointer: String,
        tokens: Vec<String>,
    },
    Add {
        pointer: String,
        tokens: Vec<String>,
        value: JsonValue,
    },
    TypeConvert {
        pointer: String,
        tokens: Vec<String>,
        conversion: TypeConversion,
    },
    TimestampNormalize {
        pointer: String,
        tokens: Vec<String>,
    },
    Truncate {
        pointer: String,
        tokens: Vec<String>,
        max_bytes: u64,
    },
}

impl ContractOp {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Preserve { .. } => "preserve",
            Self::Rename { .. } => "rename",
            Self::Remove { .. } => "remove",
            Self::Add { .. } => "add",
            Self::TypeConvert { .. } => "type_convert",
            Self::TimestampNormalize { .. } => "timestamp_normalize",
            Self::Truncate { .. } => "truncate",
        }
    }

    pub(crate) fn pointers(&self) -> (&str, Option<&str>) {
        match self {
            Self::Preserve { pointer, .. }
            | Self::Remove { pointer, .. }
            | Self::Add { pointer, .. }
            | Self::TypeConvert { pointer, .. }
            | Self::TimestampNormalize { pointer, .. }
            | Self::Truncate { pointer, .. } => (pointer, None),
            Self::Rename { from, to, .. } => (from, Some(to)),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ContractRule {
    pub(crate) id: String,
    pub(crate) op: ContractOp,
}

#[derive(Debug, Clone)]
struct ParsedBundle {
    bundle_id: String,
    bundle_hash: String,
    contract_version: String,
    stage_a: StageSpec,
    stage_b: StageSpec,
    links: Vec<LinkSpec>,
    rules: Vec<ContractRule>,
}

struct PreparedCapture {
    parsed: ParsedBundle,
    source_a: ReplaySource,
    source_b: ReplaySource,
    summary_a: CaptureStageSummary,
    summary_b: CaptureStageSummary,
}

fn open_bundle_nonblocking(path: &Path) -> io::Result<File> {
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

pub(crate) fn read_bundle_file(path: &Path) -> Result<Vec<u8>, CaptureError> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| CaptureError::io(format!("cannot access bundle: {error}")))?;
    if !metadata.is_file() {
        return Err(CaptureError::io("bundle path is not a regular file"));
    }
    if metadata.len() > MAX_CAPTURE_BUNDLE_BYTES as u64 {
        return Err(CaptureError::invalid(format!(
            "bundle exceeds maximum size of {MAX_CAPTURE_BUNDLE_BYTES} bytes"
        )));
    }
    let file = open_bundle_nonblocking(path)
        .map_err(|error| CaptureError::io(format!("cannot open bundle: {error}")))?;
    let opened_metadata = file
        .metadata()
        .map_err(|error| CaptureError::io(format!("cannot inspect bundle: {error}")))?;
    if !opened_metadata.is_file() {
        return Err(CaptureError::io("bundle path is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take((MAX_CAPTURE_BUNDLE_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| CaptureError::io(format!("cannot read bundle: {error}")))?;
    if bytes.len() > MAX_CAPTURE_BUNDLE_BYTES {
        return Err(CaptureError::invalid(format!(
            "bundle exceeds maximum size of {MAX_CAPTURE_BUNDLE_BYTES} bytes"
        )));
    }
    Ok(bytes)
}

pub(crate) fn expect_object<'a>(
    value: &'a JsonValue,
    context: &str,
) -> Result<&'a BTreeMap<String, JsonValue>, CaptureError> {
    value
        .as_object()
        .ok_or_else(|| CaptureError::invalid(format!("{context} must be a JSON object")))
}

pub(crate) fn reject_unknown_fields(
    object: &BTreeMap<String, JsonValue>,
    allowed: &[&str],
    context: &str,
) -> Result<(), CaptureError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(CaptureError::invalid(format!(
                "unknown field '{}' in {context}",
                bounded_text(key, 80)
            )));
        }
    }
    Ok(())
}

pub(crate) fn require_field<'a>(
    object: &'a BTreeMap<String, JsonValue>,
    field: &str,
    context: &str,
) -> Result<&'a JsonValue, CaptureError> {
    object
        .get(field)
        .ok_or_else(|| CaptureError::invalid(format!("missing field '{field}' in {context}")))
}

pub(crate) fn expect_string<'a>(
    object: &'a BTreeMap<String, JsonValue>,
    field: &str,
    context: &str,
) -> Result<&'a str, CaptureError> {
    require_field(object, field, context)?
        .as_str()
        .ok_or_else(|| {
            CaptureError::invalid(format!("field '{field}' in {context} must be a string"))
        })
}

pub(crate) fn expect_u64(
    object: &BTreeMap<String, JsonValue>,
    field: &str,
    context: &str,
) -> Result<u64, CaptureError> {
    require_field(object, field, context)?
        .as_number()
        .and_then(JsonNumber::as_u64)
        .ok_or_else(|| {
            CaptureError::invalid(format!(
                "field '{field}' in {context} must be an unsigned 64-bit integer"
            ))
        })
}

pub(crate) fn bounded_text(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for character in text.chars().take(max_chars) {
        out.extend(character.escape_default());
    }
    if text.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

pub(crate) fn is_ascii_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_STAGE_ID_BYTES
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-'))
}

pub(crate) fn is_ingestion_id(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("ing_") else {
        return false;
    };
    hex.len() == 32
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn parse_stage(value: &JsonValue, context: &str) -> Result<StageSpec, CaptureError> {
    let object = expect_object(value, context)?;
    reject_unknown_fields(object, &["stage_id", "store_path", "ingestion_id"], context)?;
    let stage_id = expect_string(object, "stage_id", context)?.to_owned();
    if !is_ascii_id(&stage_id) {
        return Err(CaptureError::invalid(format!(
            "stage_id in {context} must be 1..={MAX_STAGE_ID_BYTES} characters from [A-Za-z0-9._:-]"
        )));
    }
    let store_path = expect_string(object, "store_path", context)?.to_owned();
    if store_path.is_empty()
        || store_path.len() > MAX_STORE_PATH_BYTES
        || store_path.chars().any(char::is_control)
    {
        return Err(CaptureError::invalid(format!(
            "store_path in {context} must be 1..={MAX_STORE_PATH_BYTES} bytes with no control characters"
        )));
    }
    let ingestion_id = expect_string(object, "ingestion_id", context)?.to_owned();
    if !is_ingestion_id(&ingestion_id) {
        return Err(CaptureError::invalid(format!(
            "ingestion_id in {context} must be ing_ followed by 32 lowercase hex characters"
        )));
    }
    Ok(StageSpec {
        stage_id,
        store_path,
        ingestion_id,
    })
}

pub(crate) fn parse_link_key(value: &JsonValue, context: &str) -> Result<String, CaptureError> {
    let key = value
        .as_str()
        .ok_or_else(|| CaptureError::invalid(format!("{context} must be a string")))?;
    if key.is_empty()
        || key.len() > MAX_LINK_KEY_BYTES
        || !key.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
    {
        return Err(CaptureError::invalid(format!(
            "{context} must be 1..={MAX_LINK_KEY_BYTES} printable ASCII bytes without whitespace"
        )));
    }
    Ok(key.to_owned())
}

fn parse_link(value: &JsonValue, index: usize) -> Result<LinkSpec, CaptureError> {
    let context = format!("links[{index}]");
    let object = expect_object(value, &context)?;
    reject_unknown_fields(
        object,
        &["key", "stage_a_record", "stage_b_record"],
        &context,
    )?;
    let key = parse_link_key(
        require_field(object, "key", &context)?,
        &format!("{context}.key"),
    )?;
    let stage_a_record = expect_u64(object, "stage_a_record", &context)?;
    let stage_b_record = expect_u64(object, "stage_b_record", &context)?;
    Ok(LinkSpec {
        key,
        stage_a_record,
        stage_b_record,
    })
}

pub(crate) fn parse_pointer(pointer: &str, context: &str) -> Result<Vec<String>, CaptureError> {
    if pointer.is_empty() || !pointer.starts_with('/') || pointer.len() > MAX_CONTRACT_POINTER_BYTES
    {
        return Err(CaptureError::invalid(format!(
            "{context} must be a non-empty RFC 6901 JSON Pointer of at most {MAX_CONTRACT_POINTER_BYTES} bytes"
        )));
    }
    let mut tokens = Vec::new();
    for raw in pointer[1..].split('/') {
        let mut decoded = String::new();
        let mut chars = raw.chars();
        while let Some(character) = chars.next() {
            if character == '~' {
                match chars.next() {
                    Some('0') => decoded.push('~'),
                    Some('1') => decoded.push('/'),
                    _ => {
                        return Err(CaptureError::invalid(format!(
                            "{context} contains a malformed JSON Pointer escape"
                        )));
                    }
                }
            } else {
                decoded.push(character);
            }
        }
        tokens.push(decoded);
    }
    Ok(tokens)
}

fn parse_rule(value: &JsonValue, index: usize) -> Result<ContractRule, CaptureError> {
    let context = format!("contract.rules[{index}]");
    let object = expect_object(value, &context)?;
    let id = expect_string(object, "id", &context)?.to_owned();
    if !is_ascii_id(&id) {
        return Err(CaptureError::invalid(format!(
            "rule id in {context} must be 1..={MAX_STAGE_ID_BYTES} characters from [A-Za-z0-9._:-]"
        )));
    }
    let op = expect_string(object, "op", &context)?;
    let rule_op = match op {
        "preserve" => {
            reject_unknown_fields(object, &["id", "op", "pointer"], &context)?;
            let pointer = expect_string(object, "pointer", &context)?.to_owned();
            let tokens = parse_pointer(&pointer, &format!("{context}.pointer"))?;
            ContractOp::Preserve { pointer, tokens }
        }
        "rename" => {
            reject_unknown_fields(object, &["id", "op", "from", "to"], &context)?;
            let from = expect_string(object, "from", &context)?.to_owned();
            let to = expect_string(object, "to", &context)?.to_owned();
            if from == to {
                return Err(CaptureError::invalid(format!(
                    "{context} rename requires distinct from and to pointers"
                )));
            }
            let from_tokens = parse_pointer(&from, &format!("{context}.from"))?;
            let to_tokens = parse_pointer(&to, &format!("{context}.to"))?;
            ContractOp::Rename {
                from,
                from_tokens,
                to,
                to_tokens,
            }
        }
        "remove" => {
            reject_unknown_fields(object, &["id", "op", "pointer"], &context)?;
            let pointer = expect_string(object, "pointer", &context)?.to_owned();
            let tokens = parse_pointer(&pointer, &format!("{context}.pointer"))?;
            ContractOp::Remove { pointer, tokens }
        }
        "add" => {
            reject_unknown_fields(object, &["id", "op", "pointer", "value"], &context)?;
            let pointer = expect_string(object, "pointer", &context)?.to_owned();
            let tokens = parse_pointer(&pointer, &format!("{context}.pointer"))?;
            let value = require_field(object, "value", &context)?.clone();
            let canonical = canonicalize_json_value(&value).map_err(|error| {
                CaptureError::invalid(format!("{context}.value is not canonicalizable: {error}"))
            })?;
            if canonical.len() > MAX_CONTRACT_LITERAL_BYTES {
                return Err(CaptureError::invalid(format!(
                    "{context}.value exceeds maximum canonical size of {MAX_CONTRACT_LITERAL_BYTES} bytes"
                )));
            }
            ContractOp::Add {
                pointer,
                tokens,
                value,
            }
        }
        "type_convert" => {
            reject_unknown_fields(object, &["id", "op", "pointer", "conversion"], &context)?;
            let pointer = expect_string(object, "pointer", &context)?.to_owned();
            let tokens = parse_pointer(&pointer, &format!("{context}.pointer"))?;
            let conversion = match expect_string(object, "conversion", &context)? {
                "integer_to_string" => TypeConversion::IntegerToString,
                "string_to_integer" => TypeConversion::StringToInteger,
                _ => {
                    return Err(CaptureError::invalid(format!(
                        "{context}.conversion must be 'integer_to_string' or 'string_to_integer'"
                    )));
                }
            };
            ContractOp::TypeConvert {
                pointer,
                tokens,
                conversion,
            }
        }
        "timestamp_normalize" => {
            reject_unknown_fields(object, &["id", "op", "pointer"], &context)?;
            let pointer = expect_string(object, "pointer", &context)?.to_owned();
            let tokens = parse_pointer(&pointer, &format!("{context}.pointer"))?;
            ContractOp::TimestampNormalize { pointer, tokens }
        }
        "truncate" => {
            reject_unknown_fields(object, &["id", "op", "pointer", "max_bytes"], &context)?;
            let pointer = expect_string(object, "pointer", &context)?.to_owned();
            let tokens = parse_pointer(&pointer, &format!("{context}.pointer"))?;
            let max_bytes = expect_u64(object, "max_bytes", &context)?;
            if max_bytes == 0 || max_bytes > MAX_TRUNCATE_BYTES {
                return Err(CaptureError::invalid(format!(
                    "{context}.max_bytes must be in 1..={MAX_TRUNCATE_BYTES}"
                )));
            }
            ContractOp::Truncate {
                pointer,
                tokens,
                max_bytes,
            }
        }
        _ => {
            return Err(CaptureError::invalid(format!(
                "{context}.op is not a supported contract relation"
            )));
        }
    };
    Ok(ContractRule { id, op: rule_op })
}

pub(crate) fn parse_contract(
    value: &JsonValue,
) -> Result<(String, Vec<ContractRule>), CaptureError> {
    let object = expect_object(value, "contract")?;
    reject_unknown_fields(object, &["contract_version", "rules"], "contract")?;
    let version = expect_string(object, "contract_version", "contract")?.to_owned();
    if version != CAPTURE_CONTRACT_VERSION {
        return Err(CaptureError::invalid(format!(
            "unsupported contract_version; expected {CAPTURE_CONTRACT_VERSION}"
        )));
    }
    let rules_value = require_field(object, "rules", "contract")?;
    let rules_array = rules_value
        .as_array()
        .ok_or_else(|| CaptureError::invalid("contract.rules must be an array"))?;
    if rules_array.len() > MAX_CONTRACT_RULES {
        return Err(CaptureError::invalid(format!(
            "contract.rules exceeds maximum of {MAX_CONTRACT_RULES} entries"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut rules = Vec::with_capacity(rules_array.len());
    for (index, rule_value) in rules_array.iter().enumerate() {
        let rule = parse_rule(rule_value, index)?;
        if !seen.insert(rule.id.clone()) {
            return Err(CaptureError::invalid(format!(
                "duplicate contract rule id '{}'",
                bounded_text(&rule.id, 80)
            )));
        }
        rules.push(rule);
    }
    rules.sort_by(|left, right| left.id.cmp(&right.id));
    Ok((version, rules))
}

fn parse_bundle(bytes: &[u8]) -> Result<ParsedBundle, CaptureError> {
    let root = parse_json_value(bytes)
        .map_err(|error| CaptureError::invalid(format!("invalid bundle JSON: {error}")))?;
    let object = expect_object(&root, "capture bundle")?;
    reject_unknown_fields(
        object,
        &[
            "bundle_contract",
            "bundle_id",
            "stage_a",
            "stage_b",
            "links",
            "contract",
        ],
        "capture bundle",
    )?;
    let contract = expect_string(object, "bundle_contract", "capture bundle")?;
    if contract != CAPTURE_BUNDLE_CONTRACT {
        return Err(CaptureError::invalid(format!(
            "unsupported bundle_contract; expected {CAPTURE_BUNDLE_CONTRACT}"
        )));
    }
    let declared_bundle_id = expect_string(object, "bundle_id", "capture bundle")?.to_owned();
    let stage_a = parse_stage(
        require_field(object, "stage_a", "capture bundle")?,
        "stage_a",
    )?;
    let stage_b = parse_stage(
        require_field(object, "stage_b", "capture bundle")?,
        "stage_b",
    )?;
    if stage_a.stage_id == stage_b.stage_id {
        return Err(CaptureError::invalid(
            "stage_a and stage_b must have distinct stage_id values",
        ));
    }
    let links_value = require_field(object, "links", "capture bundle")?;
    let links_array = links_value
        .as_array()
        .ok_or_else(|| CaptureError::invalid("links must be an array"))?;
    if links_array.len() > MAX_CAPTURE_LINKS {
        return Err(CaptureError::invalid(format!(
            "links exceeds maximum of {MAX_CAPTURE_LINKS} entries"
        )));
    }
    let mut seen_a = BTreeSet::new();
    let mut seen_b = BTreeSet::new();
    let mut links = Vec::with_capacity(links_array.len());
    for (index, link_value) in links_array.iter().enumerate() {
        let link = parse_link(link_value, index)?;
        if !seen_a.insert(link.stage_a_record) || !seen_b.insert(link.stage_b_record) {
            return Err(CaptureError::invalid(format!(
                "links[{index}] conflicts with an earlier stage record reference; the first pilot accepts one-to-one links only"
            )));
        }
        links.push(link);
    }
    let (contract_version, rules) =
        parse_contract(require_field(object, "contract", "capture bundle")?)?;

    let mut body_map = root
        .as_object()
        .expect("validated capture bundle root object")
        .clone();
    body_map.remove("bundle_id");
    let canonical_body = canonicalize_json_value(&JsonValue::Object(body_map))
        .map_err(|error| CaptureError::invalid(format!("cannot canonicalize bundle: {error}")))?;
    if canonical_body.len() > MAX_CAPTURE_BUNDLE_BYTES {
        return Err(CaptureError::invalid(format!(
            "canonical bundle body exceeds maximum size of {MAX_CAPTURE_BUNDLE_BYTES} bytes"
        )));
    }
    let bundle_hash = capture_bundle_hash(&canonical_body);
    let expected_bundle_id = capture_bundle_id(&bundle_hash);
    if declared_bundle_id != expected_bundle_id {
        return Err(CaptureError::invalid(format!(
            "bundle_id mismatch; recomputed {expected_bundle_id}"
        )));
    }
    Ok(ParsedBundle {
        bundle_id: declared_bundle_id,
        bundle_hash,
        contract_version,
        stage_a,
        stage_b,
        links,
        rules,
    })
}

pub(crate) fn resolve_store_path(bundle_path: &Path, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    let parent = bundle_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    parent.join(path)
}

pub(crate) fn ensure_regular_store(path: &Path, label: &str) -> Result<(), CaptureError> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(CaptureError::io(format!(
            "{label} store path is not a regular file"
        ))),
        Err(error) => Err(CaptureError::io(format!(
            "cannot access {label} store: {error}"
        ))),
    }
}

fn check_capture_paths(
    bundle_path: &Path,
    store_a: &Path,
    store_b: &Path,
) -> Result<(), CaptureError> {
    ensure_regular_store(store_a, "stage_a")?;
    ensure_regular_store(store_b, "stage_b")?;
    if equivalent_path(store_a, store_b) {
        return Err(CaptureError::conflict(
            "stage_a and stage_b store paths must resolve to distinct files",
        ));
    }
    let canonical_a = std::fs::canonicalize(store_a)
        .map_err(|error| CaptureError::io(format!("cannot resolve stage_a store path: {error}")))?;
    let canonical_b = std::fs::canonicalize(store_b)
        .map_err(|error| CaptureError::io(format!("cannot resolve stage_b store path: {error}")))?;
    let sidecars_a = store_sidecars(&canonical_a);
    let sidecars_b = store_sidecars(&canonical_b);
    for (label, path) in [("stage_a", store_a), ("stage_b", store_b)] {
        if equivalent_path(bundle_path, path)
            || sidecars_a
                .iter()
                .any(|sidecar| equivalent_path(bundle_path, sidecar))
            || sidecars_b
                .iter()
                .any(|sidecar| equivalent_path(bundle_path, sidecar))
        {
            return Err(CaptureError::conflict(format!(
                "bundle path must not resolve to the {label} evidence store or its SQLite sidecars"
            )));
        }
    }
    if sidecars_b
        .iter()
        .any(|sidecar| equivalent_path(store_a, sidecar))
        || sidecars_a
            .iter()
            .any(|sidecar| equivalent_path(store_b, sidecar))
    {
        return Err(CaptureError::conflict(
            "stage store paths must not resolve to another stage's SQLite sidecars",
        ));
    }
    Ok(())
}

pub(crate) fn open_verified_stage(
    store_path: &Path,
    spec: &StageSpec,
) -> Result<(ReplaySource, CaptureStageSummary), CaptureError> {
    let (source, summary, input_evidence_hash) =
        ReplaySource::open_with_summary_no_sidecars(store_path, &spec.ingestion_id)?;
    let stage_summary = CaptureStageSummary {
        stage_id: spec.stage_id.clone(),
        ingestion_id: spec.ingestion_id.clone(),
        verification_level: summary.verification_level.as_str().to_owned(),
        ingestion_state: summary.ingestion_state.to_owned(),
        source_contract: summary.source_contract.clone(),
        full_source_hash: summary.full_source_hash.clone(),
        input_evidence_hash,
        total_bytes: summary.total_bytes,
        record_count: summary.record_count,
        empty_line_count: summary.empty_line_count,
    };
    Ok((source, stage_summary))
}

fn prepare_capture_bytes(
    bundle_path: &Path,
    bytes: &[u8],
) -> Result<PreparedCapture, CaptureError> {
    let parsed = parse_bundle(bytes)?;
    let store_a = resolve_store_path(bundle_path, &parsed.stage_a.store_path);
    let store_b = resolve_store_path(bundle_path, &parsed.stage_b.store_path);
    check_capture_paths(bundle_path, &store_a, &store_b)?;
    let (source_a, summary_a) = open_verified_stage(&store_a, &parsed.stage_a)?;
    let (source_b, summary_b) = open_verified_stage(&store_b, &parsed.stage_b)?;
    for link in &parsed.links {
        if link.stage_a_record >= summary_a.record_count {
            return Err(CaptureError::invalid(format!(
                "link references stage_a record {} outside verified record count {}",
                link.stage_a_record, summary_a.record_count
            )));
        }
        if link.stage_b_record >= summary_b.record_count {
            return Err(CaptureError::invalid(format!(
                "link references stage_b record {} outside verified record count {}",
                link.stage_b_record, summary_b.record_count
            )));
        }
    }
    Ok(PreparedCapture {
        parsed,
        source_a,
        source_b,
        summary_a,
        summary_b,
    })
}

fn prepare_capture(bundle_path: &Path) -> Result<PreparedCapture, CaptureError> {
    let bytes = read_bundle_file(bundle_path)?;
    prepare_capture_bytes(bundle_path, &bytes)
}

/// Strictly validate a capture bundle already read once from `path`.
pub(crate) fn validate_capture_bundle_bytes(
    path: &Path,
    bytes: &[u8],
) -> Result<CaptureValidationReport, CaptureError> {
    let prepared = prepare_capture_bytes(path, bytes)?;
    let mut key_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for link in &prepared.parsed.links {
        *key_counts.entry(link.key.as_str()).or_insert(0) += 1;
    }
    let ambiguous_links = prepared
        .parsed
        .links
        .iter()
        .filter(|link| key_counts.get(link.key.as_str()).copied().unwrap_or(0) > 1)
        .count() as u64;
    let total_links = prepared.parsed.links.len() as u64;
    Ok(CaptureValidationReport {
        report_contract: CAPTURE_VALIDATION_REPORT_CONTRACT.to_owned(),
        status: "valid".to_owned(),
        bundle_id: prepared.parsed.bundle_id.clone(),
        bundle_hash: prepared.parsed.bundle_hash.clone(),
        contract_version: prepared.parsed.contract_version.clone(),
        stage_a: prepared.summary_a,
        stage_b: prepared.summary_b,
        link_declarations: total_links,
        unique_link_keys: key_counts.len() as u64,
        unambiguous_links: total_links - ambiguous_links,
        ambiguous_links,
        rule_count: prepared.parsed.rules.len() as u64,
        limitations: LIMITATIONS
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
    })
}

/// Strictly validate a capture bundle and both referenced read-only evidence stores.
pub fn validate_capture_bundle(path: &Path) -> Result<CaptureValidationReport, CaptureError> {
    let bytes = read_bundle_file(path)?;
    validate_capture_bundle_bytes(path, &bytes)
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Lookup<'a> {
    Found(&'a JsonValue),
    Absent,
    Unsupported,
}

fn parse_array_index_token(token: &str) -> Option<usize> {
    let bytes = token.as_bytes();
    if bytes.is_empty()
        || (bytes.len() > 1 && bytes[0] == b'0')
        || !bytes.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    token.parse::<usize>().ok()
}

pub(crate) fn lookup_at<'a>(root: &'a JsonValue, tokens: &[String]) -> Lookup<'a> {
    let mut current = root;
    for token in tokens {
        match current {
            JsonValue::Object(object) => match object.get(token) {
                Some(value) => current = value,
                None => return Lookup::Absent,
            },
            JsonValue::Array(values) => {
                let Some(index) = parse_array_index_token(token) else {
                    return Lookup::Unsupported;
                };
                match values.get(index) {
                    Some(value) => current = value,
                    None => return Lookup::Absent,
                }
            }
            _ => return Lookup::Unsupported,
        }
    }
    Lookup::Found(current)
}

pub(crate) fn value_type(value: &JsonValue) -> &'static str {
    match value {
        JsonValue::Null => "null",
        JsonValue::Bool(_) => "boolean",
        JsonValue::Number(_) => "number",
        JsonValue::String(_) => "string",
        JsonValue::Array(_) => "array",
        JsonValue::Object(_) => "object",
    }
}

pub(crate) fn value_length(value: &JsonValue) -> Option<u64> {
    match value {
        JsonValue::String(text) => Some(text.len() as u64),
        JsonValue::Array(values) => Some(values.len() as u64),
        JsonValue::Object(object) => Some(object.len() as u64),
        _ => None,
    }
}

pub(crate) fn bounded_pointer(pointer: &str) -> (String, bool) {
    if pointer.len() <= MAX_CAPTURE_POINTER_BYTES {
        return (pointer.to_owned(), false);
    }
    let target = MAX_CAPTURE_POINTER_BYTES.saturating_sub(3);
    let mut end = target;
    while end > 0 && !pointer.is_char_boundary(end) {
        end -= 1;
    }
    let mut shortened = pointer[..end].to_owned();
    shortened.push_str("...");
    (shortened, true)
}

fn join_pointer(base: &str, token: &str) -> String {
    let escaped = token.replace('~', "~0").replace('/', "~1");
    if base.is_empty() {
        format!("/{escaped}")
    } else {
        format!("{base}/{escaped}")
    }
}

pub(crate) struct RuleSpec<'a> {
    pub(crate) status: &'static str,
    pub(crate) reason: &'static str,
    pub(crate) detail: bool,
    pub(crate) before: Option<&'a JsonValue>,
    pub(crate) after: Option<&'a JsonValue>,
}

fn rule_spec<'a>(
    status: &'static str,
    reason: &'static str,
    detail: bool,
    before: Option<&'a JsonValue>,
    after: Option<&'a JsonValue>,
) -> RuleSpec<'a> {
    RuleSpec {
        status,
        reason,
        detail,
        before,
        after,
    }
}

fn parse_canonical_integer_string(text: &str) -> Result<JsonNumber, &'static str> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Err("source_not_canonical_integer");
    }
    let (negative, digits) = if bytes[0] == b'-' {
        (true, &bytes[1..])
    } else {
        (false, bytes)
    };
    if digits.is_empty()
        || !digits.iter().all(u8::is_ascii_digit)
        || (digits.len() > 1 && digits[0] == b'0')
        || (negative && digits == b"0")
    {
        return Err("source_not_canonical_integer");
    }
    let mut magnitude = 0u64;
    for byte in digits {
        let digit = u64::from(*byte - b'0');
        magnitude = magnitude
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit))
            .ok_or("integer_out_of_range")?;
    }
    if negative {
        if magnitude == (1u64 << 63) {
            Ok(JsonNumber::Signed(i64::MIN))
        } else if magnitude < (1u64 << 63) {
            let signed = i64::try_from(magnitude).map_err(|_| "integer_out_of_range")?;
            Ok(JsonNumber::Signed(-signed))
        } else {
            Err("integer_out_of_range")
        }
    } else {
        Ok(JsonNumber::Unsigned(magnitude))
    }
}

fn type_conversion_matches(
    source: &JsonValue,
    target: &JsonValue,
    conversion: TypeConversion,
) -> Result<(), &'static str> {
    match conversion {
        TypeConversion::IntegerToString => match source {
            JsonValue::Number(number) if !matches!(number, JsonNumber::Float { .. }) => {
                let expected = number
                    .canonical_text()
                    .map_err(|_| "integer_out_of_range")?;
                match target {
                    JsonValue::String(text) if text == &expected => Ok(()),
                    JsonValue::String(_) => Err("conversion_mismatch"),
                    _ => Err("destination_type_mismatch"),
                }
            }
            _ => Err("source_type_mismatch"),
        },
        TypeConversion::StringToInteger => match source {
            JsonValue::String(text) => {
                let expected = parse_canonical_integer_string(text)?;
                match target {
                    JsonValue::Number(number) if number == &expected => Ok(()),
                    JsonValue::Number(_) => Err("conversion_mismatch"),
                    _ => Err("destination_type_mismatch"),
                }
            }
            _ => Err("source_type_mismatch"),
        },
    }
}

fn parse_digits(bytes: &[u8], start: usize, length: usize) -> Option<u32> {
    let end = start.checked_add(length)?;
    if end > bytes.len() {
        return None;
    }
    let mut value = 0u32;
    for byte in &bytes[start..end] {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(*byte - b'0'))?;
    }
    Some(value)
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[derive(Debug, Clone, Copy)]
struct ParsedTimestamp {
    instant_nanos: i128,
    offset_minutes: i32,
    utc_marker: bool,
    fraction_digits: usize,
}

fn parse_capture_timestamp(text: &str) -> Result<ParsedTimestamp, ()> {
    let bytes = text.as_bytes();
    if !(20..=40).contains(&bytes.len()) {
        return Err(());
    }
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(());
    }
    let year = i64::from(parse_digits(bytes, 0, 4).ok_or(())?);
    if !(1..=9999).contains(&year) {
        return Err(());
    }
    let month = i64::from(parse_digits(bytes, 5, 2).ok_or(())?);
    let day = i64::from(parse_digits(bytes, 8, 2).ok_or(())?);
    let hour = i64::from(parse_digits(bytes, 11, 2).ok_or(())?);
    let minute = i64::from(parse_digits(bytes, 14, 2).ok_or(())?);
    let second = i64::from(parse_digits(bytes, 17, 2).ok_or(())?);
    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(());
    }
    let mut position = 19usize;
    let mut fraction_digits = 0usize;
    let mut fraction_value = 0u32;
    if bytes.get(position) == Some(&b'.') {
        position += 1;
        while let Some(byte) = bytes.get(position) {
            if !byte.is_ascii_digit() {
                break;
            }
            fraction_digits += 1;
            if fraction_digits > 9 {
                return Err(());
            }
            fraction_value = fraction_value * 10 + u32::from(*byte - b'0');
            position += 1;
        }
        if fraction_digits == 0 {
            return Err(());
        }
    }
    let remaining = &bytes[position..];
    let (offset_minutes, utc_marker) = match remaining {
        [b'Z'] => (0i32, true),
        [sign @ (b'+' | b'-'), rest @ ..] if rest.len() == 5 && rest[2] == b':' => {
            let hours = parse_digits(rest, 0, 2).ok_or(())?;
            let minutes = parse_digits(rest, 3, 2).ok_or(())?;
            if hours > 23 || minutes > 59 {
                return Err(());
            }
            let total = i32::try_from(hours * 60 + minutes).map_err(|_| ())?;
            if *sign == b'-' {
                if total == 0 {
                    return Err(());
                }
                (-total, false)
            } else {
                (total, false)
            }
        }
        _ => return Err(()),
    };
    let mut fraction_nanos = fraction_value;
    for _ in fraction_digits..9 {
        fraction_nanos *= 10;
    }
    let days = days_from_civil(year, month, day);
    let local_seconds = i128::from(days) * 86_400
        + i128::from(hour) * 3_600
        + i128::from(minute) * 60
        + i128::from(second);
    let utc_seconds = local_seconds - i128::from(offset_minutes) * 60;
    let instant_nanos = utc_seconds
        .checked_mul(1_000_000_000)
        .and_then(|value| value.checked_add(i128::from(fraction_nanos)))
        .ok_or(())?;
    Ok(ParsedTimestamp {
        instant_nanos,
        offset_minutes,
        utc_marker,
        fraction_digits,
    })
}

pub(crate) fn evaluate_rule<'a>(
    rule: &ContractRule,
    a: &'a JsonValue,
    b: &'a JsonValue,
) -> RuleSpec<'a> {
    match &rule.op {
        ContractOp::Preserve { tokens, .. } => {
            let a_lookup = lookup_at(a, tokens);
            let b_lookup = lookup_at(b, tokens);
            match (a_lookup, b_lookup) {
                (Lookup::Unsupported, _) | (_, Lookup::Unsupported) => {
                    rule_spec("unsupported", "unsupported_pointer", true, None, None)
                }
                (Lookup::Absent, Lookup::Absent) => {
                    rule_spec("declared_and_satisfied", "both_absent", false, None, None)
                }
                (Lookup::Found(before), Lookup::Found(after)) if before == after => rule_spec(
                    "declared_and_satisfied",
                    "equal",
                    false,
                    Some(before),
                    Some(after),
                ),
                (Lookup::Found(before), Lookup::Found(after)) => rule_spec(
                    "declared_but_violated",
                    "value_mismatch",
                    true,
                    Some(before),
                    Some(after),
                ),
                (Lookup::Found(before), Lookup::Absent) => rule_spec(
                    "declared_but_violated",
                    "destination_missing",
                    true,
                    Some(before),
                    None,
                ),
                (Lookup::Absent, Lookup::Found(after)) => rule_spec(
                    "declared_but_violated",
                    "destination_added_without_source",
                    true,
                    None,
                    Some(after),
                ),
            }
        }
        ContractOp::Rename {
            from_tokens,
            to_tokens,
            ..
        } => {
            let a_from = lookup_at(a, from_tokens);
            let b_from = lookup_at(b, from_tokens);
            let a_to = lookup_at(a, to_tokens);
            let b_to = lookup_at(b, to_tokens);
            if matches!(a_from, Lookup::Unsupported)
                || matches!(b_from, Lookup::Unsupported)
                || matches!(a_to, Lookup::Unsupported)
                || matches!(b_to, Lookup::Unsupported)
            {
                return rule_spec("unsupported", "unsupported_pointer", true, None, None);
            }
            match a_from {
                Lookup::Found(before) => match b_to {
                    Lookup::Found(after) => match b_from {
                        Lookup::Found(_) => rule_spec(
                            "declared_but_violated",
                            "source_still_present",
                            true,
                            Some(before),
                            Some(after),
                        ),
                        Lookup::Absent => {
                            if before == after {
                                rule_spec(
                                    "declared_and_satisfied",
                                    "renamed",
                                    true,
                                    Some(before),
                                    Some(after),
                                )
                            } else {
                                rule_spec(
                                    "declared_but_violated",
                                    "target_value_mismatch",
                                    true,
                                    Some(before),
                                    Some(after),
                                )
                            }
                        }
                        Lookup::Unsupported => unreachable!("handled above"),
                    },
                    Lookup::Absent => rule_spec(
                        "declared_but_violated",
                        "target_missing",
                        true,
                        Some(before),
                        None,
                    ),
                    Lookup::Unsupported => unreachable!("handled above"),
                },
                Lookup::Absent => match (b_to, b_from, a_to) {
                    (Lookup::Absent, Lookup::Absent, Lookup::Absent) => {
                        rule_spec("declared_and_satisfied", "both_absent", false, None, None)
                    }
                    (Lookup::Found(after), _, _) => rule_spec(
                        "unknown",
                        "source_absent_destination_present",
                        true,
                        None,
                        Some(after),
                    ),
                    _ => rule_spec(
                        "unknown",
                        "source_absent_other_path_present",
                        true,
                        None,
                        None,
                    ),
                },
                Lookup::Unsupported => unreachable!("handled above"),
            }
        }
        ContractOp::Remove { tokens, .. } => {
            let a_lookup = lookup_at(a, tokens);
            let b_lookup = lookup_at(b, tokens);
            if matches!(a_lookup, Lookup::Unsupported) || matches!(b_lookup, Lookup::Unsupported) {
                return rule_spec("unsupported", "unsupported_pointer", true, None, None);
            }
            match b_lookup {
                Lookup::Found(after) => rule_spec(
                    "declared_but_violated",
                    "destination_present",
                    true,
                    match a_lookup {
                        Lookup::Found(before) => Some(before),
                        _ => None,
                    },
                    Some(after),
                ),
                Lookup::Absent => match a_lookup {
                    Lookup::Found(before) => rule_spec(
                        "declared_and_satisfied",
                        "removed",
                        true,
                        Some(before),
                        None,
                    ),
                    Lookup::Absent => {
                        rule_spec("declared_and_satisfied", "both_absent", false, None, None)
                    }
                    Lookup::Unsupported => unreachable!("handled above"),
                },
                Lookup::Unsupported => unreachable!("handled above"),
            }
        }
        ContractOp::Add { tokens, value, .. } => {
            let a_lookup = lookup_at(a, tokens);
            let b_lookup = lookup_at(b, tokens);
            if matches!(a_lookup, Lookup::Unsupported) || matches!(b_lookup, Lookup::Unsupported) {
                return rule_spec("unsupported", "unsupported_pointer", true, None, None);
            }
            let before = match a_lookup {
                Lookup::Found(value) => Some(value),
                _ => None,
            };
            match b_lookup {
                Lookup::Found(after) if after == value => {
                    let changed = !matches!(a_lookup, Lookup::Found(existing) if existing == value);
                    rule_spec(
                        "declared_and_satisfied",
                        if changed {
                            "added_or_replaced"
                        } else {
                            "already_equal"
                        },
                        changed,
                        before,
                        Some(after),
                    )
                }
                Lookup::Found(after) => rule_spec(
                    "declared_but_violated",
                    "value_mismatch",
                    true,
                    before,
                    Some(after),
                ),
                Lookup::Absent => rule_spec(
                    "declared_but_violated",
                    "destination_missing",
                    true,
                    before,
                    None,
                ),
                Lookup::Unsupported => unreachable!("handled above"),
            }
        }
        ContractOp::TypeConvert {
            tokens, conversion, ..
        } => {
            let a_lookup = lookup_at(a, tokens);
            let b_lookup = lookup_at(b, tokens);
            if matches!(a_lookup, Lookup::Unsupported) || matches!(b_lookup, Lookup::Unsupported) {
                return rule_spec("unsupported", "unsupported_pointer", true, None, None);
            }
            match (a_lookup, b_lookup) {
                (Lookup::Absent, Lookup::Absent) => {
                    rule_spec("declared_and_satisfied", "both_absent", false, None, None)
                }
                (Lookup::Found(before), Lookup::Found(after)) => {
                    match type_conversion_matches(before, after, *conversion) {
                        Ok(()) => rule_spec(
                            "declared_and_satisfied",
                            "converted",
                            true,
                            Some(before),
                            Some(after),
                        ),
                        Err(reason) => rule_spec(
                            "declared_but_violated",
                            reason,
                            true,
                            Some(before),
                            Some(after),
                        ),
                    }
                }
                (Lookup::Found(before), Lookup::Absent) => rule_spec(
                    "declared_but_violated",
                    "destination_missing",
                    true,
                    Some(before),
                    None,
                ),
                (Lookup::Absent, Lookup::Found(after)) => rule_spec(
                    "unknown",
                    "source_absent_destination_present",
                    true,
                    None,
                    Some(after),
                ),
                (Lookup::Unsupported, _) | (_, Lookup::Unsupported) => {
                    unreachable!("handled above")
                }
            }
        }
        ContractOp::TimestampNormalize { tokens, .. } => {
            let a_lookup = lookup_at(a, tokens);
            let b_lookup = lookup_at(b, tokens);
            if matches!(a_lookup, Lookup::Unsupported) || matches!(b_lookup, Lookup::Unsupported) {
                return rule_spec("unsupported", "unsupported_pointer", true, None, None);
            }
            match (a_lookup, b_lookup) {
                (Lookup::Absent, Lookup::Absent) => {
                    rule_spec("declared_and_satisfied", "both_absent", false, None, None)
                }
                (Lookup::Found(before), Lookup::Found(after)) => {
                    let before_text = match before {
                        JsonValue::String(text) => text.as_str(),
                        _ => {
                            return rule_spec(
                                "declared_but_violated",
                                "source_type_mismatch",
                                true,
                                Some(before),
                                Some(after),
                            );
                        }
                    };
                    let after_text = match after {
                        JsonValue::String(text) => text.as_str(),
                        _ => {
                            return rule_spec(
                                "declared_but_violated",
                                "destination_type_mismatch",
                                true,
                                Some(before),
                                Some(after),
                            );
                        }
                    };
                    let parsed_before = match parse_capture_timestamp(before_text) {
                        Ok(value) => value,
                        Err(()) => {
                            return rule_spec(
                                "declared_but_violated",
                                "invalid_source_timestamp",
                                true,
                                Some(before),
                                Some(after),
                            );
                        }
                    };
                    let parsed_after = match parse_capture_timestamp(after_text) {
                        Ok(value) => value,
                        Err(()) => {
                            return rule_spec(
                                "declared_but_violated",
                                "invalid_destination_timestamp",
                                true,
                                Some(before),
                                Some(after),
                            );
                        }
                    };
                    let reason = if parsed_after.offset_minutes != 0 || !parsed_after.utc_marker {
                        Some("destination_not_utc")
                    } else if parsed_after.fraction_digits != parsed_before.fraction_digits {
                        Some("precision_changed")
                    } else if parsed_after.instant_nanos != parsed_before.instant_nanos {
                        Some("instant_mismatch")
                    } else {
                        None
                    };
                    match reason {
                        None => {
                            let changed = before_text != after_text;
                            rule_spec(
                                "declared_and_satisfied",
                                if changed {
                                    "normalized"
                                } else {
                                    "already_normalized"
                                },
                                changed,
                                Some(before),
                                Some(after),
                            )
                        }
                        Some(reason) => rule_spec(
                            "declared_but_violated",
                            reason,
                            true,
                            Some(before),
                            Some(after),
                        ),
                    }
                }
                (Lookup::Found(before), Lookup::Absent) => rule_spec(
                    "declared_but_violated",
                    "destination_missing",
                    true,
                    Some(before),
                    None,
                ),
                (Lookup::Absent, Lookup::Found(after)) => rule_spec(
                    "unknown",
                    "source_absent_destination_present",
                    true,
                    None,
                    Some(after),
                ),
                (Lookup::Unsupported, _) | (_, Lookup::Unsupported) => {
                    unreachable!("handled above")
                }
            }
        }
        ContractOp::Truncate {
            tokens, max_bytes, ..
        } => {
            let a_lookup = lookup_at(a, tokens);
            let b_lookup = lookup_at(b, tokens);
            if matches!(a_lookup, Lookup::Unsupported) || matches!(b_lookup, Lookup::Unsupported) {
                return rule_spec("unsupported", "unsupported_pointer", true, None, None);
            }
            match (a_lookup, b_lookup) {
                (Lookup::Absent, Lookup::Absent) => {
                    rule_spec("declared_and_satisfied", "both_absent", false, None, None)
                }
                (Lookup::Found(before), Lookup::Found(after)) => {
                    let (JsonValue::String(before_text), JsonValue::String(after_text)) =
                        (before, after)
                    else {
                        let reason = if !matches!(before, JsonValue::String(_)) {
                            "source_type_mismatch"
                        } else {
                            "destination_type_mismatch"
                        };
                        return rule_spec(
                            "declared_but_violated",
                            reason,
                            true,
                            Some(before),
                            Some(after),
                        );
                    };
                    let mut limit = (*max_bytes as usize).min(before_text.len());
                    while limit > 0 && !before_text.is_char_boundary(limit) {
                        limit -= 1;
                    }
                    let expected = &before_text[..limit];
                    if after_text == expected {
                        let changed = before_text != after_text;
                        rule_spec(
                            "declared_and_satisfied",
                            if changed {
                                "truncated"
                            } else {
                                "already_within_limit"
                            },
                            changed,
                            Some(before),
                            Some(after),
                        )
                    } else {
                        rule_spec(
                            "declared_but_violated",
                            "truncation_mismatch",
                            true,
                            Some(before),
                            Some(after),
                        )
                    }
                }
                (Lookup::Found(before), Lookup::Absent) => rule_spec(
                    "declared_but_violated",
                    "destination_missing",
                    true,
                    Some(before),
                    None,
                ),
                (Lookup::Absent, Lookup::Found(after)) => rule_spec(
                    "unknown",
                    "source_absent_destination_present",
                    true,
                    None,
                    Some(after),
                ),
                (Lookup::Unsupported, _) | (_, Lookup::Unsupported) => {
                    unreachable!("handled above")
                }
            }
        }
    }
}

pub(crate) struct CoverageIndex {
    pointers: BTreeSet<String>,
}

impl CoverageIndex {
    pub(crate) fn from_rules(rules: &[ContractRule]) -> Self {
        let mut pointers = BTreeSet::new();
        for rule in rules {
            let (primary, secondary) = rule.op.pointers();
            pointers.insert(primary.to_owned());
            if let Some(secondary) = secondary {
                pointers.insert(secondary.to_owned());
            }
        }
        Self { pointers }
    }

    pub(crate) fn covers(&self, observed: &str) -> bool {
        if self.pointers.contains(observed) {
            return true;
        }
        let bytes = observed.as_bytes();
        for index in 1..bytes.len() {
            if bytes[index] == b'/' && self.pointers.contains(&observed[..index]) {
                return true;
            }
        }
        false
    }
}

pub(crate) fn summarize_value(value: Option<&JsonValue>) -> (Option<String>, Option<u64>) {
    match value {
        Some(value) => (Some(value_type(value).to_owned()), value_length(value)),
        None => (None, None),
    }
}

fn push_finding(
    findings: &mut Vec<CaptureFinding>,
    findings_truncated: &mut bool,
    finding: CaptureFinding,
) {
    if findings.len() < MAX_CAPTURE_FINDING_DETAILS {
        findings.push(finding);
    } else {
        *findings_truncated = true;
    }
}

fn push_record_detail(
    details: &mut Vec<CaptureRecordDetail>,
    truncated: &mut bool,
    detail: CaptureRecordDetail,
) {
    if details.len() < MAX_CAPTURE_RECORD_DETAILS {
        details.push(detail);
    } else {
        *truncated = true;
    }
}

fn unlinked_detail(side: &str, index: u64, record: &ReplayRecord) -> CaptureRecordDetail {
    let payload_hash = payload_hash(&record.payload);
    let classification = if side == "a" {
        "unlinked_stage_a"
    } else {
        "unlinked_stage_b"
    };
    CaptureRecordDetail {
        classification: classification.to_owned(),
        stage_a_record_index: (side == "a").then_some(index),
        stage_b_record_index: (side == "b").then_some(index),
        stage_a_line_number: (side == "a").then_some(record.line_number),
        stage_b_line_number: (side == "b").then_some(record.line_number),
        reason_code: Some("no_explicit_link".to_owned()),
        payload_bytes_equal: None,
        payload_byte_difference_count: None,
        stage_a_payload_hash: (side == "a").then_some(payload_hash.clone()),
        stage_b_payload_hash: (side == "b").then_some(payload_hash),
        stage_a_payload_bytes: (side == "a").then_some(record.payload.len() as u64),
        stage_b_payload_bytes: (side == "b").then_some(record.payload.len() as u64),
        stage_a_terminator: (side == "a").then(|| record.terminator.as_str().to_owned()),
        stage_b_terminator: (side == "b").then(|| record.terminator.as_str().to_owned()),
        terminator_equal: None,
        structural_equal: None,
        structural_difference_count: None,
        representation_only: None,
        rule_evaluations: None,
        findings_count: 0,
    }
}

pub(crate) fn payload_difference_count(a: &[u8], b: &[u8]) -> u64 {
    let common = a.len().min(b.len());
    let mut count = 0u64;
    for index in 0..common {
        if a[index] != b[index] {
            count += 1;
        }
    }
    let extra = a.len().abs_diff(b.len()) as u64;
    count.saturating_add(extra)
}

struct PairAccumulator<'a> {
    findings: &'a mut Vec<CaptureFinding>,
    findings_truncated: &'a mut bool,
    contract_statuses: &'a mut CaptureContractStatusCounts,
    a_index: u64,
    b_index: u64,
}

impl PairAccumulator<'_> {
    fn emit_rule_finding(
        &mut self,
        rule: &ContractRule,
        spec: &RuleSpec<'_>,
        before: Option<&JsonValue>,
        after: Option<&JsonValue>,
    ) {
        self.contract_statuses.increment(spec.status);
        if !spec.detail {
            return;
        }
        let (primary, secondary) = rule.op.pointers();
        let (pointer, pointer_truncated) = bounded_pointer(primary);
        let (related_pointer, related_pointer_truncated) = match secondary {
            Some(pointer) => {
                let (bounded, truncated) = bounded_pointer(pointer);
                (Some(bounded), Some(truncated))
            }
            None => (None, None),
        };
        let (before_type, before_length) = summarize_value(before);
        let (after_type, after_length) = summarize_value(after);
        let value = CaptureFinding {
            stage_a_record_index: self.a_index,
            stage_b_record_index: self.b_index,
            rule_id: Some(rule.id.clone()),
            op: rule.op.name().to_owned(),
            status: spec.status.to_owned(),
            reason_code: spec.reason.to_owned(),
            pointer,
            pointer_truncated,
            related_pointer,
            related_pointer_truncated,
            before_type,
            after_type,
            before_length,
            after_length,
        };
        push_finding(self.findings, self.findings_truncated, value);
    }

    fn emit_undeclared(
        &mut self,
        pointer: &str,
        kind: &str,
        before: Option<(&str, Option<u64>)>,
        after: Option<(&str, Option<u64>)>,
    ) {
        self.contract_statuses.increment("undeclared_change");
        let (bounded, truncated) = bounded_pointer(pointer);
        let value = CaptureFinding {
            stage_a_record_index: self.a_index,
            stage_b_record_index: self.b_index,
            rule_id: None,
            op: "observed".to_owned(),
            status: "undeclared_change".to_owned(),
            reason_code: kind.to_owned(),
            pointer: bounded,
            pointer_truncated: truncated,
            related_pointer: None,
            related_pointer_truncated: None,
            before_type: before.map(|(value_type, _)| value_type.to_owned()),
            after_type: after.map(|(value_type, _)| value_type.to_owned()),
            before_length: before.and_then(|(_, length)| length),
            after_length: after.and_then(|(_, length)| length),
        };
        push_finding(self.findings, self.findings_truncated, value);
    }
}

struct ComparisonBuilder {
    findings: Vec<CaptureFinding>,
    findings_truncated: bool,
    record_details: Vec<CaptureRecordDetail>,
    record_details_truncated: bool,
    stage_a_statuses: CaptureRecordStatusCounts,
    stage_b_statuses: CaptureRecordStatusCounts,
    byte_summary: CaptureByteSummary,
    contract_statuses: CaptureContractStatusCounts,
    earliest: Option<CaptureEarliestBoundary>,
}

pub(crate) fn parse_record_payload(record: &ReplayRecord) -> Result<JsonValue, String> {
    parse_json_value(&record.payload).map_err(|error| error.to_string())
}

fn build_compare_report(prepared: PreparedCapture) -> Result<CaptureCompareReport, CaptureError> {
    let mut key_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for link in &prepared.parsed.links {
        *key_counts.entry(link.key.as_str()).or_insert(0) += 1;
    }
    let ambiguous_link_count = prepared
        .parsed
        .links
        .iter()
        .filter(|link| key_counts.get(link.key.as_str()).copied().unwrap_or(0) > 1)
        .count() as u64;
    let total_links = prepared.parsed.links.len() as u64;
    let mut builder = ComparisonBuilder {
        findings: Vec::new(),
        findings_truncated: false,
        record_details: Vec::new(),
        record_details_truncated: false,
        stage_a_statuses: CaptureRecordStatusCounts::default(),
        stage_b_statuses: CaptureRecordStatusCounts::default(),
        byte_summary: CaptureByteSummary {
            empty_line_count_equal: prepared.summary_a.empty_line_count
                == prepared.summary_b.empty_line_count,
            ..CaptureByteSummary::default()
        },
        contract_statuses: CaptureContractStatusCounts::default(),
        earliest: None,
    };
    let coverage = CoverageIndex::from_rules(&prepared.parsed.rules);
    let mut links: Vec<&LinkSpec> = prepared.parsed.links.iter().collect();
    links.sort_by(|left, right| {
        (left.stage_a_record, left.stage_b_record)
            .cmp(&(right.stage_a_record, right.stage_b_record))
    });

    for link in links {
        let a_record = prepared
            .source_a
            .record_at(link.stage_a_record)
            .map_err(CaptureError::Evidence)?
            .ok_or_else(|| CaptureError::ComparisonFailed {
                message: "verified stage_a record disappeared from snapshot".to_owned(),
            })?;
        let b_record = prepared
            .source_b
            .record_at(link.stage_b_record)
            .map_err(CaptureError::Evidence)?
            .ok_or_else(|| CaptureError::ComparisonFailed {
                message: "verified stage_b record disappeared from snapshot".to_owned(),
            })?;
        let ambiguous = key_counts.get(link.key.as_str()).copied().unwrap_or(0) > 1;
        if ambiguous {
            builder.stage_a_statuses.increment("ambiguous");
            builder.stage_b_statuses.increment("ambiguous");
            let detail = CaptureRecordDetail {
                classification: "ambiguous".to_owned(),
                stage_a_record_index: Some(link.stage_a_record),
                stage_b_record_index: Some(link.stage_b_record),
                stage_a_line_number: Some(a_record.line_number),
                stage_b_line_number: Some(b_record.line_number),
                reason_code: Some("duplicate_link_key".to_owned()),
                payload_bytes_equal: None,
                payload_byte_difference_count: None,
                stage_a_payload_hash: Some(payload_hash(&a_record.payload)),
                stage_b_payload_hash: Some(payload_hash(&b_record.payload)),
                stage_a_payload_bytes: Some(a_record.payload.len() as u64),
                stage_b_payload_bytes: Some(b_record.payload.len() as u64),
                stage_a_terminator: Some(a_record.terminator.as_str().to_owned()),
                stage_b_terminator: Some(b_record.terminator.as_str().to_owned()),
                terminator_equal: None,
                structural_equal: None,
                structural_difference_count: None,
                representation_only: None,
                rule_evaluations: None,
                findings_count: 0,
            };
            push_record_detail(
                &mut builder.record_details,
                &mut builder.record_details_truncated,
                detail,
            );
            continue;
        }

        let payload_equal = a_record.payload == b_record.payload;
        let terminator_equal = a_record.terminator == b_record.terminator;
        let byte_diff_count = payload_difference_count(&a_record.payload, &b_record.payload);
        builder.byte_summary.linked_pairs_compared += 1;
        if payload_equal {
            builder.byte_summary.payload_byte_identical_pairs += 1;
        } else {
            builder.byte_summary.payload_byte_different_pairs += 1;
        }
        builder.byte_summary.payload_byte_difference_count = builder
            .byte_summary
            .payload_byte_difference_count
            .checked_add(byte_diff_count)
            .ok_or_else(|| CaptureError::ComparisonFailed {
                message: "payload byte difference count overflow".to_owned(),
            })?;
        if terminator_equal {
            builder.byte_summary.terminator_identical_pairs += 1;
        } else {
            builder.byte_summary.terminator_different_pairs += 1;
        }

        let a_json = parse_record_payload(&a_record);
        let b_json = parse_record_payload(&b_record);
        let (
            structural_equal,
            structural_diff_count,
            classification,
            findings_count,
            rule_evaluations,
        ) = match (a_json, b_json) {
            (Ok(a_value), Ok(b_value)) => {
                let structural_equal = a_value == b_value;
                let mut pair = PairAccumulator {
                    findings: &mut builder.findings,
                    findings_truncated: &mut builder.findings_truncated,
                    contract_statuses: &mut builder.contract_statuses,
                    a_index: link.stage_a_record,
                    b_index: link.stage_b_record,
                };
                let mut pair_findings_count = 0u64;
                let mut violated = 0u64;
                let mut unknown = 0u64;
                let mut unsupported = 0u64;
                for rule in &prepared.parsed.rules {
                    let spec = evaluate_rule(rule, &a_value, &b_value);
                    pair.emit_rule_finding(rule, &spec, spec.before, spec.after);
                    if spec.detail {
                        pair_findings_count += 1;
                    }
                    match spec.status {
                        "declared_but_violated" => violated += 1,
                        "unknown" => unknown += 1,
                        "unsupported" => unsupported += 1,
                        _ => {}
                    }
                }
                let mut structural_diff_count = 0u64;
                let mut undeclared = 0u64;
                walk_differences(
                    &a_value,
                    &b_value,
                    "",
                    &mut |pointer, kind, before, after| {
                        structural_diff_count += 1;
                        if !coverage.covers(pointer) {
                            undeclared += 1;
                            pair.emit_undeclared(
                                pointer,
                                kind,
                                before.map(|value| (value_type(value), value_length(value))),
                                after.map(|value| (value_type(value), value_length(value))),
                            );
                            pair_findings_count += 1;
                        }
                    },
                );
                if structural_equal {
                    builder.byte_summary.structural_equal_pairs += 1;
                } else {
                    builder.byte_summary.structural_different_pairs += 1;
                }
                builder.byte_summary.structural_difference_count = builder
                    .byte_summary
                    .structural_difference_count
                    .checked_add(structural_diff_count)
                    .ok_or_else(|| CaptureError::ComparisonFailed {
                        message: "structural difference count overflow".to_owned(),
                    })?;
                if structural_equal && (!payload_equal || !terminator_equal) {
                    builder.byte_summary.representation_only_pairs += 1;
                }
                let classification = if violated > 0 || undeclared > 0 {
                    "matched_unexpected_change"
                } else if unknown > 0 {
                    "matched_unknown"
                } else if unsupported > 0 {
                    "unsupported"
                } else if !structural_equal {
                    "matched_expected_change"
                } else if payload_equal && terminator_equal {
                    "matched_unchanged"
                } else {
                    "matched_representation_only"
                };
                (
                    Some(structural_equal),
                    Some(structural_diff_count),
                    classification,
                    pair_findings_count,
                    Some(prepared.parsed.rules.len() as u64),
                )
            }
            (a_result, b_result) => {
                // Valid evidence can still contain a JSON number outside the exact
                // Phase 5 parser range; report it conservatively instead of guessing.
                let reason = match (a_result, b_result) {
                    (Err(_), _) | (_, Err(_)) => "record_json_unsupported",
                    _ => unreachable!(),
                };
                push_finding(
                    &mut builder.findings,
                    &mut builder.findings_truncated,
                    CaptureFinding {
                        stage_a_record_index: link.stage_a_record,
                        stage_b_record_index: link.stage_b_record,
                        rule_id: None,
                        op: "parse".to_owned(),
                        status: "unsupported".to_owned(),
                        reason_code: reason.to_owned(),
                        pointer: String::new(),
                        pointer_truncated: false,
                        related_pointer: None,
                        related_pointer_truncated: None,
                        before_type: None,
                        after_type: None,
                        before_length: None,
                        after_length: None,
                    },
                );
                builder.contract_statuses.increment("unsupported");
                (None, None, "unsupported", 1, None)
            }
        };
        builder.stage_a_statuses.increment(classification);
        builder.stage_b_statuses.increment(classification);
        let representation_only =
            structural_equal.map(|equal| equal && (!payload_equal || !terminator_equal));
        let observed_difference =
            !payload_equal || !terminator_equal || structural_equal == Some(false);
        if builder.earliest.is_none() && observed_difference {
            builder.earliest = Some(CaptureEarliestBoundary {
                boundary: "stage_a_to_stage_b".to_owned(),
                stage_a_record_index: link.stage_a_record,
                stage_b_record_index: link.stage_b_record,
                classification: classification.to_owned(),
            });
        }
        {
            let detail = CaptureRecordDetail {
                classification: classification.to_owned(),
                stage_a_record_index: Some(link.stage_a_record),
                stage_b_record_index: Some(link.stage_b_record),
                stage_a_line_number: Some(a_record.line_number),
                stage_b_line_number: Some(b_record.line_number),
                reason_code: match classification {
                    "matched_unexpected_change" => Some("unexpected_or_violated_change".to_owned()),
                    "matched_unknown" => Some("indeterminate_contract_applicability".to_owned()),
                    "unsupported" => Some("unsupported_comparison".to_owned()),
                    "matched_representation_only" => Some("representation_only_change".to_owned()),
                    "matched_expected_change" => Some("declared_change".to_owned()),
                    _ => None,
                },
                payload_bytes_equal: Some(payload_equal),
                payload_byte_difference_count: Some(byte_diff_count),
                stage_a_payload_hash: Some(payload_hash(&a_record.payload)),
                stage_b_payload_hash: Some(payload_hash(&b_record.payload)),
                stage_a_payload_bytes: Some(a_record.payload.len() as u64),
                stage_b_payload_bytes: Some(b_record.payload.len() as u64),
                stage_a_terminator: Some(a_record.terminator.as_str().to_owned()),
                stage_b_terminator: Some(b_record.terminator.as_str().to_owned()),
                terminator_equal: Some(terminator_equal),
                structural_equal,
                structural_difference_count: structural_diff_count,
                representation_only,
                rule_evaluations,
                findings_count,
            };
            push_record_detail(
                &mut builder.record_details,
                &mut builder.record_details_truncated,
                detail,
            );
        }
    }

    let unlinked_a = prepared.summary_a.record_count - total_links;
    let unlinked_b = prepared.summary_b.record_count - total_links;
    for _ in 0..unlinked_a {
        builder.stage_a_statuses.increment("unlinked_stage_a");
    }
    for _ in 0..unlinked_b {
        builder.stage_b_statuses.increment("unlinked_stage_b");
    }
    let linked_a: BTreeSet<u64> = prepared
        .parsed
        .links
        .iter()
        .map(|link| link.stage_a_record)
        .collect();
    let linked_b: BTreeSet<u64> = prepared
        .parsed
        .links
        .iter()
        .map(|link| link.stage_b_record)
        .collect();
    for index in 0..prepared.summary_a.record_count {
        if linked_a.contains(&index) {
            continue;
        }
        if builder.record_details.len() >= MAX_CAPTURE_RECORD_DETAILS {
            builder.record_details_truncated = true;
            break;
        }
        let record = prepared
            .source_a
            .record_at(index)
            .map_err(CaptureError::Evidence)?
            .ok_or_else(|| CaptureError::ComparisonFailed {
                message: "verified stage_a unlinked record disappeared from snapshot".to_owned(),
            })?;
        push_record_detail(
            &mut builder.record_details,
            &mut builder.record_details_truncated,
            unlinked_detail("a", index, &record),
        );
    }
    for index in 0..prepared.summary_b.record_count {
        if linked_b.contains(&index) {
            continue;
        }
        if builder.record_details.len() >= MAX_CAPTURE_RECORD_DETAILS {
            builder.record_details_truncated = true;
            break;
        }
        let record = prepared
            .source_b
            .record_at(index)
            .map_err(CaptureError::Evidence)?
            .ok_or_else(|| CaptureError::ComparisonFailed {
                message: "verified stage_b unlinked record disappeared from snapshot".to_owned(),
            })?;
        push_record_detail(
            &mut builder.record_details,
            &mut builder.record_details_truncated,
            unlinked_detail("b", index, &record),
        );
    }

    let report = CaptureCompareReport {
        report_contract: CAPTURE_REPORT_CONTRACT.to_owned(),
        status: "compared".to_owned(),
        bundle_id: prepared.parsed.bundle_id.clone(),
        bundle_hash: prepared.parsed.bundle_hash.clone(),
        contract_version: prepared.parsed.contract_version.clone(),
        stage_a: prepared.summary_a.clone(),
        stage_b: prepared.summary_b.clone(),
        counts: CaptureCounts {
            link_declarations: total_links,
            unique_link_keys: key_counts.len() as u64,
            unambiguous_links: total_links - ambiguous_link_count,
            ambiguous_links: ambiguous_link_count,
            stage_a_statuses: builder.stage_a_statuses,
            stage_b_statuses: builder.stage_b_statuses,
        },
        byte_comparison: builder.byte_summary,
        contract_statuses: builder.contract_statuses,
        earliest_observed_boundary: builder.earliest,
        findings: builder.findings,
        findings_truncated: builder.findings_truncated,
        record_details: builder.record_details,
        record_details_truncated: builder.record_details_truncated,
        limitations: LIMITATIONS
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
    };
    let rendered = serde_json::to_vec(&report).map_err(|error| CaptureError::ComparisonFailed {
        message: format!("cannot render report: {error}"),
    })?;
    if rendered.len() > MAX_CAPTURE_REPORT_BYTES {
        return Err(CaptureError::ComparisonFailed {
            message: format!(
                "rendered report exceeds maximum size of {MAX_CAPTURE_REPORT_BYTES} bytes"
            ),
        });
    }
    Ok(report)
}

pub(crate) fn walk_differences<'a>(
    left: &'a JsonValue,
    right: &'a JsonValue,
    pointer: &str,
    callback: &mut impl FnMut(&str, &str, Option<&'a JsonValue>, Option<&'a JsonValue>),
) {
    if left == right {
        return;
    }
    match (left, right) {
        (JsonValue::Object(left_map), JsonValue::Object(right_map)) => {
            let keys: BTreeSet<&str> = left_map
                .keys()
                .chain(right_map.keys())
                .map(String::as_str)
                .collect();
            for key in keys {
                let child = join_pointer(pointer, key);
                match (left_map.get(key), right_map.get(key)) {
                    (Some(left_value), Some(right_value)) => {
                        walk_differences(left_value, right_value, &child, callback);
                    }
                    (Some(left_value), None) => {
                        callback(&child, "field_removed", Some(left_value), None);
                    }
                    (None, Some(right_value)) => {
                        callback(&child, "field_added", None, Some(right_value));
                    }
                    (None, None) => {}
                }
            }
        }
        (JsonValue::Array(left_values), JsonValue::Array(right_values)) => {
            let maximum = left_values.len().max(right_values.len());
            for index in 0..maximum {
                let child = join_pointer(pointer, &index.to_string());
                match (left_values.get(index), right_values.get(index)) {
                    (Some(left_value), Some(right_value)) => {
                        walk_differences(left_value, right_value, &child, callback);
                    }
                    (Some(left_value), None) => {
                        callback(&child, "field_removed", Some(left_value), None);
                    }
                    (None, Some(right_value)) => {
                        callback(&child, "field_added", None, Some(right_value));
                    }
                    (None, None) => {}
                }
            }
        }
        (left_value, right_value) => {
            let kind = if value_type(left_value) != value_type(right_value) {
                "type_changed"
            } else {
                "value_changed"
            };
            callback(pointer, kind, Some(left_value), Some(right_value));
        }
    }
}

/// Compare two verified capture stages using explicit opaque link keys and a closed contract.
pub fn compare_capture_bundle(path: &Path) -> Result<CaptureCompareReport, CaptureError> {
    let prepared = prepare_capture(path)?;
    build_compare_report(prepared)
}
