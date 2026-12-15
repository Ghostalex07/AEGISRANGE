use aegisrange::hashing::{payload_hash, prefix_hash, record_hash};
use aegisrange::ingest::{IngestStatus, RecordIssueCode};
use aegisrange::jsonl::{JsonlLimits, Terminator};
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::{IngestionState, Store, StoreError, StoreIngestOutcome, VerifyStatus};
use rusqlite::Connection;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn ingest(
    store: &Store,
    root: &Path,
    relative: &str,
    limits: JsonlLimits,
) -> Result<StoreIngestOutcome, StoreError> {
    let dataset_root = DatasetRoot::open(root).expect("dataset root");
    let mut file = dataset_root.open_file(relative).expect("dataset file");
    let size = file.metadata().expect("metadata").len();
    store.ingest_file(&mut file, size, relative, limits)
}

fn init_store(path: &Path) -> Store {
    Store::init(path).expect("init store")
}

#[test]
fn store_init_open_is_idempotent_and_rejects_missing_or_corrupt_files() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("missing.db");
    let error = Store::open(&missing).expect_err("missing store");
    assert_eq!(error.code(), "STORE_NOT_INITIALIZED");
    assert_eq!(error.exit_code(), 3);

    let store = init_store(&missing);
    assert_eq!(store.verify().expect("verify").status, VerifyStatus::Intact);
    // A second init on a compatible store is idempotent and does not erase data.
    let _again = Store::init(&missing).expect("idempotent init");
    Store::open(&missing).expect("open initialized store");

    let corrupt = dir.path().join("corrupt.db");
    fs::write(&corrupt, b"not a sqlite database at all").expect("write garbage");
    let error = Store::init(&corrupt).expect_err("corrupt store init");
    assert_eq!(error.code(), "STORE_CORRUPT");
    assert_eq!(error.exit_code(), 13);
    let error = Store::open(&corrupt).expect_err("corrupt store open");
    assert_eq!(error.code(), "STORE_CORRUPT");
}

#[test]
fn ingest_persists_exact_payload_bytes_offsets_hashes_and_completes() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path();
    let input =
        b"{\"a\":1,\"b\":2}\r\n\n{ \"b\" : 2, \"a\":1 }\n{\"t\":\"\xc3\xa1\xc3\xa9\xe6\xbc\xa2\"}";
    fs::write(root.join("data.jsonl"), input).expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);

    let outcome = ingest(&store, root, "data.jsonl", JsonlLimits::default()).expect("ingest");
    assert!(!outcome.resumed);
    assert!(outcome.ingestion_id.starts_with("ing_"));
    assert_eq!(outcome.report.status, IngestStatus::Complete);
    assert_eq!(outcome.report.records_found, 3);
    assert_eq!(outcome.report.records_valid, 3);
    assert_eq!(outcome.report.records_invalid, 0);
    assert_eq!(outcome.report.empty_lines, 1);
    assert_eq!(outcome.report.bytes_processed, input.len() as u64);
    assert!(outcome.report.issues.is_empty());
    assert!(outcome.checkpoint.complete);
    assert_eq!(outcome.checkpoint.next_offset, input.len() as u64);
    assert_eq!(outcome.checkpoint.next_line_number, 4);
    assert_eq!(outcome.checkpoint.record_count, 3);
    assert_eq!(outcome.checkpoint.empty_line_count, 1);
    assert_eq!(outcome.checkpoint.prefix_hash, prefix_hash(input));

    let payloads: [&[u8]; 3] = [
        b"{\"a\":1,\"b\":2}",
        b"{ \"b\" : 2, \"a\":1 }",
        "{\"t\":\"áé漢\"}".as_bytes(),
    ];
    let terms = [Terminator::CrLf, Terminator::Lf, Terminator::None];
    let starts = [0u64, 16, 35];
    let lines = [1u64, 3, 4];
    let last_hash = record_hash(payloads[2], Terminator::None);
    assert_eq!(
        outcome.checkpoint.last_record_hash.as_deref(),
        Some(last_hash.as_str())
    );

    drop(store);
    let conn = Connection::open(&store_path).expect("open sqlite");
    let mut stmt = conn
        .prepare(
            "SELECT record_index, line_number, payload_start, payload_len, terminator, terminator_len,
                    next_offset, payload, payload_hash, record_hash, validation_status
             FROM records ORDER BY record_index",
        )
        .expect("prepare");
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, Vec<u8>>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, String>(10)?,
            ))
        })
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows");
    assert_eq!(rows.len(), 3);
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row.0, index as i64);
        assert_eq!(row.1, lines[index] as i64);
        assert_eq!(row.2, starts[index] as i64);
        assert_eq!(row.3, payloads[index].len() as i64);
        assert_eq!(row.4, terms[index].as_str());
        assert_eq!(row.5, terms[index].len() as i64);
        assert_eq!(
            row.6,
            (starts[index] + payloads[index].len() as u64 + terms[index].len()) as i64
        );
        assert_eq!(row.7, payloads[index]);
        assert_eq!(row.8, payload_hash(payloads[index]));
        assert_eq!(row.9, record_hash(payloads[index], terms[index]));
        assert_eq!(row.10, "valid");
    }
    let empty: (i64, i64, String) = conn
        .query_row(
            "SELECT line_number, payload_start, terminator FROM empty_lines",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("empty line row");
    assert_eq!(empty, (2, 15, "LF".to_owned()));

    let reopened = Store::open(&store_path).expect("reopen");
    let report = reopened.verify().expect("verify");
    assert_eq!(report.status, VerifyStatus::Intact, "{:?}", report.issues);
    assert_eq!(report.ingestions_checked, 1);
    assert_eq!(report.records_checked, 3);
    assert!(report.issues.is_empty());

    let inspection = reopened.inspect().expect("inspect");
    assert_eq!(inspection.ingestions.len(), 1);
    let item = &inspection.ingestions[0];
    assert_eq!(item.ingestion_id, outcome.ingestion_id);
    assert_eq!(item.dataset_path, "data.jsonl");
    assert_eq!(item.state, IngestionState::Complete);
    assert!(item.complete);
    assert_eq!(item.records_valid, 3);
    assert_eq!(item.records_invalid, 0);
    assert_eq!(item.empty_lines, 1);
    assert_eq!(
        item.checkpoint.as_ref().expect("checkpoint").record_count,
        3
    );
}

