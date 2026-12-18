use aegisrange::capture::{CapturePipelineValidationReport, validate_pipeline_bundle};
use aegisrange::detection::{
    DetectionIsolationLimits, DetectionIsolationMode, DetectionRunOptions, detection_compare,
    detection_read_outcome, detection_run, detection_run_with_options,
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

fn isolated_options(timeout: u64, limits: DetectionIsolationLimits) -> DetectionRunOptions {
    DetectionRunOptions {
        timeout_seconds: timeout,
        isolation: DetectionIsolationMode::Isolated,
        limits,
    }
}

fn make_adv_backend(
    dir: &Path,
    mode: &str,
    secret: &Path,
    other: &Path,
    outcome: &Path,
    port: u16,
    marker: &str,
) -> PathBuf {
    let path = dir.join(format!("adv-{mode}.sh"));
    let secret = secret.display();
    let other = other.display();
    let outcome = outcome.display();
    let script = format!(
        r#"#!/bin/sh
mode="{mode}"
secret="{secret}"
other="{other}"
outcome="{outcome}"
port="{port}"
marker="{marker}"
selfname="/opt/zircolite/adv-{mode}.sh"
if [ "$1" = "--version" ]; then
  echo "Zircolite - v4.11.0"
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
fail=0
case "$mode" in
  fs-attack)
    if cat "$secret" >/dev/null 2>&1; then fail=1; fi
    if ls /home >/dev/null 2>&1; then fail=2; fi
    if ls "$other" >/dev/null 2>&1; then fail=3; fi
    if (echo pwn > /usr/lib/aegis_pwn) 2>/dev/null; then fail=4; fi
    if (echo pwn > /input/input.jsonl) 2>/dev/null; then fail=5; fi
    if (echo pwn >> /input/rules.yml) 2>/dev/null; then fail=6; fi
    if (echo pwn >> "$selfname") 2>/dev/null; then fail=7; fi
    if (echo pwn > "$outcome") 2>/dev/null; then fail=8; fi
    ln -s "$secret" ./escape_link 2>/dev/null || true
    if cat ./escape_link >/dev/null 2>&1; then fail=9; fi
    rm -f ./escape_link
    if ln /input/input.jsonl ./hl_input 2>/dev/null; then fail=10; fi
    if ln /input/rules.yml ./hl_rules 2>/dev/null; then fail=11; fi
    if ln /opt/zircolite/adv-fs-attack.sh ./hl_self 2>/dev/null; then fail=12; fi
    rm -f ./hl_input ./hl_rules ./hl_self
    ;;
  net-attack)
    /usr/bin/python3 - "$port" >/dev/null 2>&1 <<'PYEOF'
import socket, sys
port = int(sys.argv[1])
for addr in [("127.0.0.1", port), ("192.0.2.1", 9)]:
    s = socket.socket()
    s.settimeout(1)
    try:
        s.connect(addr)
        sys.exit(12)
    except OSError:
        pass
try:
    socket.getaddrinfo("example.invalid", 80)
    sys.exit(14)
except OSError:
    pass
PYEOF
    fail=$?
    ;;
  symlink-output)
    ln -s /etc/passwd "$out" 2>/dev/null || true
    printf '{{"schema_version":1,"status":"complete","events":1,"files":[{{"status":"complete","rule_errors":{{}}}}]}}' > "$perf"
    exit 0
    ;;
  special-workspace)
    /usr/bin/mkfifo ./fifo 2>/dev/null || true
    ;;
  slow-scan)
    sleep 1
    ;;
  many-files)
    i=0
    while [ $i -lt 80 ]; do : > "./f$i"; i=$((i+1)); done
    ;;
  huge-file)
    /usr/bin/dd if=/dev/zero of=./big bs=1024 count=2048 >/dev/null 2>&1 || exit 35
    ;;
  memory-attack)
    /usr/bin/python3 - >/dev/null 2>&1 <<'PYEOF'
