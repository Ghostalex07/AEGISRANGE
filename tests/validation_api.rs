use aegisrange::event::Event;
use aegisrange::experiment::Experiment;
use aegisrange::validation::{DocumentKind, ErrorKind, validate_bytes, validate_file};
use serde_json::Value;
use std::path::Path;

const EVENT_MINIMAL: &str = include_str!("../fixtures/valid/event-minimal.json");
const EVENT_DERIVED: &str = include_str!("../fixtures/valid/event-derived.json");
const EXPERIMENT_MINIMAL: &str = include_str!("../fixtures/valid/experiment-minimal.json");
const EXPERIMENT_FULL: &str = include_str!("../fixtures/valid/experiment-full.json");
const MAX: usize = 1_048_576;

fn event_with(overrides: &[(&str, Value)]) -> Value {
    let mut value: Value = serde_json::from_str(EVENT_MINIMAL).expect("fixture is JSON");
    for (key, replacement) in overrides {
        value[*key] = replacement.clone();
    }
    value
}

fn experiment_with(overrides: &[(&str, Value)]) -> Value {
    let mut value: Value = serde_json::from_str(EXPERIMENT_MINIMAL).expect("fixture is JSON");
    for (key, replacement) in overrides {
        value[*key] = replacement.clone();
    }
    value
}

fn validate(
    value: &Value,
) -> Result<aegisrange::validation::ValidDocument, aegisrange::validation::ValidationError> {
    validate_bytes(value.to_string().as_bytes(), MAX)
}

#[test]
fn validates_minimal_event_document() {
    let doc = validate_bytes(EVENT_MINIMAL.as_bytes(), MAX).expect("event is valid");
    assert_eq!(doc.kind(), DocumentKind::Event);
    assert_eq!(doc.schema_version(), "aegis.event/v0.1");
    assert!(doc.event().is_some());
    assert!(doc.experiment().is_none());
}

#[test]
fn validates_event_with_parent_representation() {
    let doc = validate_bytes(EVENT_DERIVED.as_bytes(), MAX).expect("derived event is valid");
    assert_eq!(doc.kind(), DocumentKind::Event);
}

#[test]
fn validates_event_without_optional_interpreted_field() {
    let mut value = event_with(&[]);
    value.as_object_mut().expect("object").remove("interpreted");
    validate(&value).expect("interpreted is optional");
}

#[test]
fn validates_minimal_experiment_without_optional_description() {
    let doc = validate_bytes(EXPERIMENT_MINIMAL.as_bytes(), MAX).expect("experiment is valid");
    assert_eq!(doc.kind(), DocumentKind::Experiment);
    assert_eq!(doc.schema_version(), "aegis.experiment/v0.1");
    assert!(doc.event().is_none());
    assert!(doc.experiment().is_some());
}

#[test]
fn validates_experiment_with_optional_description() {
    let doc = validate_bytes(EXPERIMENT_FULL.as_bytes(), MAX).expect("experiment is valid");
    assert_eq!(doc.kind(), DocumentKind::Experiment);
}

#[test]
fn rejects_json_syntax_error() {
    let err = validate_bytes(b"{\"schema_version\":", MAX).expect_err("truncated JSON must fail");
    assert_eq!(err.kind(), ErrorKind::Syntax);
}

