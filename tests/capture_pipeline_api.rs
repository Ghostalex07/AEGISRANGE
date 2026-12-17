use aegisrange::capture::{
    diagnose_capture_bundle, validate_capture_bundle_any, validate_pipeline_bundle,
};
use aegisrange::experiment_contract::{canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{capture_pipeline_bundle_hash, capture_pipeline_bundle_id};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

struct Stage {
    id: String,
    store_name: String,
    ingestion_id: String,
}

fn setup_stages(dir: &Path, data: &[(&str, &str)]) -> Vec<Stage> {
    let mut stages = Vec::new();
    for (id, text) in data {
        let root = dir.join(format!("root-{id}"));
        fs::create_dir_all(&root).expect("root");
        fs::write(root.join("data.jsonl"), text).expect("dataset");
        let store_name = format!("{id}.db");
        let store_path = dir.join(&store_name);
        let store = Store::init(&store_path).expect("init store");
        let dataset_root = DatasetRoot::open(&root).expect("dataset root");
        let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
        let size = file.metadata().expect("metadata").len();
        let outcome = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect("ingest");
        stages.push(Stage {
            id: (*id).to_owned(),
            store_name,
            ingestion_id: outcome.ingestion_id,
        });
    }
    stages
}

fn seam_bundle(mut value: Value) -> String {
    {
        let object = value.as_object_mut().expect("bundle object");
        object.remove("bundle_id");
    }
    let text = serde_json::to_vec(&value).expect("bundle json");
    let parsed = parse_json_value(&text).expect("strict bundle");
    let canonical = canonicalize_json_value(&parsed).expect("canonical bundle");
    let hash = capture_pipeline_bundle_hash(&canonical);
    let id = capture_pipeline_bundle_id(&hash);
    value
        .as_object_mut()
        .expect("bundle object")
        .insert("bundle_id".to_owned(), json!(id));
    serde_json::to_string_pretty(&value).expect("bundle pretty")
}

fn stage_json(stage: &Stage) -> Value {
    json!({
        "stage_id": stage.id,
        "store_path": stage.store_name,
        "ingestion_id": stage.ingestion_id,
    })
}

fn boundary_json(
    boundary_id: &str,
    from_stage: &str,
    to_stage: &str,
    links: Value,
    rules: Value,
) -> Value {
    json!({
        "boundary_id": boundary_id,
        "from_stage": from_stage,
        "to_stage": to_stage,
        "links": links,
        "contract": {
            "contract_version": "aegis.capture.contract/v1",
            "rules": rules,
        }
    })
}

fn write_bundle(dir: &Path, name: &str, stages: &[Stage], boundaries: Value) -> PathBuf {
    let value = json!({
        "bundle_contract": "aegis.capture.bundle/v2",
        "bundle_id": "bnd_00000000000000000000000000000000",
        "pipeline_id": "phase6.2-test-pipeline",
        "stages": stages.iter().map(stage_json).collect::<Vec<_>>(),
        "boundaries": boundaries,
    });
    let path = dir.join(name);
    fs::write(&path, seam_bundle(value)).expect("write bundle");
    path
}

#[test]
fn four_stage_pipeline_tracks_expected_unexpected_and_restoration() {
    let dir = tempdir().expect("tempdir");
    let stages = setup_stages(
        dir.path(),
        &[
            (
                "raw",
                concat!(
                    "{\"id\":0,\"old\":\"v\",\"keep\":true}\n",
                    "{\"id\":1,\"field\":\"orig\",\"keep\":true}\n",
                    "{\"id\":2,\"keep\":true}\n"
                ),
            ),
            (
                "collector",
                concat!(
                    "{\"id\":0,\"new\":\"v\",\"keep\":true}\n",
                    "{\"id\":1,\"field\":\"orig\",\"keep\":true}\n",
                    "{\"id\":2,\"keep\":true}\n"
                ),
            ),
            (
                "normalizer",
                concat!(
                    "{\"id\":0,\"new\":\"v\",\"keep\":true}\n",
                    "{\"id\":1,\"keep\":true}\n",
                    "{\"id\":2,\"keep\":true,\"extra\":\"x\"}\n"
                ),
            ),
            (
                "storage",
                concat!(
                    "{\"id\":0,\"new\":\"v\",\"keep\":true}\n",
                    "{\"id\":1,\"field\":\"orig\",\"keep\":true}\n",
                    "{\"id\":2,\"keep\":true}\n"
                ),
            ),
        ],
    );
    let links = |base: u64, count: usize| {
        (0..count)
            .map(|offset| {
                json!({
                    "key": format!("k{}", base + offset as u64),
                    "from_record": offset,
                    "to_record": offset,
                })
            })
            .collect::<Vec<_>>()
    };
    let boundaries = json!([
        boundary_json(
            "raw-to-collector",
            "raw",
            "collector",
            Value::Array(links(0, 3)),
            json!([
                {"id":"rename-old","op":"rename","from":"/old","to":"/new"},
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-keep","op":"preserve","pointer":"/keep"}
            ]),
        ),
        boundary_json(
            "collector-to-normalizer",
            "collector",
            "normalizer",
            Value::Array(links(10, 3)),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-keep","op":"preserve","pointer":"/keep"}
            ]),
        ),
        boundary_json(
            "normalizer-to-storage",
            "normalizer",
            "storage",
            Value::Array(links(20, 3)),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-keep","op":"preserve","pointer":"/keep"}
            ]),
        ),
    ]);
    let bundle = write_bundle(dir.path(), "pipeline.json", &stages, boundaries);

    let validation = validate_pipeline_bundle(&bundle).expect("validate pipeline");
    assert_eq!(validation.status, "valid");
    assert_eq!(validation.stages.len(), 4);
    assert_eq!(validation.boundary_count, 3);
    assert_eq!(validation.link_declarations, 9);
    assert_eq!(validation.rule_count, 7);
    assert_eq!(
        validation.report_contract,
        "aegis.capture.validation-report/v2"
    );

    let before: Vec<Vec<u8>> = stages
        .iter()
        .map(|stage| fs::read(dir.path().join(&stage.store_name)).expect("store before"))
        .collect();
    let bundle_before = fs::read(&bundle).expect("bundle before");
    let report = diagnose_capture_bundle(&bundle).expect("diagnose");
    assert_eq!(report.report_contract, "aegis.capture.diagnosis-report/v1");
    assert_eq!(report.status, "diagnosed");
    assert_eq!(report.pipeline_id, "phase6.2-test-pipeline");
    assert_eq!(report.stages.len(), 4);
    assert_eq!(report.boundaries.len(), 3);
    assert_eq!(report.boundaries[0].from_stage_id, "raw");
    assert_eq!(report.boundaries[0].to_stage_id, "collector");
    assert_eq!(report.boundaries[0].counts.unambiguous_links, 3);
    assert_eq!(
        report.boundaries[0]
            .counts
            .from_statuses
            .matched_expected_change,
        1
    );
    assert_eq!(
        report.boundaries[0].counts.from_statuses.matched_unchanged,
        2
    );
    assert_eq!(
        report.boundaries[1].counts.from_statuses.matched_unchanged,
        1
    );
    assert_eq!(
        report.boundaries[1]
            .counts
            .from_statuses
            .matched_unexpected_change,
        2
    );
    assert_eq!(
        report.boundaries[2]
            .counts
            .to_statuses
            .matched_unexpected_change,
        2
    );

    assert_eq!(report.counts.link_declarations, 9);
    assert_eq!(report.counts.pairs_expected_change, 1);
    assert_eq!(report.counts.pairs_unexpected_change, 4);
    assert_eq!(report.counts.pairs_unchanged, 4);
    assert_eq!(report.counts.disappearance_observations, 0);
    assert_eq!(report.counts.appearance_without_continuity_observations, 0);
    assert_eq!(report.counts.restoration_observations, 2);
    assert_eq!(report.restoration_observations.len(), 2);
    assert!(report.restoration_observations.iter().any(|obs| {
        obs.boundary_id == "normalizer-to-storage"
            && obs.pointer == "/field"
            && obs.restored_to_stage_id == "collector"
            && obs.first_divergence_boundary_id == "collector-to-normalizer"
    }));
    assert!(report.restoration_observations.iter().any(|obs| {
        obs.boundary_id == "normalizer-to-storage"
            && obs.pointer == "/extra"
            && obs.restored_to_stage_id == "collector"
    }));

    let earliest = report
        .earliest_observed_divergence
        .as_ref()
        .expect("earliest divergence");
    assert_eq!(earliest.boundary_id, "collector-to-normalizer");
    assert_eq!(earliest.from_record_index, Some(1));
    assert_eq!(earliest.classification, "unexpected_transformation");
    assert_eq!(
        report
            .first_observations
            .expected_transformation
            .as_ref()
            .map(|o| o.boundary_id.as_str()),
        Some("raw-to-collector")
    );
    assert_eq!(
        report
            .first_observations
            .unexpected_transformation
            .as_ref()
            .map(|o| o.boundary_id.as_str()),
        Some("collector-to-normalizer")
    );
    assert!(report.first_observations.disappearance.is_none());
    assert!(report.first_observations.duplication.is_none());
    assert!(report.first_observations.ambiguity.is_none());
    assert!(
        report
            .first_observations
            .unsupported_transformation
            .is_none()
    );
    assert!(report.first_observations.unevaluable_boundary.is_none());

    // Evidence and bundle are immutable, and repeated diagnosis is byte-identical.
    let second = diagnose_capture_bundle(&bundle).expect("diagnose again");
    assert_eq!(
        serde_json::to_vec(&report).expect("report json"),
        serde_json::to_vec(&second).expect("second json")
    );
    for (stage, expected) in stages.iter().zip(before.iter()) {
        assert_eq!(
            &fs::read(dir.path().join(&stage.store_name)).expect("store after"),
            expected
        );
    }
    assert_eq!(fs::read(&bundle).expect("bundle after"), bundle_before);
}

