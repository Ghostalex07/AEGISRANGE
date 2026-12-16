use crate::experiment_contract::{
    CANONICAL_JSON_CONTRACT, ExperimentDefinition, JsonValue, TRANSFORM_CONTRACT,
    canonicalize_json_value, parse_experiment_definition, parse_json_value,
};
use crate::hashing::{
    experiment_definition_hash, experiment_id, experiment_manifest_hash, experiment_run_id,
    is_valid_blake3_hash,
};
use crate::replay_manifest::push_json_string;
use crate::validation::EXIT_IO;
use std::fmt::Write as _;

pub const EXPERIMENT_MANIFEST_CONTRACT: &str = "aegis.experiment.manifest.v1";
pub const MAX_EXPERIMENT_MANIFEST_BYTES: usize = 262_144;
pub const MANIFEST_STATUS_COMPLETE: &str = "complete";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExperimentManifestError {
    CanonicalJson(String),
    InvalidBody(String),
    TooLarge { byte_count: usize },
}

impl ExperimentManifestError {
    pub fn code(&self) -> &'static str {
        "EXPERIMENT_MANIFEST_ENCODING_ERROR"
    }

    pub fn exit_code(&self) -> u8 {
        EXIT_IO
    }
}

impl std::fmt::Display for ExperimentManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CanonicalJson(message) => {
                write!(f, "cannot canonicalize experiment manifest: {message}")
            }
            Self::InvalidBody(message) => {
                write!(f, "invalid experiment manifest body: {message}")
            }
            Self::TooLarge { byte_count } => write!(
                f,
                "experiment manifest exceeds maximum size of {MAX_EXPERIMENT_MANIFEST_BYTES} bytes ({byte_count} bytes)"
            ),
        }
    }
}

