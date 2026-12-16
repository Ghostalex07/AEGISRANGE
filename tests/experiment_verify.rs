use aegisrange::experiment::run_experiment;
use aegisrange::experiment_contract::parse_experiment_definition;
use aegisrange::experiment_manifest::MAX_EXPERIMENT_MANIFEST_BYTES;
use aegisrange::experiment_verify::verify_experiment;
use aegisrange::hashing::{experiment_manifest_hash, experiment_run_id};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::{TempDir, tempdir};

const GOLDEN_MANIFEST: &str = r#"{"canonical_json_contract":"aegis.canonical-json.v1","definition":{"limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":42,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden — á/\"quoted\"\nline","transform_contract":"aegis.transform.v1","transformations":[{"id":"T-1","op":"replace_value","pointer":"/s","selector":{"kind":"all"},"value":"ñ"}]},"definition_hash":"blake3:a047f34fb745f6406aaab71cdfa7ea8f54d92c9e5557b126269f909ad456034e","experiment_id":"exp_1834eaefce77a56c0a24eeab639ecd52","full_source_hash":"blake3:90b8a256cdcd82f2c241e22ecc19133136f1490cf722b44ca95568cd70380a95","ingestion_id":"ing_0123456789abcdef0123456789abcdef","ingestion_state":"complete","input_byte_count":10,"input_empty_line_count":0,"input_evidence_hash":"blake3:90b8a256cdcd82f2c241e22ecc19133136f1490cf722b44ca95568cd70380a95","input_record_count":1,"manifest_contract":"aegis.experiment.manifest.v1","manifest_hash":"blake3:cdb67f46f4372193944bea9d77f58a94bdd1fe399fc83ee9e4d4cd7c2139fc38","output_byte_count":11,"output_empty_line_count":0,"output_record_count":1,"output_stream_hash":"blake3:c46716e9887cee8344b973b2643208eab34a445ebee7fa8b2d96688bc84d5424","run_id":"run_f93f6b1d1284d7f9cb60df4bffb51508","source_contract":"aegis.source.v1","status":"complete","steps":[{"affected_record_count":1,"after_stream_hash":"blake3:c46716e9887cee8344b973b2643208eab34a445ebee7fa8b2d96688bc84d5424","before_stream_hash":"blake3:a0237dac2f838d0c657afbae16b19edeed3cbb090b582142cf36618c11e8363c","op":"replace_value","output_byte_count":11,"output_empty_line_count":0,"output_record_count":1,"step_index":0,"transform_id":"T-1"}],"transform_contract":"aegis.transform.v1","verification_level":"modern_source_verified"}"#;
const GOLDEN_OUTPUT: &[u8] = b"{\"s\":\"\xc3\xb1\"}\n";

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