#[test]
fn three_stage_pipeline_reports_duplication_ambiguity_and_unlinked_records() {
    let dir = tempdir().expect("tempdir");
    let stages = setup_stages(
        dir.path(),
        &[
            (
                "source",
                concat!(
                    "{\"id\":0,\"v\":\"one\"}\n",
                    "{\"id\":1,\"v\":\"two\"}\n",
                    "{\"id\":2,\"v\":\"three\"}\n",
                    "{\"id\":3,\"v\":\"drop\"}\n",
                    "{\"id\":4,\"v\":\"live\"}\n"
                ),
            ),
            (
                "forwarder",
                concat!(
                    "{\"id\":0,\"v\":\"one\"}\n",
                    "{\"id\":0,\"v\":\"one\"}\n",
                    "{\"id\":1,\"v\":\"two\"}\n",
                    "{\"id\":2,\"v\":\"three\"}\n",
                    "{\"id\":4,\"v\":\"live\"}\n",
                    "{\"id\":5,\"v\":\"new-at-forwarder\"}\n"
                ),
            ),
            (
                "indexer",
                concat!(
                    "{\"id\":3,\"v\":\"reappeared-looking\"}\n",
                    "{\"id\":5,\"v\":\"new-at-forwarder\"}\n"
                ),
            ),
        ],
    );
    let boundaries = json!([
        boundary_json(
            "source-to-forwarder",
            "source",
            "forwarder",
            json!([
                {"key":"dup","from_record":0,"to_record":0},
                {"key":"dup","from_record":0,"to_record":1},
                {"key":"amb","from_record":1,"to_record":2},
                {"key":"amb","from_record":2,"to_record":3},
                {"key":"live","from_record":4,"to_record":4}
            ]),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-v","op":"preserve","pointer":"/v"}
            ]),
        ),
        boundary_json(
            "forwarder-to-indexer",
            "forwarder",
            "indexer",
            json!([
                {"key":"new","from_record":5,"to_record":1}
            ]),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"preserve-v","op":"preserve","pointer":"/v"}
            ]),
        ),
    ]);
    let bundle = write_bundle(dir.path(), "pipeline.json", &stages, boundaries);
    let report = diagnose_capture_bundle(&bundle).expect("diagnose");

    let raw = &report.boundaries[0];
    assert_eq!(raw.counts.link_declarations, 5);
    assert_eq!(raw.counts.unique_link_keys, 3);
    assert_eq!(raw.counts.unambiguous_links, 3);
    assert_eq!(raw.counts.ambiguous_links, 2);
    assert_eq!(raw.counts.explicit_duplication_groups, 1);
    assert_eq!(raw.counts.duplicated_target_records, 1);
    assert_eq!(raw.counts.from_statuses.explicit_duplication_source, 1);
    assert_eq!(raw.counts.from_statuses.ambiguous, 2);
    assert_eq!(raw.counts.from_statuses.unlinked, 1);
    assert_eq!(raw.counts.from_statuses.matched_unchanged, 1);
    assert_eq!(raw.counts.to_statuses.matched_unchanged, 3);
    assert_eq!(raw.counts.to_statuses.ambiguous, 2);
    assert_eq!(raw.counts.to_statuses.unlinked, 1);

    let second = &report.boundaries[1];
    assert_eq!(second.counts.unambiguous_links, 1);
    assert_eq!(second.counts.from_statuses.unlinked, 5);
    assert_eq!(second.counts.to_statuses.matched_unchanged, 1);
    assert_eq!(second.counts.to_statuses.unlinked, 1);

    assert_eq!(report.counts.link_declarations, 6);
    assert_eq!(report.counts.unique_link_keys, 4);
    assert_eq!(report.counts.unambiguous_links, 4);
    assert_eq!(report.counts.ambiguous_links, 2);
    assert_eq!(report.counts.explicit_duplication_groups, 1);
    assert_eq!(report.counts.duplicated_target_records, 1);
    assert_eq!(report.counts.disappearance_observations, 6);
    assert_eq!(report.counts.appearance_without_continuity_observations, 2);
    assert_eq!(report.counts.restoration_observations, 0);
    assert_eq!(
        report
            .first_observations
            .duplication
            .as_ref()
            .map(|o| (o.boundary_id.as_str(), o.from_record_index)),
        Some(("source-to-forwarder", Some(0)))
    );
    assert_eq!(
        report
            .first_observations
            .ambiguity
            .as_ref()
            .map(|o| (o.boundary_id.as_str(), o.from_record_index)),
        Some(("source-to-forwarder", Some(1)))
    );
    assert_eq!(
        report
            .first_observations
            .disappearance
            .as_ref()
            .map(|o| (o.boundary_id.as_str(), o.from_record_index)),
        Some(("source-to-forwarder", Some(3)))
    );
    assert_eq!(
        report
            .first_observations
            .appearance_without_continuity
            .as_ref()
            .map(|o| (o.boundary_id.as_str(), o.to_record_index)),
        Some(("source-to-forwarder", Some(5)))
    );
    let earliest = report
        .earliest_observed_divergence
        .as_ref()
        .expect("earliest");
    assert_eq!(earliest.boundary_id, "source-to-forwarder");
    assert_eq!(earliest.classification, "ambiguous_correspondence");

    assert!(report.record_details.len() <= 500);
    assert!(report.findings.len() <= 500);
}

