use aegisrange::experiment::run_experiment;
use aegisrange::experiment_compare::{
    MAX_COMPARE_FIELD_DETAILS, MAX_COMPARE_RECORD_DETAILS, compare_experiment,
};
use aegisrange::experiment_contract::parse_experiment_definition;
use aegisrange::hashing::{experiment_manifest_hash, experiment_run_id};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::{TempDir, tempdir};

fn setup_store(data: &[u8]) -> (TempDir, PathBuf, String) {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), data).expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init store");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("ingest");
    (dir, store_path, outcome.ingestion_id)
}

fn write_definition(dir: &Path, ingestion_id: &str, transformations: &str) -> PathBuf {
    let path = dir.join("experiment.json");
    fs::write(
        &path,
        format!(
            r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Compare test","seed":42,"source":{{"ingestion_id":"{ingestion_id}"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":{transformations}}}"#
        ),
    )
    .expect("write definition");
    path
}

struct Artifacts {
    dir: TempDir,
    store: PathBuf,
    manifest: PathBuf,
    output: PathBuf,
    _definition: PathBuf,
    ingestion_id: String,
}

fn make_artifacts(input: &[u8], transformations: &str) -> Artifacts {
    let (dir, store, id) = setup_store(input);
    let definition = write_definition(dir.path(), &id, transformations);
    let output = dir.path().join("out.jsonl");
    let manifest = dir.path().join("manifest.json");
    run_experiment(&definition, &store, &output, &manifest).expect("run artifacts");
    Artifacts {
        dir,
        store,
        manifest,
        output,
        _definition: definition,
        ingestion_id: id,
    }
}

fn make_legacy(store_path: &Path) {
    let conn = Connection::open(store_path).expect("sqlite");
    conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
        .expect("legacy schema");
    drop(conn);
    Store::migrate(store_path).expect("migrate");
}

fn read_value(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read json")).expect("valid json")
}

fn write_value(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).expect("json bytes")).expect("write json");
}

fn recompute_manifest_hashes(value: &mut Value) {
    let object = value.as_object_mut().expect("manifest object");
    object.remove("manifest_hash");
    object.remove("run_id");
    let body = serde_json::to_vec(value).expect("body json");
    let manifest_hash = experiment_manifest_hash(&body);
    let run_id = experiment_run_id(&manifest_hash);
    let object = value.as_object_mut().expect("manifest object");
    object.insert("manifest_hash".to_owned(), json!(manifest_hash));
    object.insert("run_id".to_owned(), json!(run_id));
}

fn recompute_definition_hashes(value: &mut Value) {
    let definition_value = value.get("definition").expect("definition").clone();
    let definition_bytes = serde_json::to_vec(&definition_value).expect("definition json");
    let definition = parse_experiment_definition(&definition_bytes).expect("valid definition");
    let canonical_value: Value =
        serde_json::from_slice(definition.canonical_bytes()).expect("canonical definition json");
    let object = value.as_object_mut().expect("manifest object");
    object.insert("definition".to_owned(), canonical_value);
    object.insert(
        "definition_hash".to_owned(),
        json!(definition.definition_hash()),
    );
    object.insert(
        "experiment_id".to_owned(),
        json!(definition.experiment_id()),
    );
    recompute_manifest_hashes(value);
}

#[test]
fn compare_identical_zero_transformations_and_read_only() {
    let input = b"{\"a\":1}\n\r\n{\"b\":2}\r\n{\"c\":3}\n";
    let artifacts = make_artifacts(input, "[]");
    let store_before = fs::read(&artifacts.store).expect("store before");
    let manifest_before = fs::read(&artifacts.manifest).expect("manifest before");
    let output_before = fs::read(&artifacts.output).expect("output before");

    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("compare");
    assert!(report.verified);
    assert_eq!(report.status, "compared");
    assert_eq!(report.verification_status, "verified");
    assert_eq!(report.scope, "store_verified");
    assert_eq!(report.verification_level, "modern_source_verified");
    assert_eq!(
        report.experiment_id,
        read_value(&artifacts.manifest)["experiment_id"]
    );
    assert_eq!(
        report.manifest_hash,
        read_value(&artifacts.manifest)["manifest_hash"]
    );
    assert_eq!(report.ingestion_id, artifacts.ingestion_id);
    assert_eq!(report.input_byte_count, input.len() as u64);
    assert_eq!(report.output_byte_count, input.len() as u64);
    assert_eq!(report.input_record_count, 3);
    assert_eq!(report.output_record_count, 3);
    assert_eq!(report.input_empty_line_count, 1);
    assert_eq!(report.output_empty_line_count, 1);
    assert!(report.byte_identical);
    assert_eq!(report.byte_difference_count, 0);
    assert!(report.first_difference.is_none());
    assert!(report.framing.framing_identical);
    assert!(report.framing.empty_line_count_identical);
    assert_eq!(report.framing.record_terminator_changes, 0);
    assert_eq!(report.record_changes.baseline_records, 3);
    assert_eq!(report.record_changes.derived_records, 3);
    assert_eq!(report.record_changes.unchanged, 3);
    assert_eq!(report.record_changes.matched_originals, 3);
    assert_eq!(report.record_changes.modified, 0);
    assert!(report.record_change_details.is_empty());
    assert!(report.field_change_details.is_empty());
    assert_eq!(report.field_changes.total, 0);
    assert!(report.steps.is_empty());
    assert!(!report.provenance_changes_observed);
    assert!(!report.provenance_divergence_observed);
    assert!(
        report
            .limitations
            .iter()
            .any(|line| line.contains("observational"))
    );
    assert!(
        report
            .limitations
            .iter()
            .any(|line| line.contains("original dataset path"))
    );
    assert_eq!(
        fs::read(&artifacts.store).expect("store after"),
        store_before
    );
    assert_eq!(
        fs::read(&artifacts.manifest).expect("manifest after"),
        manifest_before
    );
    assert_eq!(
        fs::read(&artifacts.output).expect("output after"),
        output_before
    );
}