fn write_definition(dir: &Path, ingestion_id: &str, seed: u64, transformations: &str) -> PathBuf {
    let path = dir.join("experiment.json");
    fs::write(
        &path,
        format!(
            r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Verify test","seed":{seed},"source":{{"ingestion_id":"{ingestion_id}"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":{transformations}}}"#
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
    let definition = write_definition(dir.path(), &id, 42, transformations);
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

fn issue_codes(report: &aegisrange::experiment_verify::ExperimentVerifyReport) -> Vec<&str> {
    report
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect()
}

fn assert_manifest_invalid(manifest_path: &Path, bytes: &[u8], output: &Path) {
    fs::write(manifest_path, bytes).expect("write manifest");
    let error =
        verify_experiment(manifest_path, output, None).expect_err("manifest must be invalid");
    assert_eq!(error.code(), "EXPERIMENT_MANIFEST_INVALID", "{error}");
    assert_eq!(error.exit_code(), 29, "{error}");
}

#[test]
fn golden_manifest_and_output_verify_self_contained() {
    let dir = tempdir().expect("tempdir");
    let manifest = dir.path().join("manifest.json");
    let output = dir.path().join("output.jsonl");
    fs::write(&manifest, GOLDEN_MANIFEST).expect("manifest");
    fs::write(&output, GOLDEN_OUTPUT).expect("output");
    let manifest_before = fs::read(&manifest).expect("manifest bytes");
    let output_before = fs::read(&output).expect("output bytes");
    let report = verify_experiment(&manifest, &output, None).expect("verify");
    assert!(report.verified, "{:?}", report.issues);
    assert_eq!(report.status, "verified");
    assert_eq!(report.scope, "self_contained");
    assert_eq!(report.canonical_format, Some(true));
    assert_eq!(
        report.definition_hash.as_deref(),
        Some("blake3:a047f34fb745f6406aaab71cdfa7ea8f54d92c9e5557b126269f909ad456034e")
    );
    assert_eq!(
        report.experiment_id.as_deref(),
        Some("exp_1834eaefce77a56c0a24eeab639ecd52")
    );
    assert_eq!(
        report.manifest_hash.as_deref(),
        Some("blake3:cdb67f46f4372193944bea9d77f58a94bdd1fe399fc83ee9e4d4cd7c2139fc38")
    );
    assert_eq!(
        report.run_id.as_deref(),
        Some("run_f93f6b1d1284d7f9cb60df4bffb51508")
    );
    assert_eq!(report.output_status.as_deref(), Some("valid"));
    assert_eq!(report.actual_output_byte_count, Some(11));
    assert_eq!(report.actual_output_record_count, Some(1));
    assert_eq!(report.actual_output_empty_line_count, Some(0));
    assert_eq!(
        report.actual_output_stream_hash.as_deref(),
        Some("blake3:c46716e9887cee8344b973b2643208eab34a445ebee7fa8b2d96688bc84d5424")
    );
    assert!(report.steps_consistent);
    assert!(!report.steps_verified);
    assert!(!report.source_evidence_verified);
    assert!(!report.reexecution_verified);
    assert!(report.output_verified);
    assert!(report.issues.is_empty());
    assert!(
        report
            .limitations
            .iter()
            .any(|line| line.contains("--store was not provided"))
    );
    assert_eq!(
        fs::read(&manifest).expect("manifest after"),
        manifest_before
    );
    assert_eq!(fs::read(&output).expect("output after"), output_before);
}

#[test]
fn verify_with_store_and_self_contained_reproducible_and_read_only() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[
            {"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"},
            {"id":"T-2","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}
        ]"#,
    );
    let manifest_before = fs::read(&artifacts.manifest).expect("manifest");
    let output_before = fs::read(&artifacts.output).expect("output");
    let store_before = fs::read(&artifacts.store).expect("store");
    assert_eq!(output_before, b"{\"s\":\"y\"}\n{\"s\":\"y\"}\n");

    let report = verify_experiment(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
    )
    .expect("verify with store");
    assert!(report.verified, "{:?}", report.issues);
    assert_eq!(report.scope, "store_verified");
    assert_eq!(report.canonical_format, Some(true));
    assert_eq!(
        report.ingestion_id.as_deref(),
        Some(artifacts.ingestion_id.as_str())
    );
    assert_eq!(
        report.verification_level.as_deref(),
        Some("modern_source_verified")
    );
    assert!(report.source_evidence_verified);
    assert!(report.steps_verified);
    assert!(report.reexecution_verified);
    assert!(report.output_verified);
    assert_eq!(report.output_status.as_deref(), Some("valid"));
    assert_eq!(report.actual_output_record_count, Some(2));
    assert!(report.issues.is_empty());
    assert_eq!(
        report,
        verify_experiment(
            &artifacts.manifest,
            &artifacts.output,
            Some(&artifacts.store)
        )
        .expect("repeat verify")
    );

    let self_contained = verify_experiment(&artifacts.manifest, &artifacts.output, None)
        .expect("self-contained verify");
    assert!(self_contained.verified, "{:?}", self_contained.issues);
    assert_eq!(self_contained.scope, "self_contained");
    assert!(self_contained.steps_consistent);
    assert!(!self_contained.steps_verified);
    assert!(!self_contained.source_evidence_verified);
    assert!(!self_contained.reexecution_verified);
    assert!(self_contained.output_verified);

    assert_eq!(
        fs::read(&artifacts.manifest).expect("manifest after"),
        manifest_before
    );
    assert_eq!(
        fs::read(&artifacts.output).expect("output after"),
        output_before
    );
    assert_eq!(
        fs::read(&artifacts.store).expect("store after"),
        store_before
    );
}

