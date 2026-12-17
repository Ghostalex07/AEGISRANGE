use aegisrange::experiment_contract::{canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{
    capture_bundle_hash, capture_bundle_id, capture_pipeline_bundle_hash,
    capture_pipeline_bundle_id,
};
use assert_cmd::Command;
use serde_json::{Value, json};
use std::collections::BTreeMap;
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
    let hash = capture_pipeline_bundle_hash(&canonical);
    let id = capture_pipeline_bundle_id(&hash);
    value
        .as_object_mut()
        .expect("bundle object")
        .insert("bundle_id".to_owned(), json!(id));
    serde_json::to_string_pretty(&value).expect("bundle pretty")
}

fn seal_v1(mut value: Value) -> String {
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

fn boundary(id: &str, from: &str, to: &str, links: Value, rules: Value) -> Value {
    json!({
        "boundary_id":id,
        "from_stage":from,
        "to_stage":to,
        "links":links,
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":rules}
    })
}

#[test]
fn cli_capture_pipeline_end_to_end_diagnose_is_deterministic_and_read_only() {
    let dir = tempdir().expect("tempdir");
    let raw = concat!(
        "{\"id\":0,\"keep\":\"yes\"}\n",
        "{\"id\":1,\"old\":\"a\",\"keep\":\"yes\"}\n",
        "{\"id\":2,\"note\":\"x\",\"keep\":\"yes\"}\n",
        "{\"id\":3,\"drop\":\"me\"}\n",
        "{\"id\":4,\"dup\":\"v\"}\n",
        "{\"id\":5,\"move\":\"m\"}\n",
        "{\"id\":6,\"amb\":\"a\"}\n",
        "{\"id\":7,\"amb\":\"b\"}\n",
        "{\"id\":8,\"reappear\":\"later\"}\n"
    );
    let collector = concat!(
        "{\"id\":0,\"keep\":\"yes\"}\n",
        "{\"id\":1,\"new\":\"a\",\"keep\":\"yes\"}\n",
        "{\"id\":2,\"note\":\"x\",\"keep\":\"yes\"}\n",
        "{\"id\":5,\"move\":\"m\"}\n",
        "{\"id\":4,\"dup\":\"v\"}\n",
        "{\"id\":4,\"dup\":\"v\"}\n",
        "{\"id\":8,\"reappear\":\"later\"}\n",
        "{\"id\":6,\"amb\":\"a\"}\n",
        "{\"id\":7,\"amb\":\"b\"}\n"
    );
    let normalizer = concat!(
        "{\"id\":0,\"keep\":\"yes\"}\n",
        "{\"id\":1,\"new\":\"a\",\"keep\":\"yes\"}\n",
        "{\"id\":2,\"keep\":\"yes\"}\n",
        "{\"id\":5,\"move\":\"m\"}\n",
        "{\"id\":4,\"dup\":\"v\"}\n",
        "{\"id\":8,\"reappear\":\"later\"}\n"
    );
    let storage = concat!(
        "{\"id\":0,\"keep\":\"yes\"}\n",
        "{\"id\":1,\"new\":\"a\",\"keep\":\"yes\"}\n",
        "{\"id\":2,\"note\":\"x\",\"keep\":\"yes\"}\n",
        "{\"id\":5,\"move\":\"m\"}\n",
        "{\"id\":4,\"dup\":\"v\"}\n",
        "{\"id\":8,\"reappear\":\"later\"}\n"
    );
    let (raw_store, raw_ing) = ingest_via_cli(dir.path(), "raw", raw);
    let (collector_store, collector_ing) = ingest_via_cli(dir.path(), "collector", collector);
    let (normalizer_store, normalizer_ing) = ingest_via_cli(dir.path(), "normalizer", normalizer);
    let (storage_store, storage_ing) = ingest_via_cli(dir.path(), "storage", storage);

    let stages = json!([
        {"stage_id":"raw","store_path":raw_store,"ingestion_id":raw_ing},
        {"stage_id":"collector","store_path":collector_store,"ingestion_id":collector_ing},
        {"stage_id":"normalizer","store_path":normalizer_store,"ingestion_id":normalizer_ing},
        {"stage_id":"storage","store_path":storage_store,"ingestion_id":storage_ing}
    ]);
    let boundaries = json!([
        boundary(
            "raw-to-collector",
            "raw",
            "collector",
            json!([
                {"key":"k0","from_record":0,"to_record":0},
                {"key":"k1","from_record":1,"to_record":1},
                {"key":"k2","from_record":2,"to_record":2},
                {"key":"kmove","from_record":5,"to_record":3},
                {"key":"dup","from_record":4,"to_record":4},
                {"key":"dup","from_record":4,"to_record":5},
                {"key":"kreappear","from_record":8,"to_record":6},
                {"key":"amb","from_record":6,"to_record":7},
                {"key":"amb","from_record":7,"to_record":8}
            ]),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-keep","op":"preserve","pointer":"/keep"},
                {"id":"rename-old","op":"rename","from":"/old","to":"/new"}
            ]),
        ),
        boundary(
            "collector-to-normalizer",
            "collector",
            "normalizer",
            json!([
                {"key":"k0","from_record":0,"to_record":0},
                {"key":"k1","from_record":1,"to_record":1},
                {"key":"k2","from_record":2,"to_record":2},
                {"key":"kmove","from_record":3,"to_record":3},
                {"key":"dup","from_record":4,"to_record":4}
            ]),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-keep","op":"preserve","pointer":"/keep"}
            ]),
        ),
        boundary(
            "normalizer-to-storage",
            "normalizer",
            "storage",
            json!([
                {"key":"k0","from_record":0,"to_record":0},
                {"key":"k1","from_record":1,"to_record":1},
                {"key":"k2","from_record":2,"to_record":2},
                {"key":"kmove","from_record":3,"to_record":3},
                {"key":"dup","from_record":4,"to_record":4},
                {"key":"kreappear","from_record":5,"to_record":5}
            ]),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-keep","op":"preserve","pointer":"/keep"}
            ]),
        )
    ]);
    let bundle_value = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"cli-four-stage",
        "stages":stages,
        "boundaries":boundaries
    });
    let bundle_path: PathBuf = dir.path().join("pipeline.json");
    fs::write(&bundle_path, seal(bundle_value)).expect("write bundle");

    let mut before = BTreeMap::new();
    for name in [
        &raw_store,
        &collector_store,
        &normalizer_store,
        &storage_store,
    ] {
        before.insert(
            name.clone(),
            fs::read(dir.path().join(name)).expect("store bytes"),
        );
    }
    let bundle_before = fs::read(&bundle_path).expect("bundle bytes");

    let validate = aegis()
        .args(["capture", "validate"])
        .arg(&bundle_path)
        .args(["--format", "json"])
        .output()
        .expect("validate");
    assert_eq!(validate.status.code(), Some(0), "{validate:?}");
    let validate_json: Value = serde_json::from_slice(&validate.stdout).expect("validate json");
    assert_eq!(
        validate_json["report_contract"],
        "aegis.capture.validation-report/v2"
    );
    assert_eq!(validate_json["status"], "valid");
    assert_eq!(validate_json["boundary_count"], 3);
    assert_eq!(validate_json["stages"].as_array().unwrap().len(), 4);

    let diagnose1 = aegis()
        .args(["capture", "diagnose"])
        .arg(&bundle_path)
        .args(["--format", "json"])
        .output()
        .expect("diagnose json");
    assert_eq!(diagnose1.status.code(), Some(0), "{diagnose1:?}");
    let diagnose2 = aegis()
        .args(["capture", "diagnose"])
        .arg(&bundle_path)
        .args(["--format", "json"])
        .output()
        .expect("diagnose json repeat");
    assert_eq!(diagnose2.status.code(), Some(0));
    assert_eq!(diagnose1.stdout, diagnose2.stdout);
    assert!(diagnose1.stderr.is_empty());

    let report: Value = serde_json::from_slice(&diagnose1.stdout).expect("diagnosis json");
    assert_eq!(
        report["report_contract"],
        "aegis.capture.diagnosis-report/v1"
    );
    assert_eq!(report["status"], "diagnosed");
    assert_eq!(report["pipeline_id"], "cli-four-stage");
    assert_eq!(report["stages"].as_array().unwrap().len(), 4);
    assert_eq!(report["boundaries"].as_array().unwrap().len(), 3);
    assert_eq!(report["counts"]["stage_count"], 4);
    assert_eq!(report["counts"]["boundary_count"], 3);
    assert_eq!(report["counts"]["explicit_duplication_groups"], 1);
    assert_eq!(report["counts"]["duplicated_target_records"], 1);
    assert_eq!(report["counts"]["restoration_observations"], 1);
    assert_eq!(report["restoration_observations"][0]["pointer"], "/note");
    assert_eq!(
        report["restoration_observations"][0]["restored_to_stage_id"],
        "collector"
    );
    assert_eq!(
        report["restoration_observations"][0]["first_divergence_boundary_id"],
        "collector-to-normalizer"
    );
    assert_eq!(
        report["earliest_observed_divergence"]["boundary_id"],
        "raw-to-collector"
    );
    assert_eq!(
        report["earliest_observed_divergence"]["classification"],
        "disappearance"
    );
    assert_eq!(
        report["first_observations"]["expected_transformation"]["boundary_id"],
        "raw-to-collector"
    );
    assert_eq!(
        report["first_observations"]["unexpected_transformation"]["boundary_id"],
        "collector-to-normalizer"
    );
    assert_eq!(
        report["first_observations"]["ambiguity"]["from_record_index"],
        6
    );
    assert_eq!(
        report["first_observations"]["duplication"]["from_record_index"],
        4
    );
    assert_eq!(
        report["first_observations"]["appearance_without_continuity"]["boundary_id"],
        "collector-to-normalizer"
    );
    assert!(report["limitations"].as_array().unwrap().len() >= 7);

    let text = aegis()
        .args(["capture", "diagnose"])
        .arg(&bundle_path)
        .args(["--format", "text"])
        .output()
        .expect("diagnose text");
    assert_eq!(text.status.code(), Some(0), "{text:?}");
    let text = String::from_utf8(text.stdout).expect("utf8 text");
    assert!(text.contains("earliest_observed_divergence:"));
    assert!(text.contains("boundary_id=raw-to-collector"));
    assert!(text.contains("restoration_observations:"));
    assert!(text.contains("related_pointer=/new"));

    // v2 bundles are not accepted by the legacy two-stage compare command.
    let compare_v2 = aegis()
        .args(["capture", "compare"])
        .arg(&bundle_path)
        .output()
        .expect("compare v2");
    assert_eq!(compare_v2.status.code(), Some(32), "{compare_v2:?}");

    // Legacy v1 bundles still validate and compare; diagnose rejects them with exit 32.
    let v1_body = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"raw","store_path":raw_store,"ingestion_id":raw_ing},
        "stage_b":{"stage_id":"collector","store_path":collector_store,"ingestion_id":collector_ing},
        "links":[
            {"key":"k0","stage_a_record":0,"stage_b_record":0},
            {"key":"k1","stage_a_record":1,"stage_b_record":1}
        ],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[
            {"id":"rename-old","op":"rename","from":"/old","to":"/new"},
            {"id":"preserve-id","op":"preserve","pointer":"/id"}
        ]}
    });
    let v1_bundle_path = dir.path().join("two-stage.json");
    fs::write(&v1_bundle_path, seal_v1(v1_body)).expect("write v1 bundle");
    let v1_validate = aegis()
        .args(["capture", "validate"])
        .arg(&v1_bundle_path)
        .args(["--format", "json"])
        .output()
        .expect("validate v1");
    assert_eq!(v1_validate.status.code(), Some(0), "{v1_validate:?}");
    let v1_validate_json: Value =
        serde_json::from_slice(&v1_validate.stdout).expect("v1 validation json");
    assert_eq!(
        v1_validate_json["report_contract"],
        "aegis.capture.validation-report/v1"
    );
    let v1_compare = aegis()
        .args(["capture", "compare"])
        .arg(&v1_bundle_path)
        .args(["--format", "json"])
        .output()
        .expect("compare v1");
    assert_eq!(v1_compare.status.code(), Some(0), "{v1_compare:?}");
    let v1_compare_json: Value =
        serde_json::from_slice(&v1_compare.stdout).expect("v1 compare json");
    assert_eq!(
        v1_compare_json["report_contract"],
        "aegis.capture.report/v1"
    );
    let v1_diagnose = aegis()
        .args(["capture", "diagnose"])
        .arg(&v1_bundle_path)
        .args(["--format", "json"])
        .output()
        .expect("diagnose v1");
    assert_eq!(v1_diagnose.status.code(), Some(32), "{v1_diagnose:?}");
    assert!(String::from_utf8_lossy(&v1_diagnose.stderr).contains("CAPTURE_BUNDLE_INVALID"));

    let help = aegis()
        .args(["capture", "diagnose", "--help"])
        .output()
        .expect("help");
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).contains("Diagnose"));

    // No mutation of stores/bundle and no SQLite sidecars or extra files left.
    for (name, bytes) in &before {
        assert_eq!(
            &fs::read(dir.path().join(name)).expect("store after"),
            bytes
        );
    }
    assert_eq!(fs::read(&bundle_path).expect("bundle after"), bundle_before);
    for name in [
        &raw_store,
        &collector_store,
        &normalizer_store,
        &storage_store,
    ] {
        for suffix in ["-wal", "-shm", "-journal"] {
            assert!(!dir.path().join(format!("{name}{suffix}")).exists());
        }
    }
}