#[test]
fn compare_representation_only_framing_only_and_noop_provenance() {
    let representation = make_artifacts(
        b"{ \"s\" : \"x\" }\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"x"}]"#,
    );
    let report = compare_experiment(&representation.store, &representation.manifest)
        .expect("representation compare");
    assert!(!report.byte_identical);
    assert_eq!(report.record_changes.representation_only, 1);
    assert_eq!(report.record_changes.modified, 0);
    assert_eq!(report.record_changes.payload_changed_records, 1);
    assert_eq!(report.record_changes.structural_changed_records, 0);
    assert_eq!(report.field_changes.total, 0);
    assert_eq!(
        report.first_difference.as_ref().map(|d| d.kind.as_str()),
        Some("payload")
    );
    assert_eq!(
        report.first_difference.as_ref().unwrap().attribution.status,
        "proven"
    );
    assert!(report.provenance_divergence_observed);
    let detail = &report.record_change_details[0];
    assert_eq!(detail.status, "representation_only");
    assert_eq!(detail.payload_bytes_equal, Some(false));
    assert_eq!(detail.json_structure_equal, Some(true));
    assert_eq!(
        detail
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("replace_value")
    );

    // Duplicate of a NONE-terminated record makes the original use LF and the copy NONE.
    let framing = make_artifacts(
        b"{\"s\":\"x\"}",
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}]"#,
    );
    let report = compare_experiment(&framing.store, &framing.manifest).expect("framing compare");
    assert!(!report.byte_identical);
    assert!(!report.framing.framing_identical);
    assert_eq!(report.framing.record_terminator_changes, 1);
    assert_eq!(report.framing.framing_only_records, 1);
    assert_eq!(report.record_changes.framing_only, 1);
    assert_eq!(report.record_changes.duplicated, 1);
    assert_eq!(report.record_changes.unchanged, 0);
    let statuses = report
        .record_change_details
        .iter()
        .map(|detail| detail.status.as_str())
        .collect::<Vec<_>>();
    assert!(statuses.contains(&"framing_only"), "{statuses:?}");
    assert!(statuses.contains(&"duplicated"), "{statuses:?}");
    let first = report.first_difference.as_ref().expect("first difference");
    assert_eq!(first.kind, "extension");
    assert_eq!(first.expected_byte, None);
    assert_eq!(first.actual_byte, Some(b'\n'));
    assert_eq!(first.attribution.status, "proven");

    // A field transformation that produces identical canonical bytes still records provenance.
    let noop = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"x"}]"#,
    );
    let report = compare_experiment(&noop.store, &noop.manifest).expect("noop compare");
    assert!(report.byte_identical);
    assert_eq!(report.record_changes.unchanged, 1);
    assert!(report.provenance_changes_observed);
    assert!(!report.provenance_divergence_observed);
    assert_eq!(report.steps.len(), 1);
    assert!(!report.steps[0].changed_from_previous);
    assert!(!report.steps[0].changed_from_baseline);
}

