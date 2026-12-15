use aegisrange::hashing::{payload_hash, prefix_hash, record_hash, source_hash};
use aegisrange::jsonl::{JsonlLimits, Terminator};
use aegisrange::reconstruct::VerificationLevel;
use aegisrange::replay::replay_to_writer;
use aegisrange::replay_manifest::{IngestionState, parse_manifest_semantic};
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

fn setup_partial_store() -> (TempDir, PathBuf, String) {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial dataset");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init store");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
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
    (dir, store_path, outcome.ingestion_id)
}

fn run_replay(store: &Path, id: &str, args: &[&str]) -> Output {
    aegis()
        .arg("store")
        .arg("replay")
        .arg(store)
        .arg(id)
        .args(args)
        .output()
        .expect("run aegis store replay")
}

fn no_temp_files(dir: &Path) {
    for entry in fs::read_dir(dir).expect("read dir") {
        let name = entry.expect("entry").file_name();
        let text = name.to_string_lossy();
        assert!(
            !text.contains(".aegis-tmp"),
            "temporary file remains: {text}"
        );
    }
}

#[test]
fn cli_replay_stdout_is_exact_raw_bytes_and_deterministic() {
    let input = b"{\"a\":1}\r\n\n{ \"b\" : 2 }\n{\"c\":3}";
    let (dir, store, id) = setup_store(input);
    let first = run_replay(&store, &id, &[]);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    assert!(first.stderr.is_empty());
    assert_eq!(first.stdout, input);
    let second = run_replay(&store, &id, &[]);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    assert_eq!(second.stdout, input);
    no_temp_files(dir.path());
}

#[test]
fn cli_replay_output_and_manifest_success_is_canonical_and_manifest_last() {
    let input = b"{\"a\":1}\r\n\n{ \"b\" : 2 }\n{\"c\":3}";
    let (dir, store, id) = setup_store(input);
    let mut expected_output = Vec::new();
    let report = replay_to_writer(&store, &id, &mut expected_output).expect("library replay");
    let expected_manifest = report.manifest.canonical_bytes();
    assert_eq!(expected_output, input);

    let output = dir.path().join("replay.jsonl");
    let manifest = dir.path().join("replay.manifest.json");
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            output.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(result.stderr.is_empty());
    assert_eq!(fs::read(&output).expect("output"), expected_output);
    assert_eq!(fs::read(&manifest).expect("manifest"), expected_manifest);
    no_temp_files(dir.path());

    let parsed = parse_manifest_semantic(&fs::read(&manifest).expect("manifest")).expect("parse");
    assert!(parsed.canonical_format);
    assert_eq!(parsed.manifest, report.manifest);
    assert_eq!(parsed.manifest.body().ingestion_id, id);
    assert_eq!(parsed.manifest.body().byte_count, input.len() as u64);
    assert!(!expected_manifest.ends_with(b"\n"));

    // Repeating into fresh target paths is byte-deterministic.
    let output2 = dir.path().join("replay2.jsonl");
    let manifest2 = dir.path().join("replay2.manifest.json");
    let second = run_replay(
        &store,
        &id,
        &[
            "--output",
            output2.to_str().unwrap(),
            "--manifest",
            manifest2.to_str().unwrap(),
        ],
    );
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    assert_eq!(fs::read(&output2).expect("output2"), expected_output);
    assert_eq!(fs::read(&manifest2).expect("manifest2"), expected_manifest);
    no_temp_files(dir.path());
}