#[test]
fn malformed_linear_pipelines_and_unsupported_correspondence_are_rejected() {
    let dir = tempdir().expect("tempdir");
    let stages = setup_stages(
        dir.path(),
        &[
            ("a", "{\"id\":0}\n"),
            ("b", "{\"id\":0}\n"),
            ("c", "{\"id\":0}\n"),
        ],
    );

    // Two stages must use the v1 bundle contract; v2 requires at least three stages.
    let two = setup_stages(dir.path(), &[("x", "{\"id\":0}\n"), ("y", "{\"id\":0}\n")]);
    let bad_two = write_bundle(
        dir.path(),
        "two.json",
        &two,
        json!([boundary_json(
            "x-y",
            "x",
            "y",
            json!([{"key":"k","from_record":0,"to_record":0}]),
            json!([])
        )]),
    );
    assert_eq!(
        validate_pipeline_bundle(&bad_two)
            .expect_err("two-stage v2 invalid")
            .exit_code(),
        32
    );

    // Missing boundary.
    let missing = write_bundle(
        dir.path(),
        "missing.json",
        &stages,
        json!([boundary_json("a-b", "a", "b", json!([]), json!([])),]),
    );
    assert_eq!(
        validate_pipeline_bundle(&missing)
            .expect_err("missing")
            .exit_code(),
        32
    );

    // Wrong boundary order (and duplicate edge naming) rejected explicitly.
    let wrong_order = write_bundle(
        dir.path(),
        "order.json",
        &stages,
        json!([
            boundary_json("b-c", "b", "c", json!([]), json!([])),
            boundary_json("a-b", "a", "b", json!([]), json!([])),
        ]),
    );
    assert_eq!(
        validate_pipeline_bundle(&wrong_order)
            .expect_err("order")
            .exit_code(),
        32
    );

    // Branching attempt: second boundary does not connect adjacent stages.
    let branch = write_bundle(
        dir.path(),
        "branch.json",
        &stages,
        json!([
            boundary_json("a-b", "a", "b", json!([]), json!([])),
            boundary_json("a-c", "a", "c", json!([]), json!([])),
        ]),
    );
    assert_eq!(
        validate_pipeline_bundle(&branch)
            .expect_err("branch")
            .exit_code(),
        32
    );

    // Duplicate stage IDs.
    let mut duplicate_stage_stages =
        serde_json::to_value(stages.iter().map(stage_json).collect::<Vec<_>>()).unwrap();
    duplicate_stage_stages[2]["stage_id"] = json!("b");
    let duplicate_stage_bundle = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"p",
        "stages": duplicate_stage_stages,
        "boundaries": [
            boundary_json("a-b", "a", "b", json!([]), json!([])),
            boundary_json("b-b", "b", "b", json!([]), json!([]))
        ]
    });
    let path = dir.path().join("dup-stage.json");
    fs::write(&path, seam_bundle(duplicate_stage_bundle)).expect("write");
    assert_eq!(
        validate_pipeline_bundle(&path)
            .expect_err("duplicate stage")
            .exit_code(),
        32
    );

    // Many-to-one correspondence is rejected rather than guessed.
    let many_to_one = write_bundle(
        dir.path(),
        "many-to-one.json",
        &stages,
        json!([
            boundary_json(
                "a-b",
                "a",
                "b",
                json!([
                    {"key":"k1","from_record":0,"to_record":0},
                    {"key":"k2","from_record":0,"to_record":0}
                ]),
                json!([])
            ),
            boundary_json("b-c", "b", "c", json!([]), json!([]))
        ]),
    );
    assert_eq!(
        validate_pipeline_bundle(&many_to_one)
            .expect_err("many-to-one")
            .exit_code(),
        32
    );

    // One source record with two different keys is a conflicting claim.
    let conflicting = write_bundle(
        dir.path(),
        "conflict.json",
        &stages,
        json!([
            boundary_json(
                "a-b",
                "a",
                "b",
                json!([
                    {"key":"k1","from_record":0,"to_record":0},
                    {"key":"k2","from_record":0,"to_record":0}
                ]),
                json!([])
            ),
            boundary_json("b-c", "b", "c", json!([]), json!([]))
        ]),
    );
    assert_eq!(
        validate_pipeline_bundle(&conflicting)
            .expect_err("conflict")
            .exit_code(),
        32
    );

    // A valid bundle is still valid, and the auto dispatcher reports v2.
    let valid_links = json!([{"key":"k","from_record":0,"to_record":0}]);
    let valid = write_bundle(
        dir.path(),
        "valid.json",
        &stages,
        json!([
            boundary_json("a-b", "a", "b", valid_links.clone(), json!([])),
            boundary_json("b-c", "b", "c", valid_links, json!([]))
        ]),
    );
    let outcome = validate_capture_bundle_any(&valid).expect("auto validate");
    assert!(matches!(
        outcome,
        aegisrange::capture::CaptureValidationOutcome::MultiStage(_)
    ));
}

