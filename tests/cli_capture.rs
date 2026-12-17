use aegisrange::experiment_contract::{canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{capture_bundle_hash, capture_bundle_id};
use assert_cmd::Command;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn aegis() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aegis"))
}

fn ingest_via_cli(dir: &Path, label: &str, data: &str) -> (String, String) {
    let root = format!("root-{label}");
    fs::create_dir_all(dir.join(&root)).expect("root");
    fs::write(dir.join(&root).join("data.jsonl"), data).expect("dataset");
    let store_name = format!("{label}.db");
    let init = aegis()
        .args(["store", "init"])
        .arg(dir.join(&store_name))
        .output()
        .expect("store init");
    assert_eq!(init.status.code(), Some(0), "{init:?}");
    let output = aegis()
        .args(["ingest", "--root"])
        .arg(dir.join(&root))
        .arg("--store")
        .arg(dir.join(&store_name))
        .args(["--format", "json", "data.jsonl"])
        .output()
        .expect("ingest");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).expect("ingest json");
    (
        store_name,
        value["ingestion_id"]
            .as_str()
            .expect("ingestion id")
            .to_owned(),
    )
}

fn seal(mut value: Value) -> String {
    {
        let object = value.as_object_mut().expect("bundle object");
        object.remove("bundle_id");
    }
    let text = serde_json::to_vec(&value).expect("bundle text");
    let parsed = parse_json_value(&text).expect("strict bundle");
    let canonical = canonicalize_json_value(&parsed).expect("canonical");
    let hash = capture_bundle_hash(&canonical);
    let id = capture_bundle_id(&hash);
    value
        .as_object_mut()
        .expect("bundle object")
        .insert("bundle_id".to_owned(), json!(id));
    serde_json::to_string_pretty(&value).expect("bundle pretty")
}

fn write_bundle(dir: &Path, store_a: &str, ing_a: &str, store_b: &str, ing_b: &str) -> PathBuf {
    let links = json!([
        {"key":"k0","stage_a_record":0,"stage_b_record":0},
        {"key":"k1","stage_a_record":1,"stage_b_record":1},
        {"key":"k2","stage_a_record":2,"stage_b_record":2},
        {"key":"k3","stage_a_record":3,"stage_b_record":3},
        {"key":"k4","stage_a_record":4,"stage_b_record":4},
        {"key":"k5","stage_a_record":5,"stage_b_record":5},
        {"key":"k6","stage_a_record":6,"stage_b_record":6},
        {"key":"dup","stage_a_record":8,"stage_b_record":8},
        {"key":"dup","stage_a_record":9,"stage_b_record":9},
        {"key":"k11","stage_a_record":11,"stage_b_record":10},
        {"key":"k10","stage_a_record":10,"stage_b_record":11},
        {"key":"k12","stage_a_record":12,"stage_b_record":12}
    ]);
    let rules = json!([
        {"id":"preserve-id","op":"preserve","pointer":"/id"},
        {"id":"rename-old","op":"rename","from":"/old","to":"/new"},
        {"id":"remove-secret","op":"remove","pointer":"/secret"},
        {"id":"add-normalized","op":"add","pointer":"/normalized","value":true},
        {"id":"convert-count","op":"type_convert","pointer":"/count","conversion":"integer_to_string"},
        {"id":"normalize-ts","op":"timestamp_normalize","pointer":"/ts"},
        {"id":"truncate-msg","op":"truncate","pointer":"/msg","max_bytes":3}
    ]);
    let bundle = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"collector","store_path":store_a,"ingestion_id":ing_a},
        "stage_b":{"stage_id":"normalizer","store_path":store_b,"ingestion_id":ing_b},
        "links":links,
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":rules}
    });
    let path = dir.join("bundle.json");
    fs::write(&path, seal(bundle)).expect("write bundle");
    path
}

