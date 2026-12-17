use aegisrange::capture::{
    CaptureCompareReport, CaptureError, CaptureValidationReport, compare_capture_bundle,
    validate_capture_bundle,
};
use aegisrange::experiment_contract::{canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{capture_bundle_hash, capture_bundle_id};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::{TempDir, tempdir};

struct Pair {
    dir: TempDir,
    store_a: PathBuf,
    ing_a: String,
    store_b: PathBuf,
    ing_b: String,
}

fn setup_pair(a: &[u8], b: &[u8]) -> Pair {
    let dir = tempdir().expect("tempdir");
    let (store_a, ing_a) = setup_stage(&dir, "a", a);
    let (store_b, ing_b) = setup_stage(&dir, "b", b);
    Pair {
        dir,
        store_a,
        ing_a,
        store_b,
        ing_b,
    }
}

fn setup_stage(dir: &TempDir, label: &str, data: &[u8]) -> (PathBuf, String) {
    let root = dir.path().join(format!("root-{label}"));
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), data).expect("dataset");
    let store_path = dir.path().join(format!("{label}.db"));
    let store = Store::init(&store_path).expect("init store");
    let dataset_root = DatasetRoot::open(&root).expect("dataset root");
    let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("ingest");
    (store_path, outcome.ingestion_id)
}

fn sealed_bundle(mut value: Value) -> String {
    {
        let object = value.as_object_mut().expect("bundle object");
        object.remove("bundle_id");
    }
    let text = serde_json::to_vec(&value).expect("bundle json text");
    let parsed = parse_json_value(&text).expect("strict bundle json");
    let canonical = canonicalize_json_value(&parsed).expect("canonical bundle");
    let hash = capture_bundle_hash(&canonical);
    let id = capture_bundle_id(&hash);
    value
        .as_object_mut()
        .expect("bundle object")
        .insert("bundle_id".to_owned(), json!(id));
    serde_json::to_string_pretty(&value).expect("bundle pretty")
}

fn write_bundle(dir: &Path, name: &str, value: Value) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, sealed_bundle(value)).expect("write bundle");
    path
}

fn base_bundle(pair: &Pair, links: Value, rules: Value) -> Value {
    json!({
        "bundle_contract": "aegis.capture.bundle/v1",
        "bundle_id": "bnd_00000000000000000000000000000000",
        "stage_a": {
            "stage_id": "collector_out",
            "store_path": "a.db",
            "ingestion_id": pair.ing_a
        },
        "stage_b": {
            "stage_id": "normalized",
            "store_path": "b.db",
            "ingestion_id": pair.ing_b
        },
        "links": links,
        "contract": {
            "contract_version": "aegis.capture.contract/v1",
            "rules": rules
        }
    })
}