#[test]
fn verify_preserves_framing_counts_for_crlf_empty_lines_and_final_none() {
    let input = b"{\"a\":1}\r\n\r\n{\"b\":2}";
    let artifacts = make_artifacts(input, "[]");
    assert_eq!(fs::read(&artifacts.output).expect("output"), input);
    let report = verify_experiment(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
    )
    .expect("verify framing");
    assert!(report.verified, "{:?}", report.issues);
    assert_eq!(report.actual_output_byte_count, Some(input.len() as u64));
    assert_eq!(report.actual_output_record_count, Some(2));
    assert_eq!(report.actual_output_empty_line_count, Some(1));
    assert_eq!(report.output_status.as_deref(), Some("valid"));
    let self_contained = verify_experiment(&artifacts.manifest, &artifacts.output, None)
        .expect("self-contained framing");
    assert!(self_contained.verified, "{:?}", self_contained.issues);
    assert_eq!(self_contained.actual_output_record_count, Some(2));
    assert_eq!(self_contained.actual_output_empty_line_count, Some(1));

    // Non-object JSON roots and serde_json-accepted large integers are valid pass-through records.
    let non_objects = b"[1,2]\n\"text\"\n123456789012345678901234567890\nnull\n";
    let non_object_artifacts = make_artifacts(non_objects, "[]");
    let report = verify_experiment(
        &non_object_artifacts.manifest,
        &non_object_artifacts.output,
        Some(&non_object_artifacts.store),
    )
    .expect("non-object records verify");
    assert!(report.verified, "{:?}", report.issues);
    assert_eq!(report.actual_output_record_count, Some(4));
    let report = verify_experiment(
        &non_object_artifacts.manifest,
        &non_object_artifacts.output,
        None,
    )
    .expect("non-object self verify");
    assert!(report.verified, "{:?}", report.issues);
}

#[test]
fn verify_accepts_pretty_manifest_with_canonical_format_false() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let value = read_value(&artifacts.manifest);
    let pretty = serde_json::to_vec_pretty(&value).expect("pretty");
    fs::write(&artifacts.manifest, pretty).expect("write pretty");
    let report = verify_experiment(&artifacts.manifest, &artifacts.output, None)
        .expect("pretty manifest verify");
    assert!(report.verified, "{:?}", report.issues);
    assert_eq!(report.canonical_format, Some(false));
}

