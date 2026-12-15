use aegisrange::hashing::{
    MANIFEST_CONTRACT, REPLAY_CONTRACT, SOURCE_CONTRACT, payload_hash, prefix_hash, record_hash,
    source_hash,
};
use aegisrange::jsonl::{JsonlLimits, Terminator};
use aegisrange::reconstruct::{VerificationLevel, reconstruct_to_writer};
use aegisrange::replay::{ReplayRecord, ReplaySource, replay_to_writer};
use aegisrange::replay_manifest::{IngestionState, derive_manifest, parse_manifest_semantic};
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

fn replay(
    store_path: &Path,
    id: &str,
) -> (
    Result<aegisrange::replay::ReplayReport, aegisrange::reconstruct::Phase4Error>,
    Vec<u8>,
) {
    let mut output = Vec::new();
    let result = replay_to_writer(store_path, id, &mut output);
    (result, output)
}

fn assert_manifest_matches_report(report: &aegisrange::replay::ReplayReport, input: &[u8]) {
    let manifest = &report.manifest;
    let body = manifest.body();
    assert_eq!(body.byte_count, input.len() as u64);
    assert_eq!(body.input_evidence_hash, report.input_evidence_hash);
    assert_eq!(body.output_stream_hash, report.output_stream_hash);
    assert_eq!(body.input_evidence_hash, body.output_stream_hash);
    assert_eq!(body.manifest_contract, MANIFEST_CONTRACT);
    assert_eq!(body.replay_contract, REPLAY_CONTRACT);
    assert_eq!(
        body.replay_config_fingerprint,
        aegisrange::hashing::replay_config_fingerprint()
    );
    assert_eq!(body.status, "complete");
    assert_eq!(
        manifest.manifest_hash(),
        aegisrange::hashing::manifest_hash(&manifest.canonical_body_bytes())
    );
    assert_eq!(
        manifest.replay_id(),
        aegisrange::hashing::replay_id(manifest.manifest_hash())
    );
    let parsed = parse_manifest_semantic(&manifest.canonical_bytes()).expect("parse canonical");
    assert!(parsed.canonical_format);
    assert_eq!(&parsed.manifest, manifest);
    assert_eq!(derive_manifest(body.clone()).expect("rederive"), *manifest);
    assert!(!manifest.canonical_bytes().ends_with(b"\n"));
}

