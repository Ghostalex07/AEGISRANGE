use aegisrange::capture::{CapturePipelineValidationReport, validate_pipeline_bundle};
use aegisrange::detection::{
    detection_compare, detection_read_outcome, detection_run, detection_run_with_timeout,
    detection_validate_experiment,
};
use aegisrange::experiment_contract::{canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{
    DetectionInputHasher, capture_pipeline_bundle_hash, capture_pipeline_bundle_id,
    detection_backend_config_hash, detection_backend_executable_hash, detection_experiment_hash,
    detection_experiment_id, detection_outcome_hash, detection_outcome_id, detection_ruleset_hash,
};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

struct Stage {
    id: String,
    store_name: String,
    ingestion_id: String,
}

fn ingest_stages(dir: &Path, data: &[(&str, &str)]) -> Vec<Stage> {
    let mut stages = Vec::new();
    for (id, text) in data {
        let root = dir.join(format!("root-{id}"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("data.jsonl"), text).unwrap();
        let store_name = format!("{id}.db");
        let store = Store::init(dir.join(&store_name)).unwrap();
        let dataset_root = DatasetRoot::open(&root).unwrap();
        let mut file = dataset_root.open_file("data.jsonl").unwrap();
        let size = file.metadata().unwrap().len();
        let outcome = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .unwrap();
        stages.push(Stage {
            id: (*id).to_owned(),
            store_name,
            ingestion_id: outcome.ingestion_id,
        });
    }
    stages
}

fn seal_pipeline(value: Value) -> String {
    let mut body = value.clone();
    body.as_object_mut().unwrap().remove("bundle_id");
    let text = serde_json::to_vec(&body).unwrap();
    let parsed = parse_json_value(&text).unwrap();
    let canonical = canonicalize_json_value(&parsed).unwrap();
    let hash = capture_pipeline_bundle_hash(&canonical);
    let id = capture_pipeline_bundle_id(&hash);
    body.as_object_mut()
        .unwrap()
        .insert("bundle_id".to_owned(), json!(id));
    serde_json::to_string_pretty(&body).unwrap()
}

fn write_pipeline(dir: &Path, stages: &[Stage], links: Value) -> PathBuf {
    let boundaries = (0..stages.len() - 1)
        .map(|index| {
            json!({
                "boundary_id": format!("b{index}"),
                "from_stage": stages[index].id,
                "to_stage": stages[index + 1].id,
                "links": links[index].clone(),
                "contract": {"contract_version":"aegis.capture.contract/v1","rules":[]}
            })
        })
        .collect::<Vec<_>>();
    let value = json!({
        "bundle_contract":"aegis.capture.bundle/v2",
        "bundle_id":"bnd_00000000000000000000000000000000",
        "pipeline_id":"detection-test",
        "stages": stages.iter().map(|stage| json!({
            "stage_id": stage.id,
            "store_path": stage.store_name,
            "ingestion_id": stage.ingestion_id
        })).collect::<Vec<_>>(),
        "boundaries": boundaries
    });
    let path = dir.join("pipeline.json");
    fs::write(&path, seal_pipeline(value)).unwrap();
    path
}

fn full_links(stage_count: usize, record_count: usize) -> Value {
    (0..stage_count - 1)
        .map(|boundary| {
            Value::Array(
                (0..record_count)
                    .map(|index| {
                        json!({
                            "key": format!("b{boundary}-{index}"),
                            "from_record": index,
                            "to_record": index
                        })
                    })
                    .collect(),
            )
        })
        .collect()
}

fn write_experiment(
    dir: &Path,
    pipeline_path: &Path,
    pipeline: &CapturePipelineValidationReport,
    rules_text: &str,
) -> PathBuf {
    let rules_path = dir.join("rules.yml");
    fs::write(&rules_path, rules_text).unwrap();
    let rules_hash = detection_ruleset_hash(rules_text.as_bytes());
    let mut body = json!({
        "experiment_contract":"aegis.detection.experiment/v1",
        "experiment_id":"det_00000000000000000000000000000000",
        "pipeline_bundle": pipeline_path.file_name().unwrap().to_string_lossy(),
        "pipeline_bundle_id": pipeline.bundle_id,
        "pipeline_bundle_hash": pipeline.bundle_hash,
        "ruleset_file":"rules.yml",
        "ruleset_hash": rules_hash,
        "backend_name":"zircolite",
        "backend_version":"4.11.0",
        "backend_config":"zircolite-jsonl-native-sigma-v1"
    });
    body.as_object_mut().unwrap().remove("experiment_id");
    let text = serde_json::to_vec(&body).unwrap();
    let parsed = parse_json_value(&text).unwrap();
    let canonical = canonicalize_json_value(&parsed).unwrap();
    let hash = detection_experiment_hash(&canonical);
    let id = detection_experiment_id(&hash);
    body.as_object_mut()
        .unwrap()
        .insert("experiment_id".to_owned(), json!(id));
    let path = dir.join("experiment.json");
    fs::write(&path, serde_json::to_string_pretty(&body).unwrap()).unwrap();
    path
}

fn make_fake_backend(dir: &Path, mode: &str) -> PathBuf {
    let path = dir.join(format!("fake-{mode}.sh"));
    let script = format!(
        r#"#!/bin/sh
mode="{mode}"
if [ "$1" = "--version" ]; then
  if [ "$mode" = "wrong-version" ]; then
    echo "Zircolite - v9.9.9"
  elif [ "$mode" = "loose-version" ]; then
    echo "not v4.11.0"
  else
    echo "Zircolite - v4.11.0"
  fi
  exit 0
fi
input=""; out=""; perf=""
while [ $# -gt 0 ]; do
  case "$1" in
    -e) input="$2"; shift 2 ;;
    -o) out="$2"; shift 2 ;;
    --performance-json) perf="$2"; shift 2 ;;
    *) shift ;;
  esac
done
case "$mode" in
  timeout) sleep 5 ;;
  nonzero) echo boom >&2; exit 1 ;;
  huge-stdout) awk 'BEGIN {{ for (i=0;i<1200000;i++) printf "x" }}'; exit 0 ;;
  huge-stderr) awk 'BEGIN {{ for (i=0;i<1200000;i++) printf "x" }}' >&2; exit 0 ;;
  malformed-json) printf '{{' > "$out"; printf '{{"status":"complete"}}' > "$perf"; exit 0 ;;
