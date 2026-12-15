use aegisrange::jsonl::JsonlLimits;
use aegisrange::reconstruct::reconstruct_to_writer;
use aegisrange::replay::{replay_to_writer, verify_replay_manifest};
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::{Store, VerifyStatus};
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::{TempDir, tempdir};

fn setup_store(data: &[u8]) -> (TempDir, PathBuf, String, Vec<u8>) {
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), data).expect("dataset");
    let store_path = dir.path().join("store.db");
    let store = Store::init(&store_path).expect("init");
    let dataset_root = DatasetRoot::open(&root).expect("root");
    let mut file = dataset_root.open_file("data.jsonl").expect("file");
    let size = file.metadata().expect("metadata").len();
    let outcome = store
        .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
        .expect("ingest");
    drop(store);
    let mut output = Vec::new();
    let report = replay_to_writer(&store_path, &outcome.ingestion_id, &mut output).expect("replay");
    (
        dir,
        store_path,
        outcome.ingestion_id,
        report.manifest.canonical_bytes(),
    )
}

fn assert_phase4_rejects(
    store_path: &Path,
    ingestion_id: &str,
    manifest: &[u8],
    expected_code: &str,
) {
    let report = Store::open(store_path)
        .expect("open")
        .verify()
        .expect("verify");
    assert!(
        matches!(
            report.status,
            VerifyStatus::MetadataInconsistent | VerifyStatus::CheckpointInvalid
        ),
        "store verify must reject tampered store: {:?}",
        report.issues
    );
    assert_ne!(report.exit_code(), 0);
    assert_ne!(report.status, VerifyStatus::Intact);

    let mut out = Vec::new();
    let error = reconstruct_to_writer(store_path, ingestion_id, &mut out)
        .expect_err("reconstruct must reject corrupted store");
    assert_eq!(error.code(), expected_code);
    assert_eq!(error.exit_code(), 14);
    assert!(out.is_empty(), "no bytes on rejected reconstruct");

    let mut out = Vec::new();
    let error = replay_to_writer(store_path, ingestion_id, &mut out)
        .expect_err("replay must reject corrupted store");
    assert_eq!(error.code(), expected_code);
    assert_eq!(error.exit_code(), 14);
    assert!(out.is_empty(), "no bytes on rejected replay");

    let error = verify_replay_manifest(store_path, manifest, None)
        .expect_err("verify-replay must reject corrupted store");
    assert_eq!(error.code(), expected_code);
    assert_eq!(error.exit_code(), 14);
}

#[test]
fn orphan_rows_rejected_by_all_phase4_operations() {
    let zero = format!("blake3:{}", "0".repeat(64));
    let cases = [
        (
            "ORPHAN_RECORDS",
            "INSERT INTO records(ingestion_id, record_index, line_number, payload_start, payload_len, payload_end, terminator, terminator_len, next_offset, payload, payload_hash, record_hash, validation_status, issue_code, issue_message) VALUES ('ing_orphan_rec', 0, 1, 0, 2, 2, 'LF', 1, 3, X'7b7d', 'h1', 'h2', 'valid', NULL, NULL)",
        ),
        (
            "ORPHAN_EMPTY_LINES",
            "INSERT INTO empty_lines(ingestion_id, line_number, payload_start, terminator, terminator_len, next_offset) VALUES ('ing_orphan_empty', 1, 0, 'LF', 1, 1)",
        ),
        (
            "ORPHAN_CHECKPOINTS",
            "INSERT INTO checkpoints(ingestion_id, next_offset, next_line_number, record_count, empty_line_count, prefix_hash, last_record_hash, config_fingerprint, schema_contract, hash_contract) VALUES ('ing_orphan_cp', 0, 1, 0, 0, 'h', NULL, 'c', 'aegis.store/v1', 'aegis.raw.v1')",
        ),
        (
            "ORPHAN_SOURCE_IDENTITIES",
            "INSERT INTO source_identities(ingestion_id, source_contract, full_source_hash, source_size) VALUES ('ing_orphan_source', 'aegis.source.v1', 'blake3:0000000000000000000000000000000000000000000000000000000000000000', 0)",
        ),
        (
            "ORPHAN_LEGACY_INGESTIONS",
            "INSERT INTO legacy_source_ingestions(ingestion_id) VALUES ('ing_orphan_legacy')",
        ),
    ];
    let _ = zero;
    for (code, sql) in cases {
        let (_dir, store_path, ingestion_id, manifest) = setup_store(b"{\"a\":1}\n\n{\"b\":2}\n");
        {
            let conn = Connection::open(&store_path).expect("sqlite");
            conn.execute_batch("PRAGMA foreign_keys = OFF;")
                .expect("fk off");
            conn.execute(sql, []).expect("insert orphan");
        }
        let report = Store::open(&store_path)
            .expect("open")
            .verify()
            .expect("verify");
        assert!(
            report.issues.iter().any(|issue| issue.code == code),
            "missing {code}: {:?}",
            report.issues
        );
        assert_phase4_rejects(
            &store_path,
            &ingestion_id,
            &manifest,
            "EVIDENCE_METADATA_INCONSISTENT",
        );
    }
}

