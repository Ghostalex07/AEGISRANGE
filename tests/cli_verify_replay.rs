use aegisrange::hashing::{SOURCE_CONTRACT, source_hash};
use aegisrange::jsonl::JsonlLimits;
use aegisrange::reconstruct::VerificationLevel;
use aegisrange::replay::replay_to_writer;
use aegisrange::replay_manifest::{IngestionState, ManifestBody, derive_manifest};
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

fn aegis() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aegis"));
    command.current_dir(env!("CARGO_MANIFEST_DIR"));
    command
}

fn run_verify(store: &Path, manifest: &Path, extra: &[&str]) -> Output {
    let mut command = aegis();
    command
        .arg("store")
        .arg("verify-replay")
        .arg(store)
        .arg(manifest)
        .args(extra);
    command.output().expect("run solve verify-replay")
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

fn setup_manifest(store: &Path, id: &str, dir: &Path) -> (Vec<u8>, String) {
    let mut output = Vec::new();
    let report = replay_to_writer(store, id, &mut output).expect("replay");
    let manifest_bytes = report.manifest.canonical_bytes();
    fs::write(dir.join("manifest.json"), &manifest_bytes).expect("write manifest");
    (output, dir.join("manifest.json").display().to_string())
}

fn stdout_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is not JSON: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn manifest_path(dir: &Path) -> PathBuf {
    dir.join("manifest.json")
}

fn write_manifest(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).expect("write manifest");
}

#[test]
fn cli_verify_replay_accepts_valid_manifest_with_and_without_output() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\r\n\n{ \"b\" : 2 }\n{\"c\":3}");
    let (output_bytes, _manifest) = setup_manifest(&store, &id, dir.path());
    let manifest = manifest_path(dir.path());
    let output_file = dir.path().join("replayed.jsonl");
    fs::write(&output_file, &output_bytes).expect("write output");

    let ok = run_verify(&store, &manifest, &["--format", "json"]);
    assert_eq!(ok.status.code(), Some(0), "{ok:?}");
    assert!(ok.stderr.is_empty());
    let json = stdout_json(&ok);
    assert_eq!(json["status"], "verified");
    assert_eq!(json["verified"], true);
    assert_eq!(json["canonical_format"], true);
    assert_eq!(json["ingestion_id"], id);
    assert_eq!(json["ingestion_state"], "complete");
    assert_eq!(json["verification_level"], "modern_source_verified");
    assert_eq!(json["source_contract"], "aegis.source.v1");
    assert!(
        json["full_source_hash"]
            .as_str()
            .unwrap()
            .starts_with("blake3:")
    );
    assert_eq!(json["byte_count"], output_bytes.len() as u64);
    assert_eq!(json["record_count"], 3);
    assert_eq!(json["empty_line_count"], 1);
    assert_eq!(json["issues"].as_array().unwrap().len(), 0);
    assert!(json["output"].is_null());

    let with_output = run_verify(
        &store,
        &manifest,
        &[
            "--format",
            "json",
            "--output",
            output_file.to_str().unwrap(),
        ],
    );
    assert_eq!(with_output.status.code(), Some(0), "{with_output:?}");
    let json = stdout_json(&with_output);
    assert_eq!(json["status"], "verified");
    assert_eq!(json["output"]["matches"], true);
    assert_eq!(json["output"]["first_difference_offset"], Value::Null);
    assert_eq!(json["output"]["expected_bytes"], output_bytes.len() as u64);
    assert_eq!(json["output"]["actual_bytes"], output_bytes.len() as u64);

    let text = run_verify(&store, &manifest, &["--format", "text"]);
    assert_eq!(text.status.code(), Some(0), "{text:?}");
    let text = String::from_utf8(text.stdout).expect("utf8");
    assert!(text.contains("status: verified\n"));
    assert!(text.contains(&format!("ingestion_id: {id}\n")));
    assert!(text.contains("issues: 0\n"));
}

