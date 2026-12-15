use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::io::Write;
use tempfile::tempdir;

const EVENT_MINIMAL: &str = "fixtures/valid/event-minimal.json";
const EXPERIMENT_MINIMAL: &str = "fixtures/valid/experiment-minimal.json";
const INVALID_DIR: &str = "fixtures/invalid";

fn aegis() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aegis"))
}

#[test]
fn cli_validates_event_with_exit_code_zero() {
    aegis()
        .args(["validate", EVENT_MINIMAL])
        .assert()
        .success()
        .stdout(predicate::str::contains("OK event aegis.event/v0.1"));
}

#[test]
fn cli_validates_experiment_with_exit_code_zero() {
    aegis()
        .args(["validate", EXPERIMENT_MINIMAL])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "OK experiment aegis.experiment/v0.1",
        ));
}

#[test]
fn cli_reports_syntax_error_with_exit_code_5() {
    aegis()
        .args(["validate", &format!("{INVALID_DIR}/syntax.json")])
        .assert()
        .code(5)
        .stderr(predicate::str::contains("SYNTAX_ERROR"));
}

#[test]
fn cli_reports_schema_error_for_unknown_field_with_exit_code_7() {
    aegis()
        .args([
            "validate",
            &format!("{INVALID_DIR}/event-unknown-field.json"),
        ])
        .assert()
        .code(7)
        .stderr(predicate::str::contains("SCHEMA_ERROR"));
}

#[test]
fn cli_reports_unsupported_version_with_exit_code_6() {
    aegis()
        .args([
            "validate",
            &format!("{INVALID_DIR}/event-unsupported-version.json"),
        ])
        .assert()
        .code(6)
        .stderr(predicate::str::contains("UNSUPPORTED_VERSION"));
}

#[test]
fn cli_reports_semantic_error_with_exit_code_8() {
    aegis()
        .args(["validate", &format!("{INVALID_DIR}/event-self-parent.json")])
        .assert()
        .code(8)
        .stderr(predicate::str::contains("SEMANTIC_ERROR"));
}

#[test]
fn cli_reports_missing_file_with_exit_code_3() {
    aegis()
        .args(["validate", "fixtures/does-not-exist.json"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("FILE_NOT_FOUND"));
}

#[test]
fn cli_reports_file_too_large_with_exit_code_4() {
    aegis()
        .args(["validate", EVENT_MINIMAL, "--max-bytes", "64"])
        .assert()
        .code(4)
        .stderr(predicate::str::contains("FILE_TOO_LARGE"));
}

#[test]
fn cli_accepts_default_size_limit_for_normal_fixture() {
    aegis()
        .args(["validate", EXPERIMENT_MINIMAL])
        .assert()
        .success();
}

#[test]
fn cli_rejects_file_over_default_limit() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("huge.json");
    let mut bytes = vec![b' '; 1_048_577];
    bytes[0] = b'{';
    bytes[1] = b'}';
    fs::write(&path, bytes).expect("write huge fixture");

    aegis()
        .args(["validate", path.to_str().expect("utf8 path")])
        .assert()
        .code(4)
        .stderr(predicate::str::contains("FILE_TOO_LARGE"));
}

#[test]
fn cli_reports_usage_error_with_exit_code_2() {
    aegis().arg("validate").assert().code(2);
}

#[test]
fn cli_rejects_unknown_subcommand_with_exit_code_2() {
    aegis().arg("unknown").assert().code(2);
}

#[test]
fn cli_help_exits_zero() {
    aegis()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("validate"));
}

#[test]
fn cli_reports_duplicate_key_with_exit_code_9() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("duplicate.json");
    let mut file = fs::File::create(&path).expect("create duplicate fixture");
    file.write_all(br#"{"schema_version":"aegis.event/v9.9","schema_version":"aegis.event/v0.1"}"#)
        .expect("write duplicate fixture");

    aegis()
        .args(["validate", path.to_str().expect("utf8 path")])
        .assert()
        .code(9)
        .stderr(predicate::str::contains("DUPLICATE_KEY"));
}

#[test]
fn cli_reports_directory_input_as_io_error() {
    aegis()
        .args(["validate", "fixtures"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("IO_ERROR"));
}

#[cfg(target_os = "linux")]
#[test]
fn cli_reports_write_failure_on_stdout_without_panicking() {
    use std::process::Stdio;

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["validate", EVENT_MINIMAL])
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aegis")
        .wait_with_output()
        .expect("wait for aegis");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("IO_ERROR"));
}

#[cfg(target_os = "linux")]
#[test]
fn cli_preserves_validation_exit_when_stderr_is_full() {
    use std::process::Stdio;

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["validate", &format!("{INVALID_DIR}/syntax.json")])
        .stdout(Stdio::piped())
        .stderr(Stdio::from(full))
        .spawn()
        .expect("spawn aegis")
        .wait_with_output()
        .expect("wait for aegis");
    assert_eq!(output.status.code(), Some(5));
}

#[cfg(target_os = "linux")]
#[test]
fn cli_help_write_failure_is_io_error() {
    use std::process::Stdio;

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .arg("--help")
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aegis")
        .wait_with_output()
        .expect("wait for aegis");
    assert_eq!(output.status.code(), Some(3));
}

#[cfg(unix)]
#[test]
fn cli_survives_a_broken_stdout_pipe() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let (reader, writer) = UnixStream::pair().expect("socket pair");
    drop(reader);
    let stdout: OwnedFd = writer.into();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["validate", EVENT_MINIMAL])
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aegis")
        .wait_with_output()
        .expect("wait for aegis");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
}

#[cfg(unix)]
#[test]
fn cli_preserves_validation_exit_on_broken_stderr_pipe() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let (reader, writer) = UnixStream::pair().expect("socket pair");
    drop(reader);
    let stderr: OwnedFd = writer.into();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["validate", &format!("{INVALID_DIR}/syntax.json")])
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr))
        .spawn()
        .expect("spawn aegis")
        .wait_with_output()
        .expect("wait for aegis");
    assert_eq!(output.status.code(), Some(5));
}