fn fixture_data() -> (String, String) {
    let a = [
        r#"{"id":0,"same":"yes","normalized":true}"#,
        r#"{"id":1,"old":"v","normalized":true}"#,
        r#"{"id":2,"secret":"s","normalized":true}"#,
        r#"{"id":3}"#,
        r#"{"id":4,"count":7,"normalized":true}"#,
        r#"{"id":5,"ts":"2026-03-01T01:30:00.123+02:00","normalized":true}"#,
        r#"{"id":6,"status":"ok","normalized":true}"#,
        r#"{"id":7,"dropped":true,"normalized":true}"#,
        r#"{"id":8,"dup":"a1","normalized":true}"#,
        r#"{"id":9,"dup":"a2","normalized":true}"#,
        r#"{"id":10,"msg":"héllo","normalized":true}"#,
        r#"{"id":11,"move":"eleven","normalized":true}"#,
        r#"{"id":12,"a":1,"b":2,"normalized":true}"#,
    ]
    .join("\n")
        + "\n";
    let b = [
        r#"{"id":0,"same":"yes","normalized":true}"#,
        r#"{"id":1,"new":"v","normalized":true}"#,
        r#"{"id":2,"normalized":true}"#,
        r#"{"id":3,"normalized":true}"#,
        r#"{"id":4,"count":"7","normalized":true}"#,
        r#"{"id":5,"ts":"2026-02-28T23:30:00.123Z","normalized":true}"#,
        r#"{"id":6,"status":"bad","normalized":true}"#,
        r#"{"id":77,"added_event":true,"normalized":true}"#,
        r#"{"id":8,"dup":"a1","normalized":true}"#,
        r#"{"id":9,"dup":"a2","normalized":true}"#,
        r#"{"id":11,"move":"eleven","normalized":true}"#,
        r#"{"id":10,"msg":"hé","normalized":true}"#,
        r#"{"id":12,"b":2,"a":1,"normalized":true}"#,
    ]
    .join("\n")
        + "\n";
    (a, b)
}