#[test]
fn verify_handles_modern_eof_and_legacy_provenance_without_upgrade() {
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
        42,
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let output = dir.path().join("eof.jsonl");
    let manifest = dir.path().join("eof-manifest.json");
    run_experiment(&definition, &store, &output, &manifest).expect("run eof");
    let report = verify_experiment(&manifest, &output, Some(&store)).expect("verify eof");
    assert!(report.verified, "{:?}", report.issues);
    assert_eq!(
        report.ingestion_state.as_deref(),
        Some("in_progress_at_eof")
    );
    assert_eq!(
        report.verification_level.as_deref(),
        Some("modern_source_verified")
    );

    let (legacy_dir, legacy_store, legacy_id) = setup_store(b"{\"s\":\"x\"}\n");
    make_legacy(&legacy_store);
    let legacy_def = write_definition(
        legacy_dir.path(),
        &legacy_id,
        42,
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let legacy_out = legacy_dir.path().join("legacy.jsonl");
    let legacy_manifest = legacy_dir.path().join("legacy-manifest.json");
    run_experiment(&legacy_def, &legacy_store, &legacy_out, &legacy_manifest).expect("run legacy");
    let legacy_report = verify_experiment(&legacy_manifest, &legacy_out, Some(&legacy_store))
        .expect("verify legacy");
    assert!(legacy_report.verified, "{:?}", legacy_report.issues);
    assert_eq!(
        legacy_report.verification_level.as_deref(),
        Some("legacy_migrated_internal_only")
    );
    assert_eq!(legacy_report.source_contract, None);
    assert_eq!(legacy_report.full_source_hash, None);
    assert!(!legacy_report.source_evidence_verified);
    assert!(legacy_report.steps_verified);
    assert!(
        legacy_report
            .limitations
            .iter()
            .any(|line| line.contains("legacy_migrated_internal_only"))
    );
    let legacy_self = verify_experiment(&legacy_manifest, &legacy_out, None).expect("legacy self");
    assert!(legacy_self.verified, "{:?}", legacy_self.issues);
    assert_eq!(
        legacy_self.verification_level.as_deref(),
        Some("legacy_migrated_internal_only")
    );

    // Modern manifest against legacy store must fail verification, never downgrade/upgrade.
    let (modern_dir, modern_store, modern_id) = setup_store(b"{\"s\":\"x\"}\n");
    let modern_def = write_definition(
        modern_dir.path(),
        &modern_id,
        42,
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let modern_out = modern_dir.path().join("modern.jsonl");
    let modern_manifest = modern_dir.path().join("modern-manifest.json");
    run_experiment(&modern_def, &modern_store, &modern_out, &modern_manifest).expect("run modern");
    make_legacy(&modern_store);
    let mismatch = verify_experiment(&modern_manifest, &modern_out, Some(&modern_store))
        .expect("mismatch report");
    assert!(!mismatch.verified);
    assert!(issue_codes(&mismatch).contains(&"VERIFICATION_LEVEL_MISMATCH"));
    assert!(issue_codes(&mismatch).contains(&"FULL_SOURCE_HASH_MISMATCH"));
}

#[test]
fn verify_rejects_corrupt_incompatible_orphan_unmigrated_and_missing_store() {
    let reference = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );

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
        .expect("tamper payload");
    }
    let error = verify_experiment(&corrupt.manifest, &corrupt.output, Some(&corrupt.store))
        .expect_err("corrupt store");
    assert_eq!(error.code(), "EVIDENCE_CORRUPT");
    assert_eq!(error.exit_code(), 13);

    let orphan = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    {
        let conn = Connection::open(&orphan.store).expect("sqlite");
        conn.execute("PRAGMA foreign_keys = OFF", []).expect("off");
        conn.execute(
            "INSERT INTO records(
                ingestion_id, record_index, line_number, payload_start, payload_len, payload_end,
                terminator, terminator_len, next_offset, payload, payload_hash, record_hash,
                validation_status, issue_code, issue_message
             ) VALUES ('ing_orphan', 0, 1, 0, 2, 2, 'LF', 1, 3, X'7b7d', 'h1', 'h2', 'valid', NULL, NULL)",
            [],
        )
        .expect("insert orphan");
    }
    let error = verify_experiment(&orphan.manifest, &orphan.output, Some(&orphan.store))
        .expect_err("orphan store");
    assert_eq!(error.exit_code(), 14);

    let incompatible_dir = tempdir().expect("tempdir");
    let incompatible_store = incompatible_dir.path().join("incompatible.db");
    Store::init(&incompatible_store).expect("init");
    {
        let conn = Connection::open(&incompatible_store).expect("sqlite");
        conn.execute(
            "UPDATE schema_meta SET schema_version = 'aegis.store/v999'",
            [],
        )
        .expect("version");
    }
    let error = verify_experiment(
        &reference.manifest,
        &reference.output,
        Some(&incompatible_store),
    )
    .expect_err("incompatible store");
    assert_eq!(error.code(), "STORE_INCOMPATIBLE_VERSION");
    assert_eq!(error.exit_code(), 12);

    let (missing_dir, missing_store, _missing_id) = setup_store(b"{\"s\":\"x\"}\n");
    let _ = missing_dir;
    // Empty initialized store lacks the referenced ingestion.
    let empty_dir = tempdir().expect("tempdir");
    let empty_store = empty_dir.path().join("empty.db");
    Store::init(&empty_store).expect("init empty");
    let error = verify_experiment(&reference.manifest, &reference.output, Some(&empty_store))
        .expect_err("missing ingestion");
    assert_eq!(error.code(), "INGESTION_NOT_FOUND");
    assert_eq!(error.exit_code(), 22);

    let legacy_dir = tempdir().expect("tempdir");
    let legacy_root = legacy_dir.path().join("root");
    fs::create_dir_all(&legacy_root).expect("root");
    fs::write(legacy_root.join("data.jsonl"), b"{\"s\":\"x\"}\n").expect("data");
    let legacy_store = legacy_dir.path().join("store.db");
    let store = Store::init(&legacy_store).expect("init");
    let dataset_root = DatasetRoot::open(&legacy_root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("ingest");
    assert_eq!(outcome.ingestion_id, reference.ingestion_id);
    {
        let conn = Connection::open(&legacy_store).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("unmigrated legacy");
    }
    let error = verify_experiment(&reference.manifest, &reference.output, Some(&legacy_store))
        .expect_err("unmigrated legacy");
    assert_eq!(error.code(), "STORE_MIGRATION_REQUIRED");
    assert_eq!(error.exit_code(), 21);

    // Failed ingestion with the same path/config shares the ingestion id and is ineligible.
    let failed_dir = tempdir().expect("tempdir");
    let failed_root = failed_dir.path().join("root");
    fs::create_dir_all(&failed_root).expect("root");
    fs::write(failed_root.join("data.jsonl"), b"{\"x\":\"\xff\"}\n").expect("invalid data");
    let failed_store = failed_dir.path().join("store.db");
    let store = Store::init(&failed_store).expect("init");
    let dataset_root = DatasetRoot::open(&failed_root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("failed ingest");
    assert_eq!(outcome.ingestion_id, reference.ingestion_id);
    let error = verify_experiment(&reference.manifest, &reference.output, Some(&failed_store))
        .expect_err("failed ingestion");
    assert_eq!(error.code(), "INGESTION_NOT_COMPLETE");
    assert_eq!(error.exit_code(), 23);

    // Store state changed after manifest creation: verification binding fails (30 report).
    let changed = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    {
        let conn = Connection::open(&changed.store).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status='in_progress', complete=0 WHERE ingestion_id=?1",
            [changed.ingestion_id.as_str()],
        )
        .expect("set in progress");
    }
    let report = verify_experiment(&changed.manifest, &changed.output, Some(&changed.store))
        .expect("binding report");
    assert!(!report.verified);
    assert!(issue_codes(&report).contains(&"INGESTION_STATE_MISMATCH"));
    let _ = missing_store;
}