impl std::error::Error for ExperimentManifestError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentManifestStep {
    pub step_index: u64,
    pub transform_id: String,
    pub op: String,
    pub affected_record_count: u64,
    pub before_stream_hash: String,
    pub after_stream_hash: String,
    pub output_byte_count: u64,
    pub output_record_count: u64,
    pub output_empty_line_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentManifestBody {
    pub manifest_contract: String,
    pub transform_contract: String,
    pub canonical_json_contract: String,
    pub definition_hash: String,
    pub experiment_id: String,
    pub definition: JsonValue,
    pub ingestion_id: String,
    pub ingestion_state: String,
    pub verification_level: String,
    pub source_contract: Option<String>,
    pub full_source_hash: Option<String>,
    pub input_evidence_hash: String,
    pub input_byte_count: u64,
    pub input_record_count: u64,
    pub input_empty_line_count: u64,
    pub output_stream_hash: String,
    pub output_byte_count: u64,
    pub output_record_count: u64,
    pub output_empty_line_count: u64,
    pub steps: Vec<ExperimentManifestStep>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentManifest {
    body: ExperimentManifestBody,
    manifest_hash: String,
    run_id: String,
}

impl ExperimentManifestBody {
    pub fn from_definition(definition: &ExperimentDefinition, definition_value: JsonValue) -> Self {
        Self {
            manifest_contract: EXPERIMENT_MANIFEST_CONTRACT.to_owned(),
            transform_contract: definition.transform_contract().to_owned(),
            canonical_json_contract: CANONICAL_JSON_CONTRACT.to_owned(),
            definition_hash: definition.definition_hash().to_owned(),
            experiment_id: definition.experiment_id().to_owned(),
            definition: definition_value,
            ingestion_id: definition.source_ingestion_id().to_owned(),
            ingestion_state: String::new(),
            verification_level: String::new(),
            source_contract: None,
            full_source_hash: None,
            input_evidence_hash: String::new(),
            input_byte_count: 0,
            input_record_count: 0,
            input_empty_line_count: 0,
            output_stream_hash: String::new(),
            output_byte_count: 0,
            output_record_count: 0,
            output_empty_line_count: 0,
            steps: Vec::new(),
            status: MANIFEST_STATUS_COMPLETE.to_owned(),
        }
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ExperimentManifestError> {
        validate_body(self)?;
        serialize_manifest(self, None, None)
    }
}

fn is_prefixed_hex(value: &str, prefix: &str, hex_chars: usize) -> bool {
    let Some(hex) = value.strip_prefix(prefix) else {
        return false;
    };
    hex.len() == hex_chars
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn invalid_body(message: impl Into<String>) -> ExperimentManifestError {
    ExperimentManifestError::InvalidBody(message.into())
}

fn validate_body(body: &ExperimentManifestBody) -> Result<(), ExperimentManifestError> {
    if body.manifest_contract != EXPERIMENT_MANIFEST_CONTRACT {
        return Err(invalid_body("unsupported manifest contract"));
    }
    if body.transform_contract != TRANSFORM_CONTRACT {
        return Err(invalid_body("unsupported transform contract"));
    }
    if body.canonical_json_contract != CANONICAL_JSON_CONTRACT {
        return Err(invalid_body("unsupported canonical JSON contract"));
    }
    if body.status != MANIFEST_STATUS_COMPLETE {
        return Err(invalid_body("manifest status must be complete"));
    }
    if !matches!(
        body.ingestion_state.as_str(),
        "complete" | "in_progress_at_eof"
    ) {
        return Err(invalid_body("unsupported ingestion state"));
    }
    if !is_valid_blake3_hash(&body.definition_hash)
        || !is_prefixed_hex(&body.experiment_id, "exp_", 32)
        || !is_prefixed_hex(&body.ingestion_id, "ing_", 32)
        || !is_valid_blake3_hash(&body.input_evidence_hash)
        || !is_valid_blake3_hash(&body.output_stream_hash)
    {
        return Err(invalid_body("invalid hash or identifier field"));
    }
    match body.verification_level.as_str() {
        "modern_source_verified" => {
            if body.source_contract.as_deref() != Some("aegis.source.v1") {
                return Err(invalid_body("modern manifest requires source_contract"));
            }
            if !body
                .full_source_hash
                .as_deref()
                .is_some_and(is_valid_blake3_hash)
            {
                return Err(invalid_body("modern manifest requires full_source_hash"));
            }
        }
        "legacy_migrated_internal_only" => {
            if body.source_contract.is_some() || body.full_source_hash.is_some() {
                return Err(invalid_body(
                    "legacy manifest must have null source_contract and full_source_hash",
                ));
            }
            if body.ingestion_state == "in_progress_at_eof" {
                return Err(invalid_body(
                    "legacy manifest requires complete evidence, not in_progress_at_eof",
                ));
            }
        }
        _ => return Err(invalid_body("unsupported verification level")),
    }
    if body.output_empty_line_count != body.input_empty_line_count {
        return Err(invalid_body(
            "derived output empty-line count must match input",
        ));
    }
    let definition_value = &body.definition;
    if definition_value.as_object().is_none() {
        return Err(invalid_body("embedded definition must be an object"));
    }
    let definition_bytes = canonicalize_json_value(definition_value)
        .map_err(|error| invalid_body(format!("invalid embedded definition: {error}")))?;
    let parsed = parse_experiment_definition(&definition_bytes)
        .map_err(|error| invalid_body(format!("invalid embedded definition: {error}")))?;
    if parsed.transform_contract() != body.transform_contract
        || experiment_definition_hash(&definition_bytes) != body.definition_hash
        || experiment_id(&body.definition_hash) != body.experiment_id
    {
        return Err(invalid_body(
            "embedded definition does not match definition hash/identifier",
        ));
    }
    if body.steps.len() > 64 {
        return Err(invalid_body("manifest has more than 64 steps"));
    }
    for (index, step) in body.steps.iter().enumerate() {
        if step.step_index != u64::try_from(index).unwrap_or(u64::MAX)
            || step.transform_id.is_empty()
            || step.op.is_empty()
            || !is_valid_blake3_hash(&step.before_stream_hash)
            || !is_valid_blake3_hash(&step.after_stream_hash)
        {
            return Err(invalid_body("invalid manifest step"));
        }
    }
    Ok(())
}

impl ExperimentManifest {
    pub fn from_body(body: ExperimentManifestBody) -> Result<Self, ExperimentManifestError> {
        validate_body(&body)?;
        let body_bytes = body.canonical_bytes()?;
        let manifest_hash = experiment_manifest_hash(&body_bytes);
        let run_id = experiment_run_id(&manifest_hash);
        Ok(Self {
            body,
            manifest_hash,
            run_id,
        })
    }

    pub fn body(&self) -> &ExperimentManifestBody {
        &self.body
    }

    pub fn manifest_hash(&self) -> &str {
        &self.manifest_hash
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ExperimentManifestError> {
        validate_body(&self.body)?;
        serialize_manifest(&self.body, Some(&self.manifest_hash), Some(&self.run_id))
    }

    pub fn definition_json(
        definition: &ExperimentDefinition,
    ) -> Result<JsonValue, ExperimentManifestError> {
        parse_json_value(definition.canonical_bytes())
            .map_err(|error| ExperimentManifestError::CanonicalJson(error.to_string()))
    }
}

fn push_key(output: &mut String, key: &str) {
    push_json_string(output, key);
    output.push(':');
}

fn push_u64(output: &mut String, value: u64) {
    let _ = write!(output, "{value}");
}

fn push_nullable_string(output: &mut String, value: Option<&str>) {
    match value {
        Some(value) => push_json_string(output, value),
        None => output.push_str("null"),
    }
}

fn push_step(output: &mut String, step: &ExperimentManifestStep) {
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
    body: &ExperimentManifestBody,
    manifest_hash: Option<&str>,
    run_id: Option<&str>,
) -> Result<Vec<u8>, ExperimentManifestError> {
    let definition_bytes = canonicalize_json_value(&body.definition)
        .map_err(|error| ExperimentManifestError::CanonicalJson(error.to_string()))?;
    let mut output = String::new();
    output.push('{');
    push_key(&mut output, "canonical_json_contract");
    push_json_string(&mut output, &body.canonical_json_contract);
    output.push(',');
    push_key(&mut output, "definition");
    output.push_str(
        std::str::from_utf8(&definition_bytes)
            .map_err(|error| ExperimentManifestError::CanonicalJson(error.to_string()))?,
    );
    output.push(',');
    push_key(&mut output, "definition_hash");
    push_json_string(&mut output, &body.definition_hash);
    output.push(',');
    push_key(&mut output, "experiment_id");
    push_json_string(&mut output, &body.experiment_id);
    output.push(',');
    push_key(&mut output, "full_source_hash");
    push_nullable_string(&mut output, body.full_source_hash.as_deref());
    output.push(',');
    push_key(&mut output, "ingestion_id");
    push_json_string(&mut output, &body.ingestion_id);
    output.push(',');
    push_key(&mut output, "ingestion_state");
    push_json_string(&mut output, &body.ingestion_state);
    output.push(',');
    push_key(&mut output, "input_byte_count");
    push_u64(&mut output, body.input_byte_count);
    output.push(',');
    push_key(&mut output, "input_empty_line_count");
    push_u64(&mut output, body.input_empty_line_count);
    output.push(',');
    push_key(&mut output, "input_evidence_hash");
    push_json_string(&mut output, &body.input_evidence_hash);
    output.push(',');
    push_key(&mut output, "input_record_count");
    push_u64(&mut output, body.input_record_count);
    output.push(',');
    push_key(&mut output, "manifest_contract");
    push_json_string(&mut output, &body.manifest_contract);
    output.push(',');
    if let Some(hash) = manifest_hash {
        push_key(&mut output, "manifest_hash");
        push_json_string(&mut output, hash);
        output.push(',');
    }
    push_key(&mut output, "output_byte_count");
    push_u64(&mut output, body.output_byte_count);
    output.push(',');
    push_key(&mut output, "output_empty_line_count");
    push_u64(&mut output, body.output_empty_line_count);
    output.push(',');
    push_key(&mut output, "output_record_count");
    push_u64(&mut output, body.output_record_count);
    output.push(',');
    push_key(&mut output, "output_stream_hash");
    push_json_string(&mut output, &body.output_stream_hash);
    output.push(',');
    if let Some(run_id) = run_id {
        push_key(&mut output, "run_id");
        push_json_string(&mut output, run_id);
        output.push(',');
    }
    push_key(&mut output, "source_contract");
    push_nullable_string(&mut output, body.source_contract.as_deref());
    output.push(',');
    push_key(&mut output, "status");
    push_json_string(&mut output, &body.status);
    output.push(',');
    push_key(&mut output, "steps");
    output.push('[');
    for (index, step) in body.steps.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        push_step(&mut output, step);
    }
    output.push(']');
    output.push(',');
    push_key(&mut output, "transform_contract");
    push_json_string(&mut output, &body.transform_contract);
    output.push(',');
    push_key(&mut output, "verification_level");
    push_json_string(&mut output, &body.verification_level);
    output.push('}');
    let bytes = output.into_bytes();
    if bytes.len() > MAX_EXPERIMENT_MANIFEST_BYTES {
        return Err(ExperimentManifestError::TooLarge {
            byte_count: bytes.len(),
        });
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment_contract::{TRANSFORM_CONTRACT, parse_experiment_definition};

    const DEFINITION: &str = r#"{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Manifest test","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"limits":{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576},"transformations":[]}"#;

    fn complete_body() -> ExperimentManifestBody {
        let definition = parse_experiment_definition(DEFINITION.as_bytes()).expect("definition");
        let value = ExperimentManifest::definition_json(&definition).expect("definition value");
        let mut body = ExperimentManifestBody::from_definition(&definition, value);
        body.ingestion_state = "complete".to_owned();
        body.verification_level = "modern_source_verified".to_owned();
        body.source_contract = Some("aegis.source.v1".to_owned());
        body.full_source_hash = Some(
            "blake3:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_owned(),
        );
        body.input_evidence_hash =
            "blake3:1111111111111111111111111111111111111111111111111111111111111111".to_owned();
        body.input_byte_count = 2;
        body.input_record_count = 1;
        body.input_empty_line_count = 0;
        body.output_stream_hash =
            "blake3:2222222222222222222222222222222222222222222222222222222222222222".to_owned();
        body.output_byte_count = 2;
        body.output_record_count = 1;
        body.output_empty_line_count = 0;
        body
    }

    #[test]
    fn manifest_body_and_full_bytes_are_canonical_and_sorted() {
        let body = complete_body();
        let body_value =
            parse_json_value(&body.canonical_bytes().expect("body bytes")).expect("body json");
        let object = body_value.as_object().expect("object");
        assert!(!object.contains_key("manifest_hash"));
        assert!(!object.contains_key("run_id"));
        assert_eq!(object.len(), 21);
        let manifest = ExperimentManifest::from_body(body).expect("manifest");
        let bytes = manifest.canonical_bytes().expect("full bytes");
        let full = parse_json_value(&bytes).expect("full json");
        let full_object = full.as_object().expect("full object");
        assert_eq!(full_object.len(), 23);
        assert!(manifest.manifest_hash().starts_with("blake3:"));
        assert!(manifest.run_id().starts_with("run_"));
        assert_eq!(manifest.run_id().len(), 36);
        let text = String::from_utf8(bytes.clone()).expect("utf8");
        assert!(text.starts_with("{\"canonical_json_contract\":\"aegis.canonical-json.v1\","));
        assert!(text.contains("\"manifest_hash\":\"blake3:"));
        assert!(!text.contains('\n'));
        assert_eq!(TRANSFORM_CONTRACT, manifest.body().transform_contract);
    }

    #[test]
    fn oversized_manifest_is_rejected_before_publication() {
        let mut body = complete_body();
        body.steps.push(ExperimentManifestStep {
            step_index: 0,
            transform_id: "x".repeat(MAX_EXPERIMENT_MANIFEST_BYTES + 1),
            op: "replace_value".to_owned(),
            affected_record_count: 0,
            before_stream_hash:
                "blake3:1111111111111111111111111111111111111111111111111111111111111111"
                    .to_owned(),
            after_stream_hash:
                "blake3:2222222222222222222222222222222222222222222222222222222222222222"
                    .to_owned(),
            output_byte_count: 0,
            output_record_count: 0,
            output_empty_line_count: 0,
        });
        let error = body.canonical_bytes().expect_err("manifest too large");
        assert_eq!(error.code(), "EXPERIMENT_MANIFEST_ENCODING_ERROR");
        assert_eq!(error.exit_code(), 3);
        assert!(error.to_string().contains("exceeds maximum size"));
    }

    #[test]
    fn inconsistent_manifest_body_and_tampered_manifest_are_rejected() {
        let body = complete_body();
        let mut invalid = body.clone();
        invalid.status = "in_progress".to_owned();
        assert!(matches!(
            invalid.canonical_bytes(),
            Err(ExperimentManifestError::InvalidBody(_))
        ));
        let mut legacy = body.clone();
        legacy.verification_level = "legacy_migrated_internal_only".to_owned();
        legacy.source_contract = Some("aegis.source.v1".to_owned());
        legacy.full_source_hash = None;
        assert!(matches!(
            legacy.canonical_bytes(),
            Err(ExperimentManifestError::InvalidBody(_))
        ));
        let mut legacy_in_progress = body.clone();
        legacy_in_progress.verification_level = "legacy_migrated_internal_only".to_owned();
        legacy_in_progress.ingestion_state = "in_progress_at_eof".to_owned();
        legacy_in_progress.source_contract = None;
        legacy_in_progress.full_source_hash = None;
        assert!(matches!(
            legacy_in_progress.canonical_bytes(),
            Err(ExperimentManifestError::InvalidBody(_))
        ));
        let mut mismatched = body;
        mismatched.definition_hash =
            "blake3:0000000000000000000000000000000000000000000000000000000000000000".to_owned();
        assert!(matches!(
            ExperimentManifest::from_body(mismatched),
            Err(ExperimentManifestError::InvalidBody(_))
        ));
    }
}
