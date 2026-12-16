use aegisrange::experiment::{execute_experiment_definition_to_writer, run_experiment};
use aegisrange::hashing::{experiment_stream_hash, source_hash};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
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

fn setup_partial_store() -> (TempDir, PathBuf, String) {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial dataset");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init store");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(
            &mut file,
            size,
            "data.jsonl",
            JsonlLimits {
                max_record_bytes: 4,
                ..JsonlLimits::default()
            },
        )
        .expect("partial ingest");
    (dir, store_path, outcome.ingestion_id)
}

fn make_legacy(store_path: &Path) {
    let conn = Connection::open(store_path).expect("sqlite");
    conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
        .expect("legacy schema");
    drop(conn);
    Store::migrate(store_path).expect("migrate");
}

fn definition_text(ingestion_id: &str, transformations: &str) -> String {
    format!(
        r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Run API test","seed":42,"source":{{"ingestion_id":"{ingestion_id}"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":{transformations}}}"#
    )
}

fn write_definition(dir: &Path, ingestion_id: &str, transformations: &str) -> PathBuf {
    let path = dir.join("experiment.json");
    fs::write(&path, definition_text(ingestion_id, transformations)).expect("write definition");
    path
}

fn no_experiment_temp_files(dir: &Path) {
    for entry in fs::read_dir(dir).expect("read dir") {
        let name = entry.expect("entry").file_name();
        let text = name.to_string_lossy();
        assert!(
            !text.contains(".aegis-tmp") && !text.contains(".aegis-spool"),
            "temporary artifact remains: {text}"
        );
    }
}

