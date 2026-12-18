use crate::event::Event as EventDocument;
use crate::experiment::Experiment as ExperimentDocument;
use crate::validation::DocumentKind::{Event, Experiment};
use jsonschema::Validator;
use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::collections::BTreeSet;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path};
use std::sync::OnceLock;

pub const MAX_DOCUMENT_BYTES: u64 = 1_048_576;
pub const EVENT_SCHEMA_VERSION: &str = "aegis.event/v0.1";
pub const EXPERIMENT_SCHEMA_VERSION: &str = "aegis.experiment/v0.1";

pub const EXIT_OK: u8 = 0;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_IO: u8 = 3;
pub const EXIT_TOO_LARGE: u8 = 4;
pub const EXIT_SYNTAX: u8 = 5;
pub const EXIT_UNSUPPORTED_VERSION: u8 = 6;
pub const EXIT_SCHEMA: u8 = 7;
pub const EXIT_SEMANTIC: u8 = 8;
pub const EXIT_DUPLICATE_KEY: u8 = 9;
pub const EXIT_RESOURCE_LIMIT: u8 = 10;
pub const EXIT_STORE_INCOMPATIBLE_VERSION: u8 = 12;
pub const EXIT_STORE_CORRUPT: u8 = 13;
pub const EXIT_INTEGRITY_METADATA_INCONSISTENT: u8 = 14;
pub const EXIT_INTEGRITY_CHECKPOINT_INVALID: u8 = 15;
pub const EXIT_RESUME_SOURCE_CHANGED: u8 = 16;
pub const EXIT_RESUME_CONFIG_MISMATCH: u8 = 17;
pub const EXIT_INGESTION_ALREADY_COMPLETE: u8 = 18;
pub const EXIT_INGESTION_PREVIOUSLY_FAILED: u8 = 19;
pub const EXIT_STORE_WRITE_ERROR: u8 = 20;
pub const EXIT_STORE_MIGRATION_REQUIRED: u8 = 21;
pub const EXIT_INGESTION_NOT_FOUND: u8 = 22;
pub const EXIT_INGESTION_NOT_COMPLETE: u8 = 23;
pub const EXIT_REPLAY_MANIFEST_INVALID: u8 = 24;
pub const EXIT_REPLAY_VERIFICATION_FAILED: u8 = 25;
pub const EXIT_REPLAY_PUBLICATION_INCOMPLETE: u8 = 26;
pub const EXIT_EXPERIMENT_DEFINITION_INVALID: u8 = 27;
pub const EXIT_TRANSFORMATION_FAILED: u8 = 28;
pub const EXIT_EXPERIMENT_MANIFEST_INVALID: u8 = 29;
pub const EXIT_EXPERIMENT_VERIFICATION_FAILED: u8 = 30;
pub const EXIT_EXPERIMENT_PUBLICATION_INCOMPLETE: u8 = 31;
pub const EXIT_CAPTURE_BUNDLE_INVALID: u8 = 32;
pub const EXIT_CAPTURE_COMPARISON_FAILED: u8 = 33;
pub const EXIT_DETECTION_EXPERIMENT_INVALID: u8 = 34;
pub const EXIT_DETECTION_EXECUTION_FAILED: u8 = 35;
pub const EXIT_DETECTION_OUTCOME_INVALID: u8 = 36;

const DUPLICATE_KEY_PREFIX: &str = "duplicate JSON object key: ";

const EVENT_SCHEMA_JSON: &str = include_str!("../schemas/event.schema.json");
const EXPERIMENT_SCHEMA_JSON: &str = include_str!("../schemas/experiment.schema.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Event,
    Experiment,
}

impl std::fmt::Display for DocumentKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Event => "event",
            Experiment => "experiment",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    FileNotFound,
    Io,
    FileTooLarge,
    Syntax,
    UnsupportedVersion,
    Schema,
    Semantic,
    DuplicateKey,
    ResourceLimit,
}