#[test]
fn empty_file_completes_with_zero_records() {
    let dir = tempdir().expect("tempdir");
    fs::write(dir.path().join("empty.jsonl"), b"").expect("empty dataset");
    let store = init_store(&dir.path().join("store.db"));
    let outcome =
        ingest(&store, dir.path(), "empty.jsonl", JsonlLimits::default()).expect("ingest");
    assert_eq!(outcome.report.status, IngestStatus::Complete);
    assert_eq!(outcome.checkpoint.next_offset, 0);
    assert_eq!(outcome.checkpoint.next_line_number, 1);
    assert_eq!(outcome.checkpoint.record_count, 0);
    assert_eq!(outcome.checkpoint.empty_line_count, 0);
    assert_eq!(outcome.checkpoint.prefix_hash, prefix_hash(b""));
    assert!(outcome.checkpoint.complete);
    let report = store.verify().expect("verify");
    assert_eq!(report.status, VerifyStatus::Intact);
    assert_eq!(report.records_checked, 0);
}

#[test]
fn invalid_record_is_persisted_as_failed_evidence_and_not_resumable() {
    let dir = tempdir().expect("tempdir");
    let input = b"{\"a\":1}\n{\"x\":\"\xff\"}\n{\"after\":1}\n";
    fs::write(dir.path().join("bad.jsonl"), input).expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);

    let outcome = ingest(&store, dir.path(), "bad.jsonl", JsonlLimits::default()).expect("ingest");
    assert_eq!(outcome.report.status, IngestStatus::Failed);
    assert_eq!(outcome.report.records_found, 2);
    assert_eq!(outcome.report.records_valid, 1);
    assert_eq!(outcome.report.records_invalid, 1);
    assert_eq!(outcome.report.issues.len(), 1);
    assert_eq!(
        outcome.report.issues[0].code,
        RecordIssueCode::RecordUtf8Invalid
    );
    assert_eq!(outcome.report.bytes_processed, 18);
    assert!(!outcome.checkpoint.complete);
    assert_eq!(outcome.checkpoint.record_count, 2);
    assert_eq!(outcome.exit_code(), 11);
    assert_eq!(
        outcome.checkpoint.last_record_hash,
        Some(record_hash(b"{\"x\":\"\xff\"}", Terminator::Lf))
    );

    let conn = Connection::open(&store_path).expect("open sqlite");
    let (status, complete, failure_code): (String, i64, Option<String>) = conn
        .query_row(
            "SELECT status, complete, failure_code FROM ingestions",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("ingestion row");
    assert_eq!(status, "failed");
    assert_eq!(complete, 0);
    assert_eq!(failure_code.as_deref(), Some("RECORD_UTF8_INVALID"));
    let invalid: (Vec<u8>, String, Option<String>) = conn
        .query_row(
            "SELECT payload, validation_status, issue_code FROM records WHERE record_index = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("invalid row");
    assert_eq!(invalid.0, b"{\"x\":\"\xff\"}".to_vec());
    assert_eq!(invalid.1, "invalid");
    assert_eq!(invalid.2.as_deref(), Some("RECORD_UTF8_INVALID"));
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
        .expect("count");
    assert_eq!(
        total, 2,
        "records after the first failure are not processed"
    );

    let report = store.verify().expect("verify failed ingestion store");
    assert_eq!(report.status, VerifyStatus::Intact, "{:?}", report.issues);
    assert_eq!(report.records_checked, 2);
    let inspection = store.inspect().expect("inspect");
    assert_eq!(inspection.ingestions[0].state, IngestionState::Failed);
    assert!(!inspection.ingestions[0].complete);
    assert_eq!(
        inspection.ingestions[0].failure_code.as_deref(),
        Some("RECORD_UTF8_INVALID")
    );

    let error = ingest(&store, dir.path(), "bad.jsonl", JsonlLimits::default())
        .expect_err("failed ingestion is not resumable");
    assert_eq!(error.code(), "INGESTION_PREVIOUSLY_FAILED");
    assert_eq!(error.exit_code(), 19);
}

#[test]
fn oversized_record_is_reported_and_keeps_an_in_progress_checkpoint() {
    let dir = tempdir().expect("tempdir");
    let input = b"{}\n123456\n";
    fs::write(dir.path().join("big.jsonl"), input).expect("dataset");
    let store = init_store(&dir.path().join("store.db"));
    let limits = JsonlLimits {
        max_record_bytes: 4,
        ..JsonlLimits::default()
    };
    let outcome = ingest(&store, dir.path(), "big.jsonl", limits).expect("ingest");
    assert_eq!(outcome.report.status, IngestStatus::Failed);
    assert_eq!(outcome.report.records_found, 2);
    assert_eq!(outcome.report.records_valid, 1);
    assert_eq!(outcome.report.records_invalid, 1);
    assert_eq!(outcome.report.bytes_processed, 3);
    assert_eq!(
        outcome.report.issues[0].code,
        RecordIssueCode::RecordTooLarge
    );
    assert_eq!(outcome.exit_code(), 4);
    assert_eq!(outcome.checkpoint.next_offset, 3);
    assert_eq!(outcome.checkpoint.record_count, 1);
    assert!(!outcome.checkpoint.complete);
    let inspection = store.inspect().expect("inspect");
    assert_eq!(inspection.ingestions[0].state, IngestionState::InProgress);
    assert_eq!(inspection.ingestions[0].records_valid, 1);
    assert_eq!(store.verify().expect("verify").status, VerifyStatus::Intact);

    // Repeating the same configuration resumes at offset 3 and reports the same
    // oversized record again without duplicating the first record.
    let again = ingest(&store, dir.path(), "big.jsonl", limits).expect("retry");
    assert!(again.resumed);
    assert_eq!(again.report.records_found, 2);
    assert_eq!(again.report.records_valid, 1);
    assert_eq!(again.report.records_invalid, 1);
    assert_eq!(again.checkpoint.record_count, 1);
    let conn = Connection::open(dir.path().join("store.db")).expect("sqlite");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 1);
}