#[test]
fn validate_and_compare_declared_and_undeclared_changes() {
    let a = concat!(
        r#"{"same":"keep","id":0,"added":"fixed"}"#,
        "\n",
        r#"{"old":"value","id":1,"added":"fixed"}"#,
        "\n",
        r#"{"secret":"remove-me","id":2,"added":"fixed"}"#,
        "\n",
        r#"{"id":3}"#,
        "\n",
        r#"{"n_int":42,"id":4,"added":"fixed"}"#,
        "\n",
        r#"{"n_str":"-7","id":5,"added":"fixed"}"#,
        "\n",
        r#"{"ts":"2026-01-01T02:00:00.123+02:00","id":6,"added":"fixed"}"#,
        "\n",
        r#"{"msg":"héllo","id":7,"added":"fixed"}"#,
        "\n",
        r#"{"v":1,"id":8,"added":"fixed"}"#,
        "\n",
        r#"{"old":"a","id":9,"added":"fixed"}"#,
        "\n",
        r#"{"a":1,"b":2,"id":10,"added":"fixed"}"#,
        "\n",
        r#"{"only":"a","id":11}"#
    );
    let b = concat!(
        r#"{"same":"keep","id":0,"added":"fixed"}"#,
        "\n",
        r#"{"id":1,"new":"value","added":"fixed"}"#,
        "\n",
        r#"{"id":2,"added":"fixed"}"#,
        "\n",
        r#"{"id":3,"added":"fixed"}"#,
        "\n",
        r#"{"id":4,"n_int":"42","added":"fixed"}"#,
        "\n",
        r#"{"n_str":-7,"id":5,"added":"fixed"}"#,
        "\n",
        r#"{"ts":"2026-01-01T00:00:00.123Z","id":6,"added":"fixed"}"#,
        "\n",
        r#"{"msg":"hé","id":7,"added":"fixed"}"#,
        "\n",
        r#"{"v":2,"id":8,"added":"fixed"}"#,
        "\n",
        r#"{"new":"b","id":9,"added":"fixed"}"#,
        "\n",
        r#"{"b":2,"a":1,"id":10,"added":"fixed"}"#
    );
    let pair = setup_pair(a.as_bytes(), b.as_bytes());
    let links = json!([
        {"key":"k0","stage_a_record":0,"stage_b_record":0},
        {"key":"k1","stage_a_record":1,"stage_b_record":1},
        {"key":"k2","stage_a_record":2,"stage_b_record":2},
        {"key":"k3","stage_a_record":3,"stage_b_record":3},
        {"key":"k4","stage_a_record":4,"stage_b_record":4},
        {"key":"k5","stage_a_record":5,"stage_b_record":5},
        {"key":"k6","stage_a_record":6,"stage_b_record":6},
        {"key":"k7","stage_a_record":7,"stage_b_record":7},
        {"key":"k8","stage_a_record":8,"stage_b_record":8},
        {"key":"k9","stage_a_record":9,"stage_b_record":9},
        {"key":"k10","stage_a_record":10,"stage_b_record":10}
    ]);
    let rules = json!([
        {"id":"preserve-same","op":"preserve","pointer":"/same"},
        {"id":"rename-old","op":"rename","from":"/old","to":"/new"},
        {"id":"remove-secret","op":"remove","pointer":"/secret"},
        {"id":"add-fixed","op":"add","pointer":"/added","value":"fixed"},
        {"id":"int-to-string","op":"type_convert","pointer":"/n_int","conversion":"integer_to_string"},
        {"id":"string-to-int","op":"type_convert","pointer":"/n_str","conversion":"string_to_integer"},
        {"id":"normalize-ts","op":"timestamp_normalize","pointer":"/ts"},
        {"id":"truncate-msg","op":"truncate","pointer":"/msg","max_bytes":3}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(&pair, links, rules),
    );

    let validation = validate_capture_bundle(&bundle).expect("validate bundle");
    assert_eq!(validation.status, "valid");
    assert_eq!(validation.link_declarations, 11);
    assert_eq!(validation.rule_count, 8);
    assert_eq!(validation.stage_a.record_count, 12);
    assert_eq!(validation.stage_b.record_count, 11);

    let store_a_before = fs::read(&pair.store_a).expect("store a before");
    let store_b_before = fs::read(&pair.store_b).expect("store b before");
    let bundle_before = fs::read(&bundle).expect("bundle before");
    let report = compare_capture_bundle(&bundle).expect("compare");
    assert_eq!(report.status, "compared");
    assert_eq!(report.report_contract, "aegis.capture.report/v1");
    assert_eq!(report.stage_a.ingestion_id, pair.ing_a);
    assert_eq!(report.stage_b.ingestion_id, pair.ing_b);
    assert_eq!(report.counts.link_declarations, 11);
    assert_eq!(report.stage_a.verification_level, "modern_source_verified");
    assert_eq!(report.stage_b.verification_level, "modern_source_verified");

    let a_counts = &report.counts.stage_a_statuses;
    let b_counts = &report.counts.stage_b_statuses;
    assert_eq!(a_counts.matched_unchanged, 1);
    assert_eq!(a_counts.matched_representation_only, 1);
    assert_eq!(a_counts.matched_expected_change, 7);
    assert_eq!(a_counts.matched_unexpected_change, 2);
    assert_eq!(a_counts.unlinked_stage_a, 1);
    assert_eq!(a_counts.unlinked_stage_b, 0);
    assert_eq!(b_counts.unlinked_stage_b, 0);
    assert_eq!(
        a_counts.matched_unchanged
            + a_counts.matched_representation_only
            + a_counts.matched_expected_change
            + a_counts.matched_unexpected_change
            + a_counts.matched_unknown
            + a_counts.unsupported
            + a_counts.unlinked_stage_a
            + a_counts.unlinked_stage_b
            + a_counts.ambiguous,
        12
    );
    assert_eq!(
        b_counts.matched_unchanged
            + b_counts.matched_representation_only
            + b_counts.matched_expected_change
            + b_counts.matched_unexpected_change
            + b_counts.matched_unknown
            + b_counts.unsupported
            + b_counts.unlinked_stage_a
            + b_counts.unlinked_stage_b
            + b_counts.ambiguous,
        11
    );
    assert_eq!(report.byte_comparison.linked_pairs_compared, 11);
    assert_eq!(report.byte_comparison.payload_byte_identical_pairs, 1);
    assert_eq!(report.byte_comparison.payload_byte_different_pairs, 10);
    assert_eq!(report.byte_comparison.representation_only_pairs, 1);
    assert_eq!(report.contract_statuses.declared_but_violated, 1);
    assert_eq!(report.contract_statuses.undeclared_change, 1);
    let earliest = report
        .earliest_observed_boundary
        .as_ref()
        .expect("earliest boundary");
    assert_eq!(earliest.boundary, "stage_a_to_stage_b");
    assert_eq!(earliest.stage_a_record_index, 1);
    assert_eq!(earliest.stage_b_record_index, 1);
    assert_eq!(report.findings.len(), 9);
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("rename-old")
            && finding.status == "declared_and_satisfied"
            && finding.pointer == "/old"
            && finding.related_pointer.as_deref() == Some("/new")
    }));
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("rename-old")
            && finding.status == "declared_but_violated"
            && finding.reason_code == "target_value_mismatch"
    }));
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.is_none()
            && finding.status == "undeclared_change"
            && finding.pointer == "/v"
    }));
    assert!(
        !serde_json::to_string(&report)
            .expect("json")
            .contains("héllo")
    );
    assert_eq!(
        fs::read(&pair.store_a).expect("store a after"),
        store_a_before
    );
    assert_eq!(
        fs::read(&pair.store_b).expect("store b after"),
        store_b_before
    );
    assert_eq!(fs::read(&bundle).expect("bundle after"), bundle_before);
}

#[test]
fn repeated_compare_is_byte_identical_canonical_json() {
    let pair = setup_pair(b"{\"x\":1}\n", b"{\"x\":2}\n");
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([]),
        ),
    );
    let first = compare_capture_bundle(&bundle).expect("first");
    let second = compare_capture_bundle(&bundle).expect("second");
    let first_json = serde_json::to_string(&first).expect("json 1");
    let second_json = serde_json::to_string(&second).expect("json 2");
    assert_eq!(first_json, second_json);
    assert_eq!(first, second);
}

#[test]
fn duplicate_keys_are_ambiguous_and_conflicting_links_are_rejected() {
    let pair = setup_pair(
        b"{\"id\":0}\n{\"id\":1}\n{\"id\":2}\n",
        b"{\"id\":0}\n{\"id\":1}\n{\"id\":2}\n",
    );
    let ambiguous = write_bundle(
        pair.dir.path(),
        "ambiguous.json",
        base_bundle(
            &pair,
            json!([
                {"key":"dup","stage_a_record":0,"stage_b_record":0},
                {"key":"dup","stage_a_record":1,"stage_b_record":1},
                {"key":"ok","stage_a_record":2,"stage_b_record":2}
            ]),
            json!([]),
        ),
    );
    let report = compare_capture_bundle(&ambiguous).expect("ambiguous report");
    assert_eq!(report.counts.ambiguous_links, 2);
    assert_eq!(report.counts.stage_a_statuses.ambiguous, 2);
    assert_eq!(report.counts.stage_b_statuses.ambiguous, 2);
    assert_eq!(report.counts.stage_a_statuses.matched_unchanged, 1);
    assert_eq!(report.byte_comparison.linked_pairs_compared, 1);
    assert!(
        report
            .record_details
            .iter()
            .any(|detail| detail.classification == "ambiguous"
                && detail.reason_code.as_deref() == Some("duplicate_link_key"))
    );

    let conflicting_same_a = write_bundle(
        pair.dir.path(),
        "conflict-a.json",
        base_bundle(
            &pair,
            json!([
                {"key":"k1","stage_a_record":0,"stage_b_record":0},
                {"key":"k2","stage_a_record":0,"stage_b_record":1}
            ]),
            json!([]),
        ),
    );
    let error = validate_capture_bundle(&conflicting_same_a).expect_err("conflicting A rejected");
    assert!(matches!(error, CaptureError::BundleInvalid { .. }));
    assert_eq!(error.exit_code(), 32);

    let duplicate_pair = write_bundle(
        pair.dir.path(),
        "dup-pair.json",
        base_bundle(
            &pair,
            json!([
                {"key":"k1","stage_a_record":0,"stage_b_record":0},
                {"key":"k2","stage_a_record":0,"stage_b_record":0}
            ]),
            json!([]),
        ),
    );
    let error = validate_capture_bundle(&duplicate_pair).expect_err("duplicate mapping rejected");
    assert_eq!(error.exit_code(), 32);
}

