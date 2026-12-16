use aegisrange::experiment_contract::parse_experiment_definition;
use aegisrange::experiment_manifest::{
    EXPERIMENT_MANIFEST_CONTRACT, ExperimentManifest, ExperimentManifestBody,
};
use aegisrange::hashing::{experiment_manifest_hash, experiment_run_id};

const GOLDEN_DEFINITION: &str = r#"{"limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden run","transform_contract":"aegis.transform.v1","transformations":[]}"#;
const GOLDEN_DEFINITION_HASH: &str =
    "blake3:31926029541ee28ebf731fcbf4e412bbfe9313f1b7292901b3b8990122eec523";
const GOLDEN_EXPERIMENT_ID: &str = "exp_dbc62d0e21b1db659e708e5a935574de";
const GOLDEN_MANIFEST_HASH: &str =
    "blake3:ceb062431e32f6ba0bdbf01849cf9b6f781fade9255e120598e89099777c7162";
const GOLDEN_RUN_ID: &str = "run_e2cd8dcff68d56a90a5e2d93a4785c9f";

// Independently derived from explicit canonical bytes and versioned BLAKE3
// domains using a standalone Python BLAKE3 reference implementation (verified
// against existing repository golden vectors and the official crate).
const GOLDEN_BODY: &str = r#"{"canonical_json_contract":"aegis.canonical-json.v1","definition":{"limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden run","transform_contract":"aegis.transform.v1","transformations":[]},"definition_hash":"blake3:31926029541ee28ebf731fcbf4e412bbfe9313f1b7292901b3b8990122eec523","experiment_id":"exp_dbc62d0e21b1db659e708e5a935574de","full_source_hash":"blake3:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","ingestion_id":"ing_0123456789abcdef0123456789abcdef","ingestion_state":"complete","input_byte_count":8,"input_empty_line_count":0,"input_evidence_hash":"blake3:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","input_record_count":1,"manifest_contract":"aegis.experiment.manifest.v1","output_byte_count":8,"output_empty_line_count":0,"output_record_count":1,"output_stream_hash":"blake3:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","source_contract":"aegis.source.v1","status":"complete","steps":[],"transform_contract":"aegis.transform.v1","verification_level":"modern_source_verified"}"#;
const GOLDEN_FULL: &str = r#"{"canonical_json_contract":"aegis.canonical-json.v1","definition":{"limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden run","transform_contract":"aegis.transform.v1","transformations":[]},"definition_hash":"blake3:31926029541ee28ebf731fcbf4e412bbfe9313f1b7292901b3b8990122eec523","experiment_id":"exp_dbc62d0e21b1db659e708e5a935574de","full_source_hash":"blake3:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","ingestion_id":"ing_0123456789abcdef0123456789abcdef","ingestion_state":"complete","input_byte_count":8,"input_empty_line_count":0,"input_evidence_hash":"blake3:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","input_record_count":1,"manifest_contract":"aegis.experiment.manifest.v1","manifest_hash":"blake3:ceb062431e32f6ba0bdbf01849cf9b6f781fade9255e120598e89099777c7162","output_byte_count":8,"output_empty_line_count":0,"output_record_count":1,"output_stream_hash":"blake3:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","run_id":"run_e2cd8dcff68d56a90a5e2d93a4785c9f","source_contract":"aegis.source.v1","status":"complete","steps":[],"transform_contract":"aegis.transform.v1","verification_level":"modern_source_verified"}"#;

const RICH_DEFINITION: &str = r#"{"limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden — á/\"quoted\"\nline","transform_contract":"aegis.transform.v1","transformations":[{"id":"T-1","op":"replace_value","pointer":"/s","selector":{"kind":"all"},"value":"ñ"}]}"#;
const RICH_DEFINITION_HASH: &str =
    "blake3:a047f34fb745f6406aaab71cdfa7ea8f54d92c9e5557b126269f909ad456034e";
const RICH_EXPERIMENT_ID: &str = "exp_1834eaefce77a56c0a24eeab639ecd52";
const RICH_MANIFEST_HASH: &str =
    "blake3:1e20bd9fa536adf58a033fe82b648412616d8462b3e0438b3ec44310760da8e0";