#[test]
fn compare_json_pointer_diff_classifications_escaping_and_non_object_roots() {
    let input = concat!(
        "{\"a\":\"abcdef\",\"t\":\"2024-01-01T00:00:00Z\",\"type\":1,\"remove\":\"x\",\"keep\":\"k\",\"weird~key\":{\"x/y\":1},\"obj\":{\"nested\":true},\"arr\":[1,2]}\n",
        "\"hello\"\n",
        "[1]\n",
        "null\n"
    );
    let transformations = r#"[
        {"id":"S-0","op":"remove_field","selector":{"kind":"indices","indices":[0]},"pointer":"/remove"},
        {"id":"S-1","op":"add_field","selector":{"kind":"indices","indices":[0]},"pointer":"/added","value":"v"},
        {"id":"S-2","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/type","value":"text"},
        {"id":"S-3","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/keep","value":"changed"},
        {"id":"S-4","op":"truncate_string","selector":{"kind":"indices","indices":[0]},"pointer":"/a","max_bytes":3},
        {"id":"S-5","op":"shift_timestamp","selector":{"kind":"indices","indices":[0]},"pointer":"/t","delta_ms":1000},
        {"id":"S-6","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/weird~0key/x~1y","value":9},
        {"id":"S-7","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/obj/nested","value":false},
        {"id":"S-8","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/arr","value":[1,2,3]}
    ]"#;
    let artifacts = make_artifacts(input.as_bytes(), transformations);
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("field compare");
    assert_eq!(report.record_changes.modified, 1);
    assert_eq!(report.record_changes.unchanged, 3);
    let fields = &report.field_changes;
    assert_eq!(fields.field_removed, 1);
    assert_eq!(fields.field_added, 2);
    assert_eq!(fields.type_changed, 1);
    assert_eq!(fields.string_truncated, 1);
    assert_eq!(fields.timestamp_shifted, 1);
    // value_changed: /keep, /weird~0key/x~1y, /obj/nested = 3.
    assert_eq!(fields.value_changed, 3);
    assert_eq!(
        fields.total,
        fields.field_removed
            + fields.field_added
            + fields.type_changed
            + fields.value_changed
            + fields.string_truncated
            + fields.timestamp_shifted
    );
    let pointer = |wanted: &str, classification: &str| {
        report
            .field_change_details
            .iter()
            .find(|detail| detail.pointer == wanted && detail.classification == classification)
            .unwrap_or_else(|| {
                panic!(
                    "missing {classification} at {wanted}: {:?}",
                    report.field_change_details
                )
            })
    };
    let removed = pointer("/remove", "field_removed");
    assert_eq!(
        removed
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("remove_field")
    );
    assert_eq!(removed.attribution.status, "proven");
    let added = pointer("/added", "field_added");
    assert_eq!(
        added
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("S-1")
    );
    let truncated = pointer("/a", "string_truncated");
    assert_eq!(truncated.after_summary.as_deref(), Some("string(bytes=3)"));
    assert!(!format!("{:?}", report.field_change_details).contains("abcdef"));
    assert_eq!(
        pointer("/type", "type_changed").baseline_type.as_deref(),
        Some("number")
    );
    assert_eq!(
        pointer("/type", "type_changed").derived_type.as_deref(),
        Some("string")
    );
    let timestamp = pointer("/t", "timestamp_shifted");
    assert_eq!(
        timestamp
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("shift_timestamp")
    );
    let escaped = pointer("/weird~0key/x~1y", "value_changed");
    assert_eq!(
        escaped
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("S-6")
    );
    // Non-object root records remain unchanged and are still matched by provenance identity.
    assert_eq!(report.record_changes.unchanged, 3);
}

#[test]
fn compare_reorder_drop_duplicate_and_combined_operations() {
    let reorder = make_artifacts(
        b"{\"id\":0}\n{\"id\":1}\n",
        r#"[{"id":"R-1","op":"reorder_records","order":[1,0]}]"#,
    );
    let report = compare_experiment(&reorder.store, &reorder.manifest).expect("reorder compare");
    assert_eq!(report.record_changes.reordered, 2);
    assert_eq!(report.record_changes.moved_records, 2);
    assert_eq!(report.record_changes.unchanged, 0);
    assert_eq!(report.record_changes.removed, 0);
    assert_eq!(report.record_changes.duplicated, 0);
    let first = report.first_difference.as_ref().expect("first diff");
    assert_eq!(first.kind, "position");
    assert_eq!(first.baseline_record_index, Some(0));
    assert_eq!(first.derived_working_index, Some(0));
    assert_eq!(first.attribution.status, "proven");
    assert_eq!(
        first
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("reorder_records")
    );
    assert_eq!(
        report.record_change_details[0]
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("reorder_records")
    );

    let drop = make_artifacts(
        b"{\"id\":0}\n{\"id\":1}\n{\"id\":2}\n",
        r#"[{"id":"D-1","op":"drop_record","selector":{"kind":"indices","indices":[1]}}]"#,
    );
    let report = compare_experiment(&drop.store, &drop.manifest).expect("drop compare");
    assert_eq!(report.record_changes.removed, 1);
    assert_eq!(report.record_changes.unchanged, 2);
    assert_eq!(report.record_changes.reordered, 0);
    assert_eq!(report.steps[0].removed_records, 1);
    let detail = report
        .record_change_details
        .iter()
        .find(|detail| detail.status == "removed")
        .expect("removed detail");
    assert_eq!(detail.source_record_index, Some(1));
    assert!(detail.removed);
    assert_eq!(
        detail
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("drop_record")
    );
    let first = report.first_difference.as_ref().expect("drop diff");
    assert_eq!(first.kind, "position");
    assert_eq!(
        first
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("drop_record")
    );

    let duplicate = make_artifacts(
        b"{\"id\":0}\n{\"id\":1}\n",
        r#"[{"id":"U-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}]"#,
    );
    let report = compare_experiment(&duplicate.store, &duplicate.manifest).expect("dup compare");
    assert_eq!(report.record_changes.duplicated, 1);
    assert_eq!(report.record_changes.unchanged, 2);
    assert_eq!(report.record_changes.removed, 0);
    let detail = report
        .record_change_details
        .iter()
        .find(|detail| detail.status == "duplicated")
        .expect("dup detail");
    assert_eq!(detail.copy_ordinal, Some(1));
    assert!(detail.duplicated);
    assert_eq!(
        detail
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.op.as_str()),
        Some("duplicate_record")
    );
    assert_eq!(report.first_difference.as_ref().unwrap().kind, "position");

    // Combined drop, duplicate, and reorder: provenance traces remain deterministic.
    let combined = make_artifacts(
        b"{\"id\":0}\n{\"id\":1}\n{\"id\":2}\n",
        r#"[
            {"id":"C-0","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}},
            {"id":"C-1","op":"drop_record","selector":{"kind":"indices","indices":[2]}}
        ]"#,
    );
    let report = compare_experiment(&combined.store, &combined.manifest).expect("combined compare");
    assert_eq!(report.record_changes.duplicated, 1);
    assert_eq!(report.record_changes.removed, 1);
    assert_eq!(report.record_changes.unchanged, 2);
    let dup = report
        .record_change_details
        .iter()
        .find(|d| d.status == "duplicated")
        .unwrap();
    assert_eq!(
        dup.attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("C-0")
    );
    let removed = report
        .record_change_details
        .iter()
        .find(|d| d.status == "removed")
        .unwrap();
    assert_eq!(
        removed
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("C-1")
    );
}