#[test]
fn cli_end_to_end_fixture_validate_compare_deterministic_and_read_only() {
    let dir = tempdir().expect("tempdir");
    let (a, b) = fixture_data();
    let (store_a, ing_a) = ingest_via_cli(dir.path(), "a", &a);
    let (store_b, ing_b) = ingest_via_cli(dir.path(), "b", &b);
    let bundle = write_bundle(dir.path(), &store_a, &ing_a, &store_b, &ing_b);

    let store_a_path = dir.path().join(&store_a);
    let store_b_path = dir.path().join(&store_b);
    let before_a = fs::read(&store_a_path).expect("store a before");
    let before_b = fs::read(&store_b_path).expect("store b before");
    let before_bundle = fs::read(&bundle).expect("bundle before");
    let snapshot = |dir: &Path| -> Vec<(String, Vec<u8>)> {
        let mut entries: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let meta = entry.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                Some((
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read(entry.path()).ok()?,
                ))
            })
            .collect();
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        entries
    };
    let before_dir = snapshot(dir.path());

    let validate = aegis()
        .arg("capture")
        .arg("validate")
        .arg(&bundle)
        .args(["--format", "json"])
        .output()
        .expect("capture validate");
    assert_eq!(validate.status.code(), Some(0), "{validate:?}");
    let validation: Value = serde_json::from_slice(&validate.stdout).expect("validate json");
    assert_eq!(validation["status"], "valid");
    assert_eq!(
        validation["report_contract"],
        "aegis.capture.validation-report/v1"
    );
    assert_eq!(validation["stage_a"]["record_count"], 13);
    assert_eq!(validation["stage_b"]["record_count"], 13);
    assert_eq!(validation["link_declarations"], 12);
    assert_eq!(validation["ambiguous_links"], 2);
    assert_eq!(validation["rule_count"], 7);

    let first = aegis()
        .arg("capture")
        .arg("compare")
        .arg(&bundle)
        .args(["--format", "json"])
        .output()
        .expect("capture compare");
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    assert!(first.stderr.is_empty());
    let report: Value = serde_json::from_slice(&first.stdout).expect("compare json");
    assert_eq!(report["status"], "compared");
    assert_eq!(report["report_contract"], "aegis.capture.report/v1");
    assert_eq!(report["counts"]["link_declarations"], 12);
    assert_eq!(report["counts"]["ambiguous_links"], 2);
    assert_eq!(report["counts"]["stage_a_statuses"]["matched_unchanged"], 2);
    assert_eq!(
        report["counts"]["stage_a_statuses"]["matched_representation_only"],
        1
    );
    assert_eq!(
        report["counts"]["stage_a_statuses"]["matched_expected_change"],
        6
    );
    assert_eq!(
        report["counts"]["stage_a_statuses"]["matched_unexpected_change"],
        1
    );
    assert_eq!(report["counts"]["stage_a_statuses"]["unlinked_stage_a"], 1);
    assert_eq!(report["counts"]["stage_a_statuses"]["ambiguous"], 2);
    assert_eq!(report["counts"]["stage_b_statuses"]["unlinked_stage_b"], 1);
    assert_eq!(report["byte_comparison"]["representation_only_pairs"], 1);
    assert_eq!(
        report["earliest_observed_boundary"]["stage_a_record_index"],
        1
    );
    let findings = report["findings"].as_array().expect("findings");
    assert!(
        findings
            .iter()
            .any(|f| f["rule_id"] == "rename-old" && f["status"] == "declared_and_satisfied")
    );
    assert!(
        findings
            .iter()
            .any(|f| f["rule_id"] == "remove-secret" && f["status"] == "declared_and_satisfied")
    );
    assert!(
        findings
            .iter()
            .any(|f| f["rule_id"] == "add-normalized" && f["status"] == "declared_and_satisfied")
    );
    assert!(
        findings
            .iter()
            .any(|f| f["rule_id"] == "convert-count" && f["status"] == "declared_and_satisfied")
    );
    assert!(
        findings
            .iter()
            .any(|f| f["rule_id"] == "normalize-ts" && f["status"] == "declared_and_satisfied")
    );
    assert!(
        findings
            .iter()
            .any(|f| f["rule_id"] == "truncate-msg" && f["status"] == "declared_and_satisfied")
    );
    assert!(findings.iter().any(|f| f["rule_id"].is_null()
        && f["status"] == "undeclared_change"
        && f["pointer"] == "/status"));
    let details = report["record_details"].as_array().expect("details");
    assert!(
        details
            .iter()
            .any(|d| d["classification"] == "matched_representation_only")
    );
    assert!(details.iter().any(|d| d["classification"] == "ambiguous"));
    assert!(
        details
            .iter()
            .any(|d| d["classification"] == "unlinked_stage_a")
    );
    assert!(
        details
            .iter()
            .any(|d| d["classification"] == "unlinked_stage_b")
    );
    assert!(
        details
            .iter()
            .any(|d| d["stage_a_record_index"] == 10 && d["stage_b_record_index"] == 11)
    );
    assert!(
        details
            .iter()
            .any(|d| d["stage_a_record_index"] == 11 && d["stage_b_record_index"] == 10)
    );
    assert!(!String::from_utf8_lossy(&first.stdout).contains("héllo"));

    let second = aegis()
        .arg("capture")
        .arg("compare")
        .arg(&bundle)
        .args(["--format", "json"])
        .output()
        .expect("second compare");
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout);

    let text = aegis()
        .arg("capture")
        .arg("compare")
        .arg(&bundle)
        .args(["--format", "text"])
        .output()
        .expect("text compare");
    assert_eq!(text.status.code(), Some(0));
    let text = String::from_utf8(text.stdout).expect("utf8");
    assert!(text.contains("status: compared"));
    assert!(text.contains("report_contract: aegis.capture.report/v1"));
    assert!(text.contains("bundle_id: bnd_"));
    assert!(text.contains("stage_a:"));
    assert!(text.contains("stage_b:"));
    assert!(text.contains("earliest_observed_boundary:"));
    assert!(text.contains("limitations:"));

    assert_eq!(fs::read(&store_a_path).expect("store a after"), before_a);
    assert_eq!(fs::read(&store_b_path).expect("store b after"), before_b);
    assert_eq!(fs::read(&bundle).expect("bundle after"), before_bundle);
    let after_dir = snapshot(dir.path());
    if after_dir != before_dir {
        let names: Vec<String> = before_dir.iter().map(|(n, _)| n.clone()).collect();
        let after_names: Vec<String> = after_dir.iter().map(|(n, _)| n.clone()).collect();
        let changed: Vec<String> = before_dir
            .iter()
            .filter_map(|(name, bytes)| {
                after_dir
                    .iter()
                    .find(|(n, _)| n == name)
                    .filter(|(_, after)| after != bytes)
                    .map(|_| format!("{name} changed"))
            })
            .chain(
                after_dir
                    .iter()
                    .filter(|(n, _)| !names.contains(n))
                    .map(|(n, bytes)| format!("{n} appeared len={}", bytes.len())),
            )
            .chain(
                before_dir
                    .iter()
                    .filter(|(n, _)| !after_names.contains(n))
                    .map(|(n, bytes)| format!("{n} disappeared len={}", bytes.len())),
            )
            .collect();
        panic!("capture compare modified directory entries: {changed:?}");
    }
}