#[test]
fn verify_detects_manifest_structural_errors_as_exit_29() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let valid = fs::read_to_string(&artifacts.manifest).expect("manifest text");
    let invalid_manifest = artifacts.dir.path().join("invalid-manifest.json");

    assert_manifest_invalid(
        &invalid_manifest,
        &valid.as_bytes()[..valid.len() - 10],
        &artifacts.output,
    );
    let duplicate = format!("{{\"status\":\"complete\",{}", &valid[1..]);
    assert_manifest_invalid(&invalid_manifest, duplicate.as_bytes(), &artifacts.output);
    let unknown = format!("{{\"extra\":1,{}", &valid[1..]);
    assert_manifest_invalid(&invalid_manifest, unknown.as_bytes(), &artifacts.output);
    let deep = format!("{}{}", "[".repeat(130), "]".repeat(130));
    assert_manifest_invalid(&invalid_manifest, deep.as_bytes(), &artifacts.output);
    let mut oversized = valid.clone().into_bytes();
    oversized.resize(MAX_EXPERIMENT_MANIFEST_BYTES + 1, b' ');
    assert_manifest_invalid(&invalid_manifest, &oversized, &artifacts.output);

    for mutation in [
        |value: &mut Value| value["input_byte_count"] = json!("10"),
        |value: &mut Value| value["input_byte_count"] = json!(1.5),
        |value: &mut Value| value["input_record_count"] = json!(-1),
        |value: &mut Value| value["definition"] = json!({}),
        |value: &mut Value| value["full_source_hash"] = Value::Null,
        |value: &mut Value| {
            value["verification_level"] = json!("legacy_migrated_internal_only");
        },
        |value: &mut Value| {
            value["verification_level"] = json!("legacy_migrated_internal_only");
            value["ingestion_state"] = json!("in_progress_at_eof");
            value["source_contract"] = Value::Null;
            value["full_source_hash"] = Value::Null;
        },
        |value: &mut Value| value["manifest_hash"] = json!("blake3:abc"),
        |value: &mut Value| value["manifest_contract"] = json!("aegis.experiment.manifest.v999"),
        |value: &mut Value| value["status"] = json!("incomplete"),
        |value: &mut Value| {
            value["steps"] = Value::Array((0..65).map(|_| json!({})).collect());
        },
    ] {
        let mut value = read_value(&artifacts.manifest);
        mutation(&mut value);
        write_value(&invalid_manifest, &value);
        let error = verify_experiment(&invalid_manifest, &artifacts.output, None)
            .expect_err("mutated manifest must be invalid");
        assert_eq!(error.code(), "EXPERIMENT_MANIFEST_INVALID", "{error}");
        assert_eq!(error.exit_code(), 29, "{error}");
    }
}