#[test]
fn rejects_non_object_root_as_schema_error() {
    let err = validate_bytes(b"[]", MAX).expect_err("array root must fail");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn rejects_missing_schema_version_as_schema_error() {
    let err = validate_bytes(b"{}", MAX).expect_err("missing version must fail");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn rejects_unknown_event_field() {
    let mut value = event_with(&[]);
    value["unexpected_field"] = Value::Bool(true);
    let err = validate(&value).expect_err("unknown field must fail");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn rejects_missing_required_event_field() {
    let mut value = event_with(&[]);
    value.as_object_mut().expect("object").remove("original");
    let err = validate(&value).expect_err("missing field must fail");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn rejects_unknown_experiment_field() {
    let mut value = experiment_with(&[]);
    value["faults"] = Value::Array(Vec::new());
    let err = validate(&value).expect_err("unknown field must fail");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn rejects_unsupported_event_version_before_structure_checks() {
    let err = validate_bytes(br#"{"schema_version":"aegis.event/v0.2"}"#, MAX)
        .expect_err("unsupported version must fail");
    assert_eq!(err.kind(), ErrorKind::UnsupportedVersion);
    assert_eq!(err.exit_code(), 6);
}

#[test]
fn rejects_unsupported_experiment_version() {
    let mut value = experiment_with(&[]);
    value["schema_version"] = Value::String("aegis.experiment/v1.0".into());
    let err = validate(&value).expect_err("unsupported version must fail");
    assert_eq!(err.kind(), ErrorKind::UnsupportedVersion);
}

#[test]
fn rejects_invalid_event_id_shape_as_schema_error() {
    let mut value = event_with(&[]);
    value["event_id"] = Value::String("evt_not-hex".into());
    let err = validate(&value).expect_err("invalid event id must fail");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn rejects_invalid_experiment_semver_as_schema_error() {
    let mut value = experiment_with(&[]);
    value["version"] = Value::String("1.0".into());
    let err = validate(&value).expect_err("invalid semver must fail");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn rejects_event_whose_parent_is_itself_as_semantic_error() {
    let mut value = event_with(&[]);
    let record_id = value["record_id"].clone();
    value["parent_record_id"] = record_id;
    let err = validate(&value).expect_err("self-parent must fail");
    assert_eq!(err.kind(), ErrorKind::Semantic);
    assert_eq!(err.exit_code(), 8);
}

#[test]
fn rejects_experiment_dataset_path_traversal_as_semantic_error() {
    let mut value = experiment_with(&[]);
    value["dataset"]["path"] = Value::String("../secret.jsonl".into());
    let err = validate(&value).expect_err("path traversal must fail");
    assert_eq!(err.kind(), ErrorKind::Semantic);
}

#[test]
fn rejects_absolute_experiment_dataset_path_as_semantic_error() {
    let mut value = experiment_with(&[]);
    value["dataset"]["path"] = Value::String("/tmp/input.jsonl".into());
    let err = validate(&value).expect_err("absolute path must fail");
    assert_eq!(err.kind(), ErrorKind::Semantic);
}

#[test]
fn rejects_document_over_size_limit_before_parsing() {
    let err = validate_bytes(&[b'x'; 65], 64).expect_err("oversized input must fail");
    assert_eq!(err.kind(), ErrorKind::FileTooLarge);
    assert_eq!(err.exit_code(), 4);
}

#[test]
fn error_kinds_have_distinct_automation_exit_codes() {
    let syntax = validate_bytes(b"{", MAX).expect_err("syntax");
    let schema = validate_bytes(b"[]", MAX).expect_err("schema");
    let semantic = validate(&{
        let mut value = event_with(&[]);
        let record_id = value["record_id"].clone();
        value["parent_record_id"] = record_id;
        value
    })
    .expect_err("semantic");
    let unsupported =
        validate_bytes(br#"{"schema_version":"aegis.event/v9.9"}"#, MAX).expect_err("unsupported");
    let codes = [
        syntax.exit_code(),
        schema.exit_code(),
        semantic.exit_code(),
        unsupported.exit_code(),
    ];
    assert!(codes.iter().all(|code| *code != 0));
    let mut unique = codes.to_vec();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), codes.len());
}

#[test]
fn typed_event_roundtrips_through_json() {
    let event: Event = serde_json::from_str(EVENT_MINIMAL).expect("fixture deserializes");
    let serialized = serde_json::to_string(&event).expect("event serializes");
    let again: Event = serde_json::from_str(&serialized).expect("serialized event deserializes");
    assert_eq!(event, again);
    validate(&serde_json::to_value(&again).expect("value")).expect("roundtripped event validates");
}

#[test]
fn typed_experiment_roundtrips_through_json() {
    let experiment: Experiment =
        serde_json::from_str(EXPERIMENT_FULL).expect("fixture deserializes");
    let serialized = serde_json::to_string(&experiment).expect("experiment serializes");
    let again: Experiment =
        serde_json::from_str(&serialized).expect("serialized experiment deserializes");
    assert_eq!(experiment, again);
    validate(&serde_json::to_value(&again).expect("value"))
        .expect("roundtripped experiment validates");
}

#[test]
fn rejects_duplicate_keys_at_every_checked_level() {
    let cases = [
        (
            "root and hidden version",
            r#"{"schema_version":"aegis.event/v9.9","schema_version":"aegis.event/v0.1"}"#,
        ),
        (
            "source",
            r#"{"schema_version":"aegis.event/v0.1","source":{"kind":"fixture","kind":"jsonl"}}"#,
        ),
        (
            "original",
            r#"{"schema_version":"aegis.event/v0.1","original":{"media_type":"text/plain","text":"bad","text":"ok"}}"#,
        ),
        (
            "dataset",
            r#"{"schema_version":"aegis.experiment/v0.1","dataset":{"path":"../secret","path":"input.jsonl"}}"#,
        ),
        (
            "interpreted",
            r#"{"schema_version":"aegis.event/v0.1","interpreted":{"a":1,"a":2}}"#,
        ),
        (
            "deeply nested",
            r#"{"schema_version":"aegis.event/v0.1","interpreted":{"one":{"two":{"x":1,"x":2}}}}"#,
        ),
        (
            "object inside array",
            r#"{"schema_version":"aegis.event/v0.1","interpreted":{"items":[{"a":1,"a":2}]}}"#,
        ),
        ("escaped key", r#"{"a":1,"\u0061":2}"#),
    ];

    for (name, raw) in cases {
        let error = validate_bytes(raw.as_bytes(), MAX).expect_err(name);
        assert_eq!(error.kind(), ErrorKind::DuplicateKey, "{name}");
        assert_eq!(error.code(), "DUPLICATE_KEY", "{name}");
        assert_eq!(error.exit_code(), 9, "{name}");
    }
}

#[test]
fn duplicate_key_cannot_hide_an_invalid_value() {
    let raw = r#"{"schema_version":"aegis.event/v9.9","schema_version":"aegis.event/v0.1"}"#;
    let error =
        validate_bytes(raw.as_bytes(), MAX).expect_err("must not accept the valid last value");
    assert_eq!(error.kind(), ErrorKind::DuplicateKey);
}

#[test]
fn depth_limit_is_reported_as_a_resource_limit() {
    fn nested_event(depth: usize) -> Vec<u8> {
        let mut value = event_with(&[]);
        let mut nested = Value::Null;
        for _ in 0..depth {
            nested = Value::Array(vec![nested]);
        }
        value["interpreted"] = serde_json::json!({"deep": nested});
        serde_json::to_vec(&value).expect("test document serializes")
    }

    validate_bytes(&nested_event(125), MAX).expect("125 nested arrays are accepted");
    let error = validate_bytes(&nested_event(126), MAX)
        .expect_err("126 nested arrays exceed the parser limit");
    assert_eq!(error.kind(), ErrorKind::ResourceLimit);
    assert_eq!(error.code(), "RESOURCE_LIMIT");
    assert_eq!(error.exit_code(), 10);
}

#[test]
fn rejects_invalid_utf8_and_bom() {
    for (name, bytes) in [
        ("invalid byte", vec![0xff, 0xfe]),
        ("truncated multibyte", vec![b'{', b'"', 0xc3, b'"', b'}']),
        ("BOM", b"\xef\xbb\xbf{}".to_vec()),
    ] {
        let error = validate_bytes(&bytes, MAX).expect_err(name);
        assert_eq!(error.kind(), ErrorKind::Syntax, "{name}");
    }
}

#[test]
fn rejects_empty_and_trailing_garbage() {
    assert_eq!(
        validate_bytes(b"", MAX).expect_err("empty document").kind(),
        ErrorKind::Syntax
    );
    assert_eq!(
        validate_bytes(b"{} garbage", MAX)
            .expect_err("trailing garbage")
            .kind(),
        ErrorKind::Syntax
    );
}

#[test]
fn enforces_the_exact_size_boundary() {
    let bytes = EVENT_MINIMAL.as_bytes();
    validate_bytes(bytes, bytes.len()).expect("exact limit is accepted");
    let error = validate_bytes(bytes, bytes.len() - 1).expect_err("one byte short must fail");
    assert_eq!(error.kind(), ErrorKind::FileTooLarge);
}

#[test]
fn directory_input_is_an_io_error() {
    let error = validate_file(Path::new("fixtures"), MAX as u64).expect_err("directory must fail");
    assert_eq!(error.kind(), ErrorKind::Io);
}

#[test]
fn semver_accepts_valid_prerelease_and_build_metadata() {
    for version in ["1.0.0", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0+build.01"] {
        let mut value = experiment_with(&[]);
        value["version"] = Value::String(version.to_owned());
        validate(&value).unwrap_or_else(|error| panic!("{version} should be valid: {error}"));
    }
}

#[test]
fn semver_rejects_leading_zero_prerelease_and_empty_identifiers() {
    for version in ["1.0.0-01", "1.0.0-alpha.01", "01.0.0", "1.0.0-", "1.0.0+"] {
        let mut value = experiment_with(&[]);
        value["version"] = Value::String(version.to_owned());
        let error = validate(&value).expect_err(version);
        assert_eq!(error.kind(), ErrorKind::Schema, "{version}");
    }
}

#[test]
fn raw_typed_models_can_represent_unvalidated_states() {
    let mut value = event_with(&[]);
    value["event_type"] = Value::String("BAD TYPE".to_owned());
    let serialized = serde_json::to_string(&value).expect("raw JSON serializes");
    let typed: Event = serde_json::from_str(&serialized).expect("raw serde accepts the shape");
    assert_eq!(typed.event_type, "BAD TYPE");
    assert_eq!(
        validate_bytes(serialized.as_bytes(), MAX)
            .expect_err("the validated boundary rejects it")
            .kind(),
        ErrorKind::Schema
    );
}