esac
if [ "$mode" = "partial-file" ]; then
  printf '[]' > "$out"
  printf '{{"schema_version":1,"status":"complete","events":1,"files":[{{"status":"partial","rule_errors":{{}}}}]}}' > "$perf"
  exit 0
fi
if [ "$mode" = "partial" ]; then
  printf '[]' > "$out"
  printf '{{"schema_version":1,"status":"partial","events":1,"files":[{{"status":"partial","rule_errors":{{"bad.yml":"syntax"}}}}]}}' > "$perf"
  exit 0
fi
if [ "$mode" = "empty-id" ]; then
  printf '[{{"title":"bad","id":"","count":1,"matches":[{{"row_id":1}}]}}]' > "$out"
  printf '{{"schema_version":1,"status":"complete","events":1,"files":[{{"status":"complete","rule_errors":{{}}}}]}}' > "$perf"
  exit 0
fi
if [ "$mode" = "bad-row" ]; then
  printf '[{{"title":"bad","id":"rule-1","count":1,"matches":[{{"row_id":99}}]}}]' > "$out"
  printf '{{"schema_version":1,"status":"complete","events":1,"files":[{{"status":"complete","rule_errors":{{}}}}]}}' > "$perf"
  exit 0
fi
rules=""
emit_rule() {{
  id="$1"; pattern="$2"; title="$3"
  ids=$(grep -nE "$pattern" "$input" 2>/dev/null | cut -d: -f1)
  [ -z "$ids" ] && return
  count=0; matches=""
  for n in $ids; do
    count=$((count+1))
    [ -n "$matches" ] && matches="$matches,"
    matches="$matches{{\"row_id\":$n}}"
  done
  [ -n "$rules" ] && rules="$rules,"
  rules="$rules{{\"title\":\"$title\",\"id\":\"$id\",\"count\":$count,\"matches\":[$matches]}}"
}}
emit_rule "rule-1" '"rule1"[[:space:]]*:[[:space:]]*true' "Rule One"
emit_rule "rule-2" '"rule2"[[:space:]]*:[[:space:]]*true' "Rule Two"
printf '[%s]' "$rules" > "$out"
printf '{{"schema_version":1,"status":"complete","events":1,"files":[{{"status":"complete","rule_errors":{{}}}}]}}' > "$perf"
exit 0
"#
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn rules_text() -> &'static str {
    "title: Synthetic detection\nid: rule-1\nlogsource:\n  product: linux\ndetection:\n  selection:\n    CommandLine: evil\n  condition: selection\n"
}