#[test]
fn explicit_links_handle_reorder_and_identical_content_without_content_matching() {
    let pair = setup_pair(
        b"{\"same\":true}\n{\"same\":true}\n{\"only_a\":1}\n",
        b"{\"same\":true}\n{\"same\":true}\n",
    );
    // Equal payloads with only one explicit link; the other A/B records stay unlinked.
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"explicit-1","stage_a_record":0,"stage_b_record":1}]),
            json!([]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    assert_eq!(report.counts.unambiguous_links, 1);
    assert_eq!(report.counts.stage_a_statuses.matched_unchanged, 1);
    assert_eq!(report.counts.stage_b_statuses.matched_unchanged, 1);
    assert_eq!(report.counts.stage_a_statuses.unlinked_stage_a, 2);
    assert_eq!(report.counts.stage_b_statuses.unlinked_stage_b, 1);
    assert_eq!(report.counts.stage_a_statuses.matched_expected_change, 0);
}

#[test]
fn timestamp_and_truncation_boundaries_are_exact() {
    let pair = setup_pair(
        concat!(
            "{\"ts\":\"2026-02-28T23:30:00.123456789-02:00\"}\n",
            "{\"msg\":\"😀ab\"}\n",
            "{\"n\":\"001\"}\n"
        )
        .as_bytes(),
        concat!(
            "{\"ts\":\"2026-03-01T01:30:00.123456789Z\"}\n",
            "{\"msg\":\"😀a\"}\n",
            "{\"n\":1}\n"
        )
        .as_bytes(),
    );
    let rules = json!([
        {"id":"ts","op":"timestamp_normalize","pointer":"/ts"},
        {"id":"trunc","op":"truncate","pointer":"/msg","max_bytes":5},
        {"id":"int","op":"type_convert","pointer":"/n","conversion":"string_to_integer"}
    ]);
    let links = json!([
        {"key":"k0","stage_a_record":0,"stage_b_record":0},
        {"key":"k1","stage_a_record":1,"stage_b_record":1},
        {"key":"k2","stage_a_record":2,"stage_b_record":2}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(&pair, links, rules),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    // Timestamp is exact and satisfied; UTF-8 prefix leaves 5 bytes (emoji 4 + a 1);
    // non-canonical integer string "001" violates string_to_integer.
    assert_eq!(report.counts.stage_a_statuses.matched_expected_change, 2);
    assert_eq!(report.counts.stage_a_statuses.matched_unexpected_change, 1);
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("ts") && finding.status == "declared_and_satisfied"
    }));
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("trunc") && finding.status == "declared_and_satisfied"
    }));
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("int")
            && finding.status == "declared_but_violated"
            && finding.reason_code == "source_not_canonical_integer"
    }));

    let bad_ts = setup_pair(
        b"{\"ts\":\"2026-01-01T00:00:00.123+02:00\"}\n",
        b"{\"ts\":\"2025-12-31T22:00:00.12Z\"}\n",
    );
    let bad_ts_bundle = write_bundle(
        bad_ts.dir.path(),
        "bundle.json",
        base_bundle(
            &bad_ts,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([{"id":"ts","op":"timestamp_normalize","pointer":"/ts"}]),
        ),
    );
    let bad_report = compare_capture_bundle(&bad_ts_bundle).expect("compare bad ts");
    assert!(bad_report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("ts")
            && finding.status == "declared_but_violated"
            && finding.reason_code == "precision_changed"
    }));
}

#[test]
fn validate_rejects_malformed_bundles_and_invalid_record_references() {
    let pair = setup_pair(b"{\"a\":1}\n", b"{\"a\":1}\n");
    let valid_links = json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]);

    let wrong_version = write_bundle(
        pair.dir.path(),
        "wrong-version.json",
        base_bundle(&pair, valid_links.clone(), json!([])),
    );
    let mut value: Value = serde_json::from_slice(&fs::read(&wrong_version).unwrap()).unwrap();
    value["bundle_contract"] = json!("aegis.capture.bundle/v2");
    fs::write(&wrong_version, serde_json::to_string(&value).unwrap()).unwrap();
    let error = validate_capture_bundle(&wrong_version).expect_err("wrong version");
    assert_eq!(error.exit_code(), 32);

    let mut missing_ref = base_bundle(
        &pair,
        json!([{"key":"k","stage_a_record":5,"stage_b_record":0}]),
        json!([]),
    );
    missing_ref["stage_a"]["store_path"] = json!("a.db");
    let out_of_range = write_bundle(pair.dir.path(), "range.json", missing_ref);
    let error = validate_capture_bundle(&out_of_range).expect_err("range rejected");
    assert_eq!(error.exit_code(), 32);

    let bad_pointer = write_bundle(
        pair.dir.path(),
        "pointer.json",
        base_bundle(
            &pair,
            valid_links.clone(),
            json!([{"id":"r","op":"preserve","pointer":"/bad~2escape"}]),
        ),
    );
    assert_eq!(
        validate_capture_bundle(&bad_pointer)
            .expect_err("bad pointer")
            .exit_code(),
        32
    );

    let duplicate_key = base_bundle(&pair, valid_links, json!([]));
    // Inject a raw duplicate key at top level after sealing to ensure parser rejection.
    let text = sealed_bundle(duplicate_key.clone());
    let duplicated = text.replacen(
        "\"bundle_contract\":",
        "\"bundle_contract\":\"aegis.capture.bundle/v1\",\"bundle_contract\":",
        1,
    );
    let path = pair.dir.path().join("duplicate-key.json");
    fs::write(&path, duplicated).expect("dup bundle");
    let error = validate_capture_bundle(&path).expect_err("duplicate key rejected");
    assert_eq!(error.exit_code(), 32);

    let unknown_field = write_bundle(pair.dir.path(), "unknown.json", {
        let mut v = base_bundle(&pair, json!([]), json!([]));
        v["extra"] = json!(true);
        v
    });
    assert_eq!(
        validate_capture_bundle(&unknown_field)
            .expect_err("unknown field")
            .exit_code(),
        32
    );
}