impl ErrorKind {
    pub const fn code(self) -> &'static str {
        match self {
            Self::FileNotFound => "FILE_NOT_FOUND",
            Self::Io => "IO_ERROR",
            Self::FileTooLarge => "FILE_TOO_LARGE",
            Self::Syntax => "SYNTAX_ERROR",
            Self::UnsupportedVersion => "UNSUPPORTED_VERSION",
            Self::Schema => "SCHEMA_ERROR",
            Self::Semantic => "SEMANTIC_ERROR",
            Self::DuplicateKey => "DUPLICATE_KEY",
            Self::ResourceLimit => "RESOURCE_LIMIT",
        }
    }

    pub const fn exit_code(self) -> u8 {
        match self {
            Self::FileNotFound | Self::Io => EXIT_IO,
            Self::FileTooLarge => EXIT_TOO_LARGE,
            Self::Syntax => EXIT_SYNTAX,
            Self::UnsupportedVersion => EXIT_UNSUPPORTED_VERSION,
            Self::Schema => EXIT_SCHEMA,
            Self::Semantic => EXIT_SEMANTIC,
            Self::DuplicateKey => EXIT_DUPLICATE_KEY,
            Self::ResourceLimit => EXIT_RESOURCE_LIMIT,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ValidationError {
    #[error("file not found: {path}")]
    FileNotFound { path: String },

    #[error("I/O error for {path}: {message}")]
    Io { path: String, message: String },

    #[error("file exceeds the size limit of {limit} bytes")]
    FileTooLarge { limit: u64 },

    #[error("invalid JSON syntax: {0}")]
    Syntax(String),

    #[error("unsupported schema version: {0}")]
    UnsupportedVersion(String),

    #[error("schema validation failed: {0}")]
    Schema(String),

    #[error("semantic validation failed: {0}")]
    Semantic(String),

    #[error("{message}")]
    DuplicateKey { message: String },

    #[error("resource limit exceeded: {message}")]
    ResourceLimit { message: String },
}

impl ValidationError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::FileNotFound { .. } => ErrorKind::FileNotFound,
            Self::Io { .. } => ErrorKind::Io,
            Self::FileTooLarge { .. } => ErrorKind::FileTooLarge,
            Self::Syntax(_) => ErrorKind::Syntax,
            Self::UnsupportedVersion(_) => ErrorKind::UnsupportedVersion,
            Self::Schema(_) => ErrorKind::Schema,
            Self::Semantic(_) => ErrorKind::Semantic,
            Self::DuplicateKey { .. } => ErrorKind::DuplicateKey,
            Self::ResourceLimit { .. } => ErrorKind::ResourceLimit,
        }
    }

    pub fn code(&self) -> &'static str {
        self.kind().code()
    }

    pub fn exit_code(&self) -> u8 {
        self.kind().exit_code()
    }
}

/// Parses JSON while rejecting duplicate object keys at every depth.
///
/// `serde_json::Value` cannot retain two occurrences of the same key, so the
/// deserializer checks uniqueness before inserting into a map.
#[derive(Debug)]
struct UniqueValue(Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueValueVisitor)
    }
}

struct UniqueValueVisitor;

impl<'de> Visitor<'de> for UniqueValueVisitor {
    type Value = UniqueValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("valid JSON with unique object keys")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Number(Number::from(value))))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Number(Number::from(value))))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Number::from_f64(value)
            .map(|number| UniqueValue(Value::Number(number)))
            .ok_or_else(|| E::custom("non-finite JSON number"))
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::String(value.to_owned())))
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::String(value)))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Null))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Null))
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        UniqueValue::deserialize(deserializer)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        while let Some(UniqueValue(value)) = sequence.next_element()? {
            values.push(value);
        }
        Ok(UniqueValue(Value::Array(values)))
    }

    fn visit_map<A>(self, mut object: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut values = Map::new();
        let mut seen = BTreeSet::new();
        while let Some(key) = object.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(de::Error::custom(format!(
                    "{DUPLICATE_KEY_PREFIX}{}",
                    display_key(&key)
                )));
            }
            let UniqueValue(value) = object.next_value()?;
            values.insert(key, value);
        }
        Ok(UniqueValue(Value::Object(values)))
    }
}

fn display_key(key: &str) -> String {
    let mut shown = String::new();
    for character in key.chars().take(80) {
        shown.extend(character.escape_default());
    }
    if key.chars().count() > 80 {
        shown.push_str("...");
    }
    shown
}

pub(crate) fn parse_unique_json(bytes: &[u8]) -> Result<Value, ValidationError> {
    let UniqueValue(value) = serde_json::from_slice(bytes).map_err(classify_parse_error)?;
    Ok(value)
}