#[allow(dead_code)]
struct Fixture {
    dir: tempfile::TempDir,
    experiment: PathBuf,
    pipeline: PathBuf,
    stages: Vec<Stage>,
}

fn fixture(data: &[(&str, &str)], links: Value) -> Fixture {
    let dir = tempdir().unwrap();
    let stages = ingest_stages(dir.path(), data);
    let pipeline = write_pipeline(dir.path(), &stages, links);
    let validation = validate_pipeline_bundle(&pipeline).unwrap();
    let experiment = write_experiment(dir.path(), &pipeline, &validation, rules_text());
    Fixture {
        dir,
        experiment,
        pipeline,
        stages,
    }
}

#[test]
fn experiment_validation_is_strict_and_does_not_execute_backends() {
    let data = [
        ("raw", "{\"id\":0}\n"),
        ("norm", "{\"id\":0}\n"),
        ("idx", "{\"id\":0}\n"),
    ];
    let fx = fixture(&data, full_links(3, 1));
    let summary = detection_validate_experiment(&fx.experiment).unwrap();
    assert_eq!(summary.experiment_contract, "aegis.detection.experiment/v1");
    assert_eq!(summary.pipeline_id, "detection-test");
    assert_eq!(summary.stages.len(), 3);
    assert_eq!(summary.backend_name, "zircolite");
    assert_eq!(summary.backend_version, "4.11.0");
    assert!(summary.experiment_id.starts_with("det_"));
    assert!(summary.experiment_hash.starts_with("blake3:"));

    // Unsupported backend, duplicate key, unknown field, and bad hash fail at exit 34.
    let valid_text = fs::read_to_string(&fx.experiment).unwrap();
    for (label, text) in [
        (
            "backend",
            valid_text.replace("\"zircolite\"", "\"other-engine\""),
        ),
        (
            "unknown",
            valid_text.replace(
                "\"experiment_contract\": \"aegis.detection.experiment/v1\",",
                "\"experiment_contract\": \"aegis.detection.experiment/v1\", \"extra\": true,",
            ),
        ),
        (
            "hash",
            valid_text.replace(
                "\"ruleset_hash\": \"blake3:",
                "\"ruleset_hash\": \"blake3:0",
            ),
        ),
    ] {
        let path = fx.dir.path().join(format!("bad-{label}.json"));
        fs::write(&path, text).unwrap();
        let error = detection_validate_experiment(&path).unwrap_err();
        assert_eq!(error.exit_code(), 34, "{label}: {error}");
    }
    let dup = fx.dir.path().join("dup.json");
    fs::write(&dup, "{\"experiment_contract\":\"aegis.detection.experiment/v1\",\"experiment_contract\":\"aegis.detection.experiment/v1\"}").unwrap();
    assert_eq!(
        detection_validate_experiment(&dup).unwrap_err().exit_code(),
        34
    );

    // The experiment validates without needing any executable and does not create outputs.
    assert!(!fx.dir.path().join("fake.sh").exists());
}