#[test]
fn config_mismatch_and_duplicate_ingestion_are_explicit() {
    let dir = tempdir().expect("tempdir");
    fs::write(dir.path().join("data.jsonl"), b"{\"a\":1}\n").expect("dataset");
    fs::write(dir.path().join("other.jsonl"), b"{\"b\":2}\n").expect("dataset");
    let store = init_store(&dir.path().join("store.db"));
    let first = ingest(&store, dir.path(), "data.jsonl", JsonlLimits::default()).expect("first");
    assert_eq!(first.report.status, IngestStatus::Complete);

    let changed = JsonlLimits {
        max_record_bytes: 4,
        ..JsonlLimits::default()
    };
    let error = ingest(&store, dir.path(), "data.jsonl", changed).expect_err("config changed");
    assert_eq!(error.code(), "INGESTION_CONFIG_MISMATCH");
    assert_eq!(error.exit_code(), 17);

    let error = ingest(&store, dir.path(), "data.jsonl", JsonlLimits::default())
        .expect_err("duplicate complete");
    assert_eq!(error.code(), "INGESTION_ALREADY_COMPLETE");
    assert_eq!(error.exit_code(), 18);

    let second = ingest(&store, dir.path(), "other.jsonl", JsonlLimits::default())
        .expect("different logical dataset");
    assert_ne!(second.ingestion_id, first.ingestion_id);
    let inspection = store.inspect().expect("inspect");
    assert_eq!(inspection.ingestions.len(), 2);
    assert_eq!(store.verify().expect("verify").status, VerifyStatus::Intact);
}