#[test]
fn evidence_verification_errors_are_inherited_and_legacy_is_never_upgraded() {
    let pair = setup_pair(b"{\"a\":1}\n", b"{\"a\":1}\n");
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([]),
        ),
    );
    // Corrupt one store's record payload after ingestion.
    let conn = Connection::open(&pair.store_a).expect("sqlite writer");
    conn.execute("UPDATE records SET payload = X'7b2261223a327d'", [])
        .expect("tamper");
    drop(conn);
    let error = validate_capture_bundle(&bundle).expect_err("corrupt evidence rejected");
    assert_eq!(error.exit_code(), 13);
}

#[test]
fn ai_ambiguous_source_absent_rename_is_unknown_and_unsupported_path_is_reported() {
    let pair = setup_pair(
        b"{\"scalar\":1,\"keep\":\"x\"}\n",
        b"{\"new\":\"target\"}\n",
    );
    let rules = json!([
        {"id":"rename-unknown","op":"rename","from":"/missing","to":"/new"},
        {"id":"preserve-unsupported","op":"preserve","pointer":"/scalar/child"}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            rules,
        ),
    );
    let report: CaptureCompareReport = compare_capture_bundle(&bundle).expect("compare");
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("rename-unknown")
            && finding.status == "unknown"
            && finding.reason_code == "source_absent_destination_present"
    }));
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("preserve-unsupported")
            && finding.status == "unsupported"
    }));
    let validation: CaptureValidationReport = validate_capture_bundle(&bundle).expect("validate");
    assert_eq!(
        validation.report_contract,
        "aegis.capture.validation-report/v1"
    );
}