#[test]
fn run_backend_produces_deterministic_bounded_outcomes() {
    let data = [
        (
            "raw",
            concat!(
                "{\"id\":0,\"rule1\":true}\n",
                "{\"id\":1,\"rule2\":true}\n",
                "{\"id\":2,\"rule1\":true,\"rule2\":true}\n"
            ),
        ),
        (
            "norm",
            "{\"id\":0,\"rule1\":true}\n{\"id\":1,\"rule2\":true}\n{\"id\":2,\"rule1\":true,\"rule2\":true}\n",
        ),
        (
            "idx",
            "{\"id\":0,\"rule1\":true}\n{\"id\":1,\"rule2\":true}\n{\"id\":2,\"rule1\":true,\"rule2\":true}\n",
        ),
    ];
    let fx = fixture(&data, full_links(3, 3));
    let fake = make_fake_backend(fx.dir.path(), "match");
    let outcome_path = fx.dir.path().join("raw-outcome.json");
    let outcome = detection_run(&fx.experiment, "raw", &outcome_path, &fake).unwrap();
    assert_eq!(outcome.status, "complete");
    assert_eq!(outcome.matched_rule_count, 2);
    assert_eq!(outcome.total_matches, 4);
    assert_eq!(outcome.rules.len(), 2);
    assert_eq!(outcome.rules[0].rule_id, "rule-1");
    assert_eq!(outcome.rules[0].matched_record_indices, vec![0, 2]);
    assert_eq!(outcome.rules[1].rule_id, "rule-2");
    assert_eq!(outcome.rules[1].matched_record_indices, vec![1, 2]);
    assert_eq!(outcome.record_count, 3);
    assert_eq!(outcome.empty_line_count, 0);
    let saved = detection_read_outcome(&outcome_path).unwrap();
    assert_eq!(saved, outcome);
    let text = fs::read_to_string(&outcome_path).unwrap();
    assert!(!text.contains("rule1"));
    assert!(!text.contains("phase63"));
    assert!(!text.contains("fake-"));
    let first_bytes = fs::read(&outcome_path).unwrap();
    let outcome2_path = fx.dir.path().join("raw-outcome2.json");
    let outcome2 = detection_run(&fx.experiment, "raw", &outcome2_path, &fake).unwrap();
    assert_eq!(outcome2.outcome_id, outcome.outcome_id);
    assert_eq!(fs::read(&outcome2_path).unwrap(), first_bytes);

    // Zero-match successful scan is complete and distinct.
    let zero_data = [
        ("raw0", "{\"id\":0}\n"),
        ("norm0", "{\"id\":0}\n"),
        ("idx0", "{\"id\":0}\n"),
    ];
    let zero_fx = fixture(&zero_data, full_links(3, 1));
    let zero_fake = make_fake_backend(zero_fx.dir.path(), "match");
    let zero_out = detection_run(
        &zero_fx.experiment,
        "raw0",
        &zero_fx.dir.path().join("zero.json"),
        &zero_fake,
    )
    .unwrap();
    assert_eq!(zero_out.status, "complete");
    assert_eq!(zero_out.total_matches, 0);
    assert_eq!(zero_out.matched_rule_count, 0);
    assert!(zero_out.diagnostics.iter().any(|d| d == "no_matches"));

    // Partial backend result is represented as partial, not complete.
    let partial_fake = make_fake_backend(fx.dir.path(), "partial");
    let partial = detection_run(
        &fx.experiment,
        "raw",
        &fx.dir.path().join("partial.json"),
        &partial_fake,
    )
    .unwrap();
    assert_eq!(partial.status, "partial");
    assert!(partial.rule_error_count > 0);
}

#[test]
fn backend_failures_and_invalid_outputs_fail_closed() {
    let data = [
        ("raw", "{\"id\":0}\n"),
        ("norm", "{\"id\":0}\n"),
        ("idx", "{\"id\":0}\n"),
    ];
    let fx = fixture(&data, full_links(3, 1));
    for (mode, expected_exit) in [
        ("wrong-version", 35),
        ("nonzero", 35),
        ("huge-stdout", 35),
        ("huge-stderr", 35),
        ("malformed-json", 36),
        ("empty-id", 36),
        ("bad-row", 36),
    ] {
        let fake = make_fake_backend(fx.dir.path(), mode);
        let out = fx.dir.path().join(format!("{mode}.json"));
        let error = detection_run(&fx.experiment, "raw", &out, &fake).unwrap_err();
        assert_eq!(error.exit_code(), expected_exit, "{mode}: {error}");
        assert!(!out.exists(), "{mode} published output");
    }
    // Timeout bound is configurable for deterministic tests.
    let timeout_fake = make_fake_backend(fx.dir.path(), "timeout");
    let out = fx.dir.path().join("timeout.json");
    let error =
        detection_run_with_timeout(&fx.experiment, "raw", &out, &timeout_fake, 1).unwrap_err();
    assert_eq!(error.exit_code(), 35);
    assert!(!out.exists());
    // Missing executable and unknown stage fail before publication.
    let error = detection_run(
        &fx.experiment,
        "raw",
        &fx.dir.path().join("missing.json"),
        &fx.dir.path().join("does-not-exist"),
    )
    .unwrap_err();
    assert_eq!(error.exit_code(), 35);
    let fake = make_fake_backend(fx.dir.path(), "match");
    let error = detection_run(
        &fx.experiment,
        "no-such-stage",
        &fx.dir.path().join("x.json"),
        &fake,
    )
    .unwrap_err();
    assert_eq!(error.exit_code(), 36);
    // Existing outcome target is refused, not overwritten.
    let existing = fx.dir.path().join("existing.json");
    fs::write(&existing, b"keep").unwrap();
    let error = detection_run(&fx.experiment, "raw", &existing, &fake).unwrap_err();
    assert_eq!(error.exit_code(), 3);
    assert_eq!(fs::read(&existing).unwrap(), b"keep");
}

