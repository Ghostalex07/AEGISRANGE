use serde_json::Value;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn aegis() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aegis"));
    command.current_dir(env!("CARGO_MANIFEST_DIR"));
    command
}

fn run_ingest(args: &[&str]) -> Output {
    let mut command = aegis();
    command.arg("ingest").args(args);
    command.output().expect("run aegis ingest")
}

fn stdout_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).expect("stdout must be JSON")
}

fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> String {
    fs::write(dir.join(name), bytes).expect("write dataset");
    name.to_owned()
}

#[test]
fn cli_ingests_fixture_as_deterministic_json_summary() {
    let first = run_ingest(&[
        "--root",
        "fixtures/ingest",
        "--format",
        "json",
        "sample.jsonl",
    ]);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    assert!(first.stderr.is_empty());
    let report = stdout_json(&first);
    assert_eq!(report["status"], "complete");
    assert_eq!(report["records_found"], 3);
    assert_eq!(report["records_valid"], 3);
    assert_eq!(report["records_invalid"], 0);
    assert_eq!(report["empty_lines"], 1);
    assert_eq!(report["bytes_processed"], 53);
    assert_eq!(report["issues"], serde_json::json!([]));
    let text = String::from_utf8(first.stdout.clone()).expect("utf8 output");
    assert!(
        !text.contains("áé漢"),
        "default output must not dump payloads"
    );

    let second = run_ingest(&[
        "--root",
        "fixtures/ingest",
        "--format",
        "json",
        "sample.jsonl",
    ]);
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn cli_text_output_is_stable_and_does_not_dump_events() {
    let output = run_ingest(&["--root", "fixtures/ingest", "sample.jsonl"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert_eq!(
        text,
        "status: complete\nrecords_found: 3\nrecords_valid: 3\nrecords_invalid: 0\nempty_lines: 1\nbytes_processed: 53\n"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn cli_reports_duplicate_keys_with_exit_9_and_offsets() {
    let dir = tempdir().expect("tempdir");
    let name = write_file(dir.path(), "dup.jsonl", b"{\"x\":1,\"x\":2}\n");
    let root = dir.path().to_str().expect("utf8 root");
    let output = run_ingest(&["--root", root, "--format", "json", &name]);
    assert_eq!(output.status.code(), Some(9), "{output:?}");
    assert!(output.stderr.is_empty());
    let report = stdout_json(&output);
    assert_eq!(report["status"], "failed");
    assert_eq!(report["records_found"], 1);
    assert_eq!(report["records_invalid"], 1);
    let issue = &report["issues"][0];
    assert_eq!(issue["code"], "RECORD_DUPLICATE_KEY");
    assert_eq!(issue["record_index"], 0);
    assert_eq!(issue["line_number"], 1);
    assert_eq!(issue["payload_start"], 0);
    assert_eq!(issue["payload_len"], 13);
    assert_eq!(issue["terminator"], "LF");
    assert_eq!(issue["next_offset"], 14);
}

#[test]
fn cli_distinguishes_interpretation_codes_and_exit_codes() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().to_str().expect("utf8 root");

    let malformed = write_file(dir.path(), "bad.jsonl", b"not-json\n");
    let output = run_ingest(&["--root", root, "--format", "json", &malformed]);
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    assert_eq!(
        stdout_json(&output)["issues"][0]["code"],
        "RECORD_JSON_INVALID"
    );

    let invalid_utf8 = write_file(dir.path(), "utf8.jsonl", b"{\"x\":\"\xff\"}\n");
    let output = run_ingest(&["--root", root, "--format", "json", &invalid_utf8]);
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    assert_eq!(
        stdout_json(&output)["issues"][0]["code"],
        "RECORD_UTF8_INVALID"
    );

    let too_large = write_file(dir.path(), "big.jsonl", b"123456\n");
    let output = run_ingest(&[
        "--root",
        root,
        "--format",
        "json",
        "--max-record-bytes",
        "4",
        &too_large,
    ]);
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let report = stdout_json(&output);
    assert_eq!(report["issues"][0]["code"], "RECORD_TOO_LARGE");
    assert_eq!(report["issues"][0]["terminator"], Value::Null);
    assert_eq!(report["bytes_processed"], 0);

    let mut deep = String::from("{\"deep\":");
    deep.push_str(&"[".repeat(127));
    deep.push('0');
    deep.push_str(&"]".repeat(127));
    deep.push('}');
    deep.push('\n');
    let deep_name = write_file(dir.path(), "deep.jsonl", deep.as_bytes());
    let output = run_ingest(&["--root", root, "--format", "json", &deep_name]);
    assert_eq!(output.status.code(), Some(10), "{output:?}");
    assert_eq!(
        stdout_json(&output)["issues"][0]["code"],
        "RECORD_RESOURCE_LIMIT"
    );
}

#[test]
fn cli_dataset_limits_are_fatal_errors_on_stderr() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().to_str().expect("utf8 root");
    let name = write_file(dir.path(), "two.jsonl", b"{\"n\":1}\n{\"n\":2}\n");

    let file_limit = run_ingest(&[
        "--root",
        root,
        "--format",
        "json",
        "--max-file-bytes",
        "9",
        &name,
    ]);
    assert_eq!(file_limit.status.code(), Some(4), "{file_limit:?}");
    assert!(file_limit.stdout.is_empty());
    assert!(String::from_utf8_lossy(&file_limit.stderr).contains("DATASET_TOO_LARGE"));

    let record_limit = run_ingest(&[
        "--root",
        root,
        "--format",
        "json",
        "--max-records",
        "1",
        &name,
    ]);
    assert_eq!(record_limit.status.code(), Some(4), "{record_limit:?}");
    assert!(record_limit.stdout.is_empty());
    assert!(String::from_utf8_lossy(&record_limit.stderr).contains("DATASET_TOO_MANY_RECORDS"));
}

#[test]
fn cli_rejects_unsafe_paths_and_non_regular_files() {
    let dir = tempdir().expect("tempdir");
    let root_path = dir.path().join("root");
    fs::create_dir(&root_path).expect("root dir");
    fs::write(root_path.join("data.jsonl"), b"{\"a\":1}\n").expect("dataset");
    fs::create_dir(root_path.join("subdir")).expect("subdir");
    symlink(root_path.join("data.jsonl"), root_path.join("link.jsonl")).expect("symlink inside");
    let root = root_path.to_str().expect("utf8 root");

    let traversal = run_ingest(&["--root", root, "../escape.jsonl"]);
    assert_eq!(traversal.status.code(), Some(3), "{traversal:?}");
    let traversal_err = String::from_utf8_lossy(&traversal.stderr);
    assert!(traversal_err.contains("PATH_ESCAPE"));
    assert!(traversal_err.contains("../escape.jsonl"));
    assert!(!traversal_err.contains(root));

    let absolute = run_ingest(&["--root", root, "/etc/passwd"]);
    assert_eq!(absolute.status.code(), Some(3), "{absolute:?}");
    let absolute_err = String::from_utf8_lossy(&absolute.stderr);
    assert!(absolute_err.contains("PATH_ESCAPE"));
    assert!(absolute_err.contains("/etc/passwd"));
    assert!(!absolute_err.contains(root));

    let invalid = run_ingest(&["--root", root, "bad\\name.jsonl"]);
    assert_eq!(invalid.status.code(), Some(3), "{invalid:?}");
    let invalid_err = String::from_utf8_lossy(&invalid.stderr);
    assert!(invalid_err.contains("PATH_INVALID"));
    assert!(invalid_err.contains("bad\\\\name.jsonl"));
    assert!(!invalid_err.contains(root));

    let colon = run_ingest(&["--root", root, "C:/data.jsonl"]);
    assert_eq!(colon.status.code(), Some(3), "{colon:?}");
    let colon_err = String::from_utf8_lossy(&colon.stderr);
    assert!(colon_err.contains("PATH_INVALID"));
    assert!(colon_err.contains("C:/data.jsonl"));
    assert!(!colon_err.contains(root));

    let symlink_output = run_ingest(&["--root", root, "link.jsonl"]);
    assert_eq!(symlink_output.status.code(), Some(3), "{symlink_output:?}");
    let symlink_err = String::from_utf8_lossy(&symlink_output.stderr);
    assert!(symlink_err.contains("SYMLINK_REJECTED"));
    assert!(symlink_err.contains("link.jsonl"));
    assert!(!symlink_err.contains(root));

    let directory = run_ingest(&["--root", root, "subdir"]);
    assert_eq!(directory.status.code(), Some(3), "{directory:?}");
    let directory_err = String::from_utf8_lossy(&directory.stderr);
    assert!(directory_err.contains("NOT_REGULAR_FILE"));
    assert!(directory_err.contains("subdir"));
    assert!(!directory_err.contains(root));

    let missing = run_ingest(&["--root", root, "missing.jsonl"]);
    assert_eq!(missing.status.code(), Some(3), "{missing:?}");
    let missing_err = String::from_utf8_lossy(&missing.stderr);
    assert!(missing_err.contains("OPEN_IO_ERROR"));
    assert!(missing_err.contains("missing.jsonl"));
    assert!(!missing_err.contains(root));

    let bad_root = run_ingest(&[
        "--root",
        root_path.join("data.jsonl").to_str().unwrap(),
        "x",
    ]);
    assert_eq!(bad_root.status.code(), Some(3), "{bad_root:?}");
    assert!(String::from_utf8_lossy(&bad_root.stderr).contains("ROOT_NOT_DIRECTORY"));

    let missing_root = run_ingest(&["--root", dir.path().join("absent").to_str().unwrap(), "x"]);
    assert_eq!(missing_root.status.code(), Some(3), "{missing_root:?}");
    assert!(String::from_utf8_lossy(&missing_root.stderr).contains("OPEN_IO_ERROR"));
}

#[test]
fn cli_help_lists_ingest_and_json_format() {
    let output = aegis().args(["ingest", "--help"]).output().expect("help");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("--root"));
    assert!(text.contains("--max-file-bytes"));
    assert!(text.contains("--max-record-bytes"));
    assert!(text.contains("--max-records"));
    assert!(text.contains("--format"));
    assert!(text.contains("json"));
}

#[cfg(target_os = "linux")]
#[test]
fn cli_ingest_stdout_full_returns_io_error() {
    use std::process::Stdio;

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = aegis()
        .args(["ingest", "--root", "fixtures/ingest", "sample.jsonl"])
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aegis ingest")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("IO_ERROR"));
}

#[cfg(target_os = "linux")]
#[test]
fn cli_ingest_failure_exit_is_preserved_when_stderr_is_full() {
    use std::process::Stdio;

    let dir = tempdir().expect("tempdir");
    let name = write_file(dir.path(), "dup.jsonl", b"{\"a\":1,\"a\":2}\n");
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = aegis()
        .args(["ingest", "--root", dir.path().to_str().unwrap(), &name])
        .stdout(Stdio::piped())
        .stderr(Stdio::from(full))
        .spawn()
        .expect("spawn aegis ingest")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(9), "{output:?}");
}

#[cfg(unix)]
#[test]
fn cli_ingest_survives_a_broken_stdout_pipe() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let (reader, writer) = UnixStream::pair().expect("socket pair");
    drop(reader);
    let stdout: OwnedFd = writer.into();
    let output = aegis()
        .args(["ingest", "--root", "fixtures/ingest", "sample.jsonl"])
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aegis ingest")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());
}

#[cfg(unix)]
#[test]
fn cli_ingest_path_error_exit_is_preserved_on_broken_stderr_pipe() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let (reader, writer) = UnixStream::pair().expect("socket pair");
    drop(reader);
    let stderr: OwnedFd = writer.into();
    let output = aegis()
        .args(["ingest", "--root", "fixtures/ingest", "missing.jsonl"])
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr))
        .spawn()
        .expect("spawn aegis ingest")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(3), "{output:?}");
}