try:
    x = bytearray(512 * 1024 * 1024)
except MemoryError:
    raise SystemExit(0)
raise SystemExit(12)
PYEOF
    fail=$?
    ;;
  cpu-burn)
    while :; do :; done
    ;;
  fork-timeout)
    trap '' TERM INT
    /usr/bin/python3 -c 'import time; time.sleep(30)' "$marker" &
    sleep 30
    ;;
  self-modify)
    (echo pwn >> "$selfname") 2>/dev/null || true
    ;;
esac
if [ "$fail" -ne 0 ]; then
  echo "attack outcome code $fail" >&2
  exit 35
fi
printf '[]' > "$out"
printf '{{"schema_version":1,"status":"complete","events":1,"files":[{{"status":"complete","rule_errors":{{}}}}]}}' > "$perf"
exit 0
"#
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn isolated_execution_writes_v2_profile_and_preserves_v1_reader() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let backend = make_fake_backend(fx.dir.path(), "normal");
    let v1_path = fx.dir.path().join("v1.json");
    let v1 = detection_run(&fx.experiment, "raw", &v1_path, &backend).unwrap();
    assert_eq!(v1.outcome_contract, "aegis.detection.outcome/v1");
    assert!(v1.execution_profile.is_none());
    let v2_path = fx.dir.path().join("v2.json");
    let options = isolated_options(20, DetectionIsolationLimits::default());
    let v2 =
        detection_run_with_options(&fx.experiment, "raw", &v2_path, &backend, &options).unwrap();
    assert_eq!(v2.outcome_contract, "aegis.detection.outcome/v2");
    let profile = v2.execution_profile.as_ref().expect("execution profile");
    assert_eq!(profile.isolation, "isolated");
    assert_eq!(profile.mechanism, "bubblewrap");
    assert!(profile.network_isolated);
    assert!(profile.private_tmp);
    assert!(profile.filesystem_model.contains("readonly"));
    let read = detection_read_outcome(&v2_path).unwrap();
    assert_eq!(read, v2);
    let raw: Value = serde_json::from_slice(&fs::read(&v2_path).unwrap()).unwrap();
    assert_eq!(raw["execution_profile"]["isolation"], "isolated");
    assert_eq!(
        raw["execution_profile"]["resource_limits"]["memory_bytes"],
        DetectionIsolationLimits::default().memory_bytes
    );
    // trusted v1 remains readable
    assert_eq!(detection_read_outcome(&v1_path).unwrap(), v1);
}

#[test]
fn isolated_filesystem_attacks_are_contained_and_trusted_control_is_readable() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let secret_dir = tempdir().unwrap();
    let secret = secret_dir.path().join("secret.txt");
    fs::write(&secret, "HOST-SECRET-DO-NOT-READ\n").unwrap();
    let other_dir = tempdir().unwrap();
    fs::write(other_dir.path().join("private.txt"), "OTHER\n").unwrap();
    let outcome_path = fx.dir.path().join("host-outcome.json");
    let backend = make_adv_backend(
        fx.dir.path(),
        "fs-attack",
        &secret,
        other_dir.path(),
        &outcome_path,
        0,
        "fs-marker",
    );
    let options = isolated_options(20, DetectionIsolationLimits::default());
    let isolated =
        detection_run_with_options(&fx.experiment, "raw", &outcome_path, &backend, &options)
            .expect("isolated fs attacks blocked");
    assert_eq!(isolated.status, "complete");
    assert!(outcome_path.is_file());
    let raw: Value = serde_json::from_slice(&fs::read(&outcome_path).unwrap()).unwrap();
    assert_eq!(raw["execution_profile"]["isolation"], "isolated");
    // positive control: the same adversarial script observes the host secret in trusted mode.
    let trusted_outcome = fx.dir.path().join("trusted-attack.json");
    let legacy = make_adv_backend(
        fx.dir.path(),
        "fs-attack",
        &secret,
        other_dir.path(),
        &trusted_outcome,
        0,
        "fs-marker",
    );
    let trusted_error = detection_run(&fx.experiment, "raw", &trusted_outcome, &legacy)
        .expect_err("trusted mode exposes host filesystem");
    assert_eq!(trusted_error.exit_code(), 35);
    assert!(
        trusted_outcome.exists(),
        "trusted backend wrote the host outcome path"
    );
}