#[test]
fn semantic_statuses_and_value_restoration_are_conservative() {
    let dir = tempdir().expect("tempdir");
    let stages = setup_stages(
        dir.path(),
        &[
            (
                "raw",
                concat!(
                    "{\"id\":0}\n",
                    "{\"id\":1}\n",
                    "{\"id\":2,\"arr\":[1]}\n",
                    "{\"id\":3,\"ts\":\"2026-01-01T00:00:00Z\"}\n"
                ),
            ),
            (
                "collector",
                concat!(
                    "{\"id\":0}\n",
                    "{\"id\":1}\n",
                    "{\"id\":2,\"arr\":[1]}\n",
                    "{\"id\":3,\"ts\":\"2026-01-01T00:00:00Z\"}\n"
                ),
            ),
            (
                "normalizer",
                concat!(
                    "{\"id\":0,\"new\":\"x\"}\n",
                    "{\"id\":1}\n",
                    "{\"id\":2,\"n\":99999999999999999999999999999999999999}\n",
                    "{\"id\":3,\"ts\":\"2027-01-01T00:00:00Z\"}\n"
                ),
            ),
            (
                "storage",
                concat!(
                    "{\"id\":0,\"new\":\"x\"}\n",
                    "{\"id\":1}\n",
                    "{\"id\":2,\"n\":88888888888888888888888888888888888888}\n",
                    "{\"id\":3,\"ts\":\"2026-01-01T00:00:00Z\"}\n"
                ),
            ),
        ],
    );
    let links = |base: u64| {
        json!(
            (0..4)
                .map(|offset| json!({
                    "key": format!("k{}", base + offset as u64),
                    "from_record": offset,
                    "to_record": offset,
                }))
                .collect::<Vec<_>>()
        )
    };
    let boundaries = json!([
        boundary_json("raw-to-collector", "raw", "collector", links(0), json!([])),
        boundary_json(
            "collector-to-normalizer",
            "collector",
            "normalizer",
            links(10),
            json!([
                {"id":"rename-old","op":"rename","from":"/old","to":"/new"},
                {"id":"preserve-ts","op":"preserve","pointer":"/ts"},
                {"id":"unsupported-array-child","op":"preserve","pointer":"/arr/x"}
            ]),
        ),
        boundary_json(
            "normalizer-to-storage",
            "normalizer",
            "storage",
            links(20),
            json!([])
        ),
    ]);
    let bundle = write_bundle(dir.path(), "statuses.json", &stages, boundaries);
    let report = diagnose_capture_bundle(&bundle).expect("diagnose");

    let boundary = &report.boundaries[1];
    assert_eq!(boundary.counts.from_statuses.matched_unchanged, 1);
    assert_eq!(boundary.counts.from_statuses.matched_unknown, 1);
    assert_eq!(boundary.counts.from_statuses.matched_unexpected_change, 1);
    assert_eq!(boundary.counts.from_statuses.unsupported, 1);
    assert_eq!(boundary.contract_statuses.unknown, 1);
    assert_eq!(boundary.contract_statuses.unsupported, 1);
    assert_eq!(boundary.contract_statuses.declared_but_violated, 1);

    assert_eq!(report.counts.restoration_observations, 1);
    let restoration = &report.restoration_observations[0];
    assert_eq!(restoration.boundary_id, "normalizer-to-storage");
    assert_eq!(restoration.pointer, "/ts");
    assert_eq!(restoration.restored_to_stage_id, "collector");
    assert_eq!(
        restoration.first_divergence_boundary_id,
        "collector-to-normalizer"
    );

    let earliest = report
        .earliest_observed_divergence
        .as_ref()
        .expect("earliest");
    assert_eq!(earliest.boundary_id, "collector-to-normalizer");
    assert_eq!(earliest.from_record_index, Some(0));
    assert_eq!(earliest.classification, "evidence_insufficient");
    assert_eq!(
        report
            .first_observations
            .unexpected_transformation
            .as_ref()
            .map(|o| o.from_record_index),
        Some(Some(3))
    );
    assert_eq!(
        report
            .first_observations
            .unsupported_transformation
            .as_ref()
            .map(|o| o.from_record_index),
        Some(Some(2))
    );
    assert_eq!(
        report
            .first_observations
            .unevaluable_boundary
            .as_ref()
            .map(|o| o.from_record_index),
        Some(Some(0))
    );
    assert!(report.first_observations.expected_transformation.is_none());
}