#[test]
fn ingestion_metadata_tampering_rejected_by_phase4_operations() {
    let zero = format!("blake3:{}", "0".repeat(64));
    let cases: &[(&str, &str, &str)] = &[
        (
            "dataset_path",
            "UPDATE ingestions SET dataset_path = '../outside/data.jsonl'",
            "INGESTION_DATASET_PATH_INVALID",
        ),
        (
            "config_fingerprint",
            "UPDATE ingestions SET config_fingerprint = 'blake3:0000000000000000000000000000000000000000000000000000000000000000'",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "max_file_bytes",
            "UPDATE ingestions SET max_file_bytes = max_file_bytes - 1",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "max_record_bytes",
            "UPDATE ingestions SET max_record_bytes = max_record_bytes - 1",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "max_records",
            "UPDATE ingestions SET max_records = max_records - 1",
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "ingestion_id",
            "UPDATE ingestions SET ingestion_id = 'ing_deadbeefdeadbeefdeadbeefdeadbeef'",
            "INGESTION_ID_MISMATCH",
        ),
        (
            "initial_source_size",
            "UPDATE ingestions SET initial_source_size = 999",
            "EVIDENCE_METADATA_INCONSISTENT",
        ),
        (
            "source_identity_size",
            "UPDATE source_identities SET source_size = 999",
            "EVIDENCE_METADATA_INCONSISTENT",
        ),
    ];
    let _ = zero;
    for (name, sql, expected_code) in cases {
        let (_dir, store_path, ingestion_id, manifest) = setup_store(b"{\"a\":1}\n");
        {
            let conn = Connection::open(&store_path).expect("sqlite");
            if *name == "ingestion_id" {
                conn.execute_batch("PRAGMA foreign_keys = OFF;")
                    .expect("fk off");
                conn.execute(sql, []).expect("tamper id");
                conn.execute(
                    "UPDATE checkpoints SET ingestion_id = 'ing_deadbeefdeadbeefdeadbeefdeadbeef'",
                    [],
                )
                .expect("repoint checkpoint");
                conn.execute(
                    "UPDATE records SET ingestion_id = 'ing_deadbeefdeadbeefdeadbeefdeadbeef'",
                    [],
                )
                .expect("repoint records");
            } else {
                conn.execute(sql, []).expect("tamper metadata");
            }
        }
        if *name == "ingestion_id" {
            let fake = "ing_deadbeefdeadbeefdeadbeefdeadbeef";
            let mut out = Vec::new();
            let error = reconstruct_to_writer(&store_path, fake, &mut out)
                .expect_err("tampered ingestion id must reject");
            assert_eq!(error.exit_code(), 14, "{name}");
            assert!(out.is_empty());
            let mut out = Vec::new();
            let error = replay_to_writer(&store_path, fake, &mut out)
                .expect_err("tampered ingestion id replay must reject");
            assert_eq!(error.exit_code(), 14, "{name}");
            assert!(out.is_empty());
            // Manifest still carries original id; store no longer contains it.
            let error = verify_replay_manifest(&store_path, &manifest, None)
                .expect_err("original id missing after tamper");
            assert_eq!(error.exit_code(), 22, "{name}");
        } else if *expected_code == "EVIDENCE_METADATA_INCONSISTENT" {
            let mut out = Vec::new();
            let error = reconstruct_to_writer(&store_path, &ingestion_id, &mut out)
                .expect_err("metadata mismatch must reject");
            assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT", "{name}");
            assert_eq!(error.exit_code(), 14, "{name}");
            assert!(out.is_empty());
            let mut out = Vec::new();
            let error = replay_to_writer(&store_path, &ingestion_id, &mut out)
                .expect_err("metadata mismatch replay must reject");
            assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT", "{name}");
            assert_eq!(error.exit_code(), 14, "{name}");
            assert!(out.is_empty());
            let error = verify_replay_manifest(&store_path, &manifest, None)
                .expect_err("metadata mismatch verify must reject");
            assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT", "{name}");
            assert_eq!(error.exit_code(), 14, "{name}");
        } else {
            assert_phase4_rejects(
                &store_path,
                &ingestion_id,
                &manifest,
                "EVIDENCE_METADATA_INCONSISTENT",
            );
        }
    }
}

