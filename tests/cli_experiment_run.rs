use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use assert_cmd::Command;
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use tempfile::{TempDir, tempdir};

fn aegis() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aegis"))
}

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
            r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"CLI run","seed":7,"source":{{"ingestion_id":"{ingestion_id}"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":{transformations}}}"#
        ),
    )
    .expect("write definition");
    path
}

fn run_experiment(
    definition: &Path,
    store: &Path,
    output: &Path,
    manifest: &Path,
    extra: &[&str],
) -> Output {
    aegis()
        .arg("experiment")
        .arg("run")
        .arg(definition)
        .arg("--store")
        .arg(store)
        .arg("--output")
        .arg(output)
        .arg("--manifest")
        .arg(manifest)
        .args(extra)
        .output()
        .expect("run aegis experiment run")
}

fn no_temp_files(dir: &Path) {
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
fn cli_help_lists_run_and_all_required_flags_without_breaking_validate() {
    let output = aegis()
        .args(["experiment", "--help"])
        .output()
        .expect("help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("utf8");
    assert!(help.contains("validate"));
    assert!(help.contains("run"));

    let output = aegis()
        .args(["experiment", "run", "--help"])
        .output()
        .expect("run help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("utf8");
    assert!(help.contains("EXPERIMENT"));
    assert!(help.contains("--store"));
    assert!(help.contains("--output"));
    assert!(help.contains("--manifest"));
    assert!(help.contains("--format"));

    let output = aegis().args(["experiment", "run"]).output().expect("usage");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn cli_run_publishes_exact_output_manifest_and_deterministic_text_json_reports() {
    let input = b"{\"event\":\"a\",\"keep\":1}\r\n\r\n{\"event\":\"b\",\"keep\":2}\n{\"event\":\"c\",\"keep\":3}";
    let (dir, store, id) = setup_store(input);
    let definition = write_definition(
        dir.path(),
        &id,
        r#"[
            {"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/event","value":"masked"},
            {"id":"T-2","op":"duplicate_record","selector":{"kind":"indices","indices":[1]}}
        ]"#,
    );
    let store_before = fs::read(&store).expect("store bytes");

    let output1 = dir.path().join("out1.jsonl");
    let manifest1 = dir.path().join("manifest1.json");
    let first = run_experiment(&definition, &store, &output1, &manifest1, &[]);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    assert!(first.stderr.is_empty());
    let text = String::from_utf8(first.stdout.clone()).expect("utf8");
    assert!(text.contains("status: complete\n"));
    assert!(text.contains("experiment_id: exp_"));
    assert!(text.contains("definition_hash: blake3:"));
    assert!(text.contains("run_id: run_"));
    assert!(text.contains("manifest_hash: blake3:"));
    assert!(text.contains(&format!("ingestion_id: {id}\n")));
    assert!(text.contains("ingestion_state: complete\n"));
    assert!(text.contains("verification_level: modern_source_verified\n"));
    assert!(text.contains("source_contract: aegis.source.v1\n"));
    assert!(text.contains("input_byte_count: 71\n"));
    assert!(text.contains("input_record_count: 3\n"));
    assert!(text.contains("input_empty_line_count: 1\n"));
    assert!(text.contains("output_record_count: 4\n"));
    assert!(text.contains("output_empty_line_count: 1\n"));
    assert!(text.contains("transformation_count: 2\n"));
    assert!(
        !text.contains("masked"),
        "report must not dump transformed values"
    );
    assert!(
        !text.contains("CLI run"),
        "report must not dump definition title"
    );
    let expected_output = b"{\"event\":\"masked\",\"keep\":1}\r\n\r\n{\"event\":\"masked\",\"keep\":2}\n{\"event\":\"masked\",\"keep\":2}\n{\"event\":\"masked\",\"keep\":3}";
    assert_eq!(fs::read(&output1).expect("output"), expected_output);
    assert_eq!(
        fs::read(&store).expect("store after"),
        store_before,
        "run must not mutate store"
    );
    let manifest_bytes = fs::read(&manifest1).expect("manifest");
    assert!(!manifest_bytes.is_empty());
    assert_ne!(manifest_bytes.last(), Some(&b'\n'));
    let manifest_json: Value = serde_json::from_slice(&manifest_bytes).expect("manifest json");
    assert_eq!(manifest_json["status"], "complete");
    assert_eq!(manifest_json["ingestion_id"], id.as_str());
    assert_eq!(manifest_json["output_record_count"], 4);
    assert_eq!(manifest_json["steps"].as_array().unwrap().len(), 2);

    // A second run with different targets produces identical deterministic report/manifest/output.
    #[cfg(unix)]
    {
        let mut permissions = fs::metadata(&store).expect("metadata").permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&store, permissions).expect("read-only store");
    }
    let output2 = dir.path().join("out2.jsonl");
    let manifest2 = dir.path().join("manifest2.json");
    let second = run_experiment(&definition, &store, &output2, &manifest2, &[]);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    assert_eq!(second.stdout, first.stdout);
    assert_eq!(fs::read(&output2).expect("output2"), expected_output);
    assert_eq!(fs::read(&manifest2).expect("manifest2"), manifest_bytes);

    // JSON report is a single deterministic line with the same core identities.
    let output3 = dir.path().join("out3.jsonl");
    let manifest3 = dir.path().join("manifest3.json");
    let json_run = run_experiment(
        &definition,
        &store,
        &output3,
        &manifest3,
        &["--format", "json"],
    );
    assert_eq!(json_run.status.code(), Some(0), "{json_run:?}");
    assert!(json_run.stderr.is_empty());
    let text = String::from_utf8(json_run.stdout).expect("utf8");
    assert!(text.ends_with('\n'));
    assert_eq!(text.matches('\n').count(), 1);
    let report: Value = serde_json::from_str(&text).expect("report json");
    assert_eq!(report["status"], "complete");
    assert_eq!(report["experiment_id"], manifest_json["experiment_id"]);
    assert_eq!(report["run_id"], manifest_json["run_id"]);
    assert_eq!(report["manifest_hash"], manifest_json["manifest_hash"]);
    assert_eq!(
        report["output_stream_hash"],
        manifest_json["output_stream_hash"]
    );
    assert_eq!(report["transformation_count"], 2);
    no_temp_files(dir.path());
}

#[test]
fn cli_run_maps_definition_transform_evidence_and_publication_failures_with_no_targets() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");

    let invalid_def = dir.path().join("invalid.json");
    fs::write(&invalid_def, b"{}").expect("invalid definition");
    let out = dir.path().join("invalid.jsonl");
    let man = dir.path().join("invalid-manifest.json");
    let result = run_experiment(&invalid_def, &store, &out, &man, &[]);
    assert_eq!(result.status.code(), Some(27), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("error["));
    assert!(!out.exists() && !man.exists());
    no_temp_files(dir.path());

    let transform_def = write_definition(
        dir.path(),
        &id,
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/missing"}]"#,
    );
    let out = dir.path().join("transform.jsonl");
    let man = dir.path().join("transform-manifest.json");
    let result = run_experiment(&transform_def, &store, &out, &man, &[]);
    assert_eq!(result.status.code(), Some(28), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("TRANSFORM_TARGET_MISSING"));
    assert!(!out.exists() && !man.exists());
    no_temp_files(dir.path());

    let missing_def = write_definition(dir.path(), "ing_ffffffffffffffffffffffffffffffff", "[]");
    let out = dir.path().join("missing.jsonl");
    let man = dir.path().join("missing-manifest.json");
    let result = run_experiment(&missing_def, &store, &out, &man, &[]);
    assert_eq!(result.status.code(), Some(22), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("INGESTION_NOT_FOUND"));
    assert!(!out.exists() && !man.exists());

    // Pre-existing output is never overwritten.
    let valid_def = write_definition(dir.path(), &id, "[]");
    let out = dir.path().join("foreign.jsonl");
    let man = dir.path().join("foreign-manifest.json");
    fs::write(&out, b"foreign").expect("foreign output");
    let result = run_experiment(&valid_def, &store, &out, &man, &[]);
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert_eq!(fs::read(&out).expect("foreign output"), b"foreign");
    assert!(!man.exists());
    no_temp_files(dir.path());

    // Corrupt evidence is reported as exit 13 and publishes nothing.
    let (corrupt_dir, corrupt_store, corrupt_id) = setup_store(b"{\"a\":1}\n");
    let conn = Connection::open(&corrupt_store).expect("sqlite");
    conn.execute(
        "UPDATE records SET payload=X'7b2261223a327d' WHERE ingestion_id=?1",
        [corrupt_id.as_str()],
    )
    .expect("tamper");
    drop(conn);
    let corrupt_def = write_definition(corrupt_dir.path(), &corrupt_id, "[]");
    let out = corrupt_dir.path().join("corrupt.jsonl");
    let man = corrupt_dir.path().join("corrupt-manifest.json");
    let result = run_experiment(&corrupt_def, &corrupt_store, &out, &man, &[]);
    assert_eq!(result.status.code(), Some(13), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("EVIDENCE_CORRUPT"));
    assert!(!out.exists() && !man.exists());
    no_temp_files(corrupt_dir.path());
}