#[test]
fn run_publishes_output_manifest_report_read_only_and_reproducibly() {
    let input = b"{\"event\":\"a\",\"keep\":1}\r\n\r\n{\"event\":\"b\",\"keep\":2}\n{\"event\":\"c\",\"keep\":3}";
    let (dir, store_path, ingestion_id) = setup_store(input);
    let transformations = r#"[
        {"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/event","value":"masked"},
        {"id":"T-2","op":"duplicate_record","selector":{"kind":"indices","indices":[1]}}
    ]"#;
    let definition_path = write_definition(dir.path(), &ingestion_id, transformations);
    let output_path = dir.path().join("derived.jsonl");
    let manifest_path = dir.path().join("run-manifest.json");
    let store_before = fs::read(&store_path).expect("store bytes");
    let report = run_experiment(&definition_path, &store_path, &output_path, &manifest_path)
        .expect("run succeeds");

    let expected_output = b"{\"event\":\"masked\",\"keep\":1}\r\n\r\n{\"event\":\"masked\",\"keep\":2}\n{\"event\":\"masked\",\"keep\":2}\n{\"event\":\"masked\",\"keep\":3}";
    assert_eq!(fs::read(&output_path).expect("output"), expected_output);
    assert_eq!(
        fs::read(&store_path).expect("store bytes after"),
        store_before
    );
    assert_eq!(report.status, "complete");
    assert_eq!(report.ingestion_id, ingestion_id);
    assert_eq!(report.ingestion_state, "complete");
    assert_eq!(report.verification_level, "modern_source_verified");
    assert_eq!(report.source_contract.as_deref(), Some("aegis.source.v1"));
    assert_eq!(
        report.full_source_hash.as_deref(),
        Some(report.input_evidence_hash.as_str())
    );
    assert_eq!(report.input_evidence_hash, source_hash(input));
    assert_eq!(report.input_byte_count, input.len() as u64);
    assert_eq!(report.input_record_count, 3);
    assert_eq!(report.input_empty_line_count, 1);
    assert_eq!(
        report.output_stream_hash,
        experiment_stream_hash(expected_output)
    );
    assert_eq!(report.output_byte_count, expected_output.len() as u64);
    assert_eq!(report.output_record_count, 4);
    assert_eq!(report.output_empty_line_count, 1);
    assert_eq!(report.transformation_count, 2);
    assert!(report.manifest_hash.starts_with("blake3:"));
    assert!(report.run_id.starts_with("run_"));
    assert_eq!(report.run_id.len(), 36);

    let manifest_bytes = fs::read(&manifest_path).expect("manifest bytes");
    assert!(!manifest_bytes.is_empty());
    assert_ne!(manifest_bytes.last(), Some(&b'\n'));
    let manifest_json: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).expect("manifest json");
    assert_eq!(
        manifest_json["manifest_contract"],
        "aegis.experiment.manifest.v1"
    );
    assert_eq!(manifest_json["status"], "complete");
    assert_eq!(manifest_json["manifest_hash"], report.manifest_hash);
    assert_eq!(manifest_json["run_id"], report.run_id);
    assert_eq!(
        manifest_json["input_evidence_hash"],
        report.input_evidence_hash
    );
    assert_eq!(
        manifest_json["output_stream_hash"],
        report.output_stream_hash
    );
    assert_eq!(
        manifest_json["full_source_hash"],
        report.full_source_hash.as_deref().unwrap()
    );
    let steps = manifest_json["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["step_index"], 0);
    assert_eq!(steps[0]["transform_id"], "T-1");
    assert_eq!(steps[0]["op"], "replace_value");
    assert_eq!(steps[0]["affected_record_count"], 3);
    assert_eq!(steps[0]["output_record_count"], 3);
    assert_eq!(steps[1]["step_index"], 1);
    assert_eq!(steps[1]["transform_id"], "T-2");
    assert_eq!(steps[1]["op"], "duplicate_record");
    assert_eq!(steps[1]["affected_record_count"], 1);
    assert_eq!(steps[1]["output_record_count"], 4);
    assert_eq!(
        steps[0]["after_stream_hash"],
        steps[1]["before_stream_hash"]
    );
    assert_eq!(steps[1]["after_stream_hash"], report.output_stream_hash);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&output_path, &manifest_path] {
            let mode = fs::metadata(path).expect("metadata").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "published artifact should be restrictive");
        }
    }

    // Programmatic execution to a caller writer matches published files/report.
    let definition = aegisrange::experiment_contract::validate_experiment_file(&definition_path)
        .expect("valid definition");
    let mut direct_output = Vec::new();
    let execution = execute_experiment_definition_to_writer(
        &store_path,
        &definition,
        dir.path(),
        &mut direct_output,
    )
    .expect("direct execution");
    assert_eq!(direct_output, expected_output);
    assert_eq!(
        execution
            .manifest
            .canonical_bytes()
            .expect("manifest bytes"),
        manifest_bytes
    );
    assert_eq!(execution.report, report);

    // Reproducible second run with distinct targets, read-only store.
    let mut permissions = fs::metadata(&store_path).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&store_path, permissions).expect("read-only store");
    let output2 = dir.path().join("derived2.jsonl");
    let manifest2 = dir.path().join("manifest2.json");
    let report2 =
        run_experiment(&definition_path, &store_path, &output2, &manifest2).expect("second run");
    assert_eq!(report2, report);
    assert_eq!(fs::read(&output2).expect("output2"), expected_output);
    assert_eq!(fs::read(&manifest2).expect("manifest2"), manifest_bytes);
    assert_eq!(
        fs::read(&store_path).expect("store bytes after second"),
        store_before
    );
    no_experiment_temp_files(dir.path());
}

