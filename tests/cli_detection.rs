#![allow(dead_code, unused_imports)]
use aegisrange::capture::{CapturePipelineValidationReport, validate_pipeline_bundle};
use aegisrange::detection::{
    detection_compare, detection_read_outcome, detection_run, detection_run_with_timeout,
    detection_validate_experiment,
};
use aegisrange::experiment_contract::{canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{
    capture_pipeline_bundle_hash, capture_pipeline_bundle_id, detection_experiment_hash,
    detection_experiment_id, detection_ruleset_hash,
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

use assert_cmd::Command;

fn aegis() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aegis"))
}

#[test]
fn cli_detection_validate_run_compare_end_to_end_and_errors() {
    let fx = fixture(
        &[
            ("raw", "{\"record\":0,\"rule1\":true,\"rule2\":false}\n"),
            (
                "forwarder",
                "{\"record\":0,\"rule1\":true,\"rule2\":false}\n",
            ),
            ("indexer", "{\"record\":0,\"rule1\":false,\"rule2\":true}\n"),
        ],
        full_links(3, 1),
    );
    let dir = fx.dir.path();

    // validate is read-only and does not invoke a backend.
    let validate = aegis()
        .args(["detection", "validate"])
        .arg(&fx.experiment)
        .args(["--format", "json"])
        .output()
        .expect("validate");
    assert_eq!(validate.status.code(), Some(0), "{validate:?}");
    let validate_json: Value = serde_json::from_slice(&validate.stdout).unwrap();
    assert_eq!(
        validate_json["experiment_contract"],
        "aegis.detection.experiment/v1"
    );
    assert_eq!(validate_json["status"], "valid");
    assert_eq!(validate_json["stages"].as_array().unwrap().len(), 3);
    let validate_text = aegis()
        .args(["detection", "validate"])
        .arg(&fx.experiment)
        .output()
        .expect("validate text");
    assert_eq!(validate_text.status.code(), Some(0));
    let validate_text = String::from_utf8(validate_text.stdout).unwrap();
    assert!(validate_text.contains("experiment_id: det_"));
    assert!(validate_text.contains("zircolite"));

    // No execution or outcome file is possible during validation; invalid experiment exits 34.
    let bad_experiment = dir.join("bad-experiment.json");
    fs::write(&bad_experiment, "{}").unwrap();
    let bad_validate = aegis()
        .args(["detection", "validate"])
        .arg(&bad_experiment)
        .output()
        .expect("bad validate");
    assert_eq!(bad_validate.status.code(), Some(34), "{bad_validate:?}");

    let backend = make_fake_backend(dir, "normal");
    let outcomes = dir.join("outcomes");
    fs::create_dir(&outcomes).unwrap();
    let mut outcome_paths = BTreeMap::new();
    for stage in ["raw", "forwarder", "indexer"] {
        let outcome_path = outcomes.join(format!("{stage}.json"));
        let run = aegis()
            .args(["detection", "run"])
            .arg(&fx.experiment)
            .args(["--stage", stage, "--backend"])
            .arg(&backend)
            .arg("--outcome")
            .arg(&outcome_path)
            .args(["--format", "json"])
            .output()
            .expect("run");
        assert_eq!(run.status.code(), Some(0), "{run:?}");
        let run_json: Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(run_json["outcome_contract"], "aegis.detection.outcome/v1");
        assert_eq!(run_json["status"], "complete");
        assert_eq!(run_json["stage_id"], stage);
        let file_json: Value = serde_json::from_slice(&fs::read(&outcome_path).unwrap()).unwrap();
        assert_eq!(file_json, run_json);
        outcome_paths.insert(stage.to_owned(), outcome_path.clone());

        if stage == "raw" {
            // Existing target is refused without overwrite.
            let existing = aegis()
                .args(["detection", "run"])
                .arg(&fx.experiment)
                .args(["--stage", stage, "--backend"])
                .arg(&backend)
                .arg("--outcome")
                .arg(&outcome_path)
                .output()
                .expect("existing");
            assert_eq!(existing.status.code(), Some(3), "{existing:?}");
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&outcome_path).unwrap()).unwrap(),
                file_json
            );
        }
    }

    fn compare_command(
        experiment: &Path,
        outcomes: &BTreeMap<String, PathBuf>,
        stages: &[&str],
        json: bool,
    ) -> Command {
        let mut command = aegis();
        command.args(["detection", "compare"]).arg(experiment);
        if json {
            command.args(["--format", "json"]);
        }
        for stage in stages {
            let path = &outcomes[*stage];
            command
                .arg("--outcome")
                .arg(format!("{stage}={}", path.display()));
        }
        command
    }

    let compare_one = compare_command(
        &fx.experiment,
        &outcome_paths,
        &["raw", "forwarder", "indexer"],
        true,
    )
    .output()
    .expect("compare");
    assert_eq!(compare_one.status.code(), Some(0), "{compare_one:?}");
    let report: Value = serde_json::from_slice(&compare_one.stdout).unwrap();
    assert_eq!(
        report["report_contract"],
        "aegis.detection.comparison-report/v1"
    );
    assert_eq!(report["status"], "compared");
    assert_eq!(report["stages"].as_array().unwrap().len(), 3);
    assert_eq!(report["summary"]["lost_matches"], 1);
    assert_eq!(report["summary"]["gained_matches"], 1);
    assert_eq!(report["summary"]["changed_rule_boundaries"], 2);

    let compare_two = compare_command(
        &fx.experiment,
        &outcome_paths,
        &["raw", "forwarder", "indexer"],
        true,
    )
    .output()
    .expect("compare repeat");
    assert_eq!(compare_two.status.code(), Some(0));
    assert_eq!(compare_two.stdout, compare_one.stdout);

    let text = compare_command(
        &fx.experiment,
        &outcome_paths,
        &["raw", "forwarder", "indexer"],
        false,
    )
    .output()
    .expect("compare text");
    assert_eq!(text.status.code(), Some(0), "{text:?}");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("report_contract: aegis.detection.comparison-report/v1"));
    assert!(text.contains("rule_id=rule-1"));
    assert!(text.contains("rule_id=rule-2"));

    // Missing stage outcome is rejected as incomplete comparison input (exit 36).
    let missing = compare_command(&fx.experiment, &outcome_paths, &["raw", "forwarder"], true)
        .output()
        .expect("missing outcome");
    assert_eq!(missing.status.code(), Some(36), "{missing:?}");

    // Malformed --outcome syntax is usage exit 2.
    let malformed = aegis()
        .args(["detection", "compare"])
        .arg(&fx.experiment)
        .args(["--outcome", "no-equals-sign"])
        .output()
        .expect("malformed");
    assert_eq!(malformed.status.code(), Some(2), "{malformed:?}");

    // Backend execution failures map to exit 35.
    let wrong = make_fake_backend(dir, "wrong-version");
    let wrong_outcome = dir.join("wrong-version.json");
    let wrong_run = aegis()
        .args(["detection", "run"])
        .arg(&fx.experiment)
        .args(["--stage", "raw", "--backend"])
        .arg(&wrong)
        .arg("--outcome")
        .arg(&wrong_outcome)
        .output()
        .expect("wrong version");
    assert_eq!(wrong_run.status.code(), Some(35), "{wrong_run:?}");
    assert!(!wrong_outcome.exists());

    // Backend output with invalid rule identity maps to outcome invalid exit 36.
    let bad_id = make_fake_backend(dir, "empty-id");
    let bad_outcome = dir.join("bad-id.json");
    let bad_run = aegis()
        .args(["detection", "run"])
        .arg(&fx.experiment)
        .args(["--stage", "raw", "--backend"])
        .arg(&bad_id)
        .arg("--outcome")
        .arg(&bad_outcome)
        .output()
        .expect("bad identity");
    assert_eq!(bad_run.status.code(), Some(36), "{bad_run:?}");
    assert!(!bad_outcome.exists());

    // Missing executable is a backend execution failure (exit 35).
    let missing_backend = dir.join("does-not-exist");
    let missing_outcome = dir.join("missing-backend.json");
    let missing_run = aegis()
        .args(["detection", "run"])
        .arg(&fx.experiment)
        .args(["--stage", "raw", "--backend"])
        .arg(&missing_backend)
        .arg("--outcome")
        .arg(&missing_outcome)
        .output()
        .expect("missing backend");
    assert_eq!(missing_run.status.code(), Some(35), "{missing_run:?}");

    // Help advertises the three bounded detection commands.
    let help = aegis()
        .args(["detection", "--help"])
        .output()
        .expect("help");
    assert_eq!(help.status.code(), Some(0));
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("validate"));
    assert!(help.contains("run"));
    assert!(help.contains("compare"));
}