#[test]
fn compare_record_and_field_attribution_proven_multiple_and_unknown() {
    // Single-step field modification and record-level earliest/last attribution.
    let multi = make_artifacts(
        b"{\"a\":1,\"b\":2}\n",
        r#"[
            {"id":"M-0","op":"replace_value","selector":{"kind":"all"},"pointer":"/a","value":3},
            {"id":"M-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/b","value":4}
        ]"#,
    );
    let report = compare_experiment(&multi.store, &multi.manifest).expect("multi compare");
    let record = &report.record_change_details[0];
    assert_eq!(record.status, "modified");
    assert_eq!(record.attribution.status, "proven");
    assert_eq!(
        record
            .attribution
            .first_observed_divergence
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("M-0")
    );
    assert_eq!(
        record
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("M-0")
    );
    assert_eq!(
        record
            .attribution
            .last_affecting_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("M-1")
    );
    let field_a = report
        .field_change_details
        .iter()
        .find(|d| d.pointer == "/a")
        .unwrap();
    assert_eq!(
        field_a
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("M-0")
    );
    assert_eq!(
        field_a
            .attribution
            .last_affecting_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("M-0")
    );
    let field_b = report
        .field_change_details
        .iter()
        .find(|d| d.pointer == "/b")
        .unwrap();
    assert_eq!(
        field_b
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("M-1")
    );

    // Rename plus replace: the removed source and added destination are attributed separately.
    let rename_replace = make_artifacts(
        b"{\"a\":\"old\"}\n",
        r#"[
            {"id":"N-0","op":"rename_field","selector":{"kind":"all"},"from":"/a","to":"/b"},
            {"id":"N-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/b","value":"new"}
        ]"#,
    );
    let report = compare_experiment(&rename_replace.store, &rename_replace.manifest)
        .expect("rename replace compare");
    assert_eq!(report.field_changes.field_removed, 1);
    assert_eq!(report.field_changes.field_added, 1);
    let removed = report
        .field_change_details
        .iter()
        .find(|d| d.pointer == "/a")
        .unwrap();
    assert!(removed.observed_as_rename);
    assert_eq!(removed.attribution.status, "proven");
    assert_eq!(
        removed
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("N-0")
    );
    assert_eq!(
        removed
            .attribution
            .last_affecting_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("N-0")
    );
    let added = report
        .field_change_details
        .iter()
        .find(|d| d.pointer == "/b")
        .unwrap();
    assert!(added.observed_as_rename);
    assert_eq!(
        added
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("N-0")
    );
    assert_eq!(
        added
            .attribution
            .last_affecting_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("N-1")
    );

    // Multiple candidate transformations targeting one field produce an honest unknown first responsible.
    let ambiguous = make_artifacts(
        b"{\"s\":\"abcdef\"}\n",
        r#"[
            {"id":"A-0","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"abcdefgh"},
            {"id":"A-1","op":"truncate_string","selector":{"kind":"all"},"pointer":"/s","max_bytes":3}
        ]"#,
    );
    let report =
        compare_experiment(&ambiguous.store, &ambiguous.manifest).expect("ambiguous compare");
    let field = report
        .field_change_details
        .iter()
        .find(|d| d.pointer == "/s")
        .unwrap();
    assert_eq!(field.classification, "string_truncated");
    assert_eq!(field.attribution.status, "unknown");
    assert!(field.attribution.first_responsible_transformation.is_none());
    assert!(
        field
            .attribution
            .reason
            .as_deref()
            .unwrap()
            .contains("multiple")
    );
    assert_eq!(
        field
            .attribution
            .first_observed_divergence
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("A-0")
    );
    assert_eq!(
        field
            .attribution
            .last_affecting_transformation
            .as_ref()
            .map(|s| s.transform_id.as_str()),
        Some("A-1")
    );
}