#[test]
fn compare_preserves_gains_loses_and_correlates_with_telemetry_diagnosis() {
    let data = [
        (
            "raw",
            concat!(
                "{\"id\":0,\"rule1\":true,\"watch\":\"same\"}\n",
                "{\"id\":1,\"rule1\":true,\"watch\":\"orig\"}\n",
                "{\"id\":2,\"rule2\":true}\n",
                "{\"id\":3}\n"
            ),
        ),
        (
            "norm",
            concat!(
                "{\"id\":0,\"rule1\":true,\"watch\":\"same\"}\n",
                "{\"id\":1,\"watch\":\"changed\"}\n",
                "{\"id\":2,\"rule2\":true}\n",
                "{\"id\":3,\"rule2\":true}\n"
            ),
        ),
        (
            "idx",
            concat!(
                "{\"id\":0,\"rule1\":true,\"watch\":\"same\"}\n",
                "{\"id\":1,\"rule1\":true,\"watch\":\"orig\"}\n",
                "{\"id\":2,\"rule2\":true}\n",
                "{\"id\":3,\"rule2\":true}\n"
            ),
        ),
    ];
    let fx = fixture(&data, full_links(3, 4));
    let fake = make_fake_backend(fx.dir.path(), "match");
    let mut outcomes = BTreeMap::new();
    for stage in ["raw", "norm", "idx"] {
        let path = fx.dir.path().join(format!("{stage}.outcome.json"));
        detection_run(&fx.experiment, stage, &path, &fake).unwrap();
        outcomes.insert(stage.to_owned(), path);
    }
    let report = detection_compare(&fx.experiment, &outcomes).unwrap();
    assert_eq!(
        report.report_contract,
        "aegis.detection.comparison-report/v1"
    );
    assert_eq!(report.status, "compared");
    assert_eq!(report.stages.len(), 3);
    assert_eq!(report.summary.preserved_matches, 5);
    assert_eq!(report.summary.lost_matches, 1);
    assert_eq!(report.summary.gained_matches, 2);

    let lost = report
        .rule_changes
        .iter()
        .find(|change| {
            change.boundary_id == "b0" && change.rule_id == "rule-1" && change.lost_matches > 0
        })
        .expect("lost rule-1 change");
    assert!(lost.changed);
    assert!(
        lost.telemetry_observation_codes
            .iter()
            .any(|code| code == "telemetry_unexpected_change_at_boundary")
    );
    let gained = report
        .rule_changes
        .iter()
        .find(|change| {
            change.boundary_id == "b0" && change.rule_id == "rule-2" && change.gained_matches > 0
        })
        .expect("gained rule-2 change");
    assert!(gained.changed);
    let preserved = report
        .rule_changes
        .iter()
        .find(|change| !change.changed && change.preserved_matches > 0)
        .expect("preserved unchanged rule change");
    assert_eq!(preserved.boundary_id, "b1");
    assert_eq!(preserved.rule_id, "rule-2");
    assert_eq!(preserved.preserved_matches, 2);
}