#[test]
fn cli_verify_replay_accepts_pretty_reordered_semantic_manifest() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let (output_bytes, manifest) = setup_manifest(&store, &id, dir.path());
    let _ = output_bytes;
    let canonical = fs::read(&manifest).expect("manifest bytes");
    let parsed: Value = serde_json::from_slice(&canonical).expect("json");
    let pretty = serde_json::to_vec_pretty(&parsed).expect("pretty");
    write_manifest(Path::new(&manifest), &pretty);
    let output = run_verify(&store, Path::new(&manifest), &["--format", "json"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(json["status"], "verified");
    assert_eq!(json["canonical_format"], false);

    // Reorder keys in reverse lexicographic order with whitespace around tokens.
    let object = parsed.as_object().expect("object");
    let mut reordered = String::from("{ ");
    for (index, (key, value)) in object.iter().rev().enumerate() {
        if index > 0 {
            reordered.push_str(", ");
        }
        reordered.push_str(&serde_json::to_string(key).expect("key"));
        reordered.push_str(" : ");
        reordered.push_str(&serde_json::to_string(value).expect("value"));
    }
    reordered.push_str(" }\n");
    write_manifest(Path::new(&manifest), reordered.as_bytes());
    let output = run_verify(&store, Path::new(&manifest), &["--format", "json"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout_json(&output)["canonical_format"], false);
}

#[test]
fn cli_verify_replay_rejects_invalid_manifests_structurally_before_store_lookup() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let (_output, manifest_path_text) = setup_manifest(&store, &id, dir.path());
    let manifest = Path::new(&manifest_path_text);
    let canonical = fs::read(manifest).expect("canonical");
    let canonical_text = String::from_utf8(canonical.clone()).expect("utf8");

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("bom", [&[0xEF, 0xBB, 0xBF], canonical.as_slice()].concat()),
        ("invalid utf8", vec![0xFF, 0xFE]),
        ("malformed json", b"{".to_vec()),
        ("duplicate key", {
            let mut text = canonical_text.clone();
            text.insert_str(1, &format!("\"byte_count\":{},", id.len()));
            text.into_bytes()
        }),
        ("unknown field", {
            str_replace(
                &canonical_text,
                "\"status\":\"complete\"",
                "\"status\":\"complete\",\"extra\":1",
            )
            .into_bytes()
        }),
        ("missing field", {
            str_replace(&canonical_text, ",\"status\":\"complete\"", "").into_bytes()
        }),
        ("unsupported manifest contract", {
            str_replace(
                &canonical_text,
                "aegis.replay.manifest.v1",
                "aegis.replay.manifest.v2",
            )
            .into_bytes()
        }),
        ("unsupported replay contract", {
            str_replace(&canonical_text, "aegis.replay.v1", "aegis.replay.v2").into_bytes()
        }),
        ("malformed manifest hash", {
            str_replace(
                &canonical_text,
                &extract_field_text(&canonical_text, "manifest_hash"),
                "blake3:XYZ",
            )
            .into_bytes()
        }),
        ("float count", {
            str_replace(&canonical_text, "\"byte_count\":8", "\"byte_count\":8.0").into_bytes()
        }),
        ("negative count", {
            str_replace(&canonical_text, "\"byte_count\":8", "\"byte_count\":-8").into_bytes()
        }),
        ("leading zero count", {
            str_replace(&canonical_text, "\"byte_count\":8", "\"byte_count\":008").into_bytes()
        }),
    ];
    for (name, bytes) in cases {
        write_manifest(manifest, &bytes);
        // The manifest error takes precedence even when the store does not exist.
        let missing_store = dir.path().join("missing-store.db");
        let output = run_verify(&missing_store, manifest, &["--format", "json"]);
        assert_eq!(output.status.code(), Some(24), "{name}: {output:?}");
        assert!(output.stderr.is_empty(), "{name}");
        let json = stdout_json(&output);
        assert_eq!(json["status"], "manifest_invalid", "{name}");
        assert_eq!(json["verified"], false, "{name}");
        assert_eq!(
            json["issues"][0]["code"], "REPLAY_MANIFEST_INVALID",
            "{name}"
        );
    }
}

fn str_replace(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "missing token {from} in {text}");
    text.replace(from, to)
}

fn extract_field_text(text: &str, field: &str) -> String {
    let value: Value = serde_json::from_str(text).expect("json");
    value[field].as_str().expect("string field").to_owned()
}