#[test]
fn replay_is_byte_exact_deterministic_and_manifest_backed_for_all_fixtures() {
    let fixtures: Value =
        serde_json::from_str(include_str!("../fixtures/phase4/framing-cases.json"))
            .expect("fixtures");
    let cases = fixtures["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 4);
    for case in cases {
        let case_id = case["id"].as_str().expect("case id");
        let data = decode_hex(case["input_hex"].as_str().expect("input hex"));
        let expected = decode_hex(case["output_hex"].as_str().expect("output hex"));
        let (_dir, store_path, id) = setup_store(&data);

        let (result, output) = replay(&store_path, &id);
        let report = result.unwrap_or_else(|error| panic!("{case_id}: {error}"));
        assert_eq!(output, expected, "{case_id}");
        assert_eq!(output, data, "{case_id}");
        let body = report.manifest.body();
        assert_eq!(body.byte_count, case["byte_count"].as_u64().unwrap());
        assert_eq!(body.record_count, case["record_count"].as_u64().unwrap());
        assert_eq!(
            body.empty_line_count,
            case["empty_line_count"].as_u64().unwrap()
        );
        assert_eq!(body.ingestion_id, id);
        assert_eq!(body.ingestion_state, IngestionState::Complete);
        assert_eq!(
            body.verification_level,
            VerificationLevel::ModernSourceVerified
        );
        assert_eq!(body.source_contract.as_deref(), Some(SOURCE_CONTRACT));
        assert_eq!(
            body.full_source_hash.as_deref(),
            Some(source_hash(&data).as_str())
        );
        assert_manifest_matches_report(&report, &data);

        let mut reconstructed = Vec::new();
        let reconstruct_report =
            reconstruct_to_writer(&store_path, &id, &mut reconstructed).expect("reconstruct");
        assert_eq!(reconstructed, output);
        assert_eq!(
            reconstruct_report.output_stream_hash,
            report.output_stream_hash
        );

        let (second_result, second_output) = replay(&store_path, &id);
        let second = second_result.expect("second replay");
        assert_eq!(second_output, output, "{case_id}");
        assert_eq!(second.manifest, report.manifest, "{case_id}");
        assert_eq!(
            second.manifest.canonical_bytes(),
            report.manifest.canonical_bytes(),
            "{case_id}"
        );
    }
}

#[test]
fn replay_revalidates_aegis_envelopes_plain_json_and_preserves_semantics() {
    let envelope: Value =
        serde_json::from_str(include_str!("../fixtures/valid/event-minimal.json"))
            .expect("event fixture");
    let compact_envelope = serde_json::to_vec(&envelope).expect("compact envelope");
    let mut data = compact_envelope;
    data.extend_from_slice(b"\n");
    data.extend_from_slice(br#"{"plain": true, "number": 7}"#);
    data.extend_from_slice(b"\r\n");
    data.extend_from_slice(b"\n");
    data.extend_from_slice(br#"[1, 2, {"nested": "value"}]"#);
    let (_dir, store_path, id) = setup_store(&data);

    let (result, output) = replay(&store_path, &id);
    let report = result.expect("replay valid envelope and plain JSON");
    assert_eq!(output, data);
    let body = report.manifest.body();
    assert_eq!(body.record_count, 3);
    assert_eq!(body.empty_line_count, 1);
    assert_eq!(body.byte_count, data.len() as u64);
    assert_eq!(body.input_evidence_hash, source_hash(&data));
    assert_manifest_matches_report(&report, &data);

    let source = ReplaySource::open(&store_path, &id).expect("stream replay source");
    let frames: Vec<ReplayRecord> = source
        .collect::<Result<Vec<_>, _>>()
        .expect("all replay frames valid");
    assert_eq!(frames.len(), 4);
    assert_eq!(frames[0].record_index, Some(0));
    assert_eq!(frames[0].terminator, Terminator::Lf);
    assert_eq!(&frames[0].payload, &envelope_compact(&envelope)[..]);
    assert_eq!(frames[1].record_index, Some(1));
    assert_eq!(frames[1].terminator, Terminator::CrLf);
    assert_eq!(frames[2].record_index, None);
    assert_eq!(frames[2].terminator, Terminator::Lf);
    assert!(frames[2].payload.is_empty());
    assert_eq!(frames[3].record_index, Some(2));
    assert_eq!(frames[3].terminator, Terminator::None);
    let mut streamed = Vec::new();
    for frame in frames {
        streamed.extend_from_slice(&frame.payload);
        streamed.extend_from_slice(frame.terminator.as_bytes());
    }
    assert_eq!(streamed, data);
}

fn envelope_compact(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("compact event")
}

#[test]
fn replay_rejects_hash_consistent_but_semantically_invalid_evidence_before_output() {
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    let replacement = b"notjson";
    assert_eq!(replacement.len(), 7);
    let new_payload_hash = payload_hash(replacement);
    let new_record_hash = record_hash(replacement, Terminator::Lf);
    let new_prefix_hash = prefix_hash(b"notjson\n");
    let new_source_hash = source_hash(b"notjson\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE records
             SET payload = ?1, payload_len = 7, payload_end = 7,
                 terminator = 'LF', terminator_len = 1, next_offset = 8,
                 payload_hash = ?2, record_hash = ?3
             WHERE ingestion_id = ?4 AND record_index = 0",
            rusqlite::params![replacement.to_vec(), new_payload_hash, new_record_hash, id],
        )
        .expect("tamper record");
        conn.execute(
            "UPDATE checkpoints
             SET next_offset = 8, prefix_hash = ?1, last_record_hash = ?2
             WHERE ingestion_id = ?3",
            rusqlite::params![new_prefix_hash, new_record_hash, id],
        )
        .expect("tamper checkpoint");
        conn.execute(
            "UPDATE source_identities SET full_source_hash = ?1 WHERE ingestion_id = ?2",
            rusqlite::params![new_source_hash, id],
        )
        .expect("tamper source identity");
    }
    let mut reconstructed = Vec::new();
    reconstruct_to_writer(&store_path, &id, &mut reconstructed)
        .expect("reconstruction hashes still match tampered evidence");
    assert_eq!(reconstructed, b"notjson\n");

    let (result, output) = replay(&store_path, &id);
    assert!(output.is_empty(), "semantic failure must not emit bytes");
    let error = result.expect_err("semantically invalid record rejected");
    assert_eq!(error.code(), "EVIDENCE_CORRUPT");
    assert_eq!(error.exit_code(), 13);
    assert!(error.to_string().contains("semantic revalidation"));

    let source_error = match ReplaySource::open(&store_path, &id) {
        Ok(_) => panic!("semantic failure must reject source before iteration"),
        Err(error) => error,
    };
    assert_eq!(source_error.code(), "EVIDENCE_CORRUPT");
    assert_eq!(source_error.exit_code(), 13);
}

#[test]
fn replay_classifies_modern_eof_legacy_and_rejects_ineligible_or_missing() {
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    {
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status = 'in_progress', complete = 0 WHERE ingestion_id = ?1",
            [id.as_str()],
        )
        .expect("set in progress");
    }
    let (result, output) = replay(&store_path, &id);
    let report = result.expect("EOF in-progress allowed");
    assert_eq!(output, b"{\"a\":1}\n");
    assert_eq!(
        report.manifest.body().ingestion_state,
        IngestionState::InProgressAtEof
    );
    assert_eq!(
        report.manifest.body().verification_level,
        VerificationLevel::ModernSourceVerified
    );

    let (result, output) = replay(&store_path, "ing_missing");
    assert!(output.is_empty());
    let error = result.expect_err("missing ingestion");
    assert_eq!(error.code(), "INGESTION_NOT_FOUND");
    assert_eq!(error.exit_code(), 22);

    // Migrated legacy complete evidence remains internally verified only.
    let (_legacy_dir, legacy_store, legacy_id) = setup_store(b"{\"a\":1}\r\n");
    {
        let conn = Connection::open(&legacy_store).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    let (unmigrated_result, unmigrated_output) = replay(&legacy_store, &legacy_id);
    assert!(unmigrated_output.is_empty());
    assert_eq!(
        unmigrated_result.expect_err("unmigrated store").code(),
        "STORE_MIGRATION_REQUIRED"
    );
    Store::migrate(&legacy_store).expect("migrate");
    let (legacy_result, legacy_output) = replay(&legacy_store, &legacy_id);
    let legacy_report = legacy_result.expect("legacy complete");
    assert_eq!(legacy_output, b"{\"a\":1}\r\n");
    let legacy_body = legacy_report.manifest.body();
    assert_eq!(
        legacy_body.verification_level,
        VerificationLevel::LegacyMigratedInternalOnly
    );
    assert!(legacy_body.source_contract.is_none());
    assert!(legacy_body.full_source_hash.is_none());
    assert_manifest_matches_report(&legacy_report, b"{\"a\":1}\r\n");

    // Partial modern ingestion is rejected.
    let dir = tempdir().expect("tempdir");
    let root = dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial");
    let partial_store = dir.path().join("store.db");
    let store = Store::init(&partial_store).expect("init");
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
    let (partial_result, partial_output) = replay(&partial_store, &outcome.ingestion_id);
    assert!(partial_output.is_empty());
    let error = partial_result.expect_err("partial rejected");
    assert_eq!(error.code(), "INGESTION_NOT_COMPLETE");
    assert_eq!(error.exit_code(), 23);

    // Failed ingestion is rejected.
    let failed_dir = tempdir().expect("tempdir");
    let failed_root = failed_dir.path().join("root");
    fs::create_dir_all(&failed_root).expect("root");
    fs::write(failed_root.join("data.jsonl"), b"{\"x\":\"\xff\"}\n").expect("failed input");
    let failed_store = failed_dir.path().join("store.db");
    let failed_handle = Store::init(&failed_store).expect("init");
    let failed_dataset_root = DatasetRoot::open(&failed_root).expect("root");
    let mut failed_file = failed_dataset_root.open_file("data.jsonl").expect("file");
    let size = failed_file.metadata().expect("metadata").len();
    let failed_outcome = failed_handle
        .ingest_file(&mut failed_file, size, "data.jsonl", JsonlLimits::default())
        .expect("failed ingest");
    let (failed_result, failed_output) = replay(&failed_store, &failed_outcome.ingestion_id);
    assert!(failed_output.is_empty());
    assert_eq!(
        failed_result.expect_err("failed rejected").code(),
        "INGESTION_NOT_COMPLETE"
    );
}

#[test]
fn replay_propagates_writer_errors_without_returning_a_report() {
    struct FailingWriter;
    impl std::io::Write for FailingWriter {
        fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "simulated writer failure",
            ))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
    let error = replay_to_writer(&store_path, &id, &mut FailingWriter)
        .expect_err("writer failure must propagate");
    assert_eq!(
        error.write_error_kind(),
        Some(std::io::ErrorKind::BrokenPipe)
    );
    assert_eq!(error.exit_code(), 3);
}