#[test]
fn all_contract_relations_report_violations_unknown_and_unsupported_conservatively() {
    let a = br#"{"p":"a","src_only":1,"dst_only":0,"scalar":1,"gone":"x","not_removed":"stay","old_present":"v","old_collision":"newval","new_collision":"old"}"#;
    let b = br#"{"p":"b","dst_only":1,"scalar":1,"not_removed":"stay","need":"x","present":"ok","wrong":"other","added_dest":1,"new_present":"v","new_collision":"newval"}"#;
    let pair = setup_pair(a, b);
    let rules = json!([
        {"id":"p-missing","op":"preserve","pointer":"/missing"},
        {"id":"p-mismatch","op":"preserve","pointer":"/p"},
        {"id":"p-src-only","op":"preserve","pointer":"/src_only"},
        {"id":"p-dst-only","op":"preserve","pointer":"/added_dest"},
        {"id":"p-nested","op":"preserve","pointer":"/scalar/child"},
        {"id":"rm-gone","op":"remove","pointer":"/gone"},
        {"id":"rm-still","op":"remove","pointer":"/not_removed"},
        {"id":"rm-absent","op":"remove","pointer":"/both_absent"},
        {"id":"add-missing","op":"add","pointer":"/add_missing","value":"wanted"},
        {"id":"add-present","op":"add","pointer":"/present","value":"ok"},
        {"id":"add-wrong","op":"add","pointer":"/wrong","value":"ok"},
        {"id":"ren-both-absent","op":"rename","from":"/m1","to":"/m2"},
        {"id":"ren-target-missing","op":"rename","from":"/old_present","to":"/new_missing"},
        {"id":"ren-source-absent","op":"rename","from":"/old_absent","to":"/new_present"},
        {"id":"ren-collision","op":"rename","from":"/old_collision","to":"/new_collision"}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            rules,
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    let find = |rule: &str| {
        report
            .findings
            .iter()
            .find(|finding| finding.rule_id.as_deref() == Some(rule))
            .unwrap_or_else(|| panic!("missing finding for {rule}"))
    };
    assert_eq!(find("p-mismatch").status, "declared_but_violated");
    assert_eq!(find("p-src-only").reason_code, "destination_missing");
    assert_eq!(
        find("p-dst-only").reason_code,
        "destination_added_without_source"
    );
    assert_eq!(find("p-nested").status, "unsupported");
    assert_eq!(find("rm-gone").status, "declared_and_satisfied");
    assert_eq!(find("rm-still").status, "declared_but_violated");
    assert_eq!(find("add-missing").reason_code, "destination_missing");
    assert_eq!(find("add-present").status, "declared_and_satisfied");
    assert_eq!(find("add-wrong").reason_code, "value_mismatch");
    assert_eq!(find("ren-target-missing").reason_code, "target_missing");
    assert_eq!(find("ren-source-absent").status, "unknown");
    assert_eq!(
        find("ren-source-absent").reason_code,
        "source_absent_destination_present"
    );
    assert_eq!(find("ren-collision").status, "declared_and_satisfied");
    assert_eq!(report.counts.stage_a_statuses.matched_unexpected_change, 1);
    assert!(report.contract_statuses.unknown >= 1);
    assert!(report.contract_statuses.unsupported >= 1);
    assert!(report.contract_statuses.declared_but_violated >= 5);
}

#[test]
fn type_conversions_handle_exact_decimal_and_numeric_edges() {
    let a = br#"{"vmax":18446744073709551615,"vmin":-9223372036854775808,"s":"-9223372036854775808","goodneg":"0","bad":"001","plus":"+1","negzero":"-0","overflow":"18446744073709551616","floatish":1.5}"#;
    let b = br#"{"vmax":"18446744073709551615","vmin":"-9223372036854775808","s":-9223372036854775808,"goodneg":0,"bad":1,"plus":1,"negzero":0,"overflow":1,"floatish":"1.5"}"#;
    let pair = setup_pair(a, b);
    let rules = json!([
        {"id":"vmax","op":"type_convert","pointer":"/vmax","conversion":"integer_to_string"},
        {"id":"vmin","op":"type_convert","pointer":"/vmin","conversion":"integer_to_string"},
        {"id":"floatish","op":"type_convert","pointer":"/floatish","conversion":"integer_to_string"},
        {"id":"s","op":"type_convert","pointer":"/s","conversion":"string_to_integer"},
        {"id":"goodneg","op":"type_convert","pointer":"/goodneg","conversion":"string_to_integer"},
        {"id":"bad","op":"type_convert","pointer":"/bad","conversion":"string_to_integer"},
        {"id":"plus","op":"type_convert","pointer":"/plus","conversion":"string_to_integer"},
        {"id":"negzero","op":"type_convert","pointer":"/negzero","conversion":"string_to_integer"},
        {"id":"overflow","op":"type_convert","pointer":"/overflow","conversion":"string_to_integer"}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            rules,
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    for id in ["vmax", "vmin", "s", "goodneg"] {
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.rule_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(finding.status, "declared_and_satisfied", "{finding:?}");
    }
    for (id, reason) in [
        ("floatish", "source_type_mismatch"),
        ("bad", "source_not_canonical_integer"),
        ("plus", "source_not_canonical_integer"),
        ("negzero", "source_not_canonical_integer"),
        ("overflow", "integer_out_of_range"),
    ] {
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.rule_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(finding.status, "declared_but_violated", "{finding:?}");
        assert_eq!(finding.reason_code, reason, "{finding:?}");
    }
}

#[test]
fn timestamp_normalization_rejects_precision_timezone_and_calendar_errors() {
    let a = br#"{"ok":"2026-01-01T02:00:00.123+02:00","leap":"2024-02-29T23:00:00-01:00","plus00":"2026-01-01T00:00:00Z","off":"2026-01-01T00:00:00Z","mis":"2026-01-01T00:00:00Z","prec":"2026-01-01T00:00:00.123456789Z","bad":"2026-02-30T00:00:00Z","bad2":"2026-01-01T00:00:00Z","negzero":"2026-01-01T00:00:00-00:00","sec60":"2026-01-01T00:00:60Z"}"#;
    let b = br#"{"ok":"2026-01-01T00:00:00.123Z","leap":"2024-03-01T00:00:00Z","plus00":"2026-01-01T00:00:00+00:00","off":"2026-01-01T00:00:00+00:00","mis":"2026-01-01T00:00:01Z","prec":"2026-01-01T00:00:00.12345678Z","bad":"2026-03-01T00:00:00Z","bad2":"2026-01-01t00:00:00Z","negzero":"2026-01-01T00:00:00Z","sec60":"2026-01-01T00:00:00Z"}"#;
    let pair = setup_pair(a, b);
    let rules = json!([
        {"id":"ok","op":"timestamp_normalize","pointer":"/ok"},
        {"id":"leap","op":"timestamp_normalize","pointer":"/leap"},
        {"id":"plus00","op":"timestamp_normalize","pointer":"/plus00"},
        {"id":"off","op":"timestamp_normalize","pointer":"/off"},
        {"id":"mis","op":"timestamp_normalize","pointer":"/mis"},
        {"id":"prec","op":"timestamp_normalize","pointer":"/prec"},
        {"id":"bad","op":"timestamp_normalize","pointer":"/bad"},
        {"id":"bad2","op":"timestamp_normalize","pointer":"/bad2"},
        {"id":"negzero","op":"timestamp_normalize","pointer":"/negzero"},
        {"id":"sec60","op":"timestamp_normalize","pointer":"/sec60"}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            rules,
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    let status = |id: &str| {
        report
            .findings
            .iter()
            .find(|finding| finding.rule_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing {id}"))
            .clone()
    };
    assert_eq!(status("ok").status, "declared_and_satisfied");
    assert_eq!(status("leap").status, "declared_and_satisfied");
    assert_eq!(status("plus00").reason_code, "destination_not_utc");
    assert_eq!(status("off").reason_code, "destination_not_utc");
    assert_eq!(status("mis").reason_code, "instant_mismatch");
    assert_eq!(status("prec").reason_code, "precision_changed");
    assert_eq!(status("bad").reason_code, "invalid_source_timestamp");
    assert_eq!(status("bad2").reason_code, "invalid_destination_timestamp");
    assert_eq!(status("negzero").reason_code, "invalid_source_timestamp");
    assert_eq!(status("sec60").reason_code, "invalid_source_timestamp");
}

#[test]
fn nested_null_array_empty_object_and_escaped_pointer_diffs_are_safe() {
    let a = br#"{"nested":{"a":[1,{"x":2},3],"empty":{},"n":null},"arr":[1,2],"root":1,"a/b":{"x~y":1}}"#;
    let b = br#"{"nested":{"n":null,"empty":{},"a":[1,{"x":9},3]},"arr":[1,2,4],"root":2,"a/b":{"x~y":2}}"#;
    let pair = setup_pair(a, b);
    let rules = json!([
        {"id":"empty","op":"preserve","pointer":"/nested/empty"},
        {"id":"null","op":"preserve","pointer":"/nested/n"},
        {"id":"nested-x","op":"preserve","pointer":"/nested/a/1/x"}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            rules,
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    assert_eq!(report.counts.stage_a_statuses.matched_unexpected_change, 1);
    assert_eq!(report.contract_statuses.undeclared_change, 3);
    assert!(report.findings.iter().any(|finding| {
        finding.status == "undeclared_change"
            && finding.pointer == "/arr/2"
            && finding.reason_code == "field_added"
    }));
    assert!(report.findings.iter().any(|finding| {
        finding.status == "undeclared_change"
            && finding.pointer == "/a~1b/x~0y"
            && finding.reason_code == "value_changed"
    }));
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("nested-x")
            && finding.status == "declared_but_violated"
            && finding.pointer == "/nested/a/1/x"
    }));
}

#[test]
fn empty_datasets_one_sided_unlinked_and_equal_content_with_explicit_links() {
    let empty_pair = setup_pair(b"", b"");
    let empty_bundle = write_bundle(
        empty_pair.dir.path(),
        "empty.json",
        base_bundle(&empty_pair, json!([]), json!([])),
    );
    let validation = validate_capture_bundle(&empty_bundle).expect("empty validate");
    assert_eq!(validation.stage_a.record_count, 0);
    let report = compare_capture_bundle(&empty_bundle).expect("empty compare");
    assert_eq!(report.counts.stage_a_statuses, Default::default());
    assert!(report.earliest_observed_boundary.is_none());
    assert!(report.findings.is_empty());
    assert!(report.record_details.is_empty());

    let one_sided = setup_pair(b"{\"only\":\"a\"}\n", b"");
    let bundle = write_bundle(
        one_sided.dir.path(),
        "one-sided.json",
        base_bundle(&one_sided, json!([]), json!([])),
    );
    let report = compare_capture_bundle(&bundle).expect("one-sided compare");
    assert_eq!(report.counts.stage_a_statuses.unlinked_stage_a, 1);
    assert_eq!(report.counts.stage_b_statuses.unlinked_stage_b, 0);
    assert_eq!(report.byte_comparison.linked_pairs_compared, 0);

    let equal = setup_pair(
        b"{\"same\":true}\n{\"same\":true}\n",
        b"{\"same\":true}\n{\"same\":true}\n",
    );
    let bundle = write_bundle(
        equal.dir.path(),
        "swapped.json",
        base_bundle(
            &equal,
            json!([
                {"key":"one","stage_a_record":0,"stage_b_record":1},
                {"key":"two","stage_a_record":1,"stage_b_record":0}
            ]),
            json!([]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("swapped compare");
    assert_eq!(report.counts.stage_a_statuses.matched_unchanged, 2);
    let details = report.record_details;
    assert!(details.iter().any(|detail| {
        detail.stage_a_record_index == Some(0) && detail.stage_b_record_index == Some(1)
    }));
    assert!(details.iter().any(|detail| {
        detail.stage_a_record_index == Some(1) && detail.stage_b_record_index == Some(0)
    }));
}

#[test]
fn legacy_complete_capture_is_internal_only_and_partial_is_rejected() {
    let pair = setup_pair(b"{\"a\":1}\n", b"{\"a\":1}\n");
    {
        let conn = Connection::open(&pair.store_a).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    Store::migrate(&pair.store_a).expect("migrate");
    let bundle = write_bundle(
        pair.dir.path(),
        "legacy.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("legacy compare");
    assert_eq!(
        report.stage_a.verification_level,
        "legacy_migrated_internal_only"
    );
    assert!(report.stage_a.source_contract.is_none());
    assert!(report.stage_a.full_source_hash.is_none());
    assert_eq!(report.stage_b.verification_level, "modern_source_verified");

    // Partial ingestion in stage B is rejected with inherited 23.
    let (dir, store_path, ing) = {
        let dir = tempdir().expect("partial dir");
        let root = dir.path().join("root");
        fs::create_dir_all(&root).expect("root");
        fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial");
        let store_path = dir.path().join("b.db");
        let store = Store::init(&store_path).expect("init");
        let dataset_root = DatasetRoot::open(&root).expect("root");
        let mut file = dataset_root.open_file("data.jsonl").expect("file");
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
    };
    let _ = dir;
    let partial_bundle_value = json!({
        "bundle_contract":"aegis.capture.bundle/v1",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "stage_a":{"stage_id":"a","store_path":pair.store_a.to_string_lossy(),"ingestion_id":pair.ing_a},
        "stage_b":{"stage_id":"b","store_path":store_path.to_string_lossy(),"ingestion_id":ing},
        "links":[],
        "contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}
    });
    let holder = tempdir().expect("holder");
    let partial_bundle = holder.path().join("partial.json");
    fs::write(&partial_bundle, sealed_bundle(partial_bundle_value)).expect("bundle");
    let error = compare_capture_bundle(&partial_bundle).expect_err("partial rejected");
    assert_eq!(error.exit_code(), 23);
    assert_eq!(error.code(), "INGESTION_NOT_COMPLETE");
}

#[test]
fn malformed_limited_and_oversized_bundles_fail_closed() {
    let pair = setup_pair(b"{\"a\":1}\n", b"{\"a\":1}\n");
    let valid_links = json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]);
    let cases: Vec<(&str, Value)> = vec![
        (
            "dup-rule",
            base_bundle(
                &pair,
                valid_links.clone(),
                json!([
                    {"id":"r","op":"preserve","pointer":"/a"},
                    {"id":"r","op":"preserve","pointer":"/a"}
                ]),
            ),
        ),
        (
            "unknown-op",
            base_bundle(
                &pair,
                valid_links.clone(),
                json!([{"id":"r","op":"normalize","pointer":"/a"}]),
            ),
        ),
        (
            "bad-conversion",
            base_bundle(
                &pair,
                valid_links.clone(),
                json!([{"id":"r","op":"type_convert","pointer":"/a","conversion":"float_to_int"}]),
            ),
        ),
        (
            "bad-truncate",
            base_bundle(
                &pair,
                valid_links.clone(),
                json!([{"id":"r","op":"truncate","pointer":"/a","max_bytes":0}]),
            ),
        ),
        ("bad-stage-id", {
            let mut v = base_bundle(&pair, valid_links.clone(), json!([]));
            v["stage_a"]["stage_id"] = json!("bad id");
            v
        }),
        ("same-stage-id", {
            let mut v = base_bundle(&pair, valid_links.clone(), json!([]));
            v["stage_b"]["stage_id"] = v["stage_a"]["stage_id"].clone();
            v
        }),
        ("bad-ingestion", {
            let mut v = base_bundle(&pair, valid_links.clone(), json!([]));
            v["stage_a"]["ingestion_id"] = json!("ing_wrong");
            v
        }),
        (
            "bad-key",
            base_bundle(
                &pair,
                json!([{"key":"bad key","stage_a_record":0,"stage_b_record":0}]),
                json!([]),
            ),
        ),
        (
            "empty-key",
            base_bundle(
                &pair,
                json!([{"key":"","stage_a_record":0,"stage_b_record":0}]),
                json!([]),
            ),
        ),
        (
            "missing-link-field",
            base_bundle(&pair, json!([{"key":"k","stage_a_record":0}]), json!([])),
        ),
    ];
    for (name, value) in cases {
        let path = write_bundle(pair.dir.path(), &format!("{name}.json"), value);
        let error = validate_capture_bundle(&path)
            .err()
            .unwrap_or_else(|| panic!("{name} must be rejected"));
        assert_eq!(error.exit_code(), 32, "{name}: {error}");
    }

    let bad_root = pair.dir.path().join("bad-root.json");
    fs::write(&bad_root, "[]").expect("write bad root");
    assert_eq!(
        validate_capture_bundle(&bad_root)
            .expect_err("bad root")
            .exit_code(),
        32
    );

    let mut wrong_id = base_bundle(&pair, valid_links.clone(), json!([]));
    wrong_id["bundle_id"] = json!("bnd_00000000000000000000000000000000");
    let path = pair.dir.path().join("wrong-id.json");
    fs::write(&path, serde_json::to_string(&wrong_id).unwrap()).unwrap();
    assert_eq!(
        validate_capture_bundle(&path)
            .expect_err("wrong id")
            .exit_code(),
        32
    );

    let invalid_utf8 = pair.dir.path().join("invalid-utf8.json");
    fs::write(&invalid_utf8, [0xff, 0xfe, b'{']).expect("utf8");
    assert_eq!(
        validate_capture_bundle(&invalid_utf8)
            .expect_err("utf8")
            .exit_code(),
        32
    );

    let deep = format!("{}0{}", "[".repeat(128), "]".repeat(128));
    let deep_path = pair.dir.path().join("deep.json");
    fs::write(&deep_path, deep).expect("deep");
    assert_eq!(
        validate_capture_bundle(&deep_path)
            .expect_err("deep")
            .exit_code(),
        32
    );

    let oversized = pair.dir.path().join("oversized.json");
    let file = std::fs::File::create(&oversized).expect("oversized file");
    file.set_len((aegisrange::capture::MAX_CAPTURE_BUNDLE_BYTES as u64) + 1)
        .expect("sparse oversized");
    assert_eq!(
        validate_capture_bundle(&oversized)
            .expect_err("oversized")
            .exit_code(),
        32
    );
}

#[test]
fn report_detail_caps_keep_aggregate_counts_complete() {
    let count = 501usize;
    let a = (0..count)
        .map(|index| format!("{{\"v\":{index}}}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let b = (0..count)
        .map(|index| format!("{{\"v\":{}}}", index + 1000))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let pair = setup_pair(a.as_bytes(), b.as_bytes());
    let links: Vec<Value> = (0..count)
        .map(|index| {
            json!({
                "key": format!("k{index}"),
                "stage_a_record": index as u64,
                "stage_b_record": index as u64
            })
        })
        .collect();
    let bundle = write_bundle(
        pair.dir.path(),
        "large.json",
        base_bundle(&pair, Value::Array(links), json!([])),
    );
    let report = compare_capture_bundle(&bundle).expect("large compare");
    assert_eq!(
        report.counts.stage_a_statuses.matched_unexpected_change,
        count as u64
    );
    assert_eq!(report.contract_statuses.undeclared_change, count as u64);
    assert_eq!(
        report.findings.len(),
        aegisrange::capture::MAX_CAPTURE_FINDING_DETAILS
    );
    assert!(report.findings_truncated);
    assert_eq!(
        report.record_details.len(),
        aegisrange::capture::MAX_CAPTURE_RECORD_DETAILS
    );
    assert!(report.record_details_truncated);
    assert!(
        serde_json::to_vec(&report).expect("serialize").len()
            <= aegisrange::capture::MAX_CAPTURE_REPORT_BYTES
    );
}

#[test]
fn truncation_violations_missing_destinations_and_type_mismatches_are_conservative() {
    let a = br#"{"ok":"abcdef","bad":"abcdef","typ":123,"miss":"abcdef"}"#;
    let b = br#"{"ok":"abc","bad":"abd","typ":"123","absent":null}"#;
    let pair = setup_pair(a, b);
    let rules = json!([
        {"id":"ok","op":"truncate","pointer":"/ok","max_bytes":3},
        {"id":"bad","op":"truncate","pointer":"/bad","max_bytes":3},
        {"id":"typ","op":"truncate","pointer":"/typ","max_bytes":3},
        {"id":"miss","op":"truncate","pointer":"/miss","max_bytes":3},
        {"id":"absent","op":"truncate","pointer":"/absent","max_bytes":3}
    ]);
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            rules,
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    let find = |id: &str| {
        report
            .findings
            .iter()
            .find(|finding| finding.rule_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    assert_eq!(find("ok").status, "declared_and_satisfied");
    assert_eq!(find("bad").status, "declared_but_violated");
    assert_eq!(find("bad").reason_code, "truncation_mismatch");
    assert_eq!(find("typ").reason_code, "source_type_mismatch");
    assert_eq!(find("miss").reason_code, "destination_missing");
    assert_eq!(report.counts.stage_a_statuses.matched_unexpected_change, 1);
}

#[test]
fn framing_only_differences_and_empty_line_count_changes_are_visible_not_semantic_loss() {
    let pair = setup_pair(b"{\"x\":1}\r\n\n{\"x\":2}", b"{\"x\":1}\n{\"x\":2}\r\n");
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([
                {"key":"k0","stage_a_record":0,"stage_b_record":0},
                {"key":"k1","stage_a_record":1,"stage_b_record":1}
            ]),
            json!([{"id":"x","op":"preserve","pointer":"/x"}]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    assert_eq!(
        report.counts.stage_a_statuses.matched_representation_only,
        2
    );
    assert_eq!(report.counts.stage_a_statuses.matched_unexpected_change, 0);
    assert_eq!(report.byte_comparison.terminator_different_pairs, 2);
    assert_eq!(report.byte_comparison.payload_byte_identical_pairs, 2);
    assert_eq!(report.byte_comparison.representation_only_pairs, 2);
    assert_eq!(report.stage_a.empty_line_count, 1);
    assert_eq!(report.stage_b.empty_line_count, 0);
    assert!(!report.byte_comparison.empty_line_count_equal);
    assert_eq!(report.contract_statuses.undeclared_change, 0);
    let earliest = report.earliest_observed_boundary.expect("framing boundary");
    assert_eq!(earliest.stage_a_record_index, 0);
}

#[test]
fn timestamp_rejects_year_zero_and_excessive_length() {
    let pair = setup_pair(
        b"{\"zero\":\"0000-01-01T01:00:00+01:00\",\"long\":\"2026-01-01T00:00:00Z \"}\n",
        b"{\"zero\":\"0000-01-01T00:00:00Z\",\"long\":\"2026-01-01T00:00:00Z\"}\n",
    );
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([
                {"id":"zero","op":"timestamp_normalize","pointer":"/zero"},
                {"id":"long","op":"timestamp_normalize","pointer":"/long"}
            ]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    for rule in ["zero", "long"] {
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.rule_id.as_deref() == Some(rule))
            .unwrap_or_else(|| panic!("missing {rule}"));
        assert_eq!(finding.status, "declared_but_violated");
        assert_eq!(finding.reason_code, "invalid_source_timestamp");
    }
}

#[test]
fn record_json_parse_fallback_is_unsupported_and_reports_no_rule_evaluations() {
    let pair = setup_pair(
        b"{\"big\":18446744073709551616}\n",
        b"{\"big\":18446744073709551617}\n",
    );
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([{"id":"r","op":"preserve","pointer":"/big"}]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    assert_eq!(report.counts.stage_a_statuses.unsupported, 1);
    assert_eq!(report.contract_statuses.unsupported, 1);
    assert!(report.findings.iter().any(|finding| {
        finding.status == "unsupported" && finding.reason_code == "record_json_unsupported"
    }));
    assert_eq!(report.record_details[0].rule_evaluations, None);
    assert_eq!(report.record_details[0].findings_count, 1);
}

#[test]
fn contract_only_violation_has_no_earliest_boundary_without_endpoint_difference() {
    let pair = setup_pair(b"{\"secret\":\"same\"}\n", b"{\"secret\":\"same\"}\n");
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([{"id":"rm","op":"remove","pointer":"/secret"}]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    assert_eq!(report.counts.stage_a_statuses.matched_unexpected_change, 1);
    assert!(report.earliest_observed_boundary.is_none());
    assert!(report.findings.iter().any(|finding| {
        finding.rule_id.as_deref() == Some("rm")
            && finding.status == "declared_but_violated"
            && finding.reason_code == "destination_present"
    }));
}

#[test]
fn long_multibyte_pointer_is_truncated_safely_and_flagged() {
    let key = "é".repeat(300);
    let a = format!("{{\"{}\":1}}\n", key);
    let b = format!("{{\"{}\":2}}\n", key);
    let pair = setup_pair(a.as_bytes(), b.as_bytes());
    let bundle = write_bundle(
        pair.dir.path(),
        "bundle.json",
        base_bundle(
            &pair,
            json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
            json!([]),
        ),
    );
    let report = compare_capture_bundle(&bundle).expect("compare");
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.status == "undeclared_change")
        .expect("undeclared finding");
    assert!(finding.pointer_truncated);
    assert!(finding.pointer.len() <= 512);
    assert!(finding.pointer.ends_with("..."));
    assert!(finding.pointer.starts_with('/'));
}

#[test]
fn bom_is_rejected_and_hardlink_sidecar_alias_and_active_wal_fail_closed() {
    let pair = setup_pair(b"{\"a\":1}\n", b"{\"a\":1}\n");
    let valid = base_bundle(
        &pair,
        json!([{"key":"k","stage_a_record":0,"stage_b_record":0}]),
        json!([]),
    );
    let bom_path = pair.dir.path().join("bom.json");
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(sealed_bundle(valid.clone()).as_bytes());
    fs::write(&bom_path, bom).expect("bom bundle");
    assert_eq!(
        validate_capture_bundle(&bom_path)
            .expect_err("bom rejected")
            .exit_code(),
        32
    );

    // Hardlink alias between the two stage stores is rejected.
    let hardlink = pair.dir.path().join("hardlink-a.db");
    fs::hard_link(&pair.store_a, &hardlink).expect("hardlink");
    let mut hardlink_value = valid.clone();
    hardlink_value["stage_a"]["store_path"] = json!("a.db");
    hardlink_value["stage_b"]["store_path"] = json!("hardlink-a.db");
    hardlink_value["stage_b"]["ingestion_id"] = json!(pair.ing_a);
    let hardlink_bundle = write_bundle(pair.dir.path(), "hardlink.json", hardlink_value);
    let error = validate_capture_bundle(&hardlink_bundle).expect_err("hardlink alias rejected");
    assert_eq!(error.exit_code(), 3);
    assert!(error.to_string().contains("distinct files"));

    // A bundle path resolving to a SQLite sidecar is a path conflict.
    let sidecar_alias = pair.dir.path().join("a.db-wal");
    fs::write(&sidecar_alias, sealed_bundle(valid.clone())).expect("sidecar alias bundle");
    let error = validate_capture_bundle(&sidecar_alias).expect_err("sidecar alias rejected");
    assert_eq!(error.exit_code(), 3);

    // Any existing active SQLite sidecar is refused without reading/mutating it.
    let wal = pair.dir.path().join("b.db-wal");
    fs::write(&wal, b"simulated-active-wal").expect("wal");
    let before = fs::read(&wal).expect("wal before");
    let bundle = write_bundle(pair.dir.path(), "wal-store.json", valid);
    let error = validate_capture_bundle(&bundle).expect_err("active wal refused");
    assert_eq!(error.exit_code(), 3);
    assert!(error.to_string().contains("active SQLite sidecar"));
    assert_eq!(fs::read(&wal).expect("wal after"), before);
    assert!(!pair.dir.path().join("b.db-shm").exists());
}

#[test]
fn golden_bundle_hash_and_id_vector_are_pinned() {
    let body = br#"{"bundle_contract":"aegis.capture.bundle/v1","contract":{"contract_version":"aegis.capture.contract/v1","rules":[]},"links":[],"stage_a":{"ingestion_id":"ing_00000000000000000000000000000000","stage_id":"a","store_path":"a.db"},"stage_b":{"ingestion_id":"ing_11111111111111111111111111111111","stage_id":"b","store_path":"b.db"}}"#;
    let hash = capture_bundle_hash(body);
    let id = capture_bundle_id(&hash);
    assert_eq!(
        hash,
        "blake3:fbfa244c8c29773af0f3afe2fc9c6eab4138f0a8d51196843f183639213996c4"
    );
    assert_eq!(id, "bnd_e78bf5594c9c81f0286fb3b9f7cb3604");
}
