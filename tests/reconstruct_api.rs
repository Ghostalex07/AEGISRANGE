use aegisrange::jsonl::JsonlLimits;
use aegisrange::reconstruct::{VerificationLevel, reconstruct_to_writer};
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::{TempDir, tempdir};

fn decode_hex(input: &str) -> Vec<u8> {
    assert!(input.len().is_multiple_of(2), "hex length must be even");
    (0..input.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&input[index..index + 2], 16).expect("hex byte"))
        .collect()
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

fn reconstruct(
    store_path: &Path,
    id: &str,
) -> (
    Result<aegisrange::reconstruct::ReconstructReport, aegisrange::reconstruct::Phase4Error>,
    Vec<u8>,
) {
    let mut output = Vec::new();
    let result = reconstruct_to_writer(store_path, id, &mut output);
    (result, output)
}

#[test]
fn reconstructs_all_framing_fixtures_byte_exact() {
    let fixtures: Value =
        serde_json::from_str(include_str!("../fixtures/phase4/framing-cases.json"))
            .expect("fixtures");
    let cases = fixtures["cases"].as_array().expect("cases");
    assert!(!cases.is_empty());
    for case in cases {
        let id_name = case["id"].as_str().expect("case id");
        let data = decode_hex(case["input_hex"].as_str().expect("input hex"));
        let expected = decode_hex(case["output_hex"].as_str().expect("output hex"));
        let (_dir, store_path, ingestion_id) = setup_store(&data);
        let (result, output) = reconstruct(&store_path, &ingestion_id);
        let report = result.unwrap_or_else(|error| panic!("{id_name}: {error}"));
        assert_eq!(output, expected, "{id_name}");
        assert_eq!(output, data, "{id_name}");
        assert_eq!(report.ingestion_state, "complete", "{id_name}");
        assert_eq!(
            report.verification_level,
            VerificationLevel::ModernSourceVerified
        );
        assert!(report.source_contract.as_deref() == Some("aegis.source.v1"));
        assert!(report.full_source_hash.is_some(), "{id_name}");
        assert_eq!(
            report.byte_count,
            case["byte_count"].as_u64().unwrap(),
            "{id_name}"
        );
        assert_eq!(
            report.record_count,
            case["record_count"].as_u64().unwrap(),
            "{id_name}"
        );
        assert_eq!(
            report.empty_line_count,
            case["empty_line_count"].as_u64().unwrap(),
            "{id_name}"
        );
        assert!(report.output_stream_hash.starts_with("blake3:"));
    }
}

#[test]
fn reconstructs_modern_eof_in_progress_and_rejects_partial_or_failed() {
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status='in_progress', complete=0 WHERE ingestion_id=?1",
            [id.as_str()],
        )
        .expect("set in progress");
    }
    let (result, output) = reconstruct(&store_path, &id);
    let report = result.expect("EOF in-progress allowed");
    assert_eq!(report.ingestion_state, "in_progress_at_eof");
    assert_eq!(output, b"{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE source_identities SET full_source_hash='blake3:0000000000000000000000000000000000000000000000000000000000000000' WHERE ingestion_id=?1",
            [id.as_str()],
        )
        .expect("corrupt source hash");
    }
    let (result, output) = reconstruct(&store_path, &id);
    assert!(
        output.is_empty(),
        "no bytes may be emitted after failed verification"
    );
    let error = result.expect_err("corrupt modern EOF source hash rejected");
    assert_eq!(error.code(), "EVIDENCE_CORRUPT");
    assert_eq!(error.exit_code(), 13);

    // Genuinely partial modern ingestion is rejected without output.
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("file");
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
    let (result, output) = reconstruct(&store_path, &outcome.ingestion_id);
    assert!(output.is_empty());
    let error = result.expect_err("partial rejected");
    assert_eq!(error.code(), "INGESTION_NOT_COMPLETE");
    assert_eq!(error.exit_code(), 23);

    // Failed ingestion rejected.
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{\"x\":\"\xff\"}\n").expect("invalid");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("failed ingest");
    let (result, output) = reconstruct(&store_path, &outcome.ingestion_id);
    assert!(output.is_empty());
    assert_eq!(
        result.expect_err("failed rejected").code(),
        "INGESTION_NOT_COMPLETE"
    );

    // Missing ID and unmigrated legacy store errors.
    let (result, output) = reconstruct(&store_path, "ing_missing");
    assert!(output.is_empty());
    let error = result.expect_err("missing ingestion");
    assert_eq!(error.code(), "INGESTION_NOT_FOUND");
    assert_eq!(error.exit_code(), 22);
}

#[test]
fn reconstructs_migrated_legacy_complete_and_rejects_legacy_partial() {
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    let (result, output) = reconstruct(&store_path, &id);
    assert!(output.is_empty());
    assert_eq!(
        result.expect_err("unmigrated legacy").code(),
        "STORE_MIGRATION_REQUIRED"
    );
    Store::migrate(&store_path).expect("migrate");
    let (result, output) = reconstruct(&store_path, &id);
    let report = result.expect("legacy complete reconstructable");
    assert_eq!(output, b"{\"a\":1}\n");
    assert_eq!(
        report.verification_level,
        VerificationLevel::LegacyMigratedInternalOnly
    );
    assert!(report.full_source_hash.is_none());
    assert!(report.source_contract.is_none());

    // Legacy partial ingestion remains ineligible.
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("file");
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
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    Store::migrate(&store_path).expect("migrate partial");
    let (result, output) = reconstruct(&store_path, &outcome.ingestion_id);
    assert!(output.is_empty());
    assert_eq!(
        result.expect_err("legacy partial rejected").code(),
        "INGESTION_NOT_COMPLETE"
    );
}

#[test]
fn reconstruct_rejects_corruption_before_emitting_bytes() {
    let cases: &[(&str, u8, &str)] = &[
        (
            "UPDATE records SET payload=X'7b2261223a327d' WHERE record_index=0",
            13,
            "EVIDENCE_CORRUPT",
        ),
        (
            "UPDATE records SET payload_hash='blake3:0000000000000000000000000000000000000000000000000000000000000000' WHERE record_index=0",
            13,
            "EVIDENCE_CORRUPT",
        ),
        (
            "UPDATE checkpoints SET prefix_hash='blake3:0000000000000000000000000000000000000000000000000000000000000000'",
            15,
            "CHECKPOINT_INVALID",
        ),
        (
            "UPDATE source_identities SET full_source_hash='blake3:0000000000000000000000000000000000000000000000000000000000000000'",
            13,
            "EVIDENCE_CORRUPT",
        ),
        ("DELETE FROM checkpoints", 15, "CHECKPOINT_INVALID"),
    ];
    for (sql, expected_exit, expected_code) in cases {
        let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
        {
            let conn = Connection::open(&store_path).expect("sqlite");
            conn.execute(sql, []).expect("tamper store");
        }
        let (result, output) = reconstruct(&store_path, &id);
        assert!(output.is_empty(), "no output on failure for: {sql}");
        let error = result.expect_err("tampered store rejected");
        assert_eq!(error.exit_code(), *expected_exit, "{sql}");
        assert_eq!(error.code(), *expected_code, "{sql}");
    }
}