#[test]
fn verify_detects_tampering_without_rewriting_evidence() {
    let dir = tempdir().expect("tempdir");
    fs::write(dir.path().join("data.jsonl"), b"{\"a\":1}\n{\"b\":2}\n").expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);
    ingest(&store, dir.path(), "data.jsonl", JsonlLimits::default()).expect("ingest");
    drop(store);

    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute(
        "UPDATE records SET payload = zeroblob(payload_len) WHERE record_index = 0",
        [],
    )
    .expect("tamper payload");
    conn.execute(
        "UPDATE records SET payload_hash = 'blake3:0000000000000000000000000000000000000000000000000000000000000000' WHERE record_index = 0",
        [],
    )
    .expect("tamper payload hash field too");
    drop(conn);
    let store = Store::open(&store_path).expect("open");
    let report = store.verify().expect("verify");
    assert_eq!(report.status, VerifyStatus::Corrupt);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "RECORD_PAYLOAD_HASH_MISMATCH")
    );
    assert_eq!(report.exit_code(), 13);
    let conn = Connection::open(&store_path).expect("sqlite");
    let payload: Vec<u8> = conn
        .query_row(
            "SELECT payload FROM records WHERE record_index = 0",
            [],
            |row| row.get(0),
        )
        .expect("payload");
    assert_eq!(payload, vec![0; 7], "verify must not repair tampered bytes");

    conn.execute(
        "UPDATE records SET payload = X'7b2261223a317d', payload_hash = ?1 WHERE record_index = 0",
        [payload_hash(b"{\"a\":1}")],
    )
    .expect("restore payload");
    conn.execute(
        "UPDATE records SET record_hash = 'blake3:0000000000000000000000000000000000000000000000000000000000000000' WHERE record_index = 0",
        [],
    )
    .expect("tamper evidence hash");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::Corrupt);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "RECORD_EVIDENCE_HASH_MISMATCH")
    );

    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute(
        "UPDATE records SET record_hash = ?1 WHERE record_index = 0",
        [record_hash(b"{\"a\":1}", Terminator::Lf)],
    )
    .expect("restore evidence hash");
    conn.execute("UPDATE checkpoints SET record_count = record_count + 1", [])
        .expect("tamper checkpoint count");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::MetadataInconsistent);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "RECORD_COUNT_MISMATCH")
    );
    assert_eq!(report.exit_code(), 14);

    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute("UPDATE checkpoints SET record_count = record_count - 1", [])
        .expect("restore count");
    conn.execute(
        "UPDATE checkpoints SET prefix_hash = 'blake3:0000000000000000000000000000000000000000000000000000000000000000'",
        [],
    )
    .expect("tamper checkpoint prefix");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::CheckpointInvalid);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "CHECKPOINT_PREFIX_HASH_MISMATCH")
    );
    assert_eq!(report.exit_code(), 15);

    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute("DELETE FROM checkpoints", [])
        .expect("drop checkpoint");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::CheckpointInvalid);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "MISSING_CHECKPOINT")
    );
}

#[test]
fn incompatible_schema_version_is_rejected() {
    let dir = tempdir().expect("tempdir");
    let store_path = dir.path().join("store.db");
    init_store(&store_path);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute(
        "UPDATE schema_meta SET schema_version = 'aegis.store/v999'",
        [],
    )
    .expect("downgrade/upgrade meta");
    drop(conn);
    let error = Store::open(&store_path).expect_err("incompatible schema");
    assert_eq!(error.code(), "STORE_INCOMPATIBLE_VERSION");
    assert_eq!(error.exit_code(), 12);
}

fn setup_complete_store(dir: &Path) -> (Store, std::path::PathBuf) {
    let root = dir.join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{\"a\":1}\n{\"b\":2}\n").expect("dataset");
    let store_path = dir.join("store.db");
    let store = init_store(&store_path);
    ingest(&store, &root, "data.jsonl", JsonlLimits::default()).expect("ingest");
    (store, store_path)
}

#[test]
fn verify_detects_ingestion_metadata_tampering() {
    let cases: &[(&str, &str)] = &[
        (
            "UPDATE ingestions SET max_file_bytes = max_file_bytes - 1",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "UPDATE ingestions SET max_record_bytes = 4",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "UPDATE ingestions SET max_records = 1",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "UPDATE ingestions SET dataset_path = 'renamed.jsonl'",
            "INGESTION_ID_MISMATCH",
        ),
        (
            "UPDATE ingestions SET dataset_path = ''",
            "INGESTION_DATASET_PATH_INVALID",
        ),
        (
            "UPDATE ingestions SET initial_source_size = 999",
            "COMPLETE_CHECKPOINT_NOT_AT_EOF",
        ),
        (
            "UPDATE ingestions SET initial_source_size = 0",
            "INGESTION_SOURCE_SIZE_INCONSISTENT",
        ),
        (
            "UPDATE ingestions SET config_fingerprint = 'blake3:0000000000000000000000000000000000000000000000000000000000000000'",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
    ];
    for (sql, expected_code) in cases {
        let dir = tempdir().expect("tempdir");
        let (store, store_path) = setup_complete_store(dir.path());
        drop(store);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(sql, []).expect("tamper metadata");
        drop(conn);
        let report = Store::open(&store_path)
            .expect("open")
            .verify()
            .expect("verify");
        let expected_status = if *expected_code == "INGESTION_CONFIG_FINGERPRINT_MISMATCH"
            && sql.contains("config_fingerprint =")
        {
            VerifyStatus::CheckpointInvalid
        } else {
            VerifyStatus::MetadataInconsistent
        };
        assert_eq!(
            report.status, expected_status,
            "sql: {sql}; issues: {:?}",
            report.issues
        );
        assert_eq!(
            report.exit_code(),
            expected_status.exit_code(),
            "sql: {sql}"
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == *expected_code),
            "sql: {sql}; expected {expected_code}; got {:?}",
            report.issues
        );
    }
}