fn aegis() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aegis"));
    command.current_dir(env!("CARGO_MANIFEST_DIR"));
    command
}

#[test]
fn cli_commands_reject_orphans_and_metadata_tampering_without_output() {
    for (kind, sql) in [
        (
            "orphan",
            "INSERT INTO records(ingestion_id, record_index, line_number, payload_start, payload_len, payload_end, terminator, terminator_len, next_offset, payload, payload_hash, record_hash, validation_status, issue_code, issue_message) VALUES ('ing_orphan_cli', 0, 1, 0, 2, 2, 'LF', 1, 3, X'7b7d', 'h1', 'h2', 'valid', NULL, NULL)",
        ),
        (
            "metadata",
            "UPDATE ingestions SET dataset_path = '../outside/data.jsonl'",
        ),
    ] {
        let (dir, store_path, ingestion_id, manifest) = setup_store(b"{\"a\":1}\n");
        {
            let conn = Connection::open(&store_path).expect("sqlite");
            conn.execute_batch("PRAGMA foreign_keys = OFF;")
                .expect("fk off");
            conn.execute(sql, []).expect("tamper");
        }
        let manifest_path = dir.path().join("valid-manifest.json");
        fs::write(&manifest_path, &manifest).expect("write manifest");
        let output_path = dir.path().join("out.jsonl");
        let replay_manifest_path = dir.path().join("replay-manifest.json");

        let verify = aegis()
            .args([
                "store",
                "verify",
                store_path.to_str().unwrap(),
                "--format",
                "json",
            ])
            .output()
            .expect("store verify");
        assert_eq!(verify.status.code(), Some(14), "{kind}: {:?}", verify);
        let verify_json: Value = serde_json::from_slice(&verify.stdout).expect("verify json");
        assert_eq!(verify_json["status"], "metadata_inconsistent", "{kind}");

        let reconstruct = aegis()
            .args([
                "store",
                "reconstruct",
                store_path.to_str().unwrap(),
                &ingestion_id,
                "--output",
                output_path.to_str().unwrap(),
            ])
            .output()
            .expect("reconstruct");
        assert_eq!(
            reconstruct.status.code(),
            Some(14),
            "{kind}: {:?}",
            reconstruct
        );
        assert!(
            !output_path.exists(),
            "{kind}: reconstruct output must not exist"
        );

        let replay = aegis()
            .args([
                "store",
                "replay",
                store_path.to_str().unwrap(),
                &ingestion_id,
                "--output",
                output_path.to_str().unwrap(),
                "--manifest",
                replay_manifest_path.to_str().unwrap(),
            ])
            .output()
            .expect("replay");
        assert_eq!(replay.status.code(), Some(14), "{kind}: {:?}", replay);
        assert!(
            !output_path.exists(),
            "{kind}: replay output must not exist"
        );
        assert!(
            !replay_manifest_path.exists(),
            "{kind}: replay manifest must not exist"
        );

        let verify_replay = aegis()
            .args([
                "store",
                "verify-replay",
                store_path.to_str().unwrap(),
                manifest_path.to_str().unwrap(),
                "--format",
                "json",
            ])
            .output()
            .expect("verify-replay");
        assert_eq!(
            verify_replay.status.code(),
            Some(14),
            "{kind}: {:?}",
            verify_replay
        );
        let report: Value = serde_json::from_slice(&verify_replay.stdout).expect("report json");
        assert_eq!(report["status"], "evidence_metadata_inconsistent", "{kind}");
        assert_eq!(report["verified"], false, "{kind}");
    }
}

#[test]
fn migrated_legacy_complete_remains_valid_for_phase4_commands() {
    let (_dir, store_path, ingestion_id, _manifest) = setup_store(b"{\"a\":1}\n\n{\"b\":2}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    Store::migrate(&store_path).expect("migrate");
    let mut output = Vec::new();
    let report = replay_to_writer(&store_path, &ingestion_id, &mut output).expect("legacy replay");
    assert_eq!(output, b"{\"a\":1}\n\n{\"b\":2}\n");
    assert_eq!(
        report.manifest.body().verification_level.as_str(),
        "legacy_migrated_internal_only"
    );
    assert!(report.manifest.body().source_contract.is_none());
    assert!(report.manifest.body().full_source_hash.is_none());
    let mut reconstructed = Vec::new();
    reconstruct_to_writer(&store_path, &ingestion_id, &mut reconstructed).expect("reconstruct");
    assert_eq!(reconstructed, output);
    let verified = verify_replay_manifest(&store_path, &report.manifest.canonical_bytes(), None)
        .expect("verify legacy");
    assert_eq!(
        verified.manifest.body().verification_level.as_str(),
        "legacy_migrated_internal_only"
    );
}
