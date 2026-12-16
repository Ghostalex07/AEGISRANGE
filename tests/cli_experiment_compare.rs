use aegisrange::experiment::run_experiment;
use aegisrange::experiment_contract::parse_experiment_definition;
use aegisrange::hashing::{experiment_manifest_hash, experiment_run_id};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use assert_cmd::Command;
use rusqlite::Connection;
use serde_json::{Value, json};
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

struct Artifacts {
    dir: TempDir,
    store: PathBuf,
    manifest: PathBuf,
    output: PathBuf,
    ingestion_id: String,
}

fn make_artifacts(input: &[u8], transformations: &str) -> Artifacts {
    let (dir, store, id) = setup_store(input);
    let definition = dir.path().join("experiment.json");
    fs::write(
        &definition,
        format!(
            r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"CLI compare","seed":42,"source":{{"ingestion_id":"{id}"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":{transformations}}}"#
        ),
    )
    .expect("definition");
    let output = dir.path().join("out.jsonl");
    let manifest = dir.path().join("manifest.json");
    run_experiment(&definition, &store, &output, &manifest).expect("run");
    Artifacts {
        dir,
        store,
        manifest,
        output,
        ingestion_id: id,
    }
}

fn run_compare(store: &Path, manifest: &Path, format: Option<&str>) -> Output {
    let mut command = aegis();
    command
        .arg("experiment")
        .arg("compare")
        .arg(store)
        .arg(manifest);
    if let Some(format) = format {
        command.arg("--format").arg(format);
    }
    command.output().expect("run aegis experiment compare")
}

fn read_value(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read json")).expect("valid json")
}

fn write_value(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).expect("json")).expect("write json");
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
fn cli_compare_help_shape_and_usage() {
    let output = aegis()
        .args(["experiment", "--help"])
        .output()
        .expect("experiment help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("utf8");
    assert!(help.contains("compare"));
    assert!(help.contains("validate"));
    assert!(help.contains("run"));
    assert!(help.contains("verify"));

    let output = aegis()
        .args(["experiment", "compare", "--help"])
        .output()
        .expect("compare help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("utf8");
    assert!(help.contains("STORE"));
    assert!(help.contains("MANIFEST"));
    assert!(help.contains("--format"));
    assert!(!help.contains("--output"));

    let output = aegis()
        .args(["experiment", "compare"])
        .output()
        .expect("usage");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn cli_compare_success_text_json_deterministic_and_differences_exit_zero() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    let store_before = fs::read(&artifacts.store).expect("store before");
    let manifest_before = fs::read(&artifacts.manifest).expect("manifest before");
    let output_before = fs::read(&artifacts.output).expect("output before");

    let first = run_compare(&artifacts.store, &artifacts.manifest, None);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    assert!(first.stderr.is_empty());
    let text = String::from_utf8(first.stdout.clone()).expect("utf8");
    assert!(text.contains("status: compared\n"));
    assert!(text.contains("verified: true\n"));
    assert!(text.contains("verification_status: verified\n"));
    assert!(text.contains("scope: store_verified\n"));
    assert!(text.contains("byte_identical: false\n"));
    assert!(text.contains("first_difference:\n"));
    assert!(text.contains("  kind: payload\n"));
    assert!(text.contains("record_changes:\n"));
    assert!(text.contains("  modified: 1\n"));
    assert!(text.contains("field_changes:\n"));
    assert!(text.contains("  value_changed: 1\n"));
    assert!(text.contains("classification=value_changed pointer=/s"));
    assert!(text.contains(&format!("ingestion_id: {}\n", artifacts.ingestion_id)));
    assert!(text.contains("limitations:\n"));
    assert!(!text.contains("CLI compare"));
    let second = run_compare(&artifacts.store, &artifacts.manifest, None);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(second.stdout, first.stdout);

    let json_output = run_compare(&artifacts.store, &artifacts.manifest, Some("json"));
    assert_eq!(json_output.status.code(), Some(0), "{json_output:?}");
    assert!(json_output.stderr.is_empty());
    let json_text = String::from_utf8(json_output.stdout.clone()).expect("utf8");
    assert!(json_text.ends_with('\n'));
    assert_eq!(json_text.matches('\n').count(), 1);
    let report: Value = serde_json::from_str(&json_text).expect("report json");
    assert_eq!(report["status"], "compared");
    assert_eq!(report["verified"], true);
    assert_eq!(report["verification_status"], "verified");
    assert_eq!(report["scope"], "store_verified");
    assert_eq!(report["byte_identical"], false);
    assert_eq!(report["first_difference"]["kind"], "payload");
    assert_eq!(report["record_changes"]["modified"], 1);
    assert_eq!(report["field_changes"]["value_changed"], 1);
    assert_eq!(report["field_change_details"][0]["pointer"], "/s");
    assert_eq!(report["steps"][0]["transform_id"], "T-1");
    assert_eq!(report["provenance_divergence_observed"], true);
    assert_eq!(report["limitations"].as_array().unwrap().len(), 10);
    // Deterministic JSON serialization.
    let json_again = run_compare(&artifacts.store, &artifacts.manifest, Some("json"));
    assert_eq!(json_again.stdout, json_output.stdout);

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
fn cli_compare_identical_framing_bytes_text_and_json() {
    let artifacts = make_artifacts(b"{\"a\":1}\n\r\n{\"b\":2}\r\n", "[]");
    let output = run_compare(&artifacts.store, &artifacts.manifest, Some("json"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());
    let report: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(report["byte_identical"], true);
    assert_eq!(report["byte_difference_count"], 0);
    assert!(report["first_difference"].is_null());
    assert_eq!(report["framing"]["framing_identical"], true);
    assert_eq!(report["framing"]["empty_line_count_identical"], true);
    assert_eq!(report["record_changes"]["unchanged"], 2);
    assert_eq!(report["field_changes"]["total"], 0);
    assert_eq!(report["steps"].as_array().unwrap().len(), 0);
    assert_eq!(report["provenance_changes_observed"], false);
}

#[test]
fn cli_compare_failure_reports_and_exit_codes() {
    let artifacts = make_artifacts(
        b"{\"s\":\"x\"}\n",
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
    );
    // Invalid manifest -> exit 29, failed report without valid comparison fields.
    let invalid = artifacts.dir.path().join("invalid.json");
    fs::write(&invalid, b"{not-json").expect("invalid");
    let output = run_compare(&artifacts.store, &invalid, Some("json"));
    assert_eq!(output.status.code(), Some(29), "{output:?}");
    assert!(output.stderr.is_empty());
    let failure: Value = serde_json::from_slice(&output.stdout).expect("failure json");
    assert_eq!(failure["status"], "failed");
    assert_eq!(failure["verified"], false);
    assert_eq!(failure["error_code"], "EXPERIMENT_MANIFEST_INVALID");
    assert!(failure.get("byte_identical").is_none());
    assert!(failure.get("first_difference").is_none());
    assert!(!failure["issues"].as_array().unwrap().is_empty());
    let text = run_compare(&artifacts.store, &invalid, None);
    assert_eq!(text.status.code(), Some(29));
    let text = String::from_utf8(text.stdout).expect("utf8");
    assert!(text.contains("status: failed\n"));
    assert!(text.contains("verified: false\n"));
    assert!(text.contains("error_code: EXPERIMENT_MANIFEST_INVALID\n"));

    // Tampered definition with recomputed hashes -> gate verification failure exit 30.
    let tampered = artifacts.dir.path().join("tampered.json");
    let mut value = read_value(&artifacts.manifest);
    value["definition"]["transformations"][0]["value"] = json!("z");
    recompute_definition_hashes(&mut value);
    write_value(&tampered, &value);
    let output = run_compare(&artifacts.store, &tampered, Some("json"));
    assert_eq!(output.status.code(), Some(30), "{output:?}");
    assert!(output.stderr.is_empty());
    let failure: Value = serde_json::from_slice(&output.stdout).expect("failure json");
    assert_eq!(failure["status"], "failed");
    assert_eq!(failure["verified"], false);
    assert!(failure.get("byte_identical").is_none());
    assert!(!failure["issues"].as_array().unwrap().is_empty());

    // Corrupt store evidence -> inherited evidence code 13.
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
    let output = run_compare(&corrupt.store, &corrupt.manifest, Some("json"));
    assert_eq!(output.status.code(), Some(13), "{output:?}");
    assert!(output.stderr.is_empty());
    let failure: Value = serde_json::from_slice(&output.stdout).expect("failure json");
    assert_eq!(failure["status"], "failed");
    assert_eq!(failure["verified"], false);
    assert!(!failure["error_code"].as_str().unwrap().is_empty());

    // Manifest path resolves to the evidence store itself -> path conflict exit 3.
    let output = run_compare(&artifacts.store, &artifacts.store, Some("json"));
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let failure: Value = serde_json::from_slice(&output.stdout).expect("failure json");
    assert_eq!(failure["status"], "failed");
    assert_eq!(failure["error_code"], "OUTPUT_CONFLICT");
}