#[test]
fn verify_detects_tampered_ingestion_id_with_repointed_children() {
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute("PRAGMA foreign_keys = OFF", []).expect("off");
    conn.execute("UPDATE ingestions SET ingestion_id = 'ing_fake'", [])
        .expect("id");
    conn.execute(
        "UPDATE checkpoints SET ingestion_id = 'ing_fake' WHERE ingestion_id <> 'ing_fake'",
        [],
    )
    .expect("cp");
    conn.execute(
        "UPDATE records SET ingestion_id = 'ing_fake' WHERE ingestion_id <> 'ing_fake'",
        [],
    )
    .expect("records");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::MetadataInconsistent);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "INGESTION_ID_MISMATCH")
    );
}

#[test]
fn verify_detects_impossible_completion_and_failure_states() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);
    let limits = JsonlLimits {
        max_record_bytes: 4,
        ..JsonlLimits::default()
    };
    ingest(&store, &root, "data.jsonl", limits).expect("partial");
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute(
        "UPDATE ingestions SET status = 'complete', complete = 1, failure_code = NULL, failure_message = NULL",
        [],
    )
    .expect("force complete");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::MetadataInconsistent);
    assert_eq!(report.exit_code(), 14);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "COMPLETE_CHECKPOINT_NOT_AT_EOF"),
        "{:?}",
        report.issues
    );

    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{\"x\":\"\xff\"}\n").expect("invalid dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);
    ingest(&store, &root, "data.jsonl", JsonlLimits::default()).expect("failed ingestion");
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute(
        "UPDATE ingestions SET failure_code = 'RECORD_JSON_INVALID'",
        [],
    )
    .expect("tamper failure code");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::MetadataInconsistent);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "FAILURE_METADATA_MISMATCH"),
        "{:?}",
        report.issues
    );
}

#[test]
fn in_progress_with_final_checkpoint_is_recoverable_not_corrupt() {
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute(
        "UPDATE ingestions SET status = 'in_progress', complete = 0, failure_code = NULL, failure_message = NULL",
        [],
    )
    .expect("mark in progress");
    drop(conn);
    let store = Store::open(&store_path).expect("open");
    let report = store.verify().expect("verify");
    assert_eq!(report.status, VerifyStatus::Intact, "{:?}", report.issues);
    let root = dir.path().join("root");
    let outcome =
        ingest(&store, &root, "data.jsonl", JsonlLimits::default()).expect("resume EOF state");
    assert!(outcome.resumed);
    assert_eq!(outcome.report.status, IngestStatus::Complete);
    assert!(outcome.checkpoint.complete);
    assert_eq!(outcome.report.records_found, 2);
    assert_eq!(store.verify().expect("verify").status, VerifyStatus::Intact);
}

#[test]
fn verify_detects_orphan_records_empty_lines_and_checkpoints() {
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute("PRAGMA foreign_keys = OFF", []).expect("off");
    conn.execute(
        "INSERT INTO records(
            ingestion_id, record_index, line_number, payload_start, payload_len, payload_end,
            terminator, terminator_len, next_offset, payload, payload_hash, record_hash,
            validation_status, issue_code, issue_message
         ) VALUES ('ing_orphan', 0, 1, 0, 2, 2, 'LF', 1, 3, X'7b7d', 'h1', 'h2', 'valid', NULL, NULL)",
        [],
    )
    .expect("orphan record");
    conn.execute(
        "INSERT INTO empty_lines(
            ingestion_id, line_number, payload_start, terminator, terminator_len, next_offset
         ) VALUES ('ing_empty_orphan', 1, 0, 'LF', 1, 1)",
        [],
    )
    .expect("orphan empty");
    conn.execute(
        "INSERT INTO checkpoints(
            ingestion_id, next_offset, next_line_number, record_count, empty_line_count,
            prefix_hash, last_record_hash, config_fingerprint, schema_contract, hash_contract
         ) VALUES ('ing_cp_orphan', 0, 1, 0, 0, 'h', NULL, 'c', 'aegis.store/v1', 'aegis.raw.v1')",
        [],
    )
    .expect("orphan checkpoint");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::MetadataInconsistent);
    assert_eq!(report.exit_code(), 14);
    for code in ["ORPHAN_RECORDS", "ORPHAN_EMPTY_LINES", "ORPHAN_CHECKPOINTS"] {
        assert!(
            report.issues.iter().any(|issue| issue.code == code),
            "missing {code}: {:?}",
            report.issues
        );
    }
    let conn = Connection::open(&store_path).expect("sqlite");
    let orphan_records: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM records WHERE ingestion_id = 'ing_orphan'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(orphan_records, 1, "verify must not delete orphan rows");
}

#[test]
fn equivalent_logical_paths_do_not_create_duplicate_ingestions() {
    let dir = tempdir().expect("tempdir");
    let (store, _store_path) = setup_complete_store(dir.path());
    let root = dir.path().join("root");
    let error = ingest(&store, &root, "./data.jsonl", JsonlLimits::default())
        .expect_err("equivalent path must not create a second ingestion");
    assert_eq!(error.code(), "INGESTION_ALREADY_COMPLETE");
    assert_eq!(error.exit_code(), 18);
    let inspection = store.inspect().expect("inspect");
    assert_eq!(inspection.ingestions.len(), 1);
    assert_eq!(inspection.ingestions[0].dataset_path, "data.jsonl");
}