const RICH_RUN_ID: &str = "run_ecdd94fd31ea5219bb57e24ffdbbbc58";
const RICH_BODY: &str = r#"{"canonical_json_contract":"aegis.canonical-json.v1","definition":{"limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden — á/\"quoted\"\nline","transform_contract":"aegis.transform.v1","transformations":[{"id":"T-1","op":"replace_value","pointer":"/s","selector":{"kind":"all"},"value":"ñ"}]},"definition_hash":"blake3:a047f34fb745f6406aaab71cdfa7ea8f54d92c9e5557b126269f909ad456034e","experiment_id":"exp_1834eaefce77a56c0a24eeab639ecd52","full_source_hash":"blake3:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","ingestion_id":"ing_0123456789abcdef0123456789abcdef","ingestion_state":"complete","input_byte_count":8,"input_empty_line_count":0,"input_evidence_hash":"blake3:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","input_record_count":1,"manifest_contract":"aegis.experiment.manifest.v1","output_byte_count":8,"output_empty_line_count":0,"output_record_count":1,"output_stream_hash":"blake3:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","source_contract":"aegis.source.v1","status":"complete","steps":[{"affected_record_count":1,"after_stream_hash":"blake3:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","before_stream_hash":"blake3:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd","op":"replace_value","output_byte_count":8,"output_empty_line_count":0,"output_record_count":1,"step_index":0,"transform_id":"T-1"}],"transform_contract":"aegis.transform.v1","verification_level":"modern_source_verified"}"#;
const RICH_FULL: &str = r#"{"canonical_json_contract":"aegis.canonical-json.v1","definition":{"limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden — á/\"quoted\"\nline","transform_contract":"aegis.transform.v1","transformations":[{"id":"T-1","op":"replace_value","pointer":"/s","selector":{"kind":"all"},"value":"ñ"}]},"definition_hash":"blake3:a047f34fb745f6406aaab71cdfa7ea8f54d92c9e5557b126269f909ad456034e","experiment_id":"exp_1834eaefce77a56c0a24eeab639ecd52","full_source_hash":"blake3:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","ingestion_id":"ing_0123456789abcdef0123456789abcdef","ingestion_state":"complete","input_byte_count":8,"input_empty_line_count":0,"input_evidence_hash":"blake3:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","input_record_count":1,"manifest_contract":"aegis.experiment.manifest.v1","manifest_hash":"blake3:1e20bd9fa536adf58a033fe82b648412616d8462b3e0438b3ec44310760da8e0","output_byte_count":8,"output_empty_line_count":0,"output_record_count":1,"output_stream_hash":"blake3:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","run_id":"run_ecdd94fd31ea5219bb57e24ffdbbbc58","source_contract":"aegis.source.v1","status":"complete","steps":[{"affected_record_count":1,"after_stream_hash":"blake3:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","before_stream_hash":"blake3:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd","op":"replace_value","output_byte_count":8,"output_empty_line_count":0,"output_record_count":1,"step_index":0,"transform_id":"T-1"}],"transform_contract":"aegis.transform.v1","verification_level":"modern_source_verified"}"#;

fn golden_body() -> ExperimentManifestBody {
    let definition =
        parse_experiment_definition(GOLDEN_DEFINITION.as_bytes()).expect("golden definition");
    assert_eq!(definition.definition_hash(), GOLDEN_DEFINITION_HASH);
    assert_eq!(definition.experiment_id(), GOLDEN_EXPERIMENT_ID);
    let value = ExperimentManifest::definition_json(&definition).expect("definition value");
    let mut body = ExperimentManifestBody::from_definition(&definition, value);
    assert_eq!(body.manifest_contract, EXPERIMENT_MANIFEST_CONTRACT);
    body.ingestion_state = "complete".to_owned();
    body.verification_level = "modern_source_verified".to_owned();
    body.source_contract = Some("aegis.source.v1".to_owned());
    body.full_source_hash = Some(format!("blake3:{}", "a".repeat(64)));
    body.input_evidence_hash = format!("blake3:{}", "b".repeat(64));
    body.input_byte_count = 8;
    body.input_record_count = 1;
    body.input_empty_line_count = 0;
    body.output_stream_hash = format!("blake3:{}", "c".repeat(64));
    body.output_byte_count = 8;
    body.output_record_count = 1;
    body.output_empty_line_count = 0;
    body
}