#[test]
fn report_caps_keep_aggregate_counts_and_pipeline_limits_are_enforced() {
    let dir = tempdir().expect("tempdir");
    let text: String = (0..501)
        .map(|index| format!("{{\"id\":{index}}}\n"))
        .collect();
    let stages = setup_stages(dir.path(), &[("a", &text), ("b", &text), ("c", &text)]);
    let boundaries = json!([
        boundary_json("a-b", "a", "b", json!([]), json!([])),
        boundary_json("b-c", "b", "c", json!([]), json!([]))
    ]);
    let bundle = write_bundle(dir.path(), "cap.json", &stages, boundaries);
    let report = diagnose_capture_bundle(&bundle).expect("diagnose");
    assert_eq!(report.counts.link_declarations, 0);
    assert_eq!(report.counts.disappearance_observations, 1002);
    assert_eq!(
        report.counts.appearance_without_continuity_observations,
        1002
    );
    assert_eq!(report.record_details.len(), 500);
    assert!(report.record_details_truncated);
    assert_eq!(report.boundaries[0].counts.from_statuses.unlinked, 501);

    // 17 stages are rejected before opening any evidence.
    let seventeen = (0..17)
        .map(|index| Stage {
            id: format!("s{index}"),
            store_name: format!("s{index}.db"),
            ingestion_id: "ing_00000000000000000000000000000000".to_owned(),
        })
        .collect::<Vec<_>>();
    let stages_json = seventeen.iter().map(stage_json).collect::<Vec<_>>();
    let boundaries_json = (0..16)
        .map(|index| {
            boundary_json(
                &format!("b{index}"),
                &format!("s{index}"),
                &format!("s{}", index + 1),
                json!([]),
                json!([]),
            )
        })
        .collect::<Vec<_>>();
    let too_many = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"too-many-stages",
        "stages": stages_json,
        "boundaries": boundaries_json,
    });
    let path = dir.path().join("too-many.json");
    fs::write(&path, seam_bundle(too_many)).expect("write");
    assert_eq!(
        validate_pipeline_bundle(&path)
            .expect_err("limit")
            .exit_code(),
        32
    );

    // More than 256 total rules across boundaries is rejected.
    let rules = (0..129)
        .map(|index| json!({"id":format!("r{index}"),"op":"preserve","pointer":format!("/f{index}")}))
        .collect::<Vec<_>>();
    let stages = setup_stages(
        dir.path(),
        &[
            ("x", "{\"id\":0}\n"),
            ("y", "{\"id\":0}\n"),
            ("z", "{\"id\":0}\n"),
        ],
    );
    let too_many_rules = write_bundle(
        dir.path(),
        "rules.json",
        &stages,
        json!([
            boundary_json("x-y", "x", "y", json!([]), Value::Array(rules.clone())),
            boundary_json("y-z", "y", "z", json!([]), Value::Array(rules))
        ]),
    );
    assert_eq!(
        validate_pipeline_bundle(&too_many_rules)
            .expect_err("rule limit")
            .exit_code(),
        32
    );
}