#[test]
fn run_supports_modern_eof_in_progress_and_migrated_legacy_manifest_levels() {
    let input = b"{\"a\":1}\r\n\n";
    let (dir, store_path, ingestion_id) = setup_store(input);
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status='in_progress', complete=0 WHERE ingestion_id=?1",
            [ingestion_id.as_str()],
        )
        .expect("set in progress");
    }
    let definition_path = write_definition(dir.path(), &ingestion_id, "[]");
    let output = dir.path().join("eof.jsonl");
    let manifest = dir.path().join("eof-manifest.json");
    let report =
        run_experiment(&definition_path, &store_path, &output, &manifest).expect("modern EOF run");
    assert_eq!(report.ingestion_state, "in_progress_at_eof");
    assert_eq!(report.verification_level, "modern_source_verified");
    assert_eq!(report.source_contract.as_deref(), Some("aegis.source.v1"));
    assert_eq!(
        report.full_source_hash.as_deref(),
        Some(report.input_evidence_hash.as_str())
    );
    let manifest_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).expect("manifest")).expect("json");
    assert_eq!(manifest_json["ingestion_state"], "in_progress_at_eof");
    assert_eq!(
        manifest_json["verification_level"],
        "modern_source_verified"
    );
    assert_eq!(manifest_json["output_record_count"], 1);
    assert_eq!(manifest_json["output_empty_line_count"], 1);

    let (legacy_dir, legacy_store, legacy_id) = setup_store(input);
    make_legacy(&legacy_store);
    let legacy_def = write_definition(legacy_dir.path(), &legacy_id, "[]");
    let legacy_output = legacy_dir.path().join("legacy.jsonl");
    let legacy_manifest = legacy_dir.path().join("legacy-manifest.json");
    let legacy_report =
        run_experiment(&legacy_def, &legacy_store, &legacy_output, &legacy_manifest)
            .expect("legacy run");
    assert_eq!(legacy_report.ingestion_state, "complete");
    assert_eq!(
        legacy_report.verification_level,
        "legacy_migrated_internal_only"
    );
    assert_eq!(legacy_report.source_contract, None);
    assert_eq!(legacy_report.full_source_hash, None);
    assert!(legacy_report.input_evidence_hash.starts_with("blake3:"));
    let legacy_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&legacy_manifest).expect("manifest")).expect("json");
    assert_eq!(legacy_json["source_contract"], serde_json::Value::Null);
    assert_eq!(legacy_json["full_source_hash"], serde_json::Value::Null);
    assert_eq!(
        legacy_json["verification_level"],
        "legacy_migrated_internal_only"
    );

    // Legacy in-progress is not eligible.
    let (partial_legacy_dir, partial_legacy_store, partial_legacy_id) = setup_store(input);
    {
        let conn = Connection::open(&partial_legacy_store).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status='in_progress', complete=0 WHERE ingestion_id=?1",
            [partial_legacy_id.as_str()],
        )
        .expect("set in progress");
    }
    make_legacy(&partial_legacy_store);
    let def = write_definition(partial_legacy_dir.path(), &partial_legacy_id, "[]");
    let output = partial_legacy_dir.path().join("out.jsonl");
    let manifest = partial_legacy_dir.path().join("manifest.json");
    let error = run_experiment(&def, &partial_legacy_store, &output, &manifest)
        .expect_err("legacy in progress rejected");
    assert_eq!(error.code(), "INGESTION_NOT_COMPLETE");
    assert_eq!(error.exit_code(), 23);
    assert!(!output.exists());
    assert!(!manifest.exists());
    no_experiment_temp_files(partial_legacy_dir.path());
}

#[test]
fn run_rejects_ineligible_corrupt_and_transformation_failures_without_targets() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");

    let missing_def = write_definition(dir.path(), "ing_ffffffffffffffffffffffffffffffff", "[]");
    let output = dir.path().join("missing.jsonl");
    let manifest = dir.path().join("missing-manifest.json");
    let error =
        run_experiment(&missing_def, &store, &output, &manifest).expect_err("missing ingestion");
    assert_eq!(error.code(), "INGESTION_NOT_FOUND");
    assert_eq!(error.exit_code(), 22);
    assert!(!output.exists() && !manifest.exists());
    no_experiment_temp_files(dir.path());

    let transform_def = write_definition(
        dir.path(),
        &id,
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/missing"}]"#,
    );
    let transform_out = dir.path().join("transform.jsonl");
    let transform_manifest = dir.path().join("transform-manifest.json");
    let error = run_experiment(&transform_def, &store, &transform_out, &transform_manifest)
        .expect_err("transform failure");
    assert_eq!(error.code(), "TRANSFORM_TARGET_MISSING");
    assert_eq!(error.exit_code(), 28);
    assert!(!transform_out.exists() && !transform_manifest.exists());
    no_experiment_temp_files(dir.path());

    let invalid_def = dir.path().join("invalid.json");
    fs::write(&invalid_def, b"{}").expect("invalid definition");
    let invalid_out = dir.path().join("invalid.jsonl");
    let invalid_manifest = dir.path().join("invalid-manifest.json");
    let error = run_experiment(&invalid_def, &store, &invalid_out, &invalid_manifest)
        .expect_err("invalid definition");
    assert_eq!(error.exit_code(), 27);
    assert!(!invalid_out.exists() && !invalid_manifest.exists());
    no_experiment_temp_files(dir.path());

    let (corrupt_dir, corrupt_store, corrupt_id) = setup_store(b"{\"a\":1}\n");
    let conn = Connection::open(&corrupt_store).expect("sqlite");
    conn.execute(
        "UPDATE records SET payload=X'7b2261223a327d' WHERE ingestion_id=?1",
        [corrupt_id.as_str()],
    )
    .expect("tamper payload same length");
    drop(conn);
    let corrupt_def = write_definition(corrupt_dir.path(), &corrupt_id, "[]");
    let corrupt_out = corrupt_dir.path().join("corrupt.jsonl");
    let corrupt_manifest = corrupt_dir.path().join("corrupt-manifest.json");
    let error = run_experiment(
        &corrupt_def,
        &corrupt_store,
        &corrupt_out,
        &corrupt_manifest,
    )
    .expect_err("corrupt evidence");
    assert_eq!(error.code(), "EVIDENCE_CORRUPT");
    assert_eq!(error.exit_code(), 13);
    assert!(!corrupt_out.exists() && !corrupt_manifest.exists());
    no_experiment_temp_files(corrupt_dir.path());

    let (partial_dir, partial_store, partial_id) = setup_partial_store();
    let partial_def = write_definition(partial_dir.path(), &partial_id, "[]");
    let partial_out = partial_dir.path().join("partial.jsonl");
    let partial_manifest = partial_dir.path().join("partial-manifest.json");
    let error = run_experiment(
        &partial_def,
        &partial_store,
        &partial_out,
        &partial_manifest,
    )
    .expect_err("partial evidence");
    assert_eq!(error.code(), "INGESTION_NOT_COMPLETE");
    assert_eq!(error.exit_code(), 23);
    assert!(!partial_out.exists() && !partial_manifest.exists());
    no_experiment_temp_files(partial_dir.path());
}

