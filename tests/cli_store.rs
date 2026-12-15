use aegisrange::hashing::payload_hash;
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::process::{Command, Output};
use tempfile::tempdir;

fn aegis() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aegis"));
    command.current_dir(env!("CARGO_MANIFEST_DIR"));
    command
}

fn run(args: &[&str]) -> Output {
    let mut command = aegis();
    command.args(args);
    command.output().expect("run aegis")
}

fn stdout_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).expect("stdout must be JSON")
}

#[test]
fn cli_store_init_ingest_inspect_verify_roundtrip() {
    let dir = tempdir().expect("tempdir");
    let store = dir.path().join("aegis.db");
    let store = store.to_str().expect("utf8 store");

    let init = run(&["store", "init", store]);
    assert_eq!(init.status.code(), Some(0), "{init:?}");
    assert_eq!(
        String::from_utf8(init.stdout).expect("utf8"),
        "OK store aegis.store/v1\n"
    );
    let init_again = run(&["store", "init", store]);
    assert_eq!(init_again.status.code(), Some(0), "{init_again:?}");

    let ing = run(&[
        "ingest",
        "--root",
        "fixtures/ingest",
        "--store",
        store,
        "--format",
        "json",
        "sample.jsonl",
    ]);
    assert_eq!(ing.status.code(), Some(0), "{ing:?}");
    assert!(ing.stderr.is_empty());
    let body = stdout_json(&ing);
    assert_eq!(body["resumed"], false);
    assert_eq!(body["status"], "complete");
    assert_eq!(body["records_found"], 3);
    assert_eq!(body["records_valid"], 3);
    assert_eq!(body["records_invalid"], 0);
    assert_eq!(body["empty_lines"], 1);
    assert_eq!(body["bytes_processed"], 53);
    assert_eq!(body["issues"], serde_json::json!([]));
    assert!(body["ingestion_id"].as_str().unwrap().starts_with("ing_"));
    let cp = &body["checkpoint"];
    assert_eq!(cp["next_offset"], 53);
    assert_eq!(cp["record_count"], 3);
    assert_eq!(cp["empty_line_count"], 1);
    assert_eq!(cp["complete"], true);
    assert!(cp["prefix_hash"].as_str().unwrap().starts_with("blake3:"));
    assert!(
        cp["last_record_hash"]
            .as_str()
            .unwrap()
            .starts_with("blake3:")
    );

    let inspect = run(&["store", "inspect", store, "--format", "json"]);
    assert_eq!(inspect.status.code(), Some(0), "{inspect:?}");
    let inspection = stdout_json(&inspect);
    assert_eq!(inspection["schema_version"], "aegis.store/v1");
    assert_eq!(inspection["hash_contract"], "aegis.raw.v1");
    assert_eq!(inspection["hash_algorithm"], "blake3-256");
    let items = inspection["ingestions"].as_array().expect("ingestions");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["dataset_path"], "sample.jsonl");
    assert_eq!(items[0]["state"], "complete");
    assert_eq!(items[0]["complete"], true);
    assert_eq!(items[0]["records_valid"], 3);
    assert_eq!(items[0]["records_invalid"], 0);
    assert_eq!(items[0]["empty_lines"], 1);
    assert_eq!(items[0]["ingestion_id"], body["ingestion_id"]);

    let verify = run(&["store", "verify", store, "--format", "json"]);
    assert_eq!(verify.status.code(), Some(0), "{verify:?}");
    let report = stdout_json(&verify);
    assert_eq!(report["status"], "intact");
    assert_eq!(report["schema_version"], "aegis.store/v1");
    assert_eq!(report["hash_contract"], "aegis.raw.v1");
    assert_eq!(report["ingestions_checked"], 1);
    assert_eq!(report["records_checked"], 3);
    assert_eq!(report["issues"], serde_json::json!([]));

    let text_verify = run(&["store", "verify", store]);
    assert_eq!(text_verify.status.code(), Some(0), "{text_verify:?}");
    let text = String::from_utf8(text_verify.stdout).expect("utf8");
    assert!(text.contains("status: intact\n"));
    assert!(text.contains("records_checked: 3\n"));
}

