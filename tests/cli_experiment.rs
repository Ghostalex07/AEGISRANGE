use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use std::fs;
use tempfile::tempdir;

fn aegis() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aegis"))
}

const VALID: &str = r#"{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"CLI validation","seed":7,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"limits":{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576},"transformations":[{"id":"T-001","op":"remove_field","selector":{"kind":"indices","indices":[0]},"pointer":"/a"}]}"#;

fn write_temp(name: &str, content: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join(name);
    fs::write(&path, content).expect("write definition");
    (dir, path)
}

#[test]
fn cli_help_lists_experiment_validate_without_changing_existing_commands() {
    let output = aegis()
        .args(["experiment", "--help"])
        .output()
        .expect("help");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("utf8");
    assert!(help.contains("validate"));
    aegis()
        .args(["experiment", "validate", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--format"))
        .stdout(predicate::str::contains("EXPERIMENT"));
}

#[test]
fn cli_experiment_validate_text_success_reports_identity_and_summary() {
    let (_dir, path) = write_temp("valid.json", VALID);
    let output = aegis()
        .args(["experiment", "validate", path.to_str().expect("path")])
        .output()
        .expect("run validate");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("status: valid\n"));
    assert!(text.contains("schema_version: aegis.experiment/v0.2\n"));
    assert!(text.contains("transform_contract: aegis.transform.v1\n"));
    assert!(text.contains("canonical_json_contract: aegis.canonical-json.v1\n"));
    assert!(text.contains("experiment_id: exp_"));
    assert!(text.contains("definition_hash: blake3:"));
    assert!(text.contains("transformation_count: 1\n"));
    assert!(text.contains("issues:\n  (none)\n"));
    // Report intentionally does not dump experiment title/source/value payloads.
    assert!(!text.contains("CLI validation"));
    assert!(!text.contains("ing_0123456789abcdef0123456789abcdef"));
    assert!(!text.contains("/a"));
}

#[test]
fn cli_experiment_validate_json_success_is_deterministic() {
    let (_dir, path) = write_temp("valid.json", VALID);
    let run = || {
        let output = aegis()
            .args([
                "experiment",
                "validate",
                path.to_str().expect("path"),
                "--format",
                "json",
            ])
            .output()
            .expect("run validate json");
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        output.stdout
    };
    let first = run();
    let second = run();
    assert_eq!(first, second);
    let text = String::from_utf8(first.clone()).expect("utf8");
    assert!(text.ends_with('\n'));
    assert_eq!(text.matches('\n').count(), 1);
    let report: Value = serde_json::from_slice(&first).expect("json report");
    assert_eq!(report["valid"], true);
    assert_eq!(report["status"], "valid");
    assert_eq!(report["schema_version"], "aegis.experiment/v0.2");
    assert_eq!(report["transform_contract"], "aegis.transform.v1");
    assert_eq!(report["canonical_json_contract"], "aegis.canonical-json.v1");
    assert_eq!(report["transformation_count"], 1);
    assert!(
        report["experiment_id"]
            .as_str()
            .unwrap()
            .starts_with("exp_")
    );
    assert!(
        report["definition_hash"]
            .as_str()
            .unwrap()
            .starts_with("blake3:")
    );
    assert_eq!(report["issues"].as_array().unwrap().len(), 0);
    assert!(report.get("title").is_none());
    assert!(report.get("source").is_none());
}

#[test]
fn cli_experiment_validate_invalid_returns_exit_27_in_text_and_json() {
    let (_dir, path) = write_temp("invalid.json", "{}");
    let output = aegis()
        .args(["experiment", "validate", path.to_str().expect("path")])
        .output()
        .expect("run invalid");
    assert_eq!(output.status.code(), Some(27));
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("status: invalid\n"));
    assert!(text.contains("schema_version: none\n"));
    assert!(text.contains("experiment_id: none\n"));
    assert!(text.contains("definition_hash: none\n"));
    assert!(text.contains("issues:\n  - [EXPERIMENT_FIELD_MISSING]"));

    let output = aegis()
        .args([
            "experiment",
            "validate",
            path.to_str().expect("path"),
            "--format",
            "json",
        ])
        .output()
        .expect("run invalid json");
    assert_eq!(output.status.code(), Some(27));
    assert!(output.stderr.is_empty());
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["valid"], false);
    assert_eq!(report["status"], "invalid");
    assert!(report["schema_version"].is_null());
    assert!(report["experiment_id"].is_null());
    assert!(report["definition_hash"].is_null());
    assert!(report["transformation_count"].is_null());
    assert_eq!(report["issues"][0]["code"], "EXPERIMENT_FIELD_MISSING");
}

