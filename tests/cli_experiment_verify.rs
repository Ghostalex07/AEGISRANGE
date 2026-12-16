use aegisrange::experiment::run_experiment;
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

struct Artifacts {
    _dir: TempDir,
    store: PathBuf,
    manifest: PathBuf,
    output: PathBuf,
    ingestion_id: String,
}

fn make_artifacts() -> Artifacts {
    let (dir, store, id) = setup_store(b"{\"s\":\"x\"}\n");
    let definition = dir.path().join("experiment.json");
    fs::write(
        &definition,
        format!(
            r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"CLI verify","seed":42,"source":{{"ingestion_id":"{id}"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":[{{"id":"T-1","op":"replace_value","selector":{{"kind":"all"}},"pointer":"/s","value":"y"}}]}}"#
        ),
    )
    .expect("definition");
    let output = dir.path().join("out.jsonl");
    let manifest = dir.path().join("manifest.json");
    run_experiment(&definition, &store, &output, &manifest).expect("run");
    Artifacts {
        _dir: dir,
        store,
        manifest,
        output,
        ingestion_id: id,
    }
}

fn run_verify(
    manifest: &Path,
    output: &Path,
    store: Option<&Path>,
    format: Option<&str>,
) -> Output {
    let mut command = aegis();
    command
        .arg("experiment")
        .arg("verify")
        .arg(manifest)
        .arg("--output")
        .arg(output);
    if let Some(store) = store {
        command.arg("--store").arg(store);
    }
    if let Some(format) = format {
        command.arg("--format").arg(format);
    }
    command.output().expect("run aegis experiment verify")
}

#[test]
fn cli_verify_help_shape_and_usage() {
    let output = aegis()
        .args(["experiment", "--help"])
        .output()
        .expect("experiment help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("utf8");
    assert!(help.contains("verify"));
    assert!(help.contains("validate"));
    assert!(help.contains("run"));

    let output = aegis()
        .args(["experiment", "verify", "--help"])
        .output()
        .expect("verify help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("utf8");
    assert!(help.contains("MANIFEST"));
    assert!(help.contains("--output"));
    assert!(help.contains("--store"));
    assert!(help.contains("--format"));

    let output = aegis()
        .args(["experiment", "verify"])
        .output()
        .expect("usage");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn cli_verify_success_text_json_store_and_self_contained_deterministic() {
    let artifacts = make_artifacts();
    let manifest_before = fs::read(&artifacts.manifest).expect("manifest");
    let output_before = fs::read(&artifacts.output).expect("output");
    let store_before = fs::read(&artifacts.store).expect("store");

    let first = run_verify(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
        None,
    );
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    assert!(first.stderr.is_empty());
    let text = String::from_utf8(first.stdout.clone()).expect("utf8");
    assert!(text.contains("status: verified\n"));
    assert!(text.contains("verified: true\n"));
    assert!(text.contains("scope: store_verified\n"));
    assert!(text.contains("canonical_format: true\n"));
    assert!(text.contains("source_evidence_verified: true\n"));
    assert!(text.contains("steps_consistent: true\n"));
    assert!(text.contains("steps_verified: true\n"));
    assert!(text.contains("reexecution_verified: true\n"));
    assert!(text.contains("output_verified: true\n"));
    assert!(text.contains("output_status: valid\n"));
    assert!(text.contains("issues:\n  (none)\n"));
    assert!(text.contains("unkeyed BLAKE3"));
    assert!(text.contains(&format!("ingestion_id: {}\n", artifacts.ingestion_id)));
    assert!(!text.contains("CLI verify"));
    let second = run_verify(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
        None,
    );
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(second.stdout, first.stdout);

    let json_output = run_verify(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
        Some("json"),
    );
    assert_eq!(json_output.status.code(), Some(0), "{json_output:?}");
    assert!(json_output.stderr.is_empty());
    let json_text = String::from_utf8(json_output.stdout).expect("utf8");
    assert!(json_text.ends_with('\n'));
    assert_eq!(json_text.matches('\n').count(), 1);
    let report: Value = serde_json::from_str(&json_text).expect("report json");
    assert_eq!(report["verified"], true);
    assert_eq!(report["status"], "verified");
    assert_eq!(report["scope"], "store_verified");
    assert_eq!(report["canonical_format"], true);
    assert_eq!(report["source_evidence_verified"], true);
    assert_eq!(report["steps_verified"], true);
    assert_eq!(report["reexecution_verified"], true);
    assert_eq!(report["output_verified"], true);
    assert_eq!(report["output_status"], "valid");
    assert_eq!(report["issues"].as_array().unwrap().len(), 0);
    assert!(
        report["manifest_hash"]
            .as_str()
            .unwrap()
            .starts_with("blake3:")
    );
    assert!(report["run_id"].as_str().unwrap().starts_with("run_"));
    assert!(
        report["limitations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("not authenticity"))
    );

    let self_contained = run_verify(&artifacts.manifest, &artifacts.output, None, Some("json"));
    assert_eq!(self_contained.status.code(), Some(0), "{self_contained:?}");
    assert!(self_contained.stderr.is_empty());
    let self_report: Value = serde_json::from_slice(&self_contained.stdout).expect("self json");
    assert_eq!(self_report["verified"], true);
    assert_eq!(self_report["scope"], "self_contained");
    assert_eq!(self_report["source_evidence_verified"], false);
    assert_eq!(self_report["steps_consistent"], true);
    assert_eq!(self_report["steps_verified"], false);
    assert_eq!(self_report["reexecution_verified"], false);
    assert_eq!(self_report["output_verified"], true);
    assert!(
        self_report["limitations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("--store was not provided"))
    );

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
fn cli_verify_failure_exit_mapping_reports_and_read_only() {
    let dir = tempdir().expect("tempdir");
    let invalid_manifest = dir.path().join("invalid.json");
    fs::write(&invalid_manifest, b"{}").expect("invalid manifest");
    let dummy_output = dir.path().join("dummy.jsonl");
    fs::write(&dummy_output, b"{}\n").expect("dummy output");
    let result = run_verify(&invalid_manifest, &dummy_output, None, Some("json"));
    assert_eq!(result.status.code(), Some(29), "{result:?}");
    assert!(result.stderr.is_empty());
    let report: Value = serde_json::from_slice(&result.stdout).expect("failure report");
    assert_eq!(report["verified"], false);
    assert_eq!(report["status"], "failed");
    assert_eq!(report["issues"][0]["code"], "EXPERIMENT_MANIFEST_INVALID");
    assert_eq!(
        fs::read(&invalid_manifest).expect("invalid manifest bytes"),
        b"{}"
    );

    let artifacts = make_artifacts();
    let manifest_before = fs::read(&artifacts.manifest).expect("manifest");
    let store_before = fs::read(&artifacts.store).expect("store");
    fs::write(&artifacts.output, b"{\"s\":\"z\"}\n").expect("tamper output");
    let output_before = fs::read(&artifacts.output).expect("output");
    let result = run_verify(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
        Some("json"),
    );
    assert_eq!(result.status.code(), Some(30), "{result:?}");
    assert!(result.stderr.is_empty());
    let report: Value = serde_json::from_slice(&result.stdout).expect("failed verify report");
    assert_eq!(report["verified"], false);
    assert_eq!(report["status"], "failed");
    assert_eq!(report["output_status"], "modified");
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "OUTPUT_MISMATCH")
    );
    let repeat = run_verify(
        &artifacts.manifest,
        &artifacts.output,
        Some(&artifacts.store),
        Some("json"),
    );
    assert_eq!(repeat.status.code(), Some(30));
    assert_eq!(repeat.stdout, result.stdout);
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

    fs::remove_file(&artifacts.output).expect("remove output");
    let result = run_verify(&artifacts.manifest, &artifacts.output, None, Some("json"));
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(result.stderr.is_empty());
    let report: Value = serde_json::from_slice(&result.stdout).expect("access report");
    assert_eq!(report["issues"][0]["code"], "OUTPUT_ACCESS_ERROR");
    assert_eq!(report["output_status"], "missing");

    fs::write(&artifacts.output, b"{\"s\":\"y\"}\n").expect("restore output");
    let conflict = run_verify(&artifacts.manifest, &artifacts.manifest, None, Some("json"));
    assert_eq!(conflict.status.code(), Some(3), "{conflict:?}");
    let report: Value = serde_json::from_slice(&conflict.stdout).expect("conflict report");
    assert_eq!(report["issues"][0]["code"], "OUTPUT_CONFLICT");

    let corrupt = make_artifacts();
    {
        let conn = Connection::open(&corrupt.store).expect("sqlite");
        conn.execute(
            "UPDATE records SET payload=X'7b2273223a2279227d' WHERE ingestion_id=?1",
            [corrupt.ingestion_id.as_str()],
        )
        .expect("tamper store");
    }
    let result = run_verify(
        &corrupt.manifest,
        &corrupt.output,
        Some(&corrupt.store),
        Some("json"),
    );
    assert_eq!(result.status.code(), Some(13), "{result:?}");
    assert!(result.stderr.is_empty());
    let report: Value = serde_json::from_slice(&result.stdout).expect("store failure report");
    assert_eq!(report["verified"], false);
    assert_eq!(report["issues"][0]["code"], "EVIDENCE_CORRUPT");
}