fn classify_parse_error(error: serde_json::Error) -> ValidationError {
    let message = error.to_string();
    if message.contains(DUPLICATE_KEY_PREFIX) {
        ValidationError::DuplicateKey { message }
    } else if message.contains("recursion limit exceeded") {
        ValidationError::ResourceLimit { message }
    } else {
        ValidationError::Syntax(message)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum ParsedDocument {
    Event(EventDocument),
    Experiment(ExperimentDocument),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidDocument {
    kind: DocumentKind,
    schema_version: String,
    document: Box<ParsedDocument>,
}

impl ValidDocument {
    pub fn kind(&self) -> DocumentKind {
        self.kind
    }

    pub fn schema_version(&self) -> &str {
        &self.schema_version
    }

    pub fn event(&self) -> Option<&EventDocument> {
        match self.document.as_ref() {
            ParsedDocument::Event(event) => Some(event),
            ParsedDocument::Experiment(_) => None,
        }
    }

    pub fn experiment(&self) -> Option<&ExperimentDocument> {
        match self.document.as_ref() {
            ParsedDocument::Event(_) => None,
            ParsedDocument::Experiment(experiment) => Some(experiment),
        }
    }
}

pub fn validate_bytes(bytes: &[u8], max_bytes: usize) -> Result<ValidDocument, ValidationError> {
    let max_bytes_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if bytes.len() as u64 > max_bytes_u64 {
        return Err(ValidationError::FileTooLarge {
            limit: max_bytes_u64,
        });
    }

    let value = parse_unique_json(bytes)?;
    validate_value(value)
}

/// Validates an already parsed JSON value through the single schema/semantic
/// path and builds the typed document. Duplicate detection must have happened
/// while parsing; callers outside this module must not call this with a
/// `Value` obtained from a lossy parser.
pub(crate) fn validate_value(value: Value) -> Result<ValidDocument, ValidationError> {
    let (kind, schema_version) = classify_document(&value)?;
    validate_schema(&value, kind)?;
    validate_semantics(&value, kind)?;

    let schema_version = schema_version.to_owned();
    let document = match kind {
        Event => ParsedDocument::Event(serde_json::from_value(value).map_err(|error| {
            ValidationError::Schema(format!("typed event does not match its schema: {error}"))
        })?),
        Experiment => {
            ParsedDocument::Experiment(serde_json::from_value(value).map_err(|error| {
                ValidationError::Schema(format!(
                    "typed experiment does not match its schema: {error}"
                ))
            })?)
        }
    };

    Ok(ValidDocument {
        kind,
        schema_version,
        document: Box::new(document),
    })
}

pub fn validate_file(path: &Path, max_bytes: u64) -> Result<ValidDocument, ValidationError> {
    let path_text = path.display().to_string();
    let file = File::open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ValidationError::FileNotFound {
                path: path_text.clone(),
            }
        } else {
            ValidationError::Io {
                path: path_text.clone(),
                message: error.to_string(),
            }
        }
    })?;

    let io_error = |error: std::io::Error| ValidationError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    };

    if let Ok(metadata) = file.metadata()
        && metadata.is_file()
        && metadata.len() > max_bytes
    {
        return Err(ValidationError::FileTooLarge { limit: max_bytes });
    }

    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(io_error)?;

    if bytes.len() as u64 > max_bytes {
        return Err(ValidationError::FileTooLarge { limit: max_bytes });
    }

    let max_usize = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    validate_bytes(&bytes, max_usize)
}

fn classify_document(value: &Value) -> Result<(DocumentKind, &str), ValidationError> {
    let Some(object) = value.as_object() else {
        return Err(ValidationError::Schema(
            "document root must be a JSON object".to_owned(),
        ));
    };
    let Some(version) = object.get("schema_version").and_then(Value::as_str) else {
        return Err(ValidationError::Schema(
            "schema_version must be present and be a string".to_owned(),
        ));
    };

    match version {
        EVENT_SCHEMA_VERSION => Ok((Event, version)),
        EXPERIMENT_SCHEMA_VERSION => Ok((Experiment, version)),
        other if other.starts_with("aegis.event/") || other.starts_with("aegis.experiment/") => {
            Err(ValidationError::UnsupportedVersion(other.to_owned()))
        }
        other => Err(ValidationError::Schema(format!(
            "unknown schema_version: {other}"
        ))),
    }
}