#[test]
fn verify_detects_identity_hash_steps_and_counter_tampering() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[
            {"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"},
            {"id":"T-2","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}
        ]"#,
    );
    let path = artifacts.dir.path().join("tampered.json");

    for (code, mutate) in [
        (
            "DEFINITION_HASH_MISMATCH",
            Box::new(|value: &mut Value| {
                value["definition_hash"] = json!(
                    "blake3:0000000000000000000000000000000000000000000000000000000000000000"
                );
            }) as Box<dyn Fn(&mut Value)>,
        ),
        (
            "EXPERIMENT_ID_MISMATCH",
            Box::new(|value: &mut Value| {
                value["experiment_id"] = json!("exp_00000000000000000000000000000000");
            }),
        ),
        (
            "MANIFEST_HASH_MISMATCH",
            Box::new(|value: &mut Value| {
                value["manifest_hash"] = json!(
                    "blake3:0000000000000000000000000000000000000000000000000000000000000000"
                );
            }),
        ),
        (
            "RUN_ID_MISMATCH",
            Box::new(|value: &mut Value| {
                value["run_id"] = json!("run_00000000000000000000000000000000");
            }),
        ),
    ] {
        let mut value = read_value(&artifacts.manifest);
        mutate(&mut value);
        write_value(&path, &value);
        let report = verify_experiment(&path, &artifacts.output, None).expect("verify report");
        assert!(!report.verified, "{code}");
        assert!(
            issue_codes(&report).contains(&code),
            "{code}: {:?}",
            report.issues
        );
    }

    let mut reordered = read_value(&artifacts.manifest);
    let steps = reordered["steps"].as_array_mut().expect("steps");
    steps.swap(0, 1);
    recompute_manifest_hashes(&mut reordered);
    write_value(&path, &reordered);
    let report = verify_experiment(&path, &artifacts.output, None).expect("reorder report");
    assert!(!report.verified);
    let codes = issue_codes(&report);
    assert!(
        codes.contains(&"STEP_INDEX_MISMATCH") || codes.contains(&"STEP_TRANSFORM_MISMATCH"),
        "{codes:?}"
    );

    let mut output_hash_wrong = read_value(&artifacts.manifest);
    let wrong = json!("blake3:0000000000000000000000000000000000000000000000000000000000000000");
    output_hash_wrong["output_stream_hash"] = wrong.clone();
    if let Some(last) = output_hash_wrong["steps"]
        .as_array_mut()
        .and_then(|steps| steps.last_mut())
    {
        last["after_stream_hash"] = wrong;
    }
    recompute_manifest_hashes(&mut output_hash_wrong);
    write_value(&path, &output_hash_wrong);
    let report = verify_experiment(&path, &artifacts.output, None).expect("output hash report");
    assert!(!report.verified);
    assert!(issue_codes(&report).contains(&"OUTPUT_HASH_MISMATCH"));

    let mut counter_wrong = read_value(&artifacts.manifest);
    let declared = counter_wrong["output_record_count"]
        .as_u64()
        .expect("count")
        + 1;
    counter_wrong["output_record_count"] = json!(declared);
    if let Some(last) = counter_wrong["steps"]
        .as_array_mut()
        .and_then(|steps| steps.last_mut())
    {
        last["output_record_count"] = json!(declared);
    }
    recompute_manifest_hashes(&mut counter_wrong);
    write_value(&path, &counter_wrong);
    let report = verify_experiment(&path, &artifacts.output, None).expect("counter report");
    assert!(!report.verified);
    let codes = issue_codes(&report);
    assert!(
        codes.contains(&"OUTPUT_RECORD_COUNT_MISMATCH") || codes.contains(&"STEP_OUTPUT_MISMATCH"),
        "{codes:?}"
    );

    let mut intermediate_empty = read_value(&artifacts.manifest);
    intermediate_empty["steps"][0]["output_empty_line_count"] = json!(1);
    recompute_manifest_hashes(&mut intermediate_empty);
    write_value(&path, &intermediate_empty);
    let report = verify_experiment(&path, &artifacts.output, None).expect("empty-line step");
    assert!(!report.verified);
    assert!(issue_codes(&report).contains(&"STEP_EMPTY_LINE_INVARIANT_MISMATCH"));

    let zero_step = make_artifacts(b"{\"s\":\"x\"}\n", "[]");
    let zero_path = zero_step.dir.path().join("zero-tampered.json");
    let mut zero_value = read_value(&zero_step.manifest);
    zero_value["output_record_count"] = json!(2);
    recompute_manifest_hashes(&mut zero_value);
    write_value(&zero_path, &zero_value);
    let report = verify_experiment(&zero_path, &zero_step.output, None).expect("zero-step report");
    assert!(!report.verified);
    assert!(issue_codes(&report).contains(&"ZERO_STEP_COUNT_MISMATCH"));
}

