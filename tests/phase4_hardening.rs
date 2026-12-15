use aegisrange::jsonl::JsonlLimits;
use aegisrange::reconstruct::reconstruct_to_writer;
use aegisrange::replay::replay_to_writer;
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::{TempDir, tempdir};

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

fn make_legacy(store_path: &Path) {
    let conn = Connection::open(store_path).expect("sqlite");
    conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
        .expect("legacy schema");
    drop(conn);
    Store::migrate(store_path).expect("migrate");
}

#[test]
fn legacy_corruption_and_invalid_frames_are_rejected_during_reconstruction() {
    let cases: &[(&str, u8, &str)] = &[
        (
            "UPDATE records SET payload=X'7b2261223a327d' WHERE record_index=0",
            13,
            "EVIDENCE_CORRUPT",
        ),
        (
            "UPDATE records SET line_number=99 WHERE record_index=0",
            14,
            "EVIDENCE_METADATA_INCONSISTENT",
        ),
        ("DELETE FROM checkpoints", 15, "CHECKPOINT_INVALID"),
    ];
    for (sql, expected_exit, expected_code) in cases {
        let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
        make_legacy(&store_path);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(sql, []).expect("tamper legacy");
        drop(conn);
        let mut output = Vec::new();
        let error = reconstruct_to_writer(&store_path, &id, &mut output)
            .expect_err("corrupted legacy evidence must be rejected");
        assert_eq!(error.exit_code(), *expected_exit, "{sql}");
        assert_eq!(error.code(), *expected_code, "{sql}");
        assert!(output.is_empty());
    }
}

#[test]
fn schema_rejects_invalid_terminators_and_lengths_and_frames_reject_invalid_metadata() {
    // The existing schema CHECK constraints reject unknown record terminators
    // and NONE terminators on empty-line frames.
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        let result = conn.execute(
            "UPDATE records SET terminator='XX' WHERE ingestion_id=?1 AND record_index=0",
            [id.as_str()],
        );
        assert!(
            result.is_err(),
            "schema must reject unknown terminator code"
        );
    }

    let (_dir, store_path, id) = setup_store(b"\n{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        let result = conn.execute(
            "UPDATE empty_lines SET terminator='NONE', terminator_len=0, next_offset=payload_start WHERE ingestion_id=?1",
            [id.as_str()],
        );
        assert!(
            result.is_err(),
            "schema must reject NONE empty-line terminator"
        );
    }

    // Duplicate frame offset across records and empty_lines.
    let (_dir, store_path, id) = setup_store(b"\n{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE empty_lines SET payload_start=1, next_offset=2 WHERE ingestion_id=?1",
            [id.as_str()],
        )
        .expect("duplicate offset");
    }
    let error = reconstruct_to_writer(&store_path, &id, &mut Vec::new())
        .expect_err("duplicate frame offset");
    assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT");
    assert!(error.to_string().contains("duplicate frame offset"));

    // Payload length equations and BLOB lengths are protected by schema CHECKs.
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        let result = conn.execute(
            "UPDATE records SET payload_len=payload_len+1 WHERE ingestion_id=?1",
            [id.as_str()],
        );
        assert!(
            result.is_err(),
            "schema must reject payload length mismatch"
        );
    }

    // Non-sequential record index.
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n{\"b\":2}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE records SET record_index=7 WHERE ingestion_id=?1 AND record_index=1",
            [id.as_str()],
        )
        .expect("record index gap");
    }
    assert_eq!(
        reconstruct_to_writer(&store_path, &id, &mut Vec::new())
            .expect_err("record index gap")
            .code(),
        "EVIDENCE_METADATA_INCONSISTENT"
    );
}