fn validate_schema(value: &Value, kind: DocumentKind) -> Result<(), ValidationError> {
    let validator = validator_for(kind);
    if let Some(error) = validator.iter_errors(value).next() {
        return Err(ValidationError::Schema(format!(
            "{error} (instance path: {})",
            error.instance_path()
        )));
    }
    Ok(())
}

fn validator_for(kind: DocumentKind) -> &'static Validator {
    static EVENT_VALIDATOR: OnceLock<Validator> = OnceLock::new();
    static EXPERIMENT_VALIDATOR: OnceLock<Validator> = OnceLock::new();

    match kind {
        Event => EVENT_VALIDATOR.get_or_init(|| compile_schema(EVENT_SCHEMA_JSON)),
        Experiment => EXPERIMENT_VALIDATOR.get_or_init(|| compile_schema(EXPERIMENT_SCHEMA_JSON)),
    }
}

fn compile_schema(schema_json: &str) -> Validator {
    let schema: Value =
        serde_json::from_str(schema_json).expect("embedded JSON Schema must be valid JSON");
    jsonschema::validator_for(&schema).expect("embedded JSON Schema must compile")
}

fn validate_semantics(value: &Value, kind: DocumentKind) -> Result<(), ValidationError> {
    match kind {
        Event => validate_event_semantics(value),
        Experiment => validate_experiment_semantics(value),
    }
}

fn validate_event_semantics(value: &Value) -> Result<(), ValidationError> {
    let object = value.as_object().expect("schema validated object root");
    let record_id = object
        .get("record_id")
        .and_then(Value::as_str)
        .expect("schema validated record_id");
    let parent_id = object.get("parent_record_id").and_then(Value::as_str);

    if parent_id == Some(record_id) {
        return Err(ValidationError::Semantic(
            "parent_record_id must not equal record_id".to_owned(),
        ));
    }
    Ok(())
}

fn validate_experiment_semantics(value: &Value) -> Result<(), ValidationError> {
    let object = value.as_object().expect("schema validated object root");
    let path = object
        .get("dataset")
        .and_then(Value::as_object)
        .and_then(|dataset| dataset.get("path"))
        .and_then(Value::as_str)
        .expect("schema validated dataset.path");

    if !is_safe_relative_dataset_path(path) {
        return Err(ValidationError::Semantic(format!(
            "dataset.path must be a safe relative path, got: {path}"
        )));
    }
    Ok(())
}

fn is_safe_relative_dataset_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.contains('\0') || path.contains('\\') {
        return false;
    }
    let mut has_normal_component = false;
    for component in Path::new(path).components() {
        match component {
            Component::Normal(_) => has_normal_component = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal_component
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_relative_dataset_paths() {
        for path in [
            "input.jsonl",
            "./input.jsonl",
            "experiments/EXP-001/input.jsonl",
        ] {
            assert!(
                is_safe_relative_dataset_path(path),
                "{path} should be accepted"
            );
        }
    }

    #[test]
    fn rejects_absolute_traversal_empty_and_backslash_paths() {
        for path in [
            "",
            "/tmp/input.jsonl",
            "../input.jsonl",
            "experiments/../input.jsonl",
            "experiments\\input.jsonl",
            "input\0.jsonl",
        ] {
            assert!(
                !is_safe_relative_dataset_path(path),
                "{path} should be rejected"
            );
        }
    }

    #[test]
    fn classifies_exact_event_and_experiment_versions() {
        let event = serde_json::json!({"schema_version": "aegis.event/v0.1"});
        let experiment = serde_json::json!({"schema_version": "aegis.experiment/v0.1"});
        assert_eq!(classify_document(&event).expect("event").0, Event);
        assert_eq!(
            classify_document(&experiment).expect("experiment").0,
            Experiment
        );
    }

    #[test]
    fn classifies_future_version_as_unsupported() {
        let future = serde_json::json!({"schema_version": "aegis.event/v0.2"});
        assert_eq!(
            classify_document(&future)
                .expect_err("future version")
                .kind(),
            ErrorKind::UnsupportedVersion
        );
    }

    #[test]
    fn embeds_compilable_schemas() {
        let _ = validator_for(Event);
        let _ = validator_for(Experiment);
    }
}