#[test]
fn cli_experiment_validate_invalid_cases_do_not_create_or_modify_files() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("invalid.json");
    fs::write(
        &path,
        r#"{"schema_version":"aegis.experiment/v0.2","schema_version":"aegis.experiment/v0.2"}"#,
    )
    .expect("write invalid");
    let sentinel = dir.path().join("unrelated.db");
    fs::write(&sentinel, b"sqlite-like sentinel bytes").expect("sentinel");
    let sentinel_before = fs::read(&sentinel).expect("sentinel read");
    let entries_before: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();

    let output = aegis()
        .args([
            "experiment",
            "validate",
            path.to_str().expect("path"),
            "--format",
            "json",
        ])
        .output()
        .expect("run duplicate");
    assert_eq!(output.status.code(), Some(27));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["issues"][0]["code"], "EXPERIMENT_DUPLICATE_KEY");
    assert_eq!(
        fs::read(&sentinel).expect("sentinel after"),
        sentinel_before
    );
    let entries_after: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries_before, entries_after);
}

#[test]
fn cli_experiment_validate_missing_directory_and_oversized_files() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("missing.json");
    let output = aegis()
        .args([
            "experiment",
            "validate",
            missing.to_str().expect("path"),
            "--format",
            "json",
        ])
        .output()
        .expect("run missing");
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["status"], "error");
    assert_eq!(report["issues"][0]["code"], "FILE_NOT_FOUND");

    let output = aegis()
        .args(["experiment", "validate", dir.path().to_str().expect("path")])
        .output()
        .expect("run dir");
    assert_eq!(output.status.code(), Some(3));
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("status: error\n"));
    assert!(text.contains("[IO_ERROR]"));

    let sparse_path = dir.path().join("sparse.json");
    let sparse = fs::File::create(&sparse_path).expect("sparse");
    sparse.set_len(16 * 1024 * 1024).expect("sparse len");
    let output = aegis()
        .args([
            "experiment",
            "validate",
            sparse_path.to_str().expect("path"),
        ])
        .output()
        .expect("run sparse");
    assert_eq!(output.status.code(), Some(27));
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("EXPERIMENT_BODY_TOO_LARGE"));
}

#[test]
fn cli_experiment_validate_rejects_unsupported_version_and_bad_numbers() {
    let unsupported = VALID.replace("aegis.experiment/v0.2", "aegis.experiment/v0.1");
    let (_dir, path) = write_temp("unsupported.json", &unsupported);
    let output = aegis()
        .args([
            "experiment",
            "validate",
            path.to_str().expect("path"),
            "--format",
            "json",
        ])
        .output()
        .expect("run unsupported");
    assert_eq!(output.status.code(), Some(27));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["issues"][0]["code"], "UNSUPPORTED_EXPERIMENT_SCHEMA");

    let bad_number = VALID.replace(r#""seed":7"#, r#""seed":9007199254740992"#);
    let (_dir2, path2) = write_temp("bad-number.json", &bad_number);
    let output = aegis()
        .args(["experiment", "validate", path2.to_str().expect("path")])
        .output()
        .expect("run bad number");
    assert_eq!(output.status.code(), Some(27));
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("EXPERIMENT_FIELD_INVALID"));
}

#[test]
fn cli_experiment_validate_usage_error_is_exit_2() {
    aegis().args(["experiment", "validate"]).assert().code(2);
    aegis().args(["experiment", "unknown"]).assert().code(2);
}

#[cfg(unix)]
#[test]
fn cli_experiment_validate_broken_pipe_and_stdout_failure_policies() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let (_dir, path) = write_temp("valid.json", VALID);
    let (reader, writer) = UnixStream::pair().expect("socket pair");
    drop(reader);
    let stdout: OwnedFd = writer.into();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["experiment", "validate", path.to_str().expect("path")])
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["experiment", "validate", path.to_str().expect("path")])
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("error[IO_ERROR]"));
}