#[test]
fn malformed_huge_manifest_and_locale_timezone_independent_replay() {
    // A malformed ~2 MiB manifest must fail cleanly with exit 24.
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    let dir = tempdir().expect("tempdir");
    let huge_manifest = dir.path().join("huge-manifest.json");
    let mut bytes = Vec::with_capacity(2 * 1024 * 1024 + 64);
    bytes.extend_from_slice(br#"{"byte_count":0,"unknown":""#);
    bytes.resize(bytes.len() + 2 * 1024 * 1024, b'a');
    bytes.extend_from_slice(br#""}"#);
    fs::write(&huge_manifest, &bytes).expect("write huge manifest");
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args([
            "store",
            "verify-replay",
            store_path.to_str().unwrap(),
            huge_manifest.to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("run verify-replay");
    assert_eq!(output.status.code(), Some(24), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("REPLAY_MANIFEST_INVALID"));
    assert!(!huge_manifest.with_extension("json.tmp").exists());

    // Replay output and canonical manifest bytes do not depend on cwd/TZ/locale.
    let baseline = tempdir().expect("baseline");
    let out = baseline.path().join("out.jsonl");
    let manifest = baseline.path().join("manifest.json");
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .current_dir(baseline.path())
        .args([
            "store",
            "replay",
            store_path.to_str().unwrap(),
            &id,
            "--output",
            out.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
        ])
        .output()
        .expect("baseline replay");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let baseline_manifest = fs::read(&manifest).expect("manifest");

    let alternate = tempdir().expect("alternate");
    let out2 = alternate.path().join("different-name.bin");
    let manifest2 = alternate.path().join("provenance.json");
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .current_dir(alternate.path())
        .env("TZ", "Pacific/Kiritimati")
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .args([
            "store",
            "replay",
            store_path.to_str().unwrap(),
            &id,
            "--output",
            out2.to_str().unwrap(),
            "--manifest",
            manifest2.to_str().unwrap(),
        ])
        .output()
        .expect("alternate replay");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(fs::read(&out).expect("baseline output"), b"{\"a\":1}\n");
    assert_eq!(
        fs::read(&out2).expect("alternate output"),
        fs::read(&out).expect("baseline output")
    );
    assert_eq!(
        fs::read(&manifest2).expect("alternate manifest"),
        baseline_manifest
    );

    // Verify-replay never mutates store, manifest or verified output bytes.
    let store_before = fs::read(&store_path).expect("store before");
    let manifest_before = fs::read(&manifest2).expect("manifest before");
    let output_before = fs::read(&out2).expect("output before");
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args([
            "store",
            "verify-replay",
            store_path.to_str().unwrap(),
            manifest2.to_str().unwrap(),
            "--output",
            out2.to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("verify-replay");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(fs::read(&store_path).expect("store after"), store_before);
    assert_eq!(
        fs::read(&manifest2).expect("manifest after"),
        manifest_before
    );
    assert_eq!(fs::read(&out2).expect("output after"), output_before);
}

#[test]
fn replay_manifest_matches_reconstruct_and_legacy_is_not_upgraded() {
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\r\n\n{ \"b\" : 2 }");
    let mut reconstructed = Vec::new();
    let reconstruct =
        reconstruct_to_writer(&store_path, &id, &mut reconstructed).expect("reconstruct");
    let mut replayed = Vec::new();
    let report = replay_to_writer(&store_path, &id, &mut replayed).expect("replay modern");
    assert_eq!(reconstructed, replayed);
    assert_eq!(report.input_evidence_hash, reconstruct.output_stream_hash);
    assert_eq!(
        report.manifest.body().byte_count,
        reconstructed.len() as u64
    );
    assert_eq!(report.manifest.body().record_count, 2);
    assert_eq!(report.manifest.body().empty_line_count, 1);

    make_legacy(&store_path);
    let mut legacy_output = Vec::new();
    let legacy = replay_to_writer(&store_path, &id, &mut legacy_output).expect("replay legacy");
    assert_eq!(legacy_output, reconstructed);
    assert_eq!(
        legacy.manifest.body().verification_level.as_str(),
        "legacy_migrated_internal_only"
    );
    assert!(legacy.manifest.body().source_contract.is_none());
    assert!(legacy.manifest.body().full_source_hash.is_none());
}