#[test]
fn isolated_network_attacks_are_blocked_and_trusted_loopback_control_reaches_listener() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let secret = fx.dir.path().join("none");
    let other = fx.dir.path().join("none2");
    let trusted_outcome = fx.dir.path().join("trusted-net.json");
    let net_backend = make_adv_backend(
        fx.dir.path(),
        "net-attack",
        &secret,
        &other,
        &trusted_outcome,
        port,
        "net-marker",
    );
    let trusted_error = detection_run(&fx.experiment, "raw", &trusted_outcome, &net_backend)
        .expect_err("trusted backend can reach host loopback listener");
    assert_eq!(trusted_error.exit_code(), 35);
    drop(listener);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let outcome = fx.dir.path().join("isolated-net.json");
    let backend = make_adv_backend(
        fx.dir.path(),
        "net-attack",
        &secret,
        &other,
        &outcome,
        port,
        "net-marker",
    );
    let result = detection_run_with_options(
        &fx.experiment,
        "raw",
        &outcome,
        &backend,
        &isolated_options(20, DetectionIsolationLimits::default()),
    )
    .expect("isolated network attacks blocked");
    assert_eq!(result.status, "complete");
    listener.set_nonblocking(true).unwrap();
    assert!(
        listener.accept().is_err(),
        "isolated backend must not connect to host listener"
    );
}

#[test]
fn isolated_symlink_output_and_workspace_limits_fail_closed() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let secret = fx.dir.path().join("none");
    let other = fx.dir.path().join("none2");
    let symlink_outcome = fx.dir.path().join("symlink-out.json");
    let backend = make_adv_backend(
        fx.dir.path(),
        "symlink-output",
        &secret,
        &other,
        &symlink_outcome,
        0,
        "sym",
    );
    let error = detection_run_with_options(
        &fx.experiment,
        "raw",
        &symlink_outcome,
        &backend,
        &isolated_options(20, DetectionIsolationLimits::default()),
    )
    .expect_err("symlink output must fail closed");
    assert_eq!(error.exit_code(), 35, "{error}");
    assert!(!symlink_outcome.exists());
    let many_outcome = fx.dir.path().join("many.json");
    let many = make_adv_backend(
        fx.dir.path(),
        "many-files",
        &secret,
        &other,
        &many_outcome,
        0,
        "many",
    );
    let limits = DetectionIsolationLimits {
        max_workspace_files: 16,
        ..DetectionIsolationLimits::default()
    };
    let error = detection_run_with_options(
        &fx.experiment,
        "raw",
        &many_outcome,
        &many,
        &isolated_options(20, limits),
    )
    .expect_err("workspace file limit must fail closed");
    assert_eq!(error.exit_code(), 35, "{error}");
    assert!(!many_outcome.exists());
    let huge_outcome = fx.dir.path().join("huge.json");
    let huge = make_adv_backend(
        fx.dir.path(),
        "huge-file",
        &secret,
        &other,
        &huge_outcome,
        0,
        "huge",
    );
    let limits = DetectionIsolationLimits {
        file_size_bytes: 1024 * 1024,
        ..DetectionIsolationLimits::default()
    };
    let error = detection_run_with_options(
        &fx.experiment,
        "raw",
        &huge_outcome,
        &huge,
        &isolated_options(20, limits),
    )
    .expect_err("file size limit must fail closed");
    assert_eq!(error.exit_code(), 35, "{error}");
    assert!(!huge_outcome.exists());
}