#[test]
fn verify_checks_full_source_hash_for_eof_covering_non_complete_states() {
    let zeros = format!("blake3:{}", "0".repeat(64));

    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute(
        "UPDATE ingestions SET status='in_progress', complete=0, failure_code=NULL, failure_message=NULL",
        [],
    )
    .expect("mark in progress at EOF");
    conn.execute(
        "UPDATE source_identities SET full_source_hash = ?1",
        [zeros.as_str()],
    )
    .expect("corrupt full source hash");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::Corrupt);
    assert_eq!(report.exit_code(), 13);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "SOURCE_IDENTITY_HASH_MISMATCH"),
        "{:?}",
        report.issues
    );
    let conn = Connection::open(&store_path).expect("sqlite");
    let stored: String = conn
        .query_row(
            "SELECT full_source_hash FROM source_identities",
            [],
            |row| row.get(0),
        )
        .expect("stored hash");
    assert_eq!(stored, zeros, "verify must not repair source identity");

    // Non-Complete EOF-covering state: failed ingestion whose persisted frames
    // include the entire source (last invalid record without terminator).
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{\"x\":\"\xff\"}").expect("invalid EOF dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);
    let outcome =
        ingest(&store, &root, "data.jsonl", JsonlLimits::default()).expect("failed ingest");
    assert_eq!(outcome.report.status, IngestStatus::Failed);
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    let (state, cp_offset, initial): (String, i64, i64) = conn
        .query_row(
            "SELECT i.status, c.next_offset, i.initial_source_size
             FROM ingestions i JOIN checkpoints c USING(ingestion_id)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("state");
    assert_eq!(state, "failed");
    assert_eq!(cp_offset, initial, "failed ingestion covers full source");
    conn.execute(
        "UPDATE source_identities SET full_source_hash = ?1",
        [zeros.as_str()],
    )
    .expect("corrupt failed full source hash");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::Corrupt);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "SOURCE_IDENTITY_HASH_MISMATCH"),
        "{:?}",
        report.issues
    );

    // Genuinely incomplete checkpoint must not be misclassified as EOF-covering.
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);
    let limits = JsonlLimits {
        max_record_bytes: 4,
        ..JsonlLimits::default()
    };
    ingest(&store, &root, "data.jsonl", limits).expect("partial ingest");
    drop(store);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::Intact, "{:?}", report.issues);
}

#[test]
fn verify_detects_orphan_source_identity_and_legacy_tables() {
    let zero = format!("blake3:{}", "0".repeat(64));
    let cases: &[(&str, &[&str])] = &[
        ("source_only", &["ORPHAN_SOURCE_IDENTITIES"]),
        ("legacy_only", &["ORPHAN_LEGACY_INGESTIONS"]),
        (
            "both",
            &["ORPHAN_SOURCE_IDENTITIES", "ORPHAN_LEGACY_INGESTIONS"],
        ),
    ];
    for (name, expected_codes) in cases {
        let dir = tempdir().expect("tempdir");
        let (store, store_path) = setup_complete_store(dir.path());
        drop(store);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute("PRAGMA foreign_keys = OFF", []).expect("off");
        if *name != "legacy_only" {
            conn.execute(
                "INSERT INTO source_identities(ingestion_id, source_contract, full_source_hash, source_size)
                 VALUES ('ing_orphan_source', 'aegis.source.v1', ?1, 0)",
                [zero.as_str()],
            )
            .expect("orphan source identity");
        }
        if *name != "source_only" {
            conn.execute(
                "INSERT INTO legacy_source_ingestions(ingestion_id) VALUES ('ing_orphan_legacy')",
                [],
            )
            .expect("orphan legacy marker");
        }
        drop(conn);
        let report = Store::open(&store_path)
            .expect("open")
            .verify()
            .expect("verify");
        assert_eq!(report.status, VerifyStatus::MetadataInconsistent, "{name}");
        assert_eq!(report.exit_code(), 14, "{name}");
        for code in *expected_codes {
            assert!(
                report.issues.iter().any(|issue| issue.code == *code),
                "{name}: missing {code}: {:?}",
                report.issues
            );
        }
        let conn = Connection::open(&store_path).expect("sqlite");
        let orphan_sources: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM source_identities WHERE ingestion_id='ing_orphan_source'",
                [],
                |row| row.get(0),
            )
            .expect("count source orphan");
        let orphan_legacy: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM legacy_source_ingestions WHERE ingestion_id='ing_orphan_legacy'",
                [],
                |row| row.get(0),
            )
            .expect("count legacy orphan");
        assert_eq!(
            orphan_sources + orphan_legacy,
            if *name == "both" { 2 } else { 1 }
        );
        drop(conn);
    }
}