#[test]
fn cli_verify_replay_reports_manifest_hash_id_and_derived_field_mismatches() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let (_output, manifest_text) = setup_manifest(&store, &id, dir.path());
    let manifest = Path::new(&manifest_text);
    let canonical = fs::read(manifest).expect("canonical");
    let text = String::from_utf8(canonical).expect("utf8");

    // Structurally valid tampered manifest_hash / replay_id are 25.
    let hash = extract_field_text(&text, "manifest_hash");
    let bad_hash = if hash.ends_with('0') {
        format!("{}1", &hash[..hash.len() - 1])
    } else {
        format!("{}0", &hash[..hash.len() - 1])
    };
    write_manifest(manifest, str_replace(&text, &hash, &bad_hash).as_bytes());
    let output = run_verify(&store, manifest, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(json["status"], "verification_failed");
    assert_eq!(json["issues"][0]["code"], "REPLAY_VERIFICATION_FAILED");
    assert!(
        json["issues"][0]["message"]
            .as_str()
            .unwrap()
            .contains("MANIFEST_HASH_MISMATCH")
    );

    let replay_id = extract_field_text(&text, "replay_id");
    let bad_id = if replay_id.ends_with('0') {
        format!("{}1", &replay_id[..replay_id.len() - 1])
    } else {
        format!("{}0", &replay_id[..replay_id.len() - 1])
    };
    write_manifest(manifest, str_replace(&text, &replay_id, &bad_id).as_bytes());
    let output = run_verify(&store, manifest, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    assert!(
        stdout_json(&output)["issues"][0]["message"]
            .as_str()
            .unwrap()
            .contains("REPLAY_ID_MISMATCH")
    );

    // Recompute hashes/ids for semantically valid but mismatched derived fields.
    let report = {
        let mut bytes = Vec::new();
        replay_to_writer(&store, &id, &mut bytes).expect("replay")
    };
    type BodyMutation = Box<dyn Fn(&mut ManifestBody)>;
    let cases: Vec<(&str, BodyMutation, &str)> = vec![
        (
            "record count",
            Box::new(|body| body.record_count += 1),
            "RECORD_COUNT_MISMATCH",
        ),
        (
            "byte count",
            Box::new(|body| body.byte_count += 1),
            "BYTE_COUNT_MISMATCH",
        ),
        (
            "empty count",
            Box::new(|body| body.empty_line_count += 1),
            "EMPTY_LINE_COUNT_MISMATCH",
        ),
        (
            "config fingerprint",
            Box::new(|body| {
                body.replay_config_fingerprint =
                    "blake3:0000000000000000000000000000000000000000000000000000000000000000"
                        .to_owned();
            }),
            "REPLAY_CONFIG_FINGERPRINT_MISMATCH",
        ),
        (
            "output hash",
            Box::new(|body| {
                body.output_stream_hash =
                    "blake3:0000000000000000000000000000000000000000000000000000000000000000"
                        .to_owned();
            }),
            "OUTPUT_STREAM_HASH_MISMATCH",
        ),
    ];
    for (name, mutate, expected_code) in cases {
        let mut body = report.manifest.body().clone();
        mutate(&mut body);
        let altered = derive_manifest(body).expect("derive altered");
        write_manifest(manifest, &altered.canonical_bytes());
        let output = run_verify(&store, manifest, &["--format", "json"]);
        assert_eq!(output.status.code(), Some(25), "{name}: {output:?}");
        let message = stdout_json(&output)["issues"][0]["message"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(message.contains(expected_code), "{name}: {message}");
    }

    // Missing ingestion in an otherwise valid manifest is 22.
    let mut body = report.manifest.body().clone();
    body.ingestion_id = format!("ing_{}", "0".repeat(32));
    let altered = derive_manifest(body).expect("derive missing ingestion");
    write_manifest(manifest, &altered.canonical_bytes());
    let output = run_verify(&store, manifest, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(22), "{output:?}");
    assert_eq!(
        stdout_json(&output)["issues"][0]["code"],
        "INGESTION_NOT_FOUND"
    );
}

#[test]
fn cli_verify_replay_output_mismatch_reports_first_offset_lengths_and_hashes() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let (expected, manifest_text) = setup_manifest(&store, &id, dir.path());
    let manifest = Path::new(&manifest_text);
    let output_file = dir.path().join("actual.jsonl");
    let expected_hash = source_hash(&expected);

    // Altered byte at a known 0-based offset.
    let altered_offset = 3usize;
    let mut altered = expected.clone();
    altered[altered_offset] ^= 0x01;
    fs::write(&output_file, &altered).expect("altered output");
    let output = run_verify(
        &store,
        manifest,
        &[
            "--format",
            "json",
            "--output",
            output_file.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(json["status"], "verification_failed");
    assert_eq!(json["output"]["matches"], false);
    assert_eq!(
        json["output"]["first_difference_offset"],
        altered_offset as u64
    );
    assert_eq!(json["output"]["expected_bytes"], expected.len() as u64);
    assert_eq!(json["output"]["actual_bytes"], altered.len() as u64);
    assert_eq!(json["output"]["expected_hash"], expected_hash);
    assert_eq!(json["output"]["actual_hash"], source_hash(&altered));
    assert_eq!(json["output"]["expected_byte"], expected[altered_offset]);
    assert_eq!(json["output"]["actual_byte"], altered[altered_offset]);
    assert!(
        json["issues"][0]["message"]
            .as_str()
            .unwrap()
            .contains("OUTPUT_MISMATCH")
    );

    // Truncated output: first difference at actual length, expected byte present.
    let truncated_len = expected.len() - 2;
    let truncated = &expected[..truncated_len];
    fs::write(&output_file, truncated).expect("truncated output");
    let output = run_verify(
        &store,
        manifest,
        &[
            "--format",
            "json",
            "--output",
            output_file.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(
        json["output"]["first_difference_offset"],
        truncated_len as u64
    );
    assert_eq!(json["output"]["expected_bytes"], expected.len() as u64);
    assert_eq!(json["output"]["actual_bytes"], truncated_len as u64);
    assert_eq!(json["output"]["expected_byte"], expected[truncated_len]);
    assert_eq!(json["output"]["actual_byte"], Value::Null);
    assert_eq!(json["output"]["expected_hash"], expected_hash);
    assert_eq!(json["output"]["actual_hash"], source_hash(truncated));

    // Extended output: first difference at expected length, actual byte present.
    let mut extended = expected.clone();
    extended.push(0xFF);
    fs::write(&output_file, &extended).expect("extended output");
    let output = run_verify(
        &store,
        manifest,
        &[
            "--format",
            "text",
            "--output",
            output_file.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("status: verification_failed\n"));
    assert!(text.contains(&format!(
        "output_first_difference_offset: {}\n",
        expected.len()
    )));
    assert!(text.contains(&format!("output_expected_bytes: {}\n", expected.len())));
    assert!(text.contains(&format!("output_actual_bytes: {}\n", expected.len() + 1)));
    assert!(text.contains("output_expected_byte: none\n"));
    assert!(text.contains("output_actual_byte: ff\n"));
    assert!(text.contains(&format!("output_expected_hash: {expected_hash}\n")));
    assert!(text.contains(&format!("output_actual_hash: {}\n", source_hash(&extended))));
}

#[test]
fn cli_verify_replay_handles_large_output_diff_and_missing_output_file() {
    let dir = tempdir().expect("tempdir");
    let mut payload = String::from("{\"data\":\"");
    payload.push_str(&"a".repeat(20_000));
    payload.push_str("\"}\n");
    let (dir_data, store, id) = setup_store(payload.as_bytes());
    let (expected, manifest_text) = setup_manifest(&store, &id, dir_data.path());
    let manifest = Path::new(&manifest_text);
    let output_file = dir.path().join("large.jsonl");
    let mut altered = expected.clone();
    let offset = 12_345usize;
    altered[offset] = b'b';
    fs::write(&output_file, &altered).expect("large output");
    let output = run_verify(
        &store,
        manifest,
        &[
            "--format",
            "json",
            "--output",
            output_file.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(json["output"]["first_difference_offset"], offset as u64);
    assert_eq!(json["output"]["expected_byte"], b'a');
    assert_eq!(json["output"]["actual_byte"], b'b');

    let missing = dir.path().join("missing-output.jsonl");
    let output = run_verify(
        &store,
        manifest,
        &["--format", "json", "--output", missing.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(json["status"], "output_io_error");
    assert_eq!(json["issues"][0]["code"], "OUTPUT_IO_ERROR");
}

#[test]
fn cli_verify_replay_classifies_modern_and_legacy_evidence_without_upgrade() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let report = {
        let mut bytes = Vec::new();
        replay_to_writer(&store, &id, &mut bytes).expect("replay")
    };
    let manifest = manifest_path(dir.path());
    write_manifest(&manifest, &report.manifest.canonical_bytes());
    {
        let conn = Connection::open(&store).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status='in_progress', complete=0 WHERE ingestion_id=?1",
            [id.as_str()],
        )
        .expect("set in progress at EOF");
    }
    let mut in_progress_body = report.manifest.body().clone();
    in_progress_body.ingestion_state = IngestionState::InProgressAtEof;
    let in_progress_manifest =
        derive_manifest(in_progress_body).expect("derive in-progress manifest");
    write_manifest(&manifest, &in_progress_manifest.canonical_bytes());
    let output = run_verify(&store, &manifest, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(json["ingestion_state"], "in_progress_at_eof");

    // Modern store + legacy manifest claims a verification-level downgrade -> 25.
    let mut downgraded = report.manifest.body().clone();
    downgraded.verification_level = VerificationLevel::LegacyMigratedInternalOnly;
    downgraded.source_contract = None;
    downgraded.full_source_hash = None;
    let downgraded = derive_manifest(downgraded).expect("downgraded manifest");
    write_manifest(&manifest, &downgraded.canonical_bytes());
    let output = run_verify(&store, &manifest, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    let message = stdout_json(&output)["issues"][0]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("VERIFICATION_LEVEL_MISMATCH"), "{message}");

    // Legacy migrated store is accepted only as legacy_migrated_internal_only.
    let (legacy_dir, legacy_store, legacy_id) = setup_store(b"{\"a\":1}\n{\"b\":2}\n");
    {
        let conn = Connection::open(&legacy_store).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    Store::migrate(&legacy_store).expect("migrate");
    let legacy_report = {
        let mut bytes = Vec::new();
        replay_to_writer(&legacy_store, &legacy_id, &mut bytes).expect("legacy replay")
    };
    let legacy_manifest = manifest_path(legacy_dir.path());
    write_manifest(&legacy_manifest, &legacy_report.manifest.canonical_bytes());
    let output = run_verify(&legacy_store, &legacy_manifest, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json = stdout_json(&output);
    assert_eq!(json["verification_level"], "legacy_migrated_internal_only");
    assert_eq!(json["source_contract"], Value::Null);
    assert_eq!(json["full_source_hash"], Value::Null);

    // Legacy store + valid modern manifest -> 25, never upgraded.
    let mut upgraded = legacy_report.manifest.body().clone();
    upgraded.verification_level = VerificationLevel::ModernSourceVerified;
    upgraded.source_contract = Some(SOURCE_CONTRACT.to_owned());
    upgraded.full_source_hash =
        Some("blake3:0000000000000000000000000000000000000000000000000000000000000000".to_owned());
    let upgraded = derive_manifest(upgraded).expect("upgraded manifest");
    write_manifest(&legacy_manifest, &upgraded.canonical_bytes());
    let output = run_verify(&legacy_store, &legacy_manifest, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(25), "{output:?}");
    let message = stdout_json(&output)["issues"][0]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("VERIFICATION_LEVEL_MISMATCH"), "{message}");
}

#[test]
fn cli_verify_replay_maps_store_and_evidence_errors_and_never_mutates_inputs() {
    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let (output_bytes, manifest_text) = setup_manifest(&store, &id, dir.path());
    let manifest = Path::new(&manifest_text);
    let output_file = dir.path().join("output.jsonl");
    fs::write(&output_file, &output_bytes).expect("output");
    let store_before = fs::read(&store).expect("store bytes");
    let manifest_before = fs::read(manifest).expect("manifest bytes");
    let output_before = fs::read(&output_file).expect("output bytes");
    let output = run_verify(
        &store,
        manifest,
        &[
            "--format",
            "json",
            "--output",
            output_file.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(fs::read(&store).expect("store after"), store_before);
    assert_eq!(fs::read(manifest).expect("manifest after"), manifest_before);
    assert_eq!(fs::read(&output_file).expect("output after"), output_before);

    // Corrupt evidence -> 13; checkpoint tamper -> 15; metadata tamper -> 14.
    {
        let conn = Connection::open(&store).expect("sqlite");
        conn.execute(
            "UPDATE records SET payload=X'7b2261223a327d' WHERE record_index=0",
            [],
        )
        .expect("tamper payload");
    }
    let corrupt = run_verify(&store, manifest, &["--format", "json"]);
    assert_eq!(corrupt.status.code(), Some(13), "{corrupt:?}");
    assert_eq!(
        stdout_json(&corrupt)["issues"][0]["code"],
        "EVIDENCE_CORRUPT"
    );

    let (meta_dir, meta_store, meta_id) = setup_store(b"{\"a\":1}\n");
    let (_bytes, meta_manifest_text) = setup_manifest(&meta_store, &meta_id, meta_dir.path());
    {
        let conn = Connection::open(&meta_store).expect("sqlite");
        conn.execute("UPDATE checkpoints SET record_count=99", [])
            .expect("tamper count");
    }
    let meta = run_verify(
        &meta_store,
        Path::new(&meta_manifest_text),
        &["--format", "json"],
    );
    assert_eq!(meta.status.code(), Some(14), "{meta:?}");
    let (cp_dir, cp_store, cp_id) = setup_store(b"{\"a\":1}\n");
    let (_bytes, cp_manifest_text) = setup_manifest(&cp_store, &cp_id, cp_dir.path());
    {
        let conn = Connection::open(&cp_store).expect("sqlite");
        conn.execute("DELETE FROM checkpoints", [])
            .expect("drop checkpoint");
    }
    let cp = run_verify(
        &cp_store,
        Path::new(&cp_manifest_text),
        &["--format", "json"],
    );
    assert_eq!(cp.status.code(), Some(15), "{cp:?}");
    assert_eq!(stdout_json(&cp)["issues"][0]["code"], "CHECKPOINT_INVALID");

    // Partial ingestion is rejected 23; a manifest for that ID is enough to reach eligibility.
    let partial_dir = tempdir().expect("tempdir");
    let root = partial_dir.path().join("root");
    fs::create_dir_all(&root).expect("root");
    fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial");
    let partial_store = partial_dir.path().join("store.db");
    let local_store = Store::init(&partial_store).expect("init");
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
    let (_fresh_dir, fresh_store, fresh_id) = setup_store(b"{\"a\":1}\n");
    let mut fresh_bytes = Vec::new();
    let fresh = replay_to_writer(&fresh_store, &fresh_id, &mut fresh_bytes).expect("fresh replay");
    let mut body = fresh.manifest.body().clone();
    body.ingestion_id = outcome.ingestion_id.clone();
    let partial_manifest = partial_dir.path().join("manifest.json");
    write_manifest(
        &partial_manifest,
        &derive_manifest(body)
            .expect("derive partial")
            .canonical_bytes(),
    );
    let partial = run_verify(&partial_store, &partial_manifest, &["--format", "json"]);
    assert_eq!(partial.status.code(), Some(23), "{partial:?}");
    assert_eq!(
        stdout_json(&partial)["issues"][0]["code"],
        "INGESTION_NOT_COMPLETE"
    );

    // Unmigrated legacy store -> 21, before manifest/evidence comparison.
    let (legacy_dir, legacy_store, legacy_id) = setup_store(b"{\"a\":1}\n");
    let (_bytes, legacy_manifest_text) =
        setup_manifest(&legacy_store, &legacy_id, legacy_dir.path());
    {
        let conn = Connection::open(&legacy_store).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("legacy schema");
    }
    let legacy = run_verify(
        &legacy_store,
        Path::new(&legacy_manifest_text),
        &["--format", "json"],
    );
    assert_eq!(legacy.status.code(), Some(21), "{legacy:?}");
    assert_eq!(
        stdout_json(&legacy)["issues"][0]["code"],
        "STORE_MIGRATION_REQUIRED"
    );
}

#[test]
fn cli_verify_replay_help_usage_and_stdout_failure_policy() {
    let help = aegis()
        .args(["store", "verify-replay", "--help"])
        .output()
        .expect("help");
    assert_eq!(help.status.code(), Some(0), "{help:?}");
    let text = String::from_utf8(help.stdout).expect("utf8");
    assert!(text.contains("MANIFEST"));
    assert!(text.contains("--output"));
    assert!(text.contains("--format"));

    let missing_args = aegis()
        .args(["store", "verify-replay"])
        .output()
        .expect("usage");
    assert_eq!(missing_args.status.code(), Some(2), "{missing_args:?}");

    let (dir, store, id) = setup_store(b"{\"a\":1}\n");
    let (_bytes, manifest_text) = setup_manifest(&store, &id, dir.path());
    let manifest = Path::new(&manifest_text);

    #[cfg(unix)]
    {
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;
        use std::process::Stdio;
        let (reader, writer) = UnixStream::pair().expect("socket pair");
        drop(reader);
        let stdout: OwnedFd = writer.into();
        let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
            .args([
                "store",
                "verify-replay",
                store.to_str().unwrap(),
                manifest.to_str().unwrap(),
            ])
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn")
            .wait_with_output()
            .expect("wait");
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(output.stderr.is_empty());
    }

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let output = Command::new(env!("CARGO_BIN_EXE_aegis"))
        .args([
            "store",
            "verify-replay",
            store.to_str().unwrap(),
            manifest.to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::from(full))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn")
        .wait_with_output()
        .expect("wait");
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("IO_ERROR"));
}
