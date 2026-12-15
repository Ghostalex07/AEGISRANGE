use aegisrange::jsonl::JsonlLimits;
use aegisrange::reconstruct::reconstruct_to_writer;
use aegisrange::replay::replay_to_writer;
use aegisrange::replay_manifest::{MAX_MANIFEST_BYTES, parse_manifest_semantic};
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
    let store = Store::init(&store_path).expect("init store");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("ingest");
    (dir, store_path, outcome.ingestion_id)
}

fn run_verify(store: &Path, manifest: &Path, extra: &[&str]) -> Output {
    aegis()
        .args(["store", "verify-replay"])
        .arg(store)
        .arg(manifest)
        .args(extra)
        .output()
        .expect("run verify-replay")
}

#[test]
fn manifest_size_bound_and_whitespace_semantics_are_strict() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let mut output = Vec::new();
    let report = replay_to_writer(&store, &id, &mut output).expect("replay");
    let canonical = report.manifest.canonical_bytes();
    assert!(canonical.len() < MAX_MANIFEST_BYTES);

    let mut leading = b" \n\t".to_vec();
    leading.extend_from_slice(&canonical);
    leading.extend_from_slice(b"\r\n ");
    let parsed = parse_manifest_semantic(&leading).expect("leading/trailing whitespace accepted");
    assert!(!parsed.canonical_format);
    assert_eq!(parsed.manifest.canonical_bytes(), canonical);

    let mut exact = canonical.clone();
    exact.resize(MAX_MANIFEST_BYTES, b' ');
    let parsed = parse_manifest_semantic(&exact).expect("exact bound accepted");
    assert!(!parsed.canonical_format);

    let mut over = exact.clone();
    over.push(b' ');
    let error = parse_manifest_semantic(&over).expect_err("over bound rejected");
    assert_eq!(error.exit_code(), 24);
    assert_eq!(error.code(), "REPLAY_MANIFEST_INVALID");

    let manifest_path = dir.path().join("manifest-at-bound.json");
    fs::write(&manifest_path, &exact).expect("write bounded manifest");
    let ok = run_verify(&store, &manifest_path, &["--format", "json"]);
    assert_eq!(ok.status.code(), Some(0), "{ok:?}");
    let json: serde_json::Value = serde_json::from_slice(&ok.stdout).expect("json");
    assert_eq!(json["verified"], true);
    assert_eq!(json["canonical_format"], false);

    let oversized_path = dir.path().join("oversized.json");
    fs::write(&oversized_path, &over).expect("write over bound manifest");
    let rejected = run_verify(&store, &oversized_path, &["--format", "json"]);
    assert_eq!(rejected.status.code(), Some(24), "{rejected:?}");
    assert!(rejected.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&rejected.stdout).expect("json");
    assert_eq!(json["status"], "manifest_invalid");
    assert_eq!(json["verified"], false);
    assert_eq!(json["issues"][0]["code"], "REPLAY_MANIFEST_INVALID");

    // A large malformed manifest is rejected from its bounded read without
    // allocating the file contents.
    let huge_path = dir.path().join("huge-malformed.json");
    let huge = fs::File::create(&huge_path).expect("create huge manifest");
    huge.set_len(16 * 1024 * 1024)
        .expect("sparse huge manifest");
    let rejected = run_verify(&store, &huge_path, &["--format", "json"]);
    assert_eq!(rejected.status.code(), Some(24), "{rejected:?}");
    let json: serde_json::Value = serde_json::from_slice(&rejected.stdout).expect("json");
    assert_eq!(json["issues"][0]["code"], "REPLAY_MANIFEST_INVALID");
}