#[test]
fn legacy_marker_tampering_is_detected_or_limited_consistently() {
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute("DELETE FROM source_identities", [])
        .expect("delete identity only");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::MetadataInconsistent);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "SOURCE_IDENTITY_MISSING")
    );

    // Documented AUDIT3-009 limitation: an unauthenticated database writer can
    // add a legacy row together with deleting the source identity; this is
    // consistency metadata, not authenticated provenance.
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    let ingestion_id: String = conn
        .query_row("SELECT ingestion_id FROM ingestions", [], |row| row.get(0))
        .expect("id");
    conn.execute(
        "INSERT INTO legacy_source_ingestions(ingestion_id) VALUES (?1)",
        [ingestion_id.as_str()],
    )
    .expect("insert legacy marker");
    conn.execute("DELETE FROM source_identities", [])
        .expect("delete source identity");
    drop(conn);
    let report = Store::open(&store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert_eq!(report.status, VerifyStatus::Intact, "{:?}", report.issues);
}

#[test]
fn store_init_rejects_structurally_malformed_schema() {
    let dir = tempdir().expect("tempdir");
    let store_path = dir.path().join("bad.db");
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute_batch(
        "CREATE TABLE schema_meta(
            singleton INTEGER PRIMARY KEY, schema_version TEXT, hash_contract TEXT, hash_algorithm TEXT
         );
         INSERT INTO schema_meta VALUES(1, 'aegis.store/v1', 'aegis.raw.v1', 'blake3-256');
         CREATE TABLE ingestions(x TEXT);
         CREATE TABLE checkpoints(x TEXT);
         CREATE TABLE records(x TEXT);
         CREATE TABLE empty_lines(x TEXT);",
    )
    .expect("bad schema");
    drop(conn);
    let error = Store::init(&store_path).expect_err("malformed schema must be rejected");
    assert_eq!(error.code(), "STORE_CORRUPT");
    assert_eq!(error.exit_code(), 13);
}

#[test]
fn verify_detects_source_identity_tampering() {
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM source_identities", [], |row| {
            row.get(0)
        })
        .expect("source identity table");
    assert_eq!(rows, 1);

    let tamper_cases: &[(&str, VerifyStatus, &str)] = &[
        (
            "UPDATE source_identities SET full_source_hash = 'blake3:0000000000000000000000000000000000000000000000000000000000000000'",
            VerifyStatus::Corrupt,
            "SOURCE_IDENTITY_HASH_MISMATCH",
        ),
        (
            "UPDATE source_identities SET source_contract = 'aegis.source.v999'",
            VerifyStatus::MetadataInconsistent,
            "SOURCE_IDENTITY_CONTRACT_MISMATCH",
        ),
        (
            "UPDATE source_identities SET source_size = 999",
            VerifyStatus::MetadataInconsistent,
            "SOURCE_IDENTITY_SIZE_MISMATCH",
        ),
        (
            "DELETE FROM source_identities",
            VerifyStatus::MetadataInconsistent,
            "SOURCE_IDENTITY_MISSING",
        ),
    ];
    for (sql, expected_status, expected_code) in tamper_cases {
        let dir = tempdir().expect("tempdir");
        let (store, store_path) = setup_complete_store(dir.path());
        drop(store);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(sql, []).expect("tamper source identity");
        drop(conn);
        let report = Store::open(&store_path)
            .expect("open")
            .verify()
            .expect("verify");
        assert_eq!(
            report.status, *expected_status,
            "sql: {sql}; {:?}",
            report.issues
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == *expected_code),
            "sql: {sql}; missing {expected_code}: {:?}",
            report.issues
        );
    }
}

#[test]
fn legacy_store_migrates_evidence_and_blocks_resume_without_source_identity() {
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute_batch(
        "DROP TABLE source_identities;
         DROP TABLE legacy_source_ingestions;",
    )
    .expect("simulate v1 schema without source identity tables");
    drop(conn);

    let error = Store::open(&store_path).expect_err("legacy store must require explicit migration");
    assert_eq!(error.code(), "STORE_MIGRATION_REQUIRED");
    assert_eq!(error.exit_code(), 21);
    let error =
        Store::init(&store_path).expect_err("init must not implicitly migrate legacy store");
    assert_eq!(error.code(), "STORE_MIGRATION_REQUIRED");
    let conn = Connection::open(&store_path).expect("sqlite");
    let source_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table'
             AND name IN ('source_identities','legacy_source_ingestions')",
            [],
            |row| row.get(0),
        )
        .expect("source tables");
    assert_eq!(source_tables, 0, "verify/init must not migrate implicitly");
    drop(conn);

    Store::migrate(&store_path).expect("explicit migration");
    Store::migrate(&store_path).expect("migration is idempotent");
    let store = Store::open(&store_path).expect("open migrated store");
    let report = store.verify().expect("verify migrated legacy evidence");
    assert_eq!(report.status, VerifyStatus::Intact, "{:?}", report.issues);
    assert_eq!(report.records_checked, 2);
    let conn = Connection::open(&store_path).expect("sqlite");
    let source_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM source_identities", [], |row| {
            row.get(0)
        })
        .expect("source rows");
    let legacy_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM legacy_source_ingestions", [], |row| {
            row.get(0)
        })
        .expect("legacy rows");
    assert_eq!(source_rows, 0);
    assert_eq!(legacy_rows, 1);
    let records: i64 = conn
        .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
        .expect("records");
    assert_eq!(records, 2, "migration must preserve evidence");
    drop(conn);

    let root = dir.path().join("root");
    fs::write(root.join("second.jsonl"), b"{\"c\":3}\n").expect("second dataset");
    let outcome = ingest(&store, &root, "second.jsonl", JsonlLimits::default())
        .expect("new ingestion after migration");
    assert_eq!(outcome.report.status, IngestStatus::Complete);
    let conn = Connection::open(&store_path).expect("sqlite");
    let source_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM source_identities", [], |row| {
            row.get(0)
        })
        .expect("source rows");
    assert_eq!(source_rows, 1, "new ingestions require source identity");
}