#[test]
fn compare_gate_failures_manifest_store_and_path_conflicts() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    // Invalid manifest JSON -> exit 29.
    let invalid_path = artifacts.dir.path().join("invalid.json");
    fs::write(&invalid_path, b"{not-json").expect("invalid");
    let error = compare_experiment(&artifacts.store, &invalid_path).expect_err("invalid manifest");
    assert_eq!(error.exit_code(), 29);
    assert_eq!(error.code(), "EXPERIMENT_MANIFEST_INVALID");
    let failure = error.to_failure_report();
    assert_eq!(failure.status, "failed");
    assert!(!failure.verified);

    // Tampered defining transformation with recomputed definition hashes -> gate exit 30.
    let tampered_path = artifacts.dir.path().join("tampered.json");
    let mut tampered = read_value(&artifacts.manifest);
    tampered["definition"]["transformations"][0]["value"] = json!("z");
    recompute_definition_hashes(&mut tampered);
    write_value(&tampered_path, &tampered);
    let error = compare_experiment(&artifacts.store, &tampered_path).expect_err("gate fail");
    assert_eq!(error.exit_code(), 30, "{error}");
    let failure = error.to_failure_report();
    assert_eq!(failure.status, "failed");
    assert!(!failure.verified);
    assert!(!failure.issues.is_empty());

    // Corrupt store evidence -> inherited integrity exit code.
    let corrupt = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    {
        let conn = Connection::open(&corrupt.store).expect("sqlite");
        conn.execute(
            "UPDATE records SET payload=X'7b2273223a2279227d' WHERE ingestion_id=?1",
            [corrupt.ingestion_id.as_str()],
        )
        .expect("tamper");
    }
    let error = compare_experiment(&corrupt.store, &corrupt.manifest).expect_err("corrupt");
    assert_ne!(error.exit_code(), 0);
    assert_ne!(error.exit_code(), 30);
    let failure = error.to_failure_report();
    assert_eq!(failure.status, "failed");

    // Manifest path aliases the store -> path conflict exit 3.
    let error = compare_experiment(&artifacts.store, &artifacts.store).expect_err("conflict");
    assert_eq!(error.exit_code(), 3);
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
}