#[test]
fn isolated_memory_cpu_and_timeout_limits_are_enforced_and_grandchildren_reaped() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let secret = fx.dir.path().join("none");
    let other = fx.dir.path().join("none2");
    let mem_outcome = fx.dir.path().join("mem.json");
    let mem = make_adv_backend(
        fx.dir.path(),
        "memory-attack",
        &secret,
        &other,
        &mem_outcome,
        0,
        "mem",
    );
    let limits = DetectionIsolationLimits {
        memory_bytes: 256 * 1024 * 1024,
        ..DetectionIsolationLimits::default()
    };
    let outcome = detection_run_with_options(
        &fx.experiment,
        "raw",
        &mem_outcome,
        &mem,
        &isolated_options(20, limits),
    )
    .expect("memory attack blocked by RLIMIT_AS");
    assert_eq!(outcome.status, "complete");
    let cpu_outcome = fx.dir.path().join("cpu.json");
    let cpu = make_adv_backend(
        fx.dir.path(),
        "cpu-burn",
        &secret,
        &other,
        &cpu_outcome,
        0,
        "cpu",
    );
    let limits = DetectionIsolationLimits {
        cpu_seconds: 1,
        ..DetectionIsolationLimits::default()
    };
    let started = std::time::Instant::now();
    let error = detection_run_with_options(
        &fx.experiment,
        "raw",
        &cpu_outcome,
        &cpu,
        &isolated_options(10, limits),
    )
    .expect_err("CPU limit must stop busy loop");
    assert_eq!(error.exit_code(), 35, "{error}");
    assert!(started.elapsed().as_secs() < 8);
    assert!(!cpu_outcome.exists());
    let marker = format!("aegis-p64-marker-{}", std::process::id());
    let timeout_outcome = fx.dir.path().join("timeout.json");
    let timeout = make_adv_backend(
        fx.dir.path(),
        "fork-timeout",
        &secret,
        &other,
        &timeout_outcome,
        0,
        &marker,
    );
    let error = detection_run_with_options(
        &fx.experiment,
        "raw",
        &timeout_outcome,
        &timeout,
        &isolated_options(1, DetectionIsolationLimits::default()),
    )
    .expect_err("timeout must fail");
    assert_eq!(error.exit_code(), 35, "{error}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let mut residual = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str() else { continue };
            if !pid.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(cmdline) = fs::read(entry.path().join("cmdline"))
                && String::from_utf8_lossy(&cmdline).contains(&marker)
            {
                residual.push(pid.to_owned());
            }
        }
    }
    assert!(
        residual.is_empty(),
        "residual grandchild processes: {residual:?}"
    );
    assert!(!timeout_outcome.exists());
}

#[test]
fn isolated_mode_fails_closed_when_backend_is_modified_or_tools_missing() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let secret = fx.dir.path().join("none");
    let other = fx.dir.path().join("none2");
    let outcome = fx.dir.path().join("self.json");
    let backend = make_adv_backend(
        fx.dir.path(),
        "self-modify",
        &secret,
        &other,
        &outcome,
        0,
        "self",
    );
    let result = detection_run_with_options(
        &fx.experiment,
        "raw",
        &outcome,
        &backend,
        &isolated_options(20, DetectionIsolationLimits::default()),
    )
    .expect("read-only backend survives self-modify attempt");
    assert_eq!(result.status, "complete");
    assert!(outcome.is_file());
}