#[test]
fn legacy_in_progress_ingestion_without_source_identity_is_not_resumed() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = init_store(&store_path);
    let limits = JsonlLimits {
        max_record_bytes: 4,
        ..JsonlLimits::default()
    };
    ingest(&store, &root, "data.jsonl", limits).expect("partial digestion");
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute_batch(
        "DROP TABLE source_identities;
         DROP TABLE legacy_source_ingestions;",
    )
    .expect("simulate legacy partial");
    drop(conn);

    let error = Store::open(&store_path).expect_err("legacy partial requires explicit migration");
    assert_eq!(error.code(), "STORE_MIGRATION_REQUIRED");
    Store::migrate(&store_path).expect("explicit migration of legacy partial store");
    let store = Store::open(&store_path).expect("open migrated legacy partial store");
    assert_eq!(
        store.verify().expect("verify legacy partial").status,
        VerifyStatus::Intact
    );
    let error = ingest(&store, &root, "data.jsonl", limits)
        .expect_err("must not resume unidentified legacy source");
    assert_eq!(error.code(), "SOURCE_IDENTITY_UNAVAILABLE");
    assert_eq!(error.exit_code(), 16);
    let conn = Connection::open(&store_path).expect("sqlite");
    let (status, complete, count): (String, i64, i64) = conn
        .query_row(
            "SELECT status, complete, (SELECT COUNT(*) FROM records) FROM ingestions",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("state");
    assert_eq!((status.as_str(), complete, count), ("in_progress", 0, 1));
    let legacy_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM legacy_source_ingestions", [], |row| {
            row.get(0)
        })
        .expect("legacy rows");
    assert_eq!(legacy_rows, 1);
}

#[test]
fn partial_migration_state_is_rejected_without_losing_evidence() {
    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute("DROP TABLE legacy_source_ingestions", [])
        .expect("simulate interrupted migration state");
    drop(conn);
    let error = Store::open(&store_path).expect_err("partial migration must fail closed");
    assert_eq!(error.code(), "STORE_CORRUPT");
    let error = Store::migrate(&store_path).expect_err("migrate must reject partial state");
    assert_eq!(error.code(), "STORE_CORRUPT");
    let conn = Connection::open(&store_path).expect("sqlite");
    let records: i64 = conn
        .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
        .expect("records");
    assert_eq!(records, 2, "failed open must not destroy evidence");
}

#[cfg(unix)]
#[test]
fn failed_source_identity_migration_can_be_retried_without_losing_evidence() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().expect("tempdir");
    let (store, store_path) = setup_complete_store(dir.path());
    drop(store);
    let conn = Connection::open(&store_path).expect("sqlite");
    conn.execute_batch(
        "DROP TABLE source_identities;
         DROP TABLE legacy_source_ingestions;",
    )
    .expect("simulate legacy schema");
    drop(conn);
    fs::set_permissions(&store_path, fs::Permissions::from_mode(0o444)).expect("read-only store");
    let open_error = Store::open(&store_path).expect_err("verify/open legacy must not write");
    assert_eq!(open_error.code(), "STORE_MIGRATION_REQUIRED");
    assert_eq!(open_error.exit_code(), 21);
    let result = Store::migrate(&store_path);
    assert!(
        result.is_err(),
        "migration must not silently succeed read-only"
    );
    let conn = Connection::open(&store_path).expect("sqlite");
    let source_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table'
             AND name IN ('source_identities','legacy_source_ingestions')",
            [],
            |row| row.get(0),
        )
        .expect("migration tables");
    assert_eq!(
        source_tables, 0,
        "failed migration must roll back completely"
    );
    let records: i64 = conn
        .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
        .expect("records");
    assert_eq!(records, 2);
    drop(conn);
    for suffix in ["", "-wal", "-shm"] {
        let path = std::path::PathBuf::from(format!("{}{}", store_path.display(), suffix));
        if path.exists() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
                .expect("restore permissions");
        }
    }
    Store::migrate(&store_path).expect("retry migration after fixing permissions");
    let store = Store::open(&store_path).expect("open after migration");
    assert_eq!(store.verify().expect("verify").status, VerifyStatus::Intact);
    let conn = Connection::open(&store_path).expect("sqlite");
    let legacy: i64 = conn
        .query_row("SELECT COUNT(*) FROM legacy_source_ingestions", [], |row| {
            row.get(0)
        })
        .expect("legacy");
    assert_eq!(legacy, 1);
}
