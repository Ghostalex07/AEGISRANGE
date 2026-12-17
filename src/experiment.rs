use crate::experiment_contract::{
    ExperimentDefinition, ExperimentDefinitionError, validate_experiment_file,
};
use crate::experiment_manifest::{
    ExperimentManifest, ExperimentManifestBody, ExperimentManifestError, ExperimentManifestStep,
};
use crate::hashing::ExperimentStreamHasher;
use crate::publication::{
    ExperimentAtomicNewFile, ExperimentPublicationError, publish_experiment_pair,
};
use crate::reconstruct::Phase4Error;
use crate::replay::ReplaySource;
use crate::transform::{InputFrame, TransformError, execute_experiment_definition};
use serde::{Deserialize, Deserializer, Serialize};
use std::cell::RefCell;
use std::fmt;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentIdError {
    expected: &'static str,
}

impl fmt::Display for ExperimentIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected {}", self.expected)
    }
}

impl std::error::Error for ExperimentIdError {}

/// Stable experiment identifier, for example `EXP-001`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ExperimentId(String);

impl ExperimentId {
    pub fn parse(value: impl Into<String>) -> Result<Self, ExperimentIdError> {
        let value = value.into();
        let Some(rest) = value.strip_prefix("EXP-") else {
            return Err(ExperimentIdError {
                expected: "EXP- followed by uppercase letters, digits, or hyphens",
            });
        };
        let valid_rest = !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'-');
        if value.len() <= 64 && valid_rest {
            Ok(Self(value))
        } else {
            Err(ExperimentIdError {
                expected: "EXP- followed by 1 to 60 uppercase letters, digits, or hyphens",
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for ExperimentId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse(value).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DatasetFormat {
    Jsonl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dataset {
    /// Relative path checked semantically by the validator.
    pub path: String,
    pub format: DatasetFormat,
}

/// Minimal Phase 1 experiment manifest. Faults and expectations are deferred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Experiment {
    pub schema_version: String,
    pub id: ExperimentId,
    pub version: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub seed: u64,
    pub dataset: Dataset,
}

#[derive(Debug, thiserror::Error)]
pub enum ExperimentRunError {
    #[error(transparent)]
    Definition(#[from] ExperimentDefinitionError),
    #[error(transparent)]
    Evidence(#[from] Phase4Error),
    #[error(transparent)]
    Transform(Box<TransformError>),
    #[error(transparent)]
    Manifest(#[from] ExperimentManifestError),
    #[error(transparent)]
    Publication(#[from] ExperimentPublicationError),
}

impl From<TransformError> for ExperimentRunError {
    fn from(error: TransformError) -> Self {
        Self::Transform(Box::new(error))
    }
}

impl ExperimentRunError {
    pub fn code(&self) -> &str {
        match self {
            Self::Definition(error) => error.code(),
            Self::Evidence(error) => error.code(),
            Self::Transform(error) => error.code(),
            Self::Manifest(error) => error.code(),
            Self::Publication(error) => error.code(),
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Definition(error) => error.exit_code(),
            Self::Evidence(error) => error.exit_code(),
            Self::Transform(error) => error.exit_code(),
            Self::Manifest(error) => error.exit_code(),
            Self::Publication(error) => error.exit_code(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExperimentRunReport {
    pub status: String,
    pub experiment_id: String,
    pub definition_hash: String,
    pub run_id: String,
    pub manifest_hash: String,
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
    pub transformation_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentExecution {
    pub manifest: ExperimentManifest,
    pub report: ExperimentRunReport,
}

fn execute_source_to_writer<W: Write>(
    source: ReplaySource,
    summary: crate::reconstruct::EvidenceSummary,
    input_evidence_hash: String,
    definition: &ExperimentDefinition,
    spool_dir: &Path,
    output: &mut W,
) -> Result<ExperimentExecution, ExperimentRunError> {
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
    let pipeline = execute_experiment_definition(definition, frames, spool_dir, output)
        .map_err(ExperimentRunError::from)?;
    if pipeline.initial.byte_count != summary.total_bytes
        || pipeline.initial.record_count != summary.record_count
        || pipeline.initial.empty_line_count != summary.empty_line_count
        || pipeline.initial.stream_hash != stream_hasher.borrow().finalize()
    {
        return Err(ExperimentRunError::Evidence(Phase4Error::EvidenceCorrupt {
            message: "transformation input statistics do not match the verified evidence summary"
                .to_owned(),
        }));
    }
    if pipeline.output.empty_line_count != summary.empty_line_count {
        return Err(ExperimentRunError::Evidence(Phase4Error::EvidenceCorrupt {
            message: "derived output empty-line count does not match verified input".to_owned(),
        }));
    }

    let definition_value =
        ExperimentManifest::definition_json(definition).map_err(ExperimentRunError::Manifest)?;
    let mut body = ExperimentManifestBody::from_definition(definition, definition_value);
    body.ingestion_state = summary.ingestion_state.to_owned();
    body.verification_level = summary.verification_level.as_str().to_owned();
    body.source_contract = summary.source_contract.clone();
    body.full_source_hash = summary.full_source_hash.clone();
    body.input_evidence_hash = input_evidence_hash.clone();
    body.input_byte_count = summary.total_bytes;
    body.input_record_count = summary.record_count;
    body.input_empty_line_count = summary.empty_line_count;
    body.output_stream_hash = pipeline.output.stream_hash.clone();
    body.output_byte_count = pipeline.output.byte_count;
    body.output_record_count = pipeline.output.record_count;
    body.output_empty_line_count = pipeline.output.empty_line_count;
    body.steps = pipeline
        .steps
        .iter()
        .map(|step| ExperimentManifestStep {
            step_index: step.step_index,
            transform_id: step.transform_id.clone(),
            op: step.op.clone(),
            affected_record_count: step.affected_record_count,
            before_stream_hash: step.before_stream_hash.clone(),
            after_stream_hash: step.after_stream_hash.clone(),
            output_byte_count: step.output_byte_count,
            output_record_count: step.output_record_count,
            output_empty_line_count: step.output_empty_line_count,
        })
        .collect();
    body.validate_semantic_invariants()
        .map_err(ExperimentRunError::Manifest)?;
    let transformation_count = definition.transformation_count();
    let manifest = ExperimentManifest::from_body(body).map_err(ExperimentRunError::Manifest)?;
    let manifest_body = manifest.body();
    let report = ExperimentRunReport {
        status: manifest_body.status.clone(),
        experiment_id: manifest_body.experiment_id.clone(),
        definition_hash: manifest_body.definition_hash.clone(),
        run_id: manifest.run_id().to_owned(),
        manifest_hash: manifest.manifest_hash().to_owned(),
        ingestion_id: manifest_body.ingestion_id.clone(),
        ingestion_state: manifest_body.ingestion_state.clone(),
        verification_level: manifest_body.verification_level.clone(),
        source_contract: manifest_body.source_contract.clone(),
        full_source_hash: manifest_body.full_source_hash.clone(),
        input_evidence_hash,
        input_byte_count: manifest_body.input_byte_count,
        input_record_count: manifest_body.input_record_count,
        input_empty_line_count: manifest_body.input_empty_line_count,
        output_stream_hash: manifest_body.output_stream_hash.clone(),
        output_byte_count: manifest_body.output_byte_count,
        output_record_count: manifest_body.output_record_count,
        output_empty_line_count: manifest_body.output_empty_line_count,
        transformation_count,
    };
    Ok(ExperimentExecution { manifest, report })
}

pub fn execute_experiment_definition_to_writer<W: Write>(
    store_path: &Path,
    definition: &ExperimentDefinition,
    spool_dir: &Path,
    output: &mut W,
) -> Result<ExperimentExecution, ExperimentRunError> {
    let (source, summary, input_evidence_hash) =
        ReplaySource::open_with_summary(store_path, definition.source_ingestion_id())
            .map_err(ExperimentRunError::Evidence)?;
    execute_source_to_writer(
        source,
        summary,
        input_evidence_hash,
        definition,
        spool_dir,
        output,
    )
}

/// Run a validated experiment definition against read-only stored evidence and
/// publish the derived output plus canonical manifest manifest-last.
pub fn run_experiment(
    definition_path: &Path,
    store_path: &Path,
    output_path: &Path,
    manifest_path: &Path,
) -> Result<ExperimentRunReport, ExperimentRunError> {
    let definition =
        validate_experiment_file(definition_path).map_err(ExperimentRunError::Definition)?;
    let (source, summary, input_evidence_hash) =
        ReplaySource::open_with_summary(store_path, definition.source_ingestion_id())
            .map_err(ExperimentRunError::Evidence)?;
    let (mut output_file, mut manifest_file) = ExperimentAtomicNewFile::create_pair(
        output_path,
        manifest_path,
        store_path,
        definition_path,
    )
    .map_err(ExperimentRunError::Publication)?;
    let spool_dir = output_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let execution = execute_source_to_writer(
        source,
        summary,
        input_evidence_hash,
        &definition,
        &spool_dir,
        output_file.writer(),
    )?;
    let manifest_bytes = execution
        .manifest
        .canonical_bytes()
        .map_err(ExperimentRunError::Manifest)?;
    manifest_file
        .writer()
        .write_all(&manifest_bytes)
        .map_err(|error| {
            ExperimentRunError::Publication(ExperimentPublicationError::Io {
                message: format!("cannot write temporary manifest file: {error}"),
            })
        })?;
    publish_experiment_pair(&mut output_file, &mut manifest_file)
        .map_err(ExperimentRunError::Publication)?;
    Ok(execution.report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experiment_id_accepts_documented_shape() {
        let id = ExperimentId::parse("EXP-001-A").expect("valid id");
        assert_eq!(id.as_str(), "EXP-001-A");
    }

    #[test]
    fn experiment_run_error_maps_publication_incomplete_to_exit_31() {
        let error =
            ExperimentRunError::Publication(ExperimentPublicationError::PublicationIncomplete {
                message: "manifest failure".to_owned(),
            });
        assert_eq!(error.code(), "EXPERIMENT_PUBLICATION_INCOMPLETE");
        assert_eq!(error.exit_code(), 31);
        let conflict =
            ExperimentRunError::Publication(ExperimentPublicationError::OutputConflict {
                message: "existing output".to_owned(),
            });
        assert_eq!(conflict.code(), "OUTPUT_CONFLICT");
        assert_eq!(conflict.exit_code(), 3);
    }

    #[test]
    fn experiment_id_rejects_bad_prefix_characters_or_length() {
        for invalid in [
            "exp-001",
            "EXP-",
            "EXP-abc",
            "EXP-001!",
            &format!("EXP-{}", "A".repeat(61)),
        ] {
            assert!(
                ExperimentId::parse(invalid).is_err(),
                "{invalid} should be rejected"
            );
        }
    }
}