#[test]
fn cli_v1_validate_and_compare_stay_compatible_and_diagnose_rejects_v1() {
    let dir = tempdir().expect("tempdir");
    let (store_a, ing_a) = ingest_via_cli(dir.path(), "v1a", "{\"id\":0}\n");
    let (store_b, ing_b) = ingest_via_cli(dir.path(), "v1b", "{\"id\":0}\n");
    let bundle = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"a","store_path":store_a,"ingestion_id":ing_a},
        "stage_b":{"stage_id":"b","store_path":store_b,"ingestion_id":ing_b},
        "links":[{"key":"k","stage_a_record":0,"stage_b_record":0}],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[{"id":"id","op":"preserve","pointer":"/id"}]}
    });
    let path = dir.path().join("v1.json");
    fs::write(&path, seal_v1(bundle)).expect("write");

    let validate = aegis()
        .args(["capture", "validate"])
        .arg(&path)
        .args(["--format", "json"])
        .output()
        .expect("validate v1");
    assert_eq!(validate.status.code(), Some(0), "{validate:?}");
    let validate_json: Value = serde_json::from_slice(&validate.stdout).expect("json");
    assert_eq!(
        validate_json["report_contract"],
        "aegis.capture.validation-report/v1"
    );
    assert_eq!(validate_json["status"], "valid");

    let compare = aegis()
        .args(["capture", "compare"])
        .arg(&path)
        .args(["--format", "json"])
        .output()
        .expect("compare v1");
    assert_eq!(compare.status.code(), Some(0), "{compare:?}");
    let compare_json: Value = serde_json::from_slice(&compare.stdout).expect("json");
    assert_eq!(compare_json["report_contract"], "aegis.capture.report/v1");
    assert_eq!(compare_json["status"], "compared");

    let diagnose = aegis()
        .args(["capture", "diagnose"])
        .arg(&path)
        .output()
        .expect("diagnose v1");
    assert_eq!(diagnose.status.code(), Some(32), "{diagnose:?}");
}