#[test]
fn compare_legacy_is_internal_only_and_never_upgraded() {
    let (dir, store, id) = setup_store(b"{\"s\":\"x\"}\n");
    make_legacy(&store);
    let definition = write_definition(
        dir.path(),
        &id,
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let output = dir.path().join("legacy.jsonl");
    let manifest = dir.path().join("legacy-manifest.json");
    run_experiment(&definition, &store, &output, &manifest).expect("run legacy");
    let report = compare_experiment(&store, &manifest).expect("compare legacy");
    assert!(report.verified);
    assert_eq!(report.verification_level, "legacy_migrated_internal_only");
    assert_eq!(report.source_contract, None);
    assert_eq!(report.full_source_hash, None);
    assert!(
        report
            .limitations
            .iter()
            .any(|line| line.contains("legacy"))
    );
    assert_eq!(report.record_changes.modified, 1);
    assert!(report.first_difference.is_some());
}

#[test]
fn compare_many_diffs_are_capped_but_counts_complete() {
    let mut input = String::new();
    for index in 0..(MAX_COMPARE_FIELD_DETAILS + 25) {
        input.push_str(&format!("{{\"a\":{index}}}\n"));
    }
    let artifacts = make_artifacts(
        input.as_bytes(),
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/a","value":"changed"}]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("many diffs");
    assert_eq!(
        report.record_changes.modified,
        (MAX_COMPARE_FIELD_DETAILS + 25) as u64
    );
    assert_eq!(
        report.record_change_details.len(),
        MAX_COMPARE_RECORD_DETAILS
    );
    assert!(
        report.record_change_details_truncated
            || report.record_changes.modified <= MAX_COMPARE_RECORD_DETAILS as u64
    );
    assert_eq!(
        report.field_changes.type_changed,
        (MAX_COMPARE_FIELD_DETAILS + 25) as u64
    );
    assert_eq!(
        report.field_changes.total,
        (MAX_COMPARE_FIELD_DETAILS + 25) as u64
    );
    assert_eq!(report.field_change_details.len(), MAX_COMPARE_FIELD_DETAILS);
    assert!(report.field_change_details_truncated);
}

#[test]
fn compare_detects_all_record_identity_rules_with_content_equal_records() {
    // Two content-identical records keep distinct provenance identities under reorder.
    let artifacts = make_artifacts(
        b"{\"x\":1}\n{\"x\":1}\n",
        r#"[{"id":"R-1","op":"reorder_records","order":[1,0]}]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("equal reorder");
    // Same JSON content does not hide provenance matching: both originals are moved identities.
    assert_eq!(report.record_changes.reordered, 2);
    assert_eq!(report.record_changes.matched_originals, 2);
    assert!(report.byte_identical);
    assert!(report.first_difference.is_none());
    assert!(report.provenance_divergence_observed);
    let first_detail = &report.record_change_details[0];
    assert_eq!(first_detail.status, "reordered");
    assert_eq!(first_detail.baseline_working_index, Some(0));
    assert_eq!(first_detail.derived_working_index, Some(1));
    assert_eq!(first_detail.attribution.status, "proven");
}

#[test]
fn compare_drop_last_record_reports_truncation() {
    let artifacts = make_artifacts(
        b"{\"id\":0}\n{\"id\":1}\n{\"id\":2}\n",
        r#"[{"id":"D-LAST","op":"drop_record","selector":{"kind":"indices","indices":[2]}}]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("truncation");
    assert_eq!(report.record_changes.removed, 1);
    assert_eq!(report.record_changes.unchanged, 2);
    let first = report.first_difference.as_ref().expect("first diff");
    assert_eq!(first.kind, "truncation");
    assert!(first.expected_byte.is_some());
    assert_eq!(first.actual_byte, None);
    assert_eq!(first.baseline_component.as_deref(), Some("payload"));
    assert_eq!(first.derived_component, None);
    assert_eq!(first.baseline_record_index, Some(2));
    assert_eq!(first.derived_working_index, None);
    assert_eq!(
        first
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("D-LAST")
    );
    assert_eq!(first.attribution.status, "proven");
}

#[test]
fn compare_reverted_output_is_byte_identical_but_provenance_observable() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[
            {"id":"R-0","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"},
            {"id":"R-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"x"}
        ]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("reverted");
    assert!(report.byte_identical);
    assert_eq!(report.byte_difference_count, 0);
    assert!(report.first_difference.is_none());
    assert_eq!(report.record_changes.unchanged, 1);
    assert_eq!(report.field_changes.total, 0);
    assert!(report.record_change_details.is_empty());
    assert!(report.field_change_details.is_empty());
    assert!(report.provenance_changes_observed);
    assert!(report.provenance_divergence_observed);
    assert_eq!(report.steps.len(), 2);
    assert!(report.steps[0].changed_from_previous);
    assert!(report.steps[0].changed_from_baseline);
    assert!(report.steps[1].changed_from_previous);
    assert!(!report.steps[1].changed_from_baseline);
    assert_eq!(
        report.steps[0].after_stream_hash,
        report.steps[1].before_stream_hash
    );
    assert_eq!(
        report.steps[1].after_stream_hash,
        report.baseline_stream_hash
    );
}

#[test]
fn compare_repeated_duplicate_copies_keep_distinct_ordinals() {
    let artifacts = make_artifacts(
        b"{\"id\":0}\n{\"id\":1}\n",
        r#"[
            {"id":"U-0","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}},
            {"id":"U-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}
        ]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("repeated dup");
    assert_eq!(report.record_changes.duplicated, 2);
    assert_eq!(report.record_changes.unchanged, 2);
    assert_eq!(report.record_changes.baseline_records, 2);
    assert_eq!(report.record_changes.derived_records, 4);
    let mut ordinals = report
        .record_change_details
        .iter()
        .filter(|detail| detail.status == "duplicated")
        .map(|detail| detail.copy_ordinal.expect("copy ordinal"))
        .collect::<Vec<_>>();
    ordinals.sort_unstable();
    assert_eq!(ordinals, vec![1, 2]);
    let first_by_ordinal = |ordinal: u64| {
        report
            .record_change_details
            .iter()
            .find(|detail| detail.copy_ordinal == Some(ordinal))
            .expect("copy detail")
    };
    assert_eq!(
        first_by_ordinal(1)
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("U-0")
    );
    assert_eq!(
        first_by_ordinal(2)
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("U-1")
    );
    assert_eq!(report.record_changes.moved_records, 0);
}

#[test]
fn compare_nested_array_removals_and_replacements() {
    let artifacts = make_artifacts(
        b"{\"arr\":[1,2,3],\"o\":{\"a\":1,\"b\":2}}\n",
        r#"[
            {"id":"A-0","op":"replace_value","selector":{"kind":"all"},"pointer":"/arr","value":[1]},
            {"id":"A-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/o","value":{"a":1,"b":3}}
        ]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("nested arrays");
    assert_eq!(report.field_changes.field_removed, 2);
    assert_eq!(report.field_changes.value_changed, 1);
    let removed_pointers = report
        .field_change_details
        .iter()
        .filter(|detail| detail.classification == "field_removed")
        .map(|detail| detail.pointer.as_str())
        .collect::<Vec<_>>();
    assert_eq!(removed_pointers, vec!["/arr/1", "/arr/2"]);
    let changed = report
        .field_change_details
        .iter()
        .find(|detail| detail.classification == "value_changed")
        .expect("nested changed");
    assert_eq!(changed.pointer, "/o/b");
    assert_eq!(
        changed
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("A-1")
    );
}

#[test]
fn compare_large_dataset_streams_with_capped_details_and_complete_counts() {
    let mut input = String::new();
    for index in 0..400 {
        input.push_str(&format!("{{\"v\":{index},\"keep\":true}}\n"));
    }
    let artifacts = make_artifacts(
        input.as_bytes(),
        r#"[
            {"id":"L-0","op":"replace_value","selector":{"kind":"all"},"pointer":"/v","value":"changed"},
            {"id":"L-1","op":"drop_record","selector":{"kind":"indices","indices":[0,2,4]}}
        ]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("large compare");
    assert!(report.verified);
    assert_eq!(report.record_changes.baseline_records, 400);
    assert_eq!(report.record_changes.derived_records, 397);
    assert_eq!(report.record_changes.removed, 3);
    // All 3 dropped records are removed; the remaining 397 records are modified.
    assert_eq!(report.record_changes.modified, 397);
    assert_eq!(report.field_changes.total, 397);
    assert_eq!(
        report.record_change_details.len(),
        MAX_COMPARE_RECORD_DETAILS
    );
    assert!(report.record_change_details_truncated);
    assert_eq!(report.field_change_details.len(), MAX_COMPARE_FIELD_DETAILS);
    assert!(report.field_change_details_truncated);
    assert!(report.first_difference.is_some());
    assert_eq!(report.steps[0].removed_records, 0);
    assert_eq!(report.steps[1].removed_records, 3);
}

#[test]
fn compare_limit_failures_do_not_emit_valid_looking_reports() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let path = artifacts.dir.path().join("limit-tampered.json");
    let mut value = read_value(&artifacts.manifest);
    value["definition"]["limits"]["max_output_record_bytes"] = json!(1);
    recompute_definition_hashes(&mut value);
    write_value(&path, &value);
    let error = compare_experiment(&artifacts.store, &path).expect_err("limit failure");
    assert_ne!(error.exit_code(), 0);
    assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
    let failure = error.to_failure_report();
    assert_eq!(failure.status, "failed");
    assert!(!failure.verified);
    assert_eq!(failure.error_code, "TRANSFORM_OUTPUT_LIMIT");
    assert!(
        failure
            .limitations
            .iter()
            .any(|line| line.contains("comparison was not performed"))
    );
}

#[test]
fn compare_in_progress_at_eof_and_pretty_manifest_are_supported_without_mutation() {
    let (dir, store, id) = setup_store(b"{\"s\":\"x\"}\n");
    {
        let conn = Connection::open(&store).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status='in_progress', complete=0 WHERE ingestion_id=?1",
            [id.as_str()],
        )
        .expect("in progress");
    }
    let definition = write_definition(
        dir.path(),
        &id,
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let output = dir.path().join("eof.jsonl");
    let manifest = dir.path().join("eof-manifest.json");
    run_experiment(&definition, &store, &output, &manifest).expect("run eof");
    let value = read_value(&manifest);
    let pretty = serde_json::to_vec_pretty(&value).expect("pretty");
    fs::write(&manifest, &pretty).expect("pretty manifest");
    let store_before = fs::read(&store).expect("store before");
    let manifest_before = fs::read(&manifest).expect("manifest before");
    let report = compare_experiment(&store, &manifest).expect("eof compare");
    assert!(report.verified);
    assert_eq!(report.ingestion_state, "in_progress_at_eof");
    assert_eq!(report.verification_level, "modern_source_verified");
    assert_eq!(report.record_changes.modified, 1);
    assert_eq!(fs::read(&store).expect("store after"), store_before);
    assert_eq!(
        fs::read(&manifest).expect("manifest after"),
        manifest_before
    );
}

#[test]
fn compare_recreated_copy_ordinal_is_attributed_to_current_step() {
    let artifacts = make_artifacts(
        b"{\"id\":0}\n",
        r#"[
            {"id":"C-0","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}},
            {"id":"C-1","op":"drop_record","selector":{"kind":"indices","indices":[1]}},
            {"id":"C-2","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}
        ]"#,
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("recreate copy");
    assert_eq!(report.record_changes.baseline_records, 1);
    assert_eq!(report.record_changes.derived_records, 2);
    assert_eq!(report.record_changes.duplicated, 1);
    assert_eq!(report.record_changes.removed_copies, 1);
    let duplicate = report
        .record_change_details
        .iter()
        .find(|detail| detail.status == "duplicated")
        .expect("duplicate detail");
    assert_eq!(duplicate.copy_ordinal, Some(1));
    assert_eq!(
        duplicate
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("C-2")
    );
    let removed_copy = report
        .record_change_details
        .iter()
        .find(|detail| {
            detail
                .note
                .as_deref()
                .is_some_and(|note| note.contains("removed derived copy"))
        })
        .expect("removed copy detail");
    assert_eq!(removed_copy.copy_ordinal, Some(1));
    assert_eq!(
        removed_copy
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("C-1")
    );
}

#[test]
fn compare_long_json_pointer_is_bounded_and_flagged() {
    let long_key = "k".repeat(900);
    let input = format!("{{\"{long_key}\":1}}\n");
    let pointer = format!("/{long_key}");
    let artifacts = make_artifacts(
        input.as_bytes(),
        &format!(
            r#"[{{"id":"P-1","op":"remove_field","selector":{{"kind":"all"}},"pointer":"{pointer}"}}]"#
        ),
    );
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("long pointer");
    let detail = report.field_change_details.first().expect("field detail");
    assert_eq!(detail.classification, "field_removed");
    assert!(detail.pointer_truncated);
    assert!(
        detail.pointer.len() <= 515,
        "pointer len {}",
        detail.pointer.len()
    );
    assert!(detail.pointer.ends_with("..."));
    let json = serde_json::to_vec(&report).expect("json report");
    assert!(
        json.len() < 16_000,
        "report unexpectedly large: {}",
        json.len()
    );
    assert_eq!(report.field_changes.field_removed, 1);
}

#[test]
fn compare_many_empty_lines_use_compact_metadata() {
    let input = vec![b'\n'; 10_000];
    let artifacts = make_artifacts(&input, "[]");
    let report = compare_experiment(&artifacts.store, &artifacts.manifest).expect("empty lines");
    assert!(report.byte_identical);
    assert_eq!(report.input_empty_line_count, 10_000);
    assert_eq!(report.output_empty_line_count, 10_000);
    assert_eq!(report.input_record_count, 0);
    assert!(report.framing.empty_line_count_identical);
    assert_eq!(report.record_changes.baseline_records, 0);
    assert_eq!(report.record_changes.derived_records, 0);
    assert_eq!(report.framing.baseline_empty_line_count, 10_000);
    assert_eq!(report.framing.derived_empty_line_count, 10_000);
    assert!(report.first_difference.is_none());
}

#[test]
fn compare_combined_drop_and_reorder_first_difference_is_unknown() {
    let artifacts = make_artifacts(
        b"{\"id\":0}\n{\"id\":1}\n{\"id\":2}\n",
        r#"[
            {"id":"C-0","op":"drop_record","selector":{"kind":"indices","indices":[0]}},
            {"id":"C-1","op":"reorder_records","order":[1,0]}
        ]"#,
    );
    let report =
        compare_experiment(&artifacts.store, &artifacts.manifest).expect("combined attribution");
    let first = report.first_difference.as_ref().expect("first difference");
    assert_eq!(first.kind, "position");
    assert_eq!(first.attribution.status, "unknown");
    assert!(first.attribution.first_responsible_transformation.is_none());
    assert!(
        first
            .attribution
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("multiple transformations")
    );
    assert!(first.attribution.first_observed_divergence.is_some());
}

#[test]
fn compare_rejects_fifo_store_path_without_blocking() {
    let artifacts = make_artifacts(b"{\"s\":\"x\"}\n", "[]");
    let fifo = artifacts.dir.path().join("store.fifo");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo available");
    assert!(status.success());
    let error = compare_experiment(&fifo, &artifacts.manifest).expect_err("fifo rejected");
    assert_eq!(error.exit_code(), 3, "{error}");
    let failure = error.to_failure_report();
    assert_eq!(failure.status, "failed");
    assert!(!failure.verified);
}

#[test]
fn compare_duplicate_after_drop_and_modify_uses_fresh_copy_trace_state() {
    let artifacts = make_artifacts(
        b"{\"s\":\"a\"}\n{\"s\":\"b\"}\n",
        r#"[
            {"id":"D-0","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}},
            {"id":"D-1","op":"drop_record","selector":{"kind":"indices","indices":[0]}},
            {"id":"D-2","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/s","value":"modified"},
            {"id":"D-3","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}
        ]"#,
    );
    let report =
        compare_experiment(&artifacts.store, &artifacts.manifest).expect("copy trace reset");
    assert_eq!(report.record_changes.removed, 1);
    assert_eq!(report.record_changes.duplicated, 2);
    let copy_ordinal_2 = report
        .record_change_details
        .iter()
        .find(|detail| detail.copy_ordinal == Some(2))
        .expect("ordinal 2 detail");
    assert_eq!(
        copy_ordinal_2
            .attribution
            .first_observed_divergence
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("D-3")
    );
    assert_eq!(
        copy_ordinal_2
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("D-3")
    );
    let copy_ordinal_1 = report
        .record_change_details
        .iter()
        .find(|detail| detail.copy_ordinal == Some(1))
        .expect("ordinal 1 detail");
    assert_eq!(
        copy_ordinal_1
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("D-0")
    );
    assert_eq!(
        copy_ordinal_1
            .attribution
            .last_affecting_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("D-2")
    );
    let removed = report
        .record_change_details
        .iter()
        .find(|detail| detail.status == "removed" && detail.copy_ordinal == Some(0))
        .expect("removed original");
    assert_eq!(
        removed
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("D-1")
    );
}

#[test]
fn compare_rejects_self_inconsistent_manifest_before_trace_execution() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let path = artifacts.dir.path().join("self-inconsistent.json");
    let mut value = read_value(&artifacts.manifest);
    // Make the trace pipeline fail if it were executed (target /missing is absent)...
    value["definition"]["transformations"][0]["pointer"] = json!("/missing");
    recompute_definition_hashes(&mut value);
    // ...while also making the manifest self-inconsistent structurally.
    value["steps"][0]["step_index"] = json!(7);
    recompute_manifest_hashes(&mut value);
    write_value(&path, &value);
    let error = compare_experiment(&artifacts.store, &path).expect_err("early gate failure");
    assert_eq!(error.exit_code(), 30, "{error}");
    let failure = error.to_failure_report();
    assert!(
        failure
            .issues
            .iter()
            .any(|issue| issue.code == "STEP_INDEX_MISMATCH"),
        "{:?}",
        failure.issues
    );
    assert!(
        !failure
            .issues
            .iter()
            .any(|issue| issue.code == "TRANSFORM_TARGET_MISSING"),
        "{:?}",
        failure.issues
    );
}

#[test]
fn compare_classifies_offset_timestamp_shift_and_conservative_replace_composition() {
    let offset_shift = make_artifacts(
        b"{\"ts\":\"2024-01-01T01:00:00+01:00\"}\n",
        r#"[{"id":"S-1","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":1000}]"#,
    );
    let report = compare_experiment(&offset_shift.store, &offset_shift.manifest)
        .expect("offset timestamp shift");
    let field = report
        .field_change_details
        .iter()
        .find(|detail| detail.pointer == "/ts")
        .expect("timestamp field detail");
    assert_eq!(field.classification, "timestamp_shifted");
    assert_eq!(
        field
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("S-1")
    );
    assert_eq!(field.attribution.status, "proven");

    let replace_after_truncate = make_artifacts(
        b"{\"s\":\"abcdefgh\"}\n",
        r#"[
            {"id":"C-1","op":"truncate_string","selector":{"kind":"all"},"pointer":"/s","max_bytes":6},
            {"id":"C-2","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"abc"}
        ]"#,
    );
    let report = compare_experiment(
        &replace_after_truncate.store,
        &replace_after_truncate.manifest,
    )
    .expect("replace after truncate");
    let field = report
        .field_change_details
        .iter()
        .find(|detail| detail.pointer == "/s")
        .expect("field detail");
    assert_eq!(field.classification, "value_changed");
    assert_eq!(
        field
            .attribution
            .first_responsible_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("C-2")
    );
    assert_eq!(
        field
            .attribution
            .last_affecting_transformation
            .as_ref()
            .map(|step| step.transform_id.as_str()),
        Some("C-2")
    );
}