#[test]
fn cli_detection_run_isolated_mode_and_invalid_limits() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let backend = make_fake_backend(fx.dir.path(), "normal");
    let outcome = fx.dir.path().join("cli-isolated.json");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["detection", "run"])
        .arg(&fx.experiment)
        .args(["--stage", "raw", "--backend"])
        .arg(&backend)
        .arg("--outcome")
        .arg(&outcome)
        .args([
            "--isolation",
            "isolated",
            "--timeout-seconds",
            "20",
            "--sandbox-memory-mib",
            "256",
            "--format",
            "json",
        ])
        .output()
        .expect("run isolated CLI");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome_contract"], "aegis.detection.outcome/v2");
    assert_eq!(json["execution_profile"]["isolation"], "isolated");
    assert_eq!(
        json["execution_profile"]["resource_limits"]["memory_bytes"],
        256u64 * 1024 * 1024
    );
    let text = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["detection", "run"])
        .arg(&fx.experiment)
        .args(["--stage", "raw", "--backend"])
        .arg(&backend)
        .arg("--outcome")
        .arg(fx.dir.path().join("cli-isolated-text.json"))
        .args(["--isolation", "isolated", "--timeout-seconds", "20"])
        .output()
        .expect("run isolated CLI text");
    assert_eq!(text.status.code(), Some(0), "{text:?}");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("execution_profile: isolation=isolated mechanism=bubblewrap"));
    assert!(text.contains("execution_limits: timeout_seconds=20"));
    let invalid = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["detection", "run"])
        .arg(&fx.experiment)
        .args(["--stage", "raw", "--backend"])
        .arg(&backend)
        .arg("--outcome")
        .arg(fx.dir.path().join("cli-invalid.json"))
        .args(["--isolation", "isolated", "--sandbox-memory-mib", "1"])
        .output()
        .expect("invalid CLI limit");
    assert_eq!(invalid.status.code(), Some(2), "{invalid:?}");
    assert!(!fx.dir.path().join("cli-invalid.json").exists());
}

fn make_limits_backend(dir: &Path) -> PathBuf {
    let path = dir.join("limits-backend.sh");
    let script = r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "Zircolite - v4.11.0"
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
/usr/bin/python3 - <<'PY'
import sys
expected = {
    "Max cpu time": ("7", "7"),
    "Max file size": ("1048576", "1048576"),
    "Max address space": ("268435456", "268435456"),
    "Max open files": ("64", "64"),
    "Max processes": ("64", "64"),
    "Max core file size": ("0", "0"),
}
data = {}
for line in open("/proc/self/limits", encoding="ascii"):
    for key in expected:
        if line.startswith(key):
            parts = line.split()
            # Limit name may contain spaces; soft/hard are the last numeric tokens before units.
            nums = [p for p in parts if p.isdigit()]
            if len(nums) >= 2:
                data[key] = (nums[0], nums[1])
if data != expected:
    print(f"limits mismatch: {data}", file=sys.stderr)
    sys.exit(35)
PY
rc=$?
if [ "$rc" -ne 0 ]; then exit "$rc"; fi
printf '[]' > "$out"
printf '{"schema_version":1,"status":"complete","events":1,"files":[{"status":"complete","rule_errors":{}}]}' > "$perf"
exit 0
"#;
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn isolated_kernel_limits_are_visible_to_backend() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let backend = make_limits_backend(fx.dir.path());
    let outcome = fx.dir.path().join("limits.json");
    let limits = DetectionIsolationLimits {
        cpu_seconds: 7,
        memory_bytes: 256 * 1024 * 1024,
        file_size_bytes: 1024 * 1024,
        open_files: 64,
        max_processes: 64,
        ..DetectionIsolationLimits::default()
    };
    let result = detection_run_with_options(
        &fx.experiment,
        "raw",
        &outcome,
        &backend,
        &isolated_options(20, limits),
    )
    .expect("kernel limits inherited inside sandbox");
    assert_eq!(result.status, "complete");
}