#[test]
fn verify_detects_seed_and_parameter_changes_with_store_reexecution() {
    let records: String = (0..8)
        .map(|index| format!("{{\"s\":\"{index}\"}}\n"))
        .collect();
    let seed_artifacts = make_artifacts(
        records.as_bytes(),
        r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"sample","count":3}}]"#,
    );
    let seed_path = seed_artifacts.dir.path().join("seed-tampered.json");
    let mut seed_value = read_value(&seed_artifacts.manifest);
    seed_value["definition"]["seed"] = json!(7);
    recompute_definition_hashes(&mut seed_value);
    write_value(&seed_path, &seed_value);
    let report = verify_experiment(
        &seed_path,
        &seed_artifacts.output,
        Some(&seed_artifacts.store),
    )
    .expect("seed report");
    assert!(!report.verified);
    let codes = issue_codes(&report);
    assert!(
        codes.contains(&"STEP_SUMMARY_MISMATCH")
            || codes.contains(&"OUTPUT_MISMATCH")
            || codes.contains(&"OUTPUT_STREAM_HASH_MISMATCH"),
        "{codes:?}"
    );

    let param_artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let param_path = param_artifacts.dir.path().join("param-tampered.json");
    let mut param_value = read_value(&param_artifacts.manifest);
    param_value["definition"]["transformations"][0]["value"] = json!("z");
    recompute_definition_hashes(&mut param_value);
    write_value(&param_path, &param_value);
    let report = verify_experiment(
        &param_path,
        &param_artifacts.output,
        Some(&param_artifacts.store),
    )
    .expect("param report");
    assert!(!report.verified);
    let codes = issue_codes(&report);
    assert!(
        codes.contains(&"STEP_SUMMARY_MISMATCH") || codes.contains(&"OUTPUT_MISMATCH"),
        "{codes:?}"
    );
}