#[test]
fn cli_ingest_duplicate_and_config_mismatch_are_rejected() {
    let dir = tempdir().expect("tempdir");
    fs::write(dir.path().join("data.jsonl"), b"{\"a\":1}\n").expect("dataset");
    let store = dir.path().join("aegis.db");
    let store = store.to_str().expect("utf8 store");
    assert_eq!(run(&["store", "init", store]).status.code(), Some(0));
    let root = dir.path().to_str().expect("utf8 root");

    let first = run(&[
        "ingest",
        "--root",
        root,
        "--store",
        store,
        "--format",
        "json",
        "data.jsonl",
    ]);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    let duplicate = run(&[
        "ingest",
        "--root",
        root,
        "--store",
        store,
        "--format",
        "json",
        "data.jsonl",
    ]);
    assert_eq!(duplicate.status.code(), Some(18), "{duplicate:?}");
    assert!(duplicate.stdout.is_empty());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("INGESTION_ALREADY_COMPLETE"));

    let mismatch = run(&[
        "ingest",
        "--root",
        root,
        "--store",
        store,
        "--max-record-bytes",
        "4",
        "data.jsonl",
    ]);
    assert_eq!(mismatch.status.code(), Some(17), "{mismatch:?}");
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("INGESTION_CONFIG_MISMATCH"));
}

#[test]
fn cli_verify_reports_corrupt_metadata_and_checkpoint_statuses() {
    let dir = tempdir().expect("tempdir");
    fs::write(dir.path().join("data.jsonl"), b"{\"a\":1}\n{\"b\":2}\n").expect("dataset");
    let store = dir.path().join("aegis.db");
    let store = store.to_str().expect("utf8 store");
    assert_eq!(run(&["store", "init", store]).status.code(), Some(0));
    let root = dir.path().to_str().expect("utf8 root");
    let ing = run(&[
        "ingest",
        "--root",
        root,
        "--store",
        store,
        "--format",
        "json",
        "data.jsonl",
    ]);
    assert_eq!(ing.status.code(), Some(0), "{ing:?}");

    let conn = Connection::open(store).expect("sqlite");
    conn.execute(
        "UPDATE records SET payload = zeroblob(payload_len) WHERE record_index = 0",
        [],
    )
    .expect("tamper payload");
    drop(conn);
    let corrupt = run(&["store", "verify", store, "--format", "json"]);
    assert_eq!(corrupt.status.code(), Some(13), "{corrupt:?}");
    let report = stdout_json(&corrupt);
    assert_eq!(report["status"], "corrupt");
    assert_eq!(report["issues"][0]["code"], "RECORD_PAYLOAD_HASH_MISMATCH");

    let conn = Connection::open(store).expect("sqlite");
    conn.execute(
        "UPDATE records SET payload = X'7b2261223a317d', payload_hash = ?1 WHERE record_index = 0",
        [payload_hash(b"{\"a\":1}")],
    )
    .expect("restore payload");
    conn.execute("UPDATE checkpoints SET record_count = 99", [])
        .expect("tamper count");
    drop(conn);
    let metadata = run(&["store", "verify", store, "--format", "json"]);
    assert_eq!(metadata.status.code(), Some(14), "{metadata:?}");
    assert_eq!(stdout_json(&metadata)["status"], "metadata_inconsistent");

    let conn = Connection::open(store).expect("sqlite");
    conn.execute("UPDATE checkpoints SET record_count = 2", [])
        .expect("restore count");
    conn.execute("DELETE FROM checkpoints", [])
        .expect("drop checkpoint");
    drop(conn);
    let checkpoint = run(&["store", "verify", store, "--format", "json"]);
    assert_eq!(checkpoint.status.code(), Some(15), "{checkpoint:?}");
    assert_eq!(stdout_json(&checkpoint)["status"], "checkpoint_invalid");
}