#[test]
fn golden_manifest_body_and_full_bytes_hash_and_run_id_match_independent_vectors() {
    let body = golden_body();
    let body_bytes = body.canonical_bytes().expect("body bytes");
    assert_eq!(
        String::from_utf8(body_bytes.clone()).expect("utf8"),
        GOLDEN_BODY
    );
    assert_eq!(experiment_manifest_hash(&body_bytes), GOLDEN_MANIFEST_HASH);
    assert_eq!(experiment_run_id(GOLDEN_MANIFEST_HASH), GOLDEN_RUN_ID);

    let manifest = ExperimentManifest::from_body(body).expect("manifest");
    assert_eq!(manifest.manifest_hash(), GOLDEN_MANIFEST_HASH);
    assert_eq!(manifest.run_id(), GOLDEN_RUN_ID);
    let full = manifest.canonical_bytes().expect("full bytes");
    assert_eq!(String::from_utf8(full).expect("utf8"), GOLDEN_FULL);

    // Non-empty ordered step and escaped/Unicode embedded definition vector.
    let rich_definition =
        parse_experiment_definition(RICH_DEFINITION.as_bytes()).expect("rich definition");
    assert_eq!(rich_definition.definition_hash(), RICH_DEFINITION_HASH);
    assert_eq!(rich_definition.experiment_id(), RICH_EXPERIMENT_ID);
    let value = ExperimentManifest::definition_json(&rich_definition).expect("rich value");
    let mut rich = ExperimentManifestBody::from_definition(&rich_definition, value);
    rich.ingestion_state = "complete".to_owned();
    rich.verification_level = "modern_source_verified".to_owned();
    rich.source_contract = Some("aegis.source.v1".to_owned());
    rich.full_source_hash = Some(format!("blake3:{}", "a".repeat(64)));
    rich.input_evidence_hash = format!("blake3:{}", "b".repeat(64));
    rich.input_byte_count = 8;
    rich.input_record_count = 1;
    rich.input_empty_line_count = 0;
    rich.output_stream_hash = format!("blake3:{}", "c".repeat(64));
    rich.output_byte_count = 8;
    rich.output_record_count = 1;
    rich.output_empty_line_count = 0;
    rich.steps
        .push(aegisrange::experiment_manifest::ExperimentManifestStep {
            step_index: 0,
            transform_id: "T-1".to_owned(),
            op: "replace_value".to_owned(),
            affected_record_count: 1,
            before_stream_hash: format!("blake3:{}", "d".repeat(64)),
            after_stream_hash: format!("blake3:{}", "c".repeat(64)),
            output_byte_count: 8,
            output_record_count: 1,
            output_empty_line_count: 0,
        });
    let rich_body = rich.canonical_bytes().expect("rich body");
    assert_eq!(
        String::from_utf8(rich_body.clone()).expect("utf8"),
        RICH_BODY
    );
    assert_eq!(experiment_manifest_hash(&rich_body), RICH_MANIFEST_HASH);
    assert_eq!(experiment_run_id(RICH_MANIFEST_HASH), RICH_RUN_ID);
    let rich_manifest = ExperimentManifest::from_body(rich).expect("rich manifest");
    assert_eq!(rich_manifest.manifest_hash(), RICH_MANIFEST_HASH);
    assert_eq!(rich_manifest.run_id(), RICH_RUN_ID);
    assert_eq!(
        String::from_utf8(rich_manifest.canonical_bytes().expect("rich full")).expect("utf8"),
        RICH_FULL
    );
}

#[test]
fn full_manifest_contains_sorted_23_fields_and_no_trailing_newline() {
    let manifest = ExperimentManifest::from_body(golden_body()).expect("manifest");
    let bytes = manifest.canonical_bytes().expect("bytes");
    assert!(!bytes.is_empty());
    assert_ne!(bytes.last(), Some(&b'\n'));
    let value = aegisrange::experiment_contract::parse_json_value(&bytes).expect("valid JSON");
    let object = value.as_object().expect("object");
    assert_eq!(object.len(), 23);
    assert!(object.contains_key("manifest_hash"));
    assert!(object.contains_key("run_id"));
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted);
}