#[test]
fn cli_replay_output_only_succeeds_and_cleans_temps() {
    let input = b"{\"a\":1}\n";
    let (dir, store, id) = setup_store(input);
    let output = dir.path().join("replay.jsonl");
    let result = run_replay(&store, &id, &["--output", output.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(result.stderr.is_empty());
    assert_eq!(fs::read(&output).expect("output"), input);
    no_temp_files(dir.path());
}

#[test]
fn cli_replay_refuses_existing_symlink_directory_and_colliding_targets() {
    let input = b"{\"a\":1}\n";
    let (dir, store, id) = setup_store(input);
    let root_dataset = dir.path().join("root").join("data.jsonl");
    let dataset_before = fs::read(&root_dataset).expect("dataset before");

    let existing_output = dir.path().join("existing.jsonl");
    fs::write(&existing_output, b"keep-output").expect("existing output");
    let existing_manifest = dir.path().join("existing.json");
    fs::write(&existing_manifest, b"keep-manifest").expect("existing manifest");

    // Existing output file refused; manifest not created.
    let new_manifest = dir.path().join("new.manifest.json");
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            existing_output.to_str().unwrap(),
            "--manifest",
            new_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert_eq!(
        fs::read(&existing_output).expect("existing output"),
        b"keep-output"
    );
    assert!(!new_manifest.exists());

    // Existing manifest file refused; output not created.
    let new_output = dir.path().join("new.jsonl");
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            new_output.to_str().unwrap(),
            "--manifest",
            existing_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert!(!new_output.exists());
    assert_eq!(
        fs::read(&existing_manifest).expect("existing manifest"),
        b"keep-manifest"
    );

    // Symlink destination refused without following it.
    let symlink_target = dir.path().join("not-created.jsonl");
    let symlink = dir.path().join("link.jsonl");
    std::os::unix::fs::symlink(&symlink_target, &symlink).expect("symlink");
    let result = run_replay(&store, &id, &["--output", symlink.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert!(!symlink_target.exists());
    let new_manifest2 = dir.path().join("new2.manifest.json");
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            new_output.to_str().unwrap(),
            "--manifest",
            symlink.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(!new_output.exists());
    assert!(!new_manifest2.exists());

    // Directory destination refused.
    let directory = dir.path().join("target-dir");
    fs::create_dir(&directory).expect("directory target");
    let result = run_replay(&store, &id, &["--output", directory.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));

    // Same target path (including physical parent-alias) refused before writes.
    let same_path = dir.path().join("same.out");
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            same_path.to_str().unwrap(),
            "--manifest",
            dir.path().join(".").join("same.out").to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert!(!same_path.exists());

    let alias_parent = dir.path().join("alias-parent");
    std::os::unix::fs::symlink(dir.path(), &alias_parent).expect("parent symlink");
    let alias_target = alias_parent.join("alias.out");
    let real_target = dir.path().join("alias.out");
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            real_target.to_str().unwrap(),
            "--manifest",
            alias_target.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert!(!real_target.exists());

    // Store path and source dataset collisions are refused and untouched.
    let store_before = fs::read(&store).expect("store before");
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            store.to_str().unwrap(),
            "--manifest",
            dir.path().join("store-manifest.json").to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert_eq!(fs::read(&store).expect("store after"), store_before);
    let result = run_replay(
        &store,
        &id,
        &[
            "--output",
            dir.path().join("dataset-out.jsonl").to_str().unwrap(),
            "--manifest",
            root_dataset.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("OUTPUT_CONFLICT"));
    assert_eq!(
        fs::read(&root_dataset).expect("dataset after"),
        dataset_before
    );
    no_temp_files(dir.path());
}

#[test]
fn cli_replay_stdout_with_manifest_publishes_only_after_full_stdout() {
    let input = b"{\"a\":1}\n{\"b\":2}\r\n";
    let (dir, store, id) = setup_store(input);
    let mut expected_output = Vec::new();
    let report = replay_to_writer(&store, &id, &mut expected_output).expect("library replay");
    let manifest = dir.path().join("stdout.manifest.json");
    let result = run_replay(&store, &id, &["--manifest", manifest.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stderr.is_empty());
    assert_eq!(result.stdout, input);
    assert_eq!(result.stdout, expected_output);
    assert_eq!(
        fs::read(&manifest).expect("manifest"),
        report.manifest.canonical_bytes()
    );
    let parsed = parse_manifest_semantic(&fs::read(&manifest).expect("manifest")).expect("parse");
    assert!(parsed.canonical_format);
    assert_eq!(parsed.manifest, report.manifest);
    no_temp_files(dir.path());

    // A bad manifest target is rejected before emitting any stdout bytes.
    let existing_manifest = dir.path().join("exists.manifest.json");
    fs::write(&existing_manifest, b"keep").expect("existing");
    let result = run_replay(
        &store,
        &id,
        &["--manifest", existing_manifest.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(result.stdout.is_empty());
    assert_eq!(fs::read(&existing_manifest).expect("existing"), b"keep");

    let missing_parent = dir.path().join("missing-parent").join("m.json");
    let result = run_replay(
        &store,
        &id,
        &["--manifest", missing_parent.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(!missing_parent.exists());
    no_temp_files(dir.path());
}

#[cfg(unix)]
#[test]
fn cli_replay_stdout_broken_pipe_and_non_pipe_failures_do_not_publish_manifest() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;

    let input = b"{\"a\":1}\n";
    let (dir, store, id) = setup_store(input);

    let broken_pipe_stdout = || {
        let (reader, writer) = UnixStream::pair().expect("socket pair");
        drop(reader);
        let stdout: OwnedFd = writer.into();
        Stdio::from(stdout)
    };

    // stdout-only BrokenPipe remains success.
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args(["store", "replay", store.to_str().unwrap(), &id])
        .stdout(broken_pipe_stdout())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());

    // stdout + manifest BrokenPipe must not publish manifest and returns 26.
    let manifest = dir.path().join("broken.manifest.json");
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args([
            "store",
            "replay",
            store.to_str().unwrap(),
            &id,
            "--manifest",
            manifest.to_str().unwrap(),
        ])
        .stdout(broken_pipe_stdout())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(26), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("REPLAY_PUBLICATION_INCOMPLETE"));
    assert!(!manifest.exists());
    no_temp_files(dir.path());

    // Non-pipe stdout I/O failure is exit 3 with or without manifest; no manifest.
    for with_manifest in [false, true] {
        let manifest = dir
            .path()
            .join(format!("full-{with_manifest}.manifest.json"));
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("/dev/full");
        let mut command = Command::new(env!("CARGO_BIN_EXE_aegis"));
        command
            .args(["store", "replay", store.to_str().unwrap(), &id])
            .stdout(Stdio::from(full))
            .stderr(Stdio::piped());
        if with_manifest {
            command.arg("--manifest").arg(&manifest);
        }
        let output = command
            .spawn()
            .expect("spawn")
            .wait_with_output()
            .expect("wait");
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("OUTPUT_IO_ERROR"));
        assert!(!manifest.exists());
    }
    no_temp_files(dir.path());
}

#[test]
fn cli_replay_reports_ineligible_corrupt_and_missing_without_creating_targets() {
    let (_dir, store, id) = setup_store(b"{\"a\":1}\n");

    // Missing ingestion id.
    let dir = tempdir().expect("tempdir");
    let output_target = dir.path().join("out.jsonl");
    let manifest_target = dir.path().join("manifest.json");
    let result = run_replay(
        &store,
        "ing_missing",
        &[
            "--output",
            output_target.to_str().unwrap(),
            "--manifest",
            manifest_target.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(22), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("INGESTION_NOT_FOUND"));
    assert!(!output_target.exists());
    assert!(!manifest_target.exists());
    no_temp_files(dir.path());

    // Partial modern ingestion.
    let (partial_dir, partial_store, partial_id) = setup_partial_store();
    let partial_output = partial_dir.path().join("out.jsonl");
    let partial_manifest = partial_dir.path().join("manifest.json");
    let result = run_replay(
        &partial_store,
        &partial_id,
        &[
            "--output",
            partial_output.to_str().unwrap(),
            "--manifest",
            partial_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(23), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("INGESTION_NOT_COMPLETE"));
    assert!(!partial_output.exists());
    assert!(!partial_manifest.exists());
    no_temp_files(partial_dir.path());

    // Unmigrated legacy store.
    let (legacy_dir, legacy_store, legacy_id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&legacy_store).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    let result = run_replay(&legacy_store, &legacy_id, &[]);
    assert_eq!(result.status.code(), Some(21), "{result:?}");
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("STORE_MIGRATION_REQUIRED"));
    let legacy_output = legacy_dir.path().join("out.jsonl");
    let result = run_replay(
        &legacy_store,
        &legacy_id,
        &["--output", legacy_output.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(21), "{result:?}");
    assert!(!legacy_output.exists());

    // Hash-consistent but semantically invalid record rejected before output/manifest.
    let (corrupt_dir, corrupt_store, corrupt_id) = setup_store(b"{\"a\":1}\n");
    let replacement = b"notjson";
    let new_payload_hash = payload_hash(replacement);
    let new_record_hash = record_hash(replacement, Terminator::Lf);
    let new_prefix_hash = prefix_hash(b"notjson\n");
    let new_source_hash = source_hash(b"notjson\n");
    {
        let conn = Connection::open(&corrupt_store).expect("sqlite");
        conn.execute(
            "UPDATE records
             SET payload = ?1, payload_len = 7, payload_end = 7,
                 terminator = 'LF', terminator_len = 1, next_offset = 8,
                 payload_hash = ?2, record_hash = ?3
             WHERE ingestion_id = ?4 AND record_index = 0",
            rusqlite::params![
                replacement.to_vec(),
                new_payload_hash,
                new_record_hash,
                corrupt_id
            ],
        )
        .expect("tamper record");
        conn.execute(
            "UPDATE checkpoints
             SET next_offset = 8, prefix_hash = ?1, last_record_hash = ?2
             WHERE ingestion_id = ?3",
            rusqlite::params![new_prefix_hash, new_record_hash, corrupt_id],
        )
        .expect("tamper checkpoint");
        conn.execute(
            "UPDATE source_identities SET full_source_hash = ?1 WHERE ingestion_id = ?2",
            rusqlite::params![new_source_hash, corrupt_id],
        )
        .expect("tamper source identity");
    }
    let corrupt_output = corrupt_dir.path().join("out.jsonl");
    let corrupt_manifest = corrupt_dir.path().join("manifest.json");
    let result = run_replay(
        &corrupt_store,
        &corrupt_id,
        &[
            "--output",
            corrupt_output.to_str().unwrap(),
            "--manifest",
            corrupt_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(13), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("EVIDENCE_CORRUPT"));
    assert!(!corrupt_output.exists());
    assert!(!corrupt_manifest.exists());
    no_temp_files(corrupt_dir.path());
    let result = run_replay(&corrupt_store, &corrupt_id, &[]);
    assert_eq!(result.status.code(), Some(13), "{result:?}");
    assert!(result.stdout.is_empty());
    let _ = id;
}

#[test]
fn cli_replay_manifest_records_eof_modern_and_migrated_legacy_levels() {
    // Modern EOF-covering in-progress ingestion remains eligible.
    let (eof_dir, eof_store, eof_id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&eof_store).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status = 'in_progress', complete = 0 WHERE ingestion_id = ?1",
            [eof_id.as_str()],
        )
        .expect("set in progress");
    }
    let eof_manifest = eof_dir.path().join("eof.manifest.json");
    let result = run_replay(
        &eof_store,
        &eof_id,
        &["--manifest", eof_manifest.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(result.stdout, b"{\"a\":1}\n");
    let parsed =
        parse_manifest_semantic(&fs::read(&eof_manifest).expect("manifest")).expect("parse");
    assert_eq!(
        parsed.manifest.body().ingestion_state,
        IngestionState::InProgressAtEof
    );
    assert_eq!(
        parsed.manifest.body().verification_level,
        VerificationLevel::ModernSourceVerified
    );
    assert!(parsed.manifest.body().source_contract.is_some());
    assert!(parsed.manifest.body().full_source_hash.is_some());
    no_temp_files(eof_dir.path());

    // Migrated legacy complete evidence stays legacy_migrated_internal_only.
    let (legacy_dir, legacy_store, legacy_id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&legacy_store).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    Store::migrate(&legacy_store).expect("migrate legacy store");
    let legacy_output = legacy_dir.path().join("legacy.jsonl");
    let legacy_manifest = legacy_dir.path().join("legacy.manifest.json");
    let result = run_replay(
        &legacy_store,
        &legacy_id,
        &[
            "--output",
            legacy_output.to_str().unwrap(),
            "--manifest",
            legacy_manifest.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(
        fs::read(&legacy_output).expect("legacy output"),
        b"{\"a\":1}\n"
    );
    let parsed =
        parse_manifest_semantic(&fs::read(&legacy_manifest).expect("manifest")).expect("parse");
    assert!(parsed.canonical_format);
    assert_eq!(
        parsed.manifest.body().verification_level,
        VerificationLevel::LegacyMigratedInternalOnly
    );
    assert_eq!(
        parsed.manifest.body().ingestion_state,
        IngestionState::Complete
    );
    assert!(parsed.manifest.body().source_contract.is_none());
    assert!(parsed.manifest.body().full_source_hash.is_none());
    no_temp_files(legacy_dir.path());

    // Legacy partial ingestion is still ineligible.
    let (partial_dir, partial_store, partial_id) = setup_partial_store();
    {
        let conn = Connection::open(&partial_store).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    Store::migrate(&partial_store).expect("migrate partial legacy");
    let result = run_replay(&partial_store, &partial_id, &[]);
    assert_eq!(result.status.code(), Some(23), "{result:?}");
    assert!(result.stdout.is_empty());
    no_temp_files(partial_dir.path());
}

#[test]
fn cli_replay_help_and_manifest_only_attempts_are_explicit() {
    let output = aegis()
        .args(["store", "replay", "--help"])
        .output()
        .expect("help");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("--output"));
    assert!(text.contains("--manifest"));
    assert!(text.contains("INGESTION_ID"));
    assert!(!text.contains("--manifest-only"));

    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let manifest_target = dir.path().join("only.manifest.json");
    let output = aegis()
        .args([
            "store",
            "replay",
            store.to_str().unwrap(),
            &id,
            &format!("--manifest-only={}", manifest_target.to_str().unwrap()),
        ])
        .output()
        .expect("manifest-only attempt");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!manifest_target.exists());
    no_temp_files(dir.path());
}