#[test]
fn verify_output_modified_truncated_extended_invalid_missing_and_nonregular() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let original = fs::read(&artifacts.output).expect("output bytes");

    fs::write(&artifacts.output, b"{\"s\":\"z\"}\n").expect("modified");
    let before = fs::read(&artifacts.output).expect("modified bytes");
    let report = verify_experiment(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
    )
    .expect("modified report");
    assert!(!report.verified);
    assert_eq!(report.output_status.as_deref(), Some("modified"));
    assert!(issue_codes(&report).contains(&"OUTPUT_HASH_MISMATCH"));
    assert!(issue_codes(&report).contains(&"OUTPUT_MISMATCH"));
    assert!(report.output_first_difference_offset.is_some());
    assert_eq!(fs::read(&artifacts.output).expect("unchanged"), before);

    fs::write(&artifacts.output, &original[..original.len() - 1]).expect("truncated");
    let report = verify_experiment(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
    )
    .expect("truncated report");
    assert!(!report.verified);
    assert_eq!(report.output_status.as_deref(), Some("truncated"));
    assert!(issue_codes(&report).contains(&"OUTPUT_SIZE_MISMATCH"));
    assert_eq!(
        report.output_first_difference_offset,
        Some((original.len() - 1) as u64)
    );
    assert_eq!(report.output_expected_byte, Some(b'\n'));
    assert_eq!(report.output_actual_byte, None);

    let mut extended = original.clone();
    extended.push(b'\n');
    fs::write(&artifacts.output, &extended).expect("extended");
    let report = verify_experiment(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
    )
    .expect("extended report");
    assert!(!report.verified);
    assert_eq!(report.output_status.as_deref(), Some("extended"));
    assert_eq!(
        report.output_first_difference_offset,
        Some(original.len() as u64)
    );
    assert_eq!(report.output_expected_byte, None);
    assert_eq!(report.output_actual_byte, Some(b'\n'));

    fs::write(&artifacts.output, b"not-json!\n").expect("invalid json");
    let report = verify_experiment(&artifacts.manifest, &artifacts.output, None)
        .expect("invalid output report");
    assert!(!report.verified);
    assert_eq!(report.output_status.as_deref(), Some("invalid"));
    assert!(issue_codes(&report).contains(&"OUTPUT_RECORD_JSON_INVALID"));

    fs::write(&artifacts.output, b"{\"s\":\"y\"}\r").expect("invalid framing");
    let report = verify_experiment(&artifacts.manifest, &artifacts.output, None)
        .expect("invalid framing report");
    assert!(!report.verified);
    assert_eq!(report.output_status.as_deref(), Some("invalid"));
    assert!(issue_codes(&report).contains(&"OUTPUT_FRAMING_INVALID"));

    fs::remove_file(&artifacts.output).expect("remove output");
    let error = verify_experiment(&artifacts.manifest, &artifacts.output, None)
        .expect_err("missing output");
    assert_eq!(error.code(), "OUTPUT_ACCESS_ERROR");
    assert_eq!(error.exit_code(), 3);
    let error_report = error.to_report(false);
    assert_eq!(error_report.output_status.as_deref(), Some("missing"));
    assert!(issue_codes(&error_report).contains(&"OUTPUT_ACCESS_ERROR"));

    fs::create_dir(&artifacts.output).expect("output directory");
    let error = verify_experiment(&artifacts.manifest, &artifacts.output, None)
        .expect_err("directory output");
    assert_eq!(error.exit_code(), 3);
    assert_eq!(
        error.to_report(false).output_status.as_deref(),
        Some("not_regular")
    );

    #[cfg(unix)]
    {
        let error = verify_experiment(&artifacts.manifest, Path::new("/dev/null"), None)
            .expect_err("special output");
        assert_eq!(error.exit_code(), 3);
        assert_eq!(
            error.to_report(false).output_status.as_deref(),
            Some("not_regular")
        );
    }
}

#[test]
fn verify_path_conflicts_symlinks_and_hardlinks() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let error = verify_experiment(&artifacts.manifest, &artifacts.manifest, None)
        .expect_err("same manifest/output");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
    assert_eq!(error.exit_code(), 3);

    let error = verify_experiment(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.manifest),
    )
    .expect_err("store path aliases manifest");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
    assert_eq!(error.exit_code(), 3);

    let mut sidecar = artifacts.store.as_os_str().to_os_string();
    sidecar.push("-wal");
    let sidecar = PathBuf::from(sidecar);
    let error = verify_experiment(&artifacts.manifest, &sidecar, Some(&artifacts.store))
        .expect_err("output aliases SQLite sidecar");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");

    #[cfg(unix)]
    {
        let real_output = artifacts.dir.path().join("real-output.jsonl");
        fs::rename(&artifacts.output, &real_output).expect("rename");
        std::os::unix::fs::symlink(&real_output, &artifacts.output).expect("output symlink");
        let report = verify_experiment(&artifacts.manifest, &artifacts.output, None)
            .expect("symlink to regular output");
        assert!(report.verified, "{:?}", report.issues);
        assert_eq!(
            fs::read(&artifacts.output).expect("read through symlink"),
            fs::read(&real_output).expect("real output")
        );

        let hardlink = artifacts.dir.path().join("hardlink-output.jsonl");
        fs::hard_link(&artifacts.output, &hardlink).expect("hardlink");
        let error =
            verify_experiment(&hardlink, &artifacts.output, None).expect_err("hardlink alias");
        assert_eq!(error.code(), "OUTPUT_CONFLICT");

        let dangling = artifacts.dir.path().join("dangling.jsonl");
        std::os::unix::fs::symlink(artifacts.dir.path().join("missing"), &dangling)
            .expect("dangling symlink");
        let error = verify_experiment(&artifacts.manifest, &dangling, None)
            .expect_err("dangling output symlink");
        assert_eq!(error.exit_code(), 3);
        assert_eq!(
            error.to_report(false).output_status.as_deref(),
            Some("missing")
        );
    }
}