#[test]
fn cli_verify_reports_incompatible_storage_and_corruption_errors_structurally() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("missing.db");
    let output = run(&[
        "store",
        "verify",
        missing.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let report = stdout_json(&output);
    assert_eq!(report["status"], "storage_access_error");
    assert!(
        report["issues"][0]["code"]
            .as_str()
            .unwrap()
            .starts_with("STORE_")
    );

    let store = dir.path().join("aegis.db");
    let store_str = store.to_str().unwrap();
    assert_eq!(run(&["store", "init", store_str]).status.code(), Some(0));
    let conn = Connection::open(&store).expect("sqlite");
    conn.execute(
        "UPDATE schema_meta SET schema_version = 'aegis.store/v999'",
        [],
    )
    .expect("change schema");
    drop(conn);
    let incompatible = run(&["store", "verify", store_str, "--format", "json"]);
    assert_eq!(incompatible.status.code(), Some(12), "{incompatible:?}");
    let report = stdout_json(&incompatible);
    assert_eq!(report["status"], "incompatible_version");
    assert_eq!(report["issues"][0]["code"], "STORE_INCOMPATIBLE_VERSION");

    let corrupt = dir.path().join("garbage.db");
    fs::write(&corrupt, b"garbage not sqlite").expect("garbage");
    let output = run(&[
        "store",
        "verify",
        corrupt.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(13), "{output:?}");
    let report = stdout_json(&output);
    assert_eq!(report["status"], "corrupt");
    assert_eq!(report["issues"][0]["code"], "STORE_CORRUPT");
}

#[test]
fn cli_inspect_missing_store_and_store_init_errors_use_stderr_codes() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("missing.db");
    let output = run(&["store", "inspect", missing.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("STORE_NOT_INITIALIZED"));

    let corrupt = dir.path().join("corrupt.db");
    fs::write(&corrupt, b"garbage").expect("garbage");
    let output = run(&["store", "init", corrupt.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(13), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("STORE_CORRUPT"));
}

#[test]
fn cli_help_lists_store_subcommands_and_ingest_store_option() {
    let help = run(&["--help"]);
    let text = String::from_utf8(help.stdout).expect("utf8");
    assert!(text.contains("store"));
    assert!(text.contains("ingest"));
    let store_help = run(&["store", "--help"]);
    let text = String::from_utf8(store_help.stdout).expect("utf8");
    assert!(text.contains("init"));
    assert!(text.contains("migrate"));
    assert!(text.contains("verify"));
    assert!(text.contains("inspect"));
    let ingest_help = run(&["ingest", "--help"]);
    let text = String::from_utf8(ingest_help.stdout).expect("utf8");
    assert!(text.contains("--store"));
}

fn partial_cli_store(dir: &std::path::Path) -> (String, String, String) {
    let root = dir.join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("dataset");
    let store = dir.join("store.db");
    let store_text = store.to_str().expect("store utf8").to_owned();
    let root_text = root.to_str().expect("root utf8").to_owned();
    assert_eq!(run(&["store", "init", &store_text]).status.code(), Some(0));
    let partial = run(&[
        "ingest",
        "--root",
        &root_text,
        "--store",
        &store_text,
        "--format",
        "json",
        "--max-record-bytes",
        "4",
        "data.jsonl",
    ]);
    assert_eq!(partial.status.code(), Some(4), "{partial:?}");
    (root_text, store_text, "data.jsonl".to_owned())
}

fn run_partial_resume(root: &str, store: &str) -> std::process::Output {
    run(&[
        "ingest",
        "--root",
        root,
        "--store",
        store,
        "--format",
        "json",
        "--max-record-bytes",
        "4",
        "data.jsonl",
    ])
}

#[test]
fn cli_resume_rejects_same_size_mutation_atomic_replacement_and_hardlink() {
    let dir = tempdir().expect("tempdir");
    let (root, store, _) = partial_cli_store(dir.path());
    let data = dir.path().join("root").join("data.jsonl");

    // Same-size suffix change in the unprocessed part.
    fs::write(&data, b"{}\n654321\n").expect("same-size suffix mutation");
    let output = run_partial_resume(&root, &store);
    assert_eq!(output.status.code(), Some(16), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("RESUME_SOURCE_CHANGED"));

    // Atomic rename/replacement with a different same-size file.
    let replacement = dir.path().join("root").join("replacement.tmp");
    fs::write(&replacement, b"{}\n111111\n").expect("replacement");
    fs::rename(&replacement, &data).expect("atomic replace");
    let output = run_partial_resume(&root, &store);
    assert_eq!(output.status.code(), Some(16), "{output:?}");

    // Hardlink modification changes the same inode content.
    let dir = tempdir().expect("tempdir");
    let (root, store, _) = partial_cli_store(dir.path());
    let data = dir.path().join("root").join("data.jsonl");
    let alias = dir.path().join("root").join("alias.jsonl");
    fs::hard_link(&data, &alias).expect("hardlink");
    fs::write(&alias, b"{}\n222222\n").expect("mutate through hardlink");
    let output = run_partial_resume(&root, &store);
    assert_eq!(output.status.code(), Some(16), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("RESUME_SOURCE_CHANGED"));
}

#[test]
fn cli_resume_rejects_deleted_replaced_symlink_and_unreadable_sources() {
    let dir = tempdir().expect("tempdir");
    let (root, store, _) = partial_cli_store(dir.path());
    let data = dir.path().join("root").join("data.jsonl");
    fs::remove_file(&data).expect("delete source");
    let output = run_partial_resume(&root, &store);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("OPEN_IO_ERROR"));

    let dir = tempdir().expect("tempdir");
    let (root, store, _) = partial_cli_store(dir.path());
    let data = dir.path().join("root").join("data.jsonl");
    let real = dir.path().join("root").join("real.jsonl");
    fs::write(&real, b"{}\n123456\n").expect("real file");
    fs::remove_file(&data).expect("remove original");
    std::os::unix::fs::symlink(&real, &data).expect("replace with symlink");
    let output = run_partial_resume(&root, &store);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("SYMLINK_REJECTED"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().expect("tempdir");
        let (root, store, _) = partial_cli_store(dir.path());
        let data = dir.path().join("root").join("data.jsonl");
        fs::set_permissions(&data, fs::Permissions::from_mode(0o000)).expect("chmod 000");
        // Non-root CI/user environments must fail opening the source. If the
        // process is privileged and can still read it, skip only this assertion.
        if fs::File::open(&data).is_err() {
            let output = run_partial_resume(&root, &store);
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("OPEN_IO_ERROR"));
        }
        fs::set_permissions(&data, fs::Permissions::from_mode(0o600)).expect("restore perms");
    }
}

#[cfg(unix)]
#[test]
fn cli_legacy_store_requires_explicit_migration_even_read_only() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{\"a\":1}\n{\"b\":2}\n").expect("dataset");
    let store = dir.path().join("legacy.db");
    let store_text = store.to_str().expect("utf8");
    assert_eq!(run(&["store", "init", store_text]).status.code(), Some(0));
    let ing = run(&[
        "ingest",
        "--root",
        root.to_str().unwrap(),
        "--store",
        store_text,
        "--format",
        "json",
        "data.jsonl",
    ]);
    assert_eq!(ing.status.code(), Some(0), "{ing:?}");
    let conn = Connection::open(&store).expect("sqlite");
    conn.execute_batch(
        "DROP TABLE source_identities;
         DROP TABLE legacy_source_ingestions;",
    )
    .expect("simulate legacy store");
    drop(conn);
    fs::set_permissions(&store, fs::Permissions::from_mode(0o444)).expect("read-only store");

    let verify = run(&["store", "verify", store_text, "--format", "json"]);
    assert_eq!(verify.status.code(), Some(21), "{verify:?}");
    let report = stdout_json(&verify);
    assert_eq!(report["status"], "migration_required");
    assert_eq!(report["issues"][0]["code"], "STORE_MIGRATION_REQUIRED");

    let inspect = run(&["store", "inspect", store_text, "--format", "json"]);
    assert_eq!(inspect.status.code(), Some(21), "{inspect:?}");
    assert!(inspect.stdout.is_empty());
    assert!(String::from_utf8_lossy(&inspect.stderr).contains("STORE_MIGRATION_REQUIRED"));

    let init = run(&["store", "init", store_text]);
    assert_eq!(init.status.code(), Some(21), "{init:?}");
    assert!(String::from_utf8_lossy(&init.stderr).contains("STORE_MIGRATION_REQUIRED"));

    let migrate_ro = run(&["store", "migrate", store_text]);
    assert_eq!(migrate_ro.status.code(), Some(20), "{migrate_ro:?}");
    assert!(String::from_utf8_lossy(&migrate_ro.stderr).contains("STORE_WRITE_ERROR"));

    let conn = Connection::open(&store).expect("sqlite");
    let source_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table'
             AND name IN ('source_identities','legacy_source_ingestions')",
            [],
            |row| row.get(0),
        )
        .expect("tables");
    assert_eq!(
        source_tables, 0,
        "verify/inspect/init must not write schema"
    );
    drop(conn);
    for suffix in ["", "-wal", "-shm"] {
        let path = std::path::PathBuf::from(format!("{}{}", store.display(), suffix));
        if path.exists() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
                .expect("restore permissions");
        }
    }
    let migrate = run(&["store", "migrate", store_text]);
    assert_eq!(migrate.status.code(), Some(0), "{migrate:?}");
    assert_eq!(
        String::from_utf8(migrate.stdout).expect("utf8"),
        "OK store migrated aegis.store/v1\n"
    );
    let idempotent = run(&["store", "migrate", store_text]);
    assert_eq!(idempotent.status.code(), Some(0), "{idempotent:?}");
    let verify = run(&["store", "verify", store_text, "--format", "json"]);
    assert_eq!(verify.status.code(), Some(0), "{verify:?}");
    let report = stdout_json(&verify);
    assert_eq!(report["status"], "intact");
    assert_eq!(report["records_checked"], 2);
    let inspect = run(&["store", "inspect", store_text, "--format", "json"]);
    assert_eq!(inspect.status.code(), Some(0), "{inspect:?}");
    assert_eq!(
        stdout_json(&inspect)["ingestions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let conn = Connection::open(&store).expect("sqlite");
    let records: i64 = conn
        .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
        .expect("records");
    assert_eq!(records, 2, "migration must preserve evidence");
}

#[test]
fn cli_ingest_rejects_store_path_that_resolves_to_the_dataset() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir(&root).expect("root");
    let store_path = root.join("data.jsonl");
    let store = store_path.to_str().expect("utf8");
    assert_eq!(run(&["store", "init", store]).status.code(), Some(0));
    let root_text = root.to_str().expect("utf8");
    let direct = run(&[
        "ingest",
        "--root",
        root_text,
        "--store",
        store,
        "--format",
        "json",
        "data.jsonl",
    ]);
    assert_eq!(direct.status.code(), Some(3), "{direct:?}");
    assert!(String::from_utf8_lossy(&direct.stderr).contains("STORE_DATASET_CONFLICT"));
    assert!(direct.stdout.is_empty());
    let verify = run(&["store", "verify", store, "--format", "json"]);
    assert_eq!(verify.status.code(), Some(0), "{verify:?}");
    assert_eq!(stdout_json(&verify)["ingestions_checked"], 0);

    // A hardlink to the store outside the root is the same physical file too.
    let other_root = dir.path().join("other");
    fs::create_dir(&other_root).expect("other root");
    let outside_store = dir.path().join("outside.db");
    assert_eq!(
        run(&["store", "init", outside_store.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );
    fs::hard_link(&outside_store, other_root.join("alias.jsonl")).expect("hardlink");
    let hardlinked = run(&[
        "ingest",
        "--root",
        other_root.to_str().unwrap(),
        "--store",
        outside_store.to_str().unwrap(),
        "--format",
        "json",
        "alias.jsonl",
    ]);
    assert_eq!(hardlinked.status.code(), Some(3), "{hardlinked:?}");
    assert!(String::from_utf8_lossy(&hardlinked.stderr).contains("STORE_DATASET_CONFLICT"));
    let verify = run(&[
        "store",
        "verify",
        outside_store.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert_eq!(verify.status.code(), Some(0), "{verify:?}");
    assert_eq!(stdout_json(&verify)["ingestions_checked"], 0);
}