#[test]
fn run_rejects_foreign_targets_symlinks_and_aliases_without_mutation() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let definition_path = write_definition(dir.path(), &id, "[]");
    let store_before = fs::read(&store).expect("store");
    let definition_before = fs::read(&definition_path).expect("definition");

    let output = dir.path().join("foreign-output.jsonl");
    let manifest = dir.path().join("manifest.json");
    fs::write(&output, b"foreign-output").expect("foreign output");
    let error =
        run_experiment(&definition_path, &store, &output, &manifest).expect_err("existing output");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
    assert_eq!(error.exit_code(), 3);
    assert_eq!(fs::read(&output).expect("output"), b"foreign-output");
    assert!(!manifest.exists());
    fs::remove_file(&output).expect("remove foreign output");

    fs::write(&manifest, b"foreign-manifest").expect("foreign manifest");
    let error = run_experiment(&definition_path, &store, &output, &manifest)
        .expect_err("existing manifest");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
    assert_eq!(error.exit_code(), 3);
    assert_eq!(fs::read(&manifest).expect("manifest"), b"foreign-manifest");
    assert!(!output.exists());
    fs::remove_file(&manifest).expect("remove foreign manifest");

    let error = run_experiment(&definition_path, &store, &output, &output)
        .expect_err("same output and manifest");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
    assert!(!output.exists());

    let error = run_experiment(&definition_path, &store, &definition_path, &manifest)
        .expect_err("output aliases definition");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
    assert_eq!(
        fs::read(&definition_path).expect("definition"),
        definition_before
    );
    assert!(!manifest.exists());

    let error = run_experiment(&definition_path, &store, &output, &store)
        .expect_err("manifest aliases store");
    assert_eq!(error.code(), "OUTPUT_CONFLICT");
    assert_eq!(fs::read(&store).expect("store"), store_before);
    assert!(!output.exists());

    #[cfg(unix)]
    {
        let foreign = dir.path().join("symlink-foreign");
        fs::write(&foreign, b"symlink-target").expect("foreign target");
        let link = dir.path().join("output-link.jsonl");
        std::os::unix::fs::symlink(&foreign, &link).expect("symlink");
        let error =
            run_experiment(&definition_path, &store, &link, &manifest).expect_err("symlink target");
        assert_eq!(error.code(), "OUTPUT_CONFLICT");
        assert_eq!(fs::read(&foreign).expect("foreign"), b"symlink-target");
        assert!(!manifest.exists());
    }
    no_experiment_temp_files(dir.path());
}