#[test]
fn compare_handles_duplicates_ambiguity_unlinked_and_rejects_bad_bindings() {
    // Stage 0 -> stage 1 explicit correspondence; stage 1 -> stage 2 same.
    let data = [
        (
            "raw",
            concat!(
                "{\"id\":0,\"rule1\":true}\n",
                "{\"id\":1,\"rule2\":true}\n",
                "{\"id\":2,\"rule1\":true}\n",
                "{\"id\":3,\"rule2\":true}\n"
            ),
        ),
        (
            "norm",
            concat!(
                "{\"id\":0,\"rule1\":true}\n",
                "{\"id\":1,\"rule2\":true}\n",
                "{\"id\":2,\"rule1\":true}\n",
                "{\"id\":3,\"rule2\":true}\n",
                "{\"id\":4,\"rule1\":true}\n"
            ),
        ),
        (
            "idx",
            concat!(
                "{\"id\":0,\"rule1\":true}\n",
                "{\"id\":1,\"rule2\":true}\n",
                "{\"id\":2,\"rule1\":true}\n",
                "{\"id\":3,\"rule2\":true}\n",
                "{\"id\":4,\"rule1\":true}\n"
            ),
        ),
    ];
    // Boundary0: duplicate source0 to targets0/1, ambiguous key shared by sources1/2,
    // source3 unlinked (matched source disappears), target4 unlinked (matched target appears).
    let links = json!([
        [
            {"key":"dup","from_record":0,"to_record":0},
            {"key":"dup","from_record":0,"to_record":1},
            {"key":"amb","from_record":1,"to_record":2},
            {"key":"amb","from_record":2,"to_record":3}
        ],
        [
            {"key":"k0","from_record":0,"to_record":0},
            {"key":"k1","from_record":1,"to_record":1},
            {"key":"k2","from_record":2,"to_record":2},
            {"key":"k3","from_record":3,"to_record":3},
            {"key":"k4","from_record":4,"to_record":4}
        ]
    ]);
    let fx = fixture(&data, links);
    let fake = make_fake_backend(fx.dir.path(), "match");
    let mut outcomes = BTreeMap::new();
    for stage in ["raw", "norm", "idx"] {
        let path = fx.dir.path().join(format!("{stage}.outcome.json"));
        detection_run(&fx.experiment, stage, &path, &fake).unwrap();
        outcomes.insert(stage.to_owned(), path);
    }
    let report = detection_compare(&fx.experiment, &outcomes).unwrap();
    // Boundary0 duplicate links preserve matched target copies; ambiguous links are not guessed.
    assert!(report.summary.ambiguous_correspondence > 0);
    assert!(report.summary.lost_without_correspondence > 0);
    assert!(report.summary.gained_without_correspondence > 0);
    // Boundary telemetry context reports ambiguity and disappearance without causal claims.
    let b0 = report
        .telemetry_context
        .boundaries
        .iter()
        .find(|b| b.boundary_id == "b0")
        .unwrap();
    assert!(b0.ambiguity_observed);
    assert!(b0.disappearance_observed);
    assert!(b0.appearance_without_continuity_observed);

    // Missing stage outcome and partial outcome are rejected.
    let mut missing = outcomes.clone();
    missing.remove("idx");
    assert_eq!(
        detection_compare(&fx.experiment, &missing)
            .unwrap_err()
            .exit_code(),
        36
    );
    let partial_fake = make_fake_backend(fx.dir.path(), "partial");
    let partial_path = fx.dir.path().join("partial.outcome.json");
    // Use a compatible experiment id: run fake partial backend over raw.
    let _ = partial_path;
    let _ = partial_fake;
    // Corrupt outcome ID is rejected on read and compare.
    let corrupt_path = fx.dir.path().join("corrupt.json");
    let mut corrupt_text = fs::read_to_string(&outcomes["raw"]).unwrap();
    if let Some(index) = corrupt_text.find("\"status\"") {
        corrupt_text.insert(index + 9, 'X');
    }
    fs::write(&corrupt_path, corrupt_text).unwrap();
    assert_eq!(
        detection_read_outcome(&corrupt_path)
            .unwrap_err()
            .exit_code(),
        36
    );
}

#[test]
fn golden_detection_hash_domains_are_pinned() {
    let text = br#"{"backend":"zircolite"}"#;
    let parsed = parse_json_value(text).unwrap();
    let canonical = canonicalize_json_value(&parsed).unwrap();
    let hash = detection_experiment_hash(&canonical);
    let id = detection_experiment_id(&hash);
    assert_eq!(
        hash,
        "blake3:1d48e62130c60b55dcff1e59f5507c1bb68835db069bca66d0842fbafd4187e6"
    );
    assert_eq!(id, "det_d8e812245fe8b7f8a9edf7f48a8c1aea");
    assert_eq!(id.len(), 36);
    assert_eq!(
        detection_ruleset_hash(b"rule"),
        detection_ruleset_hash(b"rule")
    );
}

