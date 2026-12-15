use aegisrange::jsonl::JsonlLimits;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

fn aegis() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aegis"));
    command.current_dir(env!("CARGO_MANIFEST_DIR"));
    command
}

fn setup_store(data: &[u8]) -> (TempDir, PathBuf, String) {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), data).expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("ingest");
    (dir, store_path, outcome.ingestion_id)
}

fn run_reconstruct(store: &Path, id: &str, args: &[&str]) -> Output {
    let mut command = aegis();
    command
        .arg("store")
        .arg("reconstruct")
        .arg(store)
        .arg(id)
        .args(args);
    command.output().expect("run aegis reconstruct")
}

fn no_temp_files(dir: &Path) {
    for entry in fs::read_dir(dir).expect("read dir") {
        let name = entry.expect("entry").file_name();
        let text = name.to_string_lossy();
        assert!(
            !text.contains(".aegis-tmp"),
            "temporary file left behind: {text}"
        );
    }
}

#[test]
fn cli_reconstruct_writes_exact_raw_bytes_to_stdout() {
    let input = b"{\"a\":1}\r\n\n{ \"b\" : 2 }\n{\"c\":3}";
    let (_dir, store, id) = setup_store(input);
    let output = run_reconstruct(&store, &id, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, input);
}

#[test]
fn cli_reconstruct_output_is_exclusive_no_overwrite_and_cleans_temp_files() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{\"a\":1}\n").expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("ingest");
    let target = dir.path().join("reconstructed.jsonl");
    let target_text = target.to_str().unwrap();
    let output = run_reconstruct(
        &store_path,
        &outcome.ingestion_id,
        &["--output", target_text],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(&target).expect("output file"), b"{\"a\":1}\n");
    no_temp_files(dir.path());

    // Existing target is refused and unchanged.
    let existing = dir.path().join("existing.jsonl");
    fs::write(&existing, b"keep-me").expect("existing");
    let output = run_reconstruct(
        &store_path,
        &outcome.ingestion_id,
        &["--output", existing.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("OUTPUT_CONFLICT"));
    assert_eq!(fs::read(&existing).expect("existing unchanged"), b"keep-me");
    no_temp_files(dir.path());

    // Symlink destination is rejected without following it.
    let symlink_target = dir.path().join("not-created.jsonl");
    let symlink = dir.path().join("link.jsonl");
    std::os::unix::fs::symlink(&symlink_target, &symlink).expect("symlink");
    let output = run_reconstruct(
        &store_path,
        &outcome.ingestion_id,
        &["--output", symlink.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("OUTPUT_CONFLICT"));
    assert!(!symlink_target.exists(), "symlink must not be followed");
    no_temp_files(dir.path());

    // Directory destination and missing parent are refused.
    let subdir = dir.path().join("subdir");
    fs::create_dir(&subdir).expect("subdir");
    let output = run_reconstruct(
        &store_path,
        &outcome.ingestion_id,
        &["--output", subdir.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let missing_parent = dir.path().join("absent").join("out.jsonl");
    let output = run_reconstruct(
        &store_path,
        &outcome.ingestion_id,
        &["--output", missing_parent.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("OUTPUT_IO_ERROR"));

    // Output equal to the store path is refused; store stays intact.
    let store_before = fs::read(&store_path).expect("store before");
    let output = run_reconstruct(
        &store_path,
        &outcome.ingestion_id,
        &["--output", store_path.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("OUTPUT_CONFLICT"));
    assert_eq!(fs::read(&store_path).expect("store after"), store_before);
    no_temp_files(dir.path());
}

#[test]
fn cli_reconstruct_output_cleans_temp_on_evidence_failure() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let conn = Connection::open(&store).expect("sqlite");
    conn.execute(
        "UPDATE records SET payload=X'7b2261223a327d' WHERE record_index=0",
        [],
    )
    .expect("tamper payload");
    drop(conn);
    let target = dir.path().join("out.jsonl");
    let output = run_reconstruct(&store, &id, &["--output", target.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(13), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("EVIDENCE_CORRUPT"));
    assert!(!target.exists());
    no_temp_files(dir.path());
}

#[test]
fn cli_reconstruct_reports_missing_partial_and_unmigrated_errors() {
    let (_dir, store, id) = setup_store(b"{\"a\":1}\n");
    let output = run_reconstruct(&store, "ing_missing", &[]);
    assert_eq!(output.status.code(), Some(22), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("INGESTION_NOT_FOUND"));

    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial");
    let store_path = dir.path().join("store.db");
    let local_store = Store::init(&store_path).expect("init");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("file");
    let size = file.metadata().expect("metadata").len();
    let outcome = local_store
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
    let output = run_reconstruct(&store_path, &outcome.ingestion_id, &[]);
    assert_eq!(output.status.code(), Some(23), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("INGESTION_NOT_COMPLETE"));

    let conn = Connection::open(&store).expect("sqlite");
    conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
        .expect("legacy schema");
    drop(conn);
    let output = run_reconstruct(&store, &id, &[]);
    assert_eq!(output.status.code(), Some(21), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("STORE_MIGRATION_REQUIRED"));
}

#[cfg(unix)]
#[test]
fn cli_reconstruct_survives_broken_stdout_pipe_and_reports_dev_full() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let (reader, writer) = UnixStream::pair().expect("socket pair");
    drop(reader);
    let stdout: OwnedFd = writer.into();
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["store", "reconstruct", store.to_str().unwrap(), &id])
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["store", "reconstruct", store.to_str().unwrap(), &id])
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("OUTPUT_IO_ERROR"));
    let _ = dir;
}

#[test]
fn cli_help_lists_reconstruct() {
    let output = aegis()
        .args(["store", "reconstruct", "--help"])
        .output()
        .expect("help");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("--output"));
    assert!(text.contains("INGESTION_ID"));
}