#[test]
fn pipeline_path_aliasing_sidecars_and_invalid_graph_are_rejected_without_writes() {
    let dir = tempdir().expect("tempdir");
    let stages = setup_stages(
        dir.path(),
        &[
            ("a", "{\"id\":0}\n"),
            ("b", "{\"id\":0}\n"),
            ("c", "{\"id\":0}\n"),
        ],
    );
    // Duplicate stage stores must be rejected as a path conflict (exit 3).
    let mut duplicate_store_stages = stages.iter().map(stage_json).collect::<Vec<_>>();
    duplicate_store_stages[2]["store_path"] = json!(stages[0].store_name);
    let duplicate_store = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"alias",
        "stages": duplicate_store_stages,
        "boundaries": [
            boundary_json("a-b","a","b",json!([]),json!([])),
            boundary_json("b-c","b","c",json!([]),json!([]))
        ]
    });
    let path = dir.path().join("alias.json");
    fs::write(&path, seam_bundle(duplicate_store)).expect("write");
    assert_eq!(
        validate_pipeline_bundle(&path)
            .expect_err("alias")
            .exit_code(),
        3
    );

    // Existing WAL sidecar on any referenced store is refused fail-closed.
    let sidecar = dir.path().join(format!("{}-wal", stages[1].store_name));
    fs::write(&sidecar, b"wal").expect("wal");
    let valid = write_bundle(
        dir.path(),
        "valid.json",
        &stages,
        json!([
            boundary_json(
                "a-b",
                "a",
                "b",
                json!([{"key":"k","from_record":0,"to_record":0}]),
                json!([])
            ),
            boundary_json(
                "b-c",
                "b",
                "c",
                json!([{"key":"k","from_record":0,"to_record":0}]),
                json!([])
            )
        ]),
    );
    let err = diagnose_capture_bundle(&valid).expect_err("wal sidecar");
    assert_eq!(err.exit_code(), 3);
    fs::remove_file(&sidecar).expect("remove wal");

    // Bundle/store sidecar path conflict is rejected.
    let sidecar_bundle = dir.path().join(format!("{}-shm", stages[0].store_name));
    let valid_text = fs::read(&valid).expect("valid bundle bytes");
    fs::write(&sidecar_bundle, valid_text).expect("shm bundle");
    // The bundle is itself named like a store sidecar; reading it succeeds, path check refuses.
    assert_eq!(
        diagnose_capture_bundle(&sidecar_bundle)
            .expect_err("bundle sidecar alias")
            .exit_code(),
        3
    );
    fs::remove_file(&sidecar_bundle).expect("remove shm");

    // Duplicate boundary id / unknown field / duplicate JSON key are rejected.
    let dup_boundary = write_bundle(
        dir.path(),
        "dup-boundary.json",
        &stages,
        json!([
            boundary_json("same", "a", "b", json!([]), json!([])),
            boundary_json("same", "b", "c", json!([]), json!([]))
        ]),
    );
    assert_eq!(
        diagnose_capture_bundle(&dup_boundary)
            .expect_err("duplicate boundary id")
            .exit_code(),
        32
    );
    let unknown = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"unknown",
        "stages": stages.iter().map(stage_json).collect::<Vec<_>>(),
        "boundaries": [
            boundary_json("a-b","a","b",json!([]),json!([])),
            boundary_json("b-c","b","c",json!([]),json!([]))
        ],
        "extra":"nope"
    });
    let unknown_path = dir.path().join("unknown.json");
    fs::write(&unknown_path, seam_bundle(unknown)).expect("write unknown");
    assert_eq!(
        diagnose_capture_bundle(&unknown_path)
            .expect_err("unknown field")
            .exit_code(),
        32
    );

    // Normal diagnosis leaves no SQLite sidecar files behind.
    let report = diagnose_capture_bundle(&valid).expect("diagnose clean");
    assert_eq!(report.status, "diagnosed");
    for stage in &stages {
        for suffix in ["-wal", "-shm", "-journal"] {
            assert!(
                !dir.path()
                    .join(format!("{}{}", stage.store_name, suffix))
                    .exists()
            );
        }
    }
}

#[test]
fn golden_v2_bundle_hash_and_id_are_pinned() {
    let value = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"golden",
        "stages":[
            {"stage_id":"a","store_path":"a.db","ingestion_id":"ing_00000000000000000000000000000000"},
            {"stage_id":"b","store_path":"b.db","ingestion_id":"ing_11111111111111111111111111111111"},
            {"stage_id":"c","store_path":"c.db","ingestion_id":"ing_22222222222222222222222222222222"}
        ],
        "boundaries":[
            {"boundary_id":"a-b","from_stage":"a","to_stage":"b","links":[],"contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}},
            {"boundary_id":"b-c","from_stage":"b","to_stage":"c","links":[],"contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}}
        ]
    });
    let mut body = value.clone();
    body.as_object_mut().unwrap().remove("bundle_id");
    let text = serde_json::to_vec(&body).unwrap();
    let parsed = parse_json_value(&text).unwrap();
    let canonical = canonicalize_json_value(&parsed).unwrap();
    let hash = capture_pipeline_bundle_hash(&canonical);
    let id = capture_pipeline_bundle_id(&hash);
    assert_eq!(
        hash,
        "blake3:29259cfbe1b427b9db3e4deae59689fbb299f82b58719b241aa495d738ccc27b"
    );
    assert_eq!(id, "bnd_310b69afe80296eacbe3154a3ac82616");
}