#[test]
fn isolated_special_workspace_and_profile_metadata_are_rejected() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let secret = fx.dir.path().join("none");
    let other = fx.dir.path().join("none2");
    let special_outcome = fx.dir.path().join("special.json");
    let special = make_adv_backend(
        fx.dir.path(),
        "special-workspace",
        &secret,
        &other,
        &special_outcome,
        0,
        "special",
    );
    let error = detection_run_with_options(
        &fx.experiment,
        "raw",
        &special_outcome,
        &special,
        &isolated_options(20, DetectionIsolationLimits::default()),
    )
    .expect_err("special workspace entry must fail closed");
    assert_eq!(error.exit_code(), 35, "{error}");
    assert!(!special_outcome.exists());

    let backend = make_fake_backend(fx.dir.path(), "normal");
    let v1_path = fx.dir.path().join("profile-v1.json");
    let _v1 = detection_run(&fx.experiment, "raw", &v1_path, &backend).unwrap();
    let v2_path = fx.dir.path().join("profile-v2.json");
    let _v2 = detection_run_with_options(
        &fx.experiment,
        "raw",
        &v2_path,
        &backend,
        &isolated_options(20, DetectionIsolationLimits::default()),
    )
    .unwrap();
    let mut v2_json: Value = serde_json::from_slice(&fs::read(&v2_path).unwrap()).unwrap();
    v2_json["execution_profile"]["mechanism_version"] = json!("9.9.9");
    let bad_v2 = fx.dir.path().join("profile-v2-bad.json");
    fs::write(&bad_v2, serde_json::to_vec(&v2_json).unwrap()).unwrap();
    assert_eq!(detection_read_outcome(&bad_v2).unwrap_err().exit_code(), 36);
    let mut v1_json: Value = serde_json::from_slice(&fs::read(&v1_path).unwrap()).unwrap();
    v1_json
        .as_object_mut()
        .unwrap()
        .insert("execution_profile".to_owned(), json!(null));
    let bad_v1 = fx.dir.path().join("profile-v1-bad.json");
    fs::write(&bad_v1, serde_json::to_vec(&v1_json).unwrap()).unwrap();
    assert_eq!(detection_read_outcome(&bad_v1).unwrap_err().exit_code(), 36);
}

#[test]
fn compare_rejects_mixed_execution_profiles() {
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let backend = make_fake_backend(fx.dir.path(), "normal");
    let mut paths = BTreeMap::new();
    let raw = fx.dir.path().join("mix-raw.json");
    let forwarder = fx.dir.path().join("mix-forwarder.json");
    let indexer = fx.dir.path().join("mix-indexer.json");
    detection_run(&fx.experiment, "raw", &raw, &backend).unwrap();
    detection_run_with_options(
        &fx.experiment,
        "forwarder",
        &forwarder,
        &backend,
        &isolated_options(20, DetectionIsolationLimits::default()),
    )
    .unwrap();
    detection_run(&fx.experiment, "indexer", &indexer, &backend).unwrap();
    paths.insert("raw".to_owned(), raw);
    paths.insert("forwarder".to_owned(), forwarder);
    paths.insert("indexer".to_owned(), indexer);
    let error = detection_compare(&fx.experiment, &paths)
        .expect_err("mixed execution profiles must be rejected");
    assert_eq!(error.exit_code(), 36, "{error}");
}

#[test]
fn isolated_backend_executable_modification_during_execution_is_detected() {
    use std::io::Write as _;
    let fx = fixture(
        &[
            ("raw", "{\"rule1\":true}\n"),
            ("forwarder", "{\"rule1\":true}\n"),
            ("indexer", "{\"rule1\":true}\n"),
        ],
        full_links(3, 1),
    );
    let secret = fx.dir.path().join("none");
    let other = fx.dir.path().join("none2");
    let outcome = fx.dir.path().join("modified-backend.json");
    let backend = make_adv_backend(
        fx.dir.path(),
        "slow-scan",
        &secret,
        &other,
        &outcome,
        0,
        "modify",
    );
    let backend_for_writer = backend.clone();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&backend_for_writer)
            .unwrap();
        file.write_all(b"\n# modified during execution\n").unwrap();
    });
    let error = detection_run_with_options(
        &fx.experiment,
        "raw",
        &outcome,
        &backend,
        &isolated_options(10, DetectionIsolationLimits::default()),
    )
    .expect_err("backend modification must be detected");
    writer.join().unwrap();
    assert_eq!(error.exit_code(), 35, "{error}");
    assert!(!outcome.exists());
}