#[test]
fn cli_capture_invalid_bundle_exit_32_and_help_shape() {
    let dir = tempdir().expect("tempdir");
    let bad = dir.path().join("bad.json");
    fs::write(&bad, b"{not json").expect("bad bundle");
    let output = aegis()
        .args(["capture", "validate", "--format", "json"])
        .arg(&bad)
        .output()
        .expect("bad validate");
    assert_eq!(output.status.code(), Some(32), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("CAPTURE_BUNDLE_INVALID"));
    assert!(output.stdout.is_empty());

    let output = aegis()
        .args(["capture", "validate", "--help"])
        .output()
        .expect("help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("help utf8");
    assert!(help.contains("BUNDLE"));
    assert!(help.contains("--format"));

    let output = aegis()
        .args(["capture", "compare"])
        .output()
        .expect("usage");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn cli_capture_rejects_alias_store_and_fifo_without_writing() {
    let dir = tempdir().expect("tempdir");
    let (a, b) = (
        "{\"id\":0,\"normalized\":true}\n",
        "{\"id\":0,\"normalized\":true}\n",
    );
    let (store_a, ing_a) = ingest_via_cli(dir.path(), "a", a);
    let _ = ingest_via_cli(dir.path(), "b", b);
    let alive_bundle = write_bundle(dir.path(), &store_a, &ing_a, &store_a, &ing_a);
    let error = aegis()
        .args(["capture", "validate"])
        .arg(&alive_bundle)
        .output()
        .expect("alias");
    assert_eq!(error.status.code(), Some(3), "{error:?}");
    assert!(String::from_utf8_lossy(&error.stderr).contains("CAPTURE_PATH_CONFLICT"));

    let fifo = dir.path().join("store.fifo");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo");
    assert!(status.success());
    // A bundle whose stage_a store path is a FIFO must fail without blocking.
    let bundle_value = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"a","store_path":"store.fifo","ingestion_id":ing_a},
        "stage_b":{"stage_id":"b","store_path":store_a,"ingestion_id":ing_a},
        "links":[],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}
    });
    let fifo_bundle = dir.path().join("fifo-bundle.json");
    fs::write(&fifo_bundle, seal(bundle_value)).expect("write fifo bundle");
    let output = aegis()
        .args(["capture", "validate"])
        .arg(&fifo_bundle)
        .output()
        .expect("fifo");
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("CAPTURE_IO_ERROR"));
}

#[test]
fn cli_capture_symlink_missing_directory_and_fifo_bundle_paths() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().expect("tempdir");
    let (a, b) = ("{\"id\":0}\n", "{\"id\":0}\n");
    let (store_a, ing_a) = ingest_via_cli(dir.path(), "a", a);
    let (store_b, ing_b) = ingest_via_cli(dir.path(), "b", b);
    let alias = "alias-a.db";
    symlink(dir.path().join(&store_a), dir.path().join(alias)).expect("symlink");
    let streaming_value = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"a","store_path":alias,"ingestion_id":ing_a},
        "stage_b":{"stage_id":"b","store_path":store_b,"ingestion_id":ing_b},
        "links":[{"key":"k","stage_a_record":0,"stage_b_record":0}],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}
    });
    let streaming = dir.path().join("streaming.json");
    fs::write(&streaming, seal(streaming_value)).expect("streaming bundle");
    let ok = aegis()
        .args(["capture", "validate", "--format", "json"])
        .arg(&streaming)
        .output()
        .expect("symlink ok");
    assert_eq!(ok.status.code(), Some(0), "{ok:?}");

    let conflict_value = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"a","store_path":alias,"ingestion_id":ing_a},
        "stage_b":{"stage_id":"b","store_path":store_a,"ingestion_id":ing_a},
        "links":[],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}
    });
    let conflict = dir.path().join("conflict.json");
    fs::write(&conflict, seal(conflict_value)).expect("conflict bundle");
    let failed = aegis()
        .args(["capture", "validate"])
        .arg(&conflict)
        .output()
        .expect("symlink alias conflict");
    assert_eq!(failed.status.code(), Some(3), "{failed:?}");
    assert!(String::from_utf8_lossy(&failed.stderr).contains("CAPTURE_PATH_CONFLICT"));

    let missing_value = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"a","store_path":"missing.db","ingestion_id":ing_a},
        "stage_b":{"stage_id":"b","store_path":store_b,"ingestion_id":ing_b},
        "links":[],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}
    });
    let missing = dir.path().join("missing.json");
    fs::write(&missing, seal(missing_value)).expect("missing bundle");
    let failed = aegis()
        .args(["capture", "validate"])
        .arg(&missing)
        .output()
        .expect("missing store");
    assert_eq!(failed.status.code(), Some(3), "{failed:?}");

    let dir_store = dir.path().join("root-a");
    let bundle_value = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"a","store_path":dir_store.to_string_lossy(),"ingestion_id":ing_a},
        "stage_b":{"stage_id":"b","store_path":store_b,"ingestion_id":ing_b},
        "links":[],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}
    });
    let dir_bundle = dir.path().join("dir-bundle.json");
    fs::write(&dir_bundle, seal(bundle_value)).expect("dir bundle");
    let failed = aegis()
        .args(["capture", "validate"])
        .arg(&dir_bundle)
        .output()
        .expect("dir store");
    assert_eq!(failed.status.code(), Some(3), "{failed:?}");

    let fifo = dir.path().join("bundle.fifo");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo")
            .success()
    );
    let failed = aegis()
        .args(["capture", "validate"])
        .arg(&fifo)
        .output()
        .expect("fifo bundle");
    assert_eq!(failed.status.code(), Some(3), "{failed:?}");
}