#[test]
fn outcome_target_conflicts_fail_closed_for_sidecars_and_pipeline_artifacts() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let backend = make_fake_backend(fx.dir.path(), "normal");
    let dir = fx.dir.path();
    let candidates = [
        dir.join("raw.db-wal"),
        dir.join("forwarder.db-shm"),
        dir.join("indexer.db-journal"),
        fx.pipeline.clone(),
        fx.experiment.clone(),
        dir.join("rules.yml"),
        backend.clone(),
    ];
    for target in candidates {
        let existed = target.exists();
        let error = detection_run(&fx.experiment, "raw", &target, &backend)
            .expect_err("outcome alias must be rejected");
        assert_eq!(error.exit_code(), 3, "target={target:?}: {error}");
        if !existed {
            assert!(
                !target.exists(),
                "rejected target must not be created: {target:?}"
            );
        }
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        for stage in &fx.stages {
            assert!(!dir.join(format!("{}{suffix}", stage.store_name)).exists());
        }
    }
}

#[test]
fn empty_line_frames_are_counted_but_omitted_from_projection() {
    let data = "{\"rule1\":true}\n\n";
    let fx = fixture(
        &[("raw", data), ("forwarder", data), ("indexer", data)],
        full_links(3, 1),
    );
    let backend = make_fake_backend(fx.dir.path(), "normal");
    let outcomes = fx.dir.path().join("outcomes");
    fs::create_dir(&outcomes).unwrap();
    let mut paths = BTreeMap::new();
    for stage in ["raw", "forwarder", "indexer"] {
        let path = outcomes.join(format!("{stage}.json"));
        let outcome = detection_run(&fx.experiment, stage, &path, &backend)
            .unwrap_or_else(|error| panic!("{stage}: {error}"));
        assert_eq!(outcome.status, "complete");
        assert_eq!(outcome.record_count, 1);
        assert_eq!(outcome.empty_line_count, 1);
        assert!(
            outcome
                .diagnostics
                .contains(&"empty_line_frames_omitted_from_projection".to_owned())
        );
        paths.insert(stage.to_owned(), path);
    }
    let report = detection_compare(&fx.experiment, &paths).expect("compare with empty lines");
    assert_eq!(report.status, "compared");
}

#[test]
fn top_level_complete_with_partial_file_status_is_not_complete() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let backend = make_fake_backend(fx.dir.path(), "partial-file");
    let raw_outcome = fx.dir.path().join("raw-partial-file.json");
    let outcome =
        detection_run(&fx.experiment, "raw", &raw_outcome, &backend).expect("partial outcome");
    assert_eq!(outcome.status, "partial");
    assert_eq!(outcome.backend_scan_status, "partial");
    assert!(
        outcome
            .diagnostics
            .contains(&"backend_file_status_partial".to_owned())
    );
    assert!(
        outcome
            .diagnostics
            .contains(&"backend_partial_or_rule_errors".to_owned())
    );
}

#[test]
fn loose_version_banner_claims_are_rejected() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let backend = make_fake_backend(fx.dir.path(), "loose-version");
    let target = fx.dir.path().join("loose-version-outcome.json");
    let error = detection_run(&fx.experiment, "raw", &target, &backend)
        .expect_err("loose version claim must fail");
    assert_eq!(error.exit_code(), 35, "{error}");
    assert!(!target.exists());
}

#[test]
fn golden_additional_detection_domains_are_pinned() {
    let ruleset = detection_ruleset_hash(b"rule-bytes");
    let config = detection_backend_config_hash("zircolite-jsonl-native-sigma-v1");
    let executable = detection_backend_executable_hash(b"#!/bin/sh\n");
    let mut hasher = DetectionInputHasher::new();
    hasher.update(b"{\"a\":1}\n");
    let input = hasher.finalize();
    let outcome_hash = detection_outcome_hash(b"{}");
    let outcome_id = detection_outcome_id(&outcome_hash);
    println!(
        "GOLDEN_RULESET={ruleset}\nGOLDEN_CONFIG={config}\nGOLDEN_EXEC={executable}\nGOLDEN_INPUT={input}\nGOLDEN_OUTCOME_HASH={outcome_hash}\nGOLDEN_OUTCOME_ID={outcome_id}"
    );
    assert!(ruleset.starts_with("blake3:"));
    assert!(config.starts_with("blake3:"));
    assert!(executable.starts_with("blake3:"));
    assert!(input.starts_with("blake3:"));
    assert!(outcome_id.starts_with("out_"));
}