#[test]
fn pipeline_parser_rejects_symlink_alias_hardlink_duplicate_json_bom_and_oversize() {
    let dir = tempdir().expect("tempdir");
    let stages = setup_stages(
        dir.path(),
        &[
            ("a", "{\"id\":0}\n"),
            ("b", "{\"id\":0}\n"),
            ("c", "{\"id\":0}\n"),
        ],
    );
    // Symlink alias to an existing stage store conflicts.
    let symlink_path = dir.path().join("c-link.db");
    std::os::unix::fs::symlink(dir.path().join(&stages[0].store_name), &symlink_path)
        .expect("symlink");
    let mut symlink_stages = stages.iter().map(stage_json).collect::<Vec<_>>();
    symlink_stages[2]["store_path"] = json!("c-link.db");
    let symlink_bundle = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"symlink",
        "stages": symlink_stages,
        "boundaries":[
            boundary_json("a-b","a","b",json!([]),json!([])),
            boundary_json("b-c","b","c",json!([]),json!([]))
        ]
    });
    let path = dir.path().join("symlink.json");
    fs::write(&path, seam_bundle(symlink_bundle)).expect("write");
    assert_eq!(
        diagnose_capture_bundle(&path)
            .expect_err("symlink")
            .exit_code(),
        3
    );

    // Hardlink to another stage store also conflicts by canonical path/equivalence.
    let hardlink_path = dir.path().join("c-hardlink.db");
    fs::hard_link(dir.path().join(&stages[0].store_name), &hardlink_path).expect("hardlink");
    let mut hardlink_stages = stages.iter().map(stage_json).collect::<Vec<_>>();
    hardlink_stages[2]["store_path"] = json!("c-hardlink.db");
    let hardlink_bundle = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"hardlink",
        "stages": hardlink_stages,
        "boundaries":[
            boundary_json("a-b","a","b",json!([]),json!([])),
            boundary_json("b-c","b","c",json!([]),json!([]))
        ]
    });
    let path = dir.path().join("hardlink.json");
    fs::write(&path, seam_bundle(hardlink_bundle)).expect("write");
    assert_eq!(
        diagnose_capture_bundle(&path)
            .expect_err("hardlink")
            .exit_code(),
        3
    );

    // BOM, duplicate keys, and oversized bundles fail closed at exit 32.
    let bom_path = dir.path().join("bom.json");
    let mut bom = vec![0xef, 0xbb, 0xbf];
    bom.extend_from_slice(b"{}");
    fs::write(&bom_path, bom).expect("write bom");
    assert_eq!(
        validate_pipeline_bundle(&bom_path)
            .expect_err("bom")
            .exit_code(),
        32
    );

    let duplicate_keys_path = dir.path().join("duplicate-keys.json");
    fs::write(
        &duplicate_keys_path,
        r#"{"bundle_contract":"aegis.capture.bundle/v2","bundle_contract":"aegis.capture.bundle/v2"}"#,
    )
    .expect("write dup");
    assert_eq!(
        validate_pipeline_bundle(&duplicate_keys_path)
            .expect_err("duplicate keys")
            .exit_code(),
        32
    );

    let oversized_path = dir.path().join("oversized.json");
    let oversized = fs::File::create(&oversized_path).expect("create oversized");
    oversized
        .set_len(16 * 1024 * 1024 + 1)
        .expect("sparse oversize");
    assert_eq!(
        validate_pipeline_bundle(&oversized_path)
            .expect_err("oversized")
            .exit_code(),
        32
    );
}

#[test]
fn expected_changes_apply_per_boundary_and_invalid_references_and_link_limits_fail() {
    let dir = tempdir().expect("tempdir");
    let stages = setup_stages(
        dir.path(),
        &[
            ("a", "{\"id\":0}\n"),
            ("b", "{\"id\":0,\"a\":\"x\"}\n"),
            ("c", "{\"id\":0,\"b\":\"y\"}\n"),
        ],
    );
    let links = json!([{"key":"k","from_record":0,"to_record":0}]);
    let boundaries = json!([
        boundary_json(
            "a-b",
            "a",
            "b",
            links.clone(),
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"add-a","op":"add","pointer":"/a","value":"x"}
            ]),
        ),
        boundary_json(
            "b-c",
            "b",
            "c",
            links,
            json!([
                {"id":"preserve-id","op":"preserve","pointer":"/id"},
                {"id":"remove-a","op":"remove","pointer":"/a"},
                {"id":"add-b","op":"add","pointer":"/b","value":"y"}
            ]),
        ),
    ]);
    let bundle = write_bundle(dir.path(), "expected.json", &stages, boundaries);
    let report = diagnose_capture_bundle(&bundle).expect("diagnose");
    assert_eq!(
        report.boundaries[0]
            .counts
            .from_statuses
            .matched_expected_change,
        1
    );
    assert_eq!(
        report.boundaries[1]
            .counts
            .from_statuses
            .matched_expected_change,
        1
    );
    assert_eq!(report.counts.pairs_expected_change, 2);
    assert_eq!(report.counts.pairs_unexpected_change, 0);
    assert!(report.earliest_observed_divergence.is_none());
    assert_eq!(
        report
            .first_observations
            .expected_transformation
            .as_ref()
            .map(|o| o.boundary_id.as_str()),
        Some("a-b")
    );

    // Out-of-range record references fail closed.
    let out_of_range = write_bundle(
        dir.path(),
        "out-of-range.json",
        &stages,
        json!([
            boundary_json(
                "a-b",
                "a",
                "b",
                json!([{"key":"k","from_record":9,"to_record":0}]),
                json!([])
            ),
            boundary_json(
                "b-c",
                "b",
                "c",
                json!([{"key":"k","from_record":0,"to_record":0}]),
                json!([])
            )
        ]),
    );
    assert_eq!(
        diagnose_capture_bundle(&out_of_range)
            .expect_err("range")
            .exit_code(),
        32
    );

    // More than 100,000 link declarations (even before per-link parsing) are rejected.
    let excessive_links = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"too-many-links",
        "stages":stages.iter().map(stage_json).collect::<Vec<_>>(),
        "boundaries":[
            {
                "boundary_id":"a-b",
                "from_stage":"a",
                "to_stage":"b",
                "links":vec![json!({}); 100_001],
                "contract":{"contract_version":"aegis.capture.contract/v1","rules":[]}
            },
            boundary_json("b-c","b","c",json!([]),json!([]))
        ]
    });
    let excessive_path = dir.path().join("too-many-links.json");
    fs::write(
        &excessive_path,
        serde_json::to_vec(&excessive_links).unwrap(),
    )
    .expect("write links");
    assert_eq!(
        validate_pipeline_bundle(&excessive_path)
            .expect_err("link limit")
            .exit_code(),
        32
    );
}