#[test]
fn non_regular_manifest_and_output_paths_are_rejected() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let mut output = Vec::new();
    let report = replay_to_writer(&store, &id, &mut output).expect("replay");
    let manifest = dir.path().join("manifest.json");
    fs::write(&manifest, report.manifest.canonical_bytes()).expect("manifest");

    let directory = dir.path().join("output-dir");
    fs::create_dir(&directory).expect("directory");
    let rejected = run_verify(
        &store,
        &manifest,
        &["--output", directory.to_str().unwrap(), "--format", "json"],
    );
    assert_eq!(rejected.status.code(), Some(3), "{rejected:?}");
    let json: serde_json::Value = serde_json::from_slice(&rejected.stdout).expect("json");
    assert_eq!(json["status"], "output_io_error");
    assert!(rejected.stderr.is_empty());

    let rejected = run_verify(
        &store,
        &manifest,
        &["--output", "/dev/zero", "--format", "json"],
    );
    assert_eq!(rejected.status.code(), Some(3), "{rejected:?}");
    let json: serde_json::Value = serde_json::from_slice(&rejected.stdout).expect("json");
    assert_eq!(json["issues"][0]["code"], "OUTPUT_IO_ERROR");

    let rejected = run_verify(&store, &directory, &["--format", "json"]);
    assert_eq!(rejected.status.code(), Some(3), "{rejected:?}");
    let json: serde_json::Value = serde_json::from_slice(&rejected.stdout).expect("json");
    assert_eq!(json["status"], "output_io_error");

    #[cfg(unix)]
    {
        let fifo = dir.path().join("manifest.fifo");
        let status = Command::new("mkfifo").arg(&fifo).status().expect("mkfifo");
        assert!(status.success());
        let rejected = run_verify(&store, &fifo, &["--format", "json"]);
        assert_eq!(rejected.status.code(), Some(3), "{rejected:?}");
        let json: serde_json::Value = serde_json::from_slice(&rejected.stdout).expect("json");
        assert_eq!(json["issues"][0]["code"], "OUTPUT_IO_ERROR");
    }
}

fn assert_schema_rejected(store_path: &Path, id: &str, label: &str) {
    let error = reconstruct_to_writer(store_path, id, &mut Vec::new())
        .expect_err(&format!("reconstruct must reject {label}"));
    assert_eq!(error.exit_code(), 13, "{label}: {error}");
    assert_eq!(error.code(), "STORE_CORRUPT", "{label}");
    let mut replay = Vec::new();
    let error = replay_to_writer(store_path, id, &mut replay)
        .expect_err(&format!("replay must reject {label}"));
    assert_eq!(error.exit_code(), 13, "{label}: {error}");
    assert!(replay.is_empty());
}

#[test]
fn schema_structure_rejects_extra_objects_and_altered_ddl() {
    let cases = [
        ("extra table", "CREATE TABLE extra_table (x INTEGER)"),
        (
            "extra view",
            "CREATE VIEW extra_view AS SELECT ingestion_id FROM ingestions",
        ),
        (
            "extra trigger",
            "CREATE TRIGGER extra_trigger AFTER INSERT ON ingestions BEGIN SELECT 1; END",
        ),
        (
            "extra index",
            "CREATE INDEX extra_idx ON records(ingestion_id)",
        ),
        ("missing index", "DROP INDEX idx_records_ingestion_start"),
    ];
    for (label, sql) in cases {
        let (_dir, store, id) = setup_store(b"{\"a\":1}\n");
        let conn = Connection::open(&store).expect("sqlite");
        conn.execute_batch(sql).expect("schema mutation");
        drop(conn);
        assert_schema_rejected(&store, &id, label);
    }

    // Alter the table DDL while keeping the same columns and index: a
    // substring CHECK validator accepted this; exact normalized DDL rejects it.
    let (_dir, store, id) = setup_store(b"{\"a\":1}\n");
    let conn = Connection::open(&store).expect("sqlite");
    let table_sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='records'",
            [],
            |row| row.get(0),
        )
        .expect("records ddl");
    let altered = table_sql.replace(
        "CHECK(terminator IN ('LF', 'CRLF', 'NONE'))",
        "CHECK(terminator IN ('LF', 'CRLF', 'NONE', 'BAD'))",
    );
    assert_ne!(
        table_sql, altered,
        "expected terminator CHECK to be altered"
    );
    conn.execute_batch("DROP TABLE records;")
        .expect("drop records");
    conn.execute_batch(&altered)
        .expect("create altered records");
    conn.execute_batch(
        "CREATE INDEX idx_records_ingestion_start ON records(ingestion_id, payload_start);",
    )
    .expect("recreate index");
    drop(conn);
    assert_schema_rejected(&store, &id, "altered records CHECK");
}