#[test]
fn contract_only_violations_on_unchanged_records_do_not_fabricate_observed_divergence() {
    let dir = tempdir().expect("tempdir");
    let line0 = "{\"id\":0,\"x\":\"present\"}\n";
    let line1 = "{\"id\":1,\"new\":\"x\"}\n";
    let data = format!("{line0}{line1}");
    let stages = setup_stages(
        dir.path(),
        &[("raw", &data), ("collector", &data), ("normalizer", &data)],
    );
    let links = |base: u64| {
        json!([
            {"key": format!("k{base}"), "from_record":0, "to_record":0},
            {"key": format!("k{}", base + 1), "from_record":1, "to_record":1}
        ])
    };
    let boundaries = json!([
        boundary_json("raw-to-collector", "raw", "collector", links(0), json!([])),
        boundary_json(
            "collector-to-normalizer",
            "collector",
            "normalizer",
            links(10),
            json!([
                {"id":"remove-x","op":"remove","pointer":"/x"},
                {"id":"rename-old","op":"rename","from":"/old","to":"/new"}
            ])
        )
    ]);
    let bundle = write_bundle(dir.path(), "contract-only.json", &stages, boundaries);
    let report = diagnose_capture_bundle(&bundle).expect("diagnose");
    let boundary = &report.boundaries[1];
    assert_eq!(boundary.counts.from_statuses.matched_unexpected_change, 1);
    assert_eq!(boundary.counts.from_statuses.matched_unknown, 1);
    assert_eq!(boundary.contract_statuses.declared_but_violated, 1);
    assert_eq!(boundary.contract_statuses.unknown, 1);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.rule_id.as_deref() == Some("remove-x"))
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.rule_id.as_deref() == Some("rename-old"))
    );
    assert!(
        report
            .first_observations
            .unexpected_transformation
            .is_none()
    );
    assert!(report.first_observations.unevaluable_boundary.is_none());
    assert!(report.first_observations.expected_transformation.is_none());
    assert!(report.earliest_observed_divergence.is_none());
    assert!(report.restoration_observations.is_empty());
    assert_eq!(report.counts.restoration_observations, 0);
}

#[test]
fn restoration_observations_are_capped_and_long_generated_pointers_are_handled() {
    let dir = tempdir().expect("tempdir");
    let mut fields = Vec::new();
    for index in 0..550 {
        fields.push(format!("\"f{index:03}\":\"v\""));
    }
    let full = format!("{{\"id\":0,{}}}\n", fields.join(","));
    let empty = "{\"id\":0}\n";
    let stages = setup_stages(
        dir.path(),
        &[
            ("raw", &full),
            ("collector", &full),
            ("normalizer", empty),
            ("storage", &full),
        ],
    );
    let links = |base: u64| json!([{"key": format!("k{base}"), "from_record":0, "to_record":0}]);
    let boundaries = json!([
        boundary_json("raw-to-collector", "raw", "collector", links(0), json!([])),
        boundary_json(
            "collector-to-normalizer",
            "collector",
            "normalizer",
            links(1),
            json!([])
        ),
        boundary_json(
            "normalizer-to-storage",
            "normalizer",
            "storage",
            links(2),
            json!([])
        )
    ]);
    let bundle = write_bundle(dir.path(), "restoration-cap.json", &stages, boundaries);
    let report = diagnose_capture_bundle(&bundle).expect("diagnose");
    assert_eq!(report.restoration_observations.len(), 500);
    assert!(report.restoration_observations_truncated);
    assert_eq!(report.counts.restoration_observations, 500);
    assert!(
        report
            .restoration_observations
            .iter()
            .all(|obs| obs.restored_to_stage_id == "collector")
    );

    // A generated JSON Pointer longer than the 1,024-byte contract pointer limit is
    // still tokenized for restoration reporting and safely truncated for output.
    let long_name = "a".repeat(1_200);
    let long_present = format!("{{\"id\":0,\"{long_name}\":\"v\"}}\n");
    let long_stages = setup_stages(
        dir.path(),
        &[
            ("raw2", &long_present),
            ("collector2", &long_present),
            ("normalizer2", empty),
            ("storage2", &long_present),
        ],
    );
    let long_boundaries = json!([
        boundary_json(
            "raw2-to-collector2",
            "raw2",
            "collector2",
            links(10),
            json!([])
        ),
        boundary_json(
            "collector2-to-normalizer2",
            "collector2",
            "normalizer2",
            links(11),
            json!([])
        ),
        boundary_json(
            "normalizer2-to-storage2",
            "normalizer2",
            "storage2",
            links(12),
            json!([])
        )
    ]);
    let long_bundle = write_bundle(
        dir.path(),
        "long-pointer.json",
        &long_stages,
        long_boundaries,
    );
    let long_report = diagnose_capture_bundle(&long_bundle).expect("diagnose long pointer");
    assert_eq!(long_report.restoration_observations.len(), 1);
    let observation = &long_report.restoration_observations[0];
    assert_eq!(observation.restored_to_stage_id, "collector2");
    assert!(observation.pointer_truncated);
    assert!(observation.pointer.len() <= 515);
}
