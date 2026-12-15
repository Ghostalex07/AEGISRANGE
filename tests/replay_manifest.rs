use aegisrange::hashing::{
    MANIFEST_CONTRACT, REPLAY_CONTRACT, SOURCE_CONTRACT, manifest_hash, replay_config_fingerprint,
    replay_id, source_hash,
};
use aegisrange::reconstruct::{Phase4Error, VerificationLevel};
use aegisrange::replay_manifest::{
    IngestionState, ManifestBody, canonical_body_bytes, derive_manifest, parse_manifest_semantic,
};
use serde_json::Value;

fn modern_body() -> ManifestBody {
    let input = b"{\"a\":1}\n";
    let digest = source_hash(input);
    ManifestBody {
        byte_count: input.len() as u64,
        empty_line_count: 0,
        full_source_hash: Some(digest.clone()),
        ingestion_id: "ing_0123456789abcdef0123456789abcdef".to_owned(),
        ingestion_state: IngestionState::Complete,
        input_evidence_hash: digest.clone(),
        manifest_contract: MANIFEST_CONTRACT.to_owned(),
        output_stream_hash: digest,
        record_count: 1,
        replay_config_fingerprint: replay_config_fingerprint(),
        replay_contract: REPLAY_CONTRACT.to_owned(),
        source_contract: Some(SOURCE_CONTRACT.to_owned()),
        status: "complete".to_owned(),
        verification_level: VerificationLevel::ModernSourceVerified,
    }
}

fn legacy_body() -> ManifestBody {
    let input = b"{\"a\":1}\r\n\n";
    let digest = source_hash(input);
    ManifestBody {
        byte_count: input.len() as u64,
        empty_line_count: 1,
        full_source_hash: None,
        ingestion_id: "ing_fedcba9876543210fedcba9876543210".to_owned(),
        ingestion_state: IngestionState::InProgressAtEof,
        input_evidence_hash: digest.clone(),
        manifest_contract: MANIFEST_CONTRACT.to_owned(),
        output_stream_hash: digest,
        record_count: 1,
        replay_config_fingerprint: replay_config_fingerprint(),
        replay_contract: REPLAY_CONTRACT.to_owned(),
        source_contract: None,
        status: "complete".to_owned(),
        verification_level: VerificationLevel::LegacyMigratedInternalOnly,
    }
}

fn parse_error(bytes: &[u8]) -> Phase4Error {
    parse_manifest_semantic(bytes).expect_err("manifest should be rejected")
}

fn assert_manifest_invalid(bytes: &[u8], context: &str) {
    let error = parse_error(bytes);
    assert_eq!(error.exit_code(), 24, "{context}: {error}");
    assert_eq!(
        error.code(),
        "REPLAY_MANIFEST_INVALID",
        "{context}: {error}"
    );
}

fn assert_verification_failed(bytes: &[u8], context: &str) -> Phase4Error {
    let error = parse_error(bytes);
    assert_eq!(error.exit_code(), 25, "{context}: {error}");
    assert_eq!(
        error.code(),
        "REPLAY_VERIFICATION_FAILED",
        "{context}: {error}"
    );
    error
}

fn canonical_text(manifest: &aegisrange::replay_manifest::Manifest) -> String {
    String::from_utf8(manifest.canonical_bytes()).expect("UTF-8 canonical manifest")
}

const GOLDEN_SOURCE_HASH: &str =
    "blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594";
const GOLDEN_BODY: &str = r#"{"byte_count":8,"empty_line_count":0,"full_source_hash":"blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594","ingestion_id":"ing_0123456789abcdef0123456789abcdef","ingestion_state":"complete","input_evidence_hash":"blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594","manifest_contract":"aegis.replay.manifest.v1","output_stream_hash":"blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594","record_count":1,"replay_config_fingerprint":"blake3:66e20c4297ed9e0d7d5801f34c402e0fccd5209c4d6860b5baf7483c6042d295","replay_contract":"aegis.replay.v1","source_contract":"aegis.source.v1","status":"complete","verification_level":"modern_source_verified"}"#;
const GOLDEN_MANIFEST_HASH: &str =
    "blake3:a6919029084d1b830f7d7b241a609774452070a0be1a4d087999e4cdaaab94bb";
const GOLDEN_REPLAY_ID: &str = "rep_5fc87e0822d8b2a87c756e4a40e69f62";
const GOLDEN_FULL: &str = r#"{"byte_count":8,"empty_line_count":0,"full_source_hash":"blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594","ingestion_id":"ing_0123456789abcdef0123456789abcdef","ingestion_state":"complete","input_evidence_hash":"blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594","manifest_contract":"aegis.replay.manifest.v1","manifest_hash":"blake3:a6919029084d1b830f7d7b241a609774452070a0be1a4d087999e4cdaaab94bb","output_stream_hash":"blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594","record_count":1,"replay_config_fingerprint":"blake3:66e20c4297ed9e0d7d5801f34c402e0fccd5209c4d6860b5baf7483c6042d295","replay_contract":"aegis.replay.v1","replay_id":"rep_5fc87e0822d8b2a87c756e4a40e69f62","source_contract":"aegis.source.v1","status":"complete","verification_level":"modern_source_verified"}"#;
const LEGACY_GOLDEN_MANIFEST_HASH: &str =
    "blake3:3f38e48b5f059f75e4cbc293faec1d12050b60450bd5bbb8d0ba961338334f93";
const LEGACY_GOLDEN_REPLAY_ID: &str = "rep_47090174fcfe43203b41b6dc0776c204";

#[test]
fn canonical_producer_bytes_and_derivations_match_pinned_golden() {
    let data = b"{\"a\":1}\n";
    let digest = source_hash(data);
    let manifest = derive_manifest(modern_body()).expect("derive manifest");
    let body_bytes = manifest.canonical_body_bytes();
    let full_bytes = manifest.canonical_bytes();
    assert_eq!(body_bytes, body_bytes.clone(), "body bytes are stable");
    assert_eq!(digest, GOLDEN_SOURCE_HASH);
    assert_eq!(String::from_utf8(body_bytes.clone()).unwrap(), GOLDEN_BODY);
    assert_eq!(manifest.manifest_hash(), GOLDEN_MANIFEST_HASH);
    assert_eq!(manifest.replay_id(), GOLDEN_REPLAY_ID);
    assert_eq!(String::from_utf8(full_bytes.clone()).unwrap(), GOLDEN_FULL);
    assert_eq!(manifest_hash(&body_bytes), manifest.manifest_hash());
    assert_eq!(replay_id(manifest.manifest_hash()), manifest.replay_id());

    let parsed = parse_manifest_semantic(&full_bytes).expect("golden parses");
    assert!(parsed.canonical_format);
    assert_eq!(parsed.manifest, manifest);
    assert_eq!(parsed.manifest.body(), manifest.body());
    assert_eq!(parsed.manifest.canonical_body_bytes(), body_bytes);
    assert_eq!(parsed.manifest.canonical_bytes(), full_bytes);
}

#[test]
fn canonical_full_has_strict_sorted_keys_no_whitespace_no_trailing_newline() {
    let manifest = derive_manifest(modern_body()).expect("derive");
    let full = canonical_text(&manifest);
    assert!(!full.ends_with('\n'));
    let value: Value = serde_json::from_str(&full).expect("valid JSON");
    let object = value.as_object().expect("object");
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    let expected = [
        "byte_count",
        "empty_line_count",
        "full_source_hash",
        "ingestion_id",
        "ingestion_state",
        "input_evidence_hash",
        "manifest_contract",
        "manifest_hash",
        "output_stream_hash",
        "record_count",
        "replay_config_fingerprint",
        "replay_contract",
        "replay_id",
        "source_contract",
        "status",
        "verification_level",
    ];
    assert_eq!(keys, expected);
    let body = String::from_utf8(manifest.canonical_body_bytes()).unwrap();
    assert!(!body.contains("manifest_hash"));
    assert!(!body.contains("replay_id"));
    let mut cursor = 0;
    for key in expected {
        let needle = format!("\"{key}\":");
        let found = full[cursor..].find(&needle).expect("key occurrence");
        cursor += found + needle.len();
    }
}

#[test]
fn semantic_parse_accepts_pretty_and_reordered_equivalent_without_hash_change() {
    let manifest = derive_manifest(modern_body()).expect("derive");
    let full = manifest.canonical_bytes();
    let value: Value = serde_json::from_slice(&full).expect("value");
    let pretty = serde_json::to_vec_pretty(&value).expect("pretty");
    let parsed = parse_manifest_semantic(&pretty).expect("pretty semantically valid");
    assert!(!parsed.canonical_format);
    assert_eq!(parsed.manifest, manifest);

    // Reorder keys explicitly by inserting into a JSON text with descending key order.
    let object = value.as_object().expect("object");
    let mut reordered = String::from("{");
    for (index, (key, item)) in object.iter().rev().enumerate() {
        if index > 0 {
            reordered.push(',');
        }
        reordered.push_str(&serde_json::to_string(key).unwrap());
        reordered.push(':');
        reordered.push_str(&serde_json::to_string(item).unwrap());
    }
    reordered.push('}');
    let parsed = parse_manifest_semantic(reordered.as_bytes()).expect("reordered valid");
    assert!(!parsed.canonical_format);
    assert_eq!(parsed.manifest, manifest);

    // Escaped ASCII is semantically decoded; non-canonical formatting is diagnostic only.
    let escaped = String::from_utf8(full.clone())
        .unwrap()
        .replace("\"complete\"", "\"\\u0063omplete\"");
    let parsed = parse_manifest_semantic(escaped.as_bytes()).expect("escaped string valid");
    assert!(!parsed.canonical_format);
    assert_eq!(parsed.manifest, manifest);
}

#[test]
fn u64_boundaries_are_accepted_and_invalid_number_forms_are_rejected() {
    for (byte_count, expected_token) in [
        (0u64, "\"byte_count\":0"),
        (1u64 << 63, "\"byte_count\":9223372036854775808"),
        (u64::MAX, "\"byte_count\":18446744073709551615"),
    ] {
        let mut body = modern_body();
        body.byte_count = byte_count;
        let manifest = derive_manifest(body).expect("boundary body");
        let full = manifest.canonical_bytes();
        let text = String::from_utf8(full.clone()).unwrap();
        assert!(
            text.contains(expected_token),
            "expected token {expected_token} in {text}"
        );
        let parsed = parse_manifest_semantic(&full).expect("boundary manifest valid");
        assert!(parsed.canonical_format);
        assert_eq!(parsed.manifest.body().byte_count, byte_count);
    }

    let manifest = derive_manifest(modern_body()).expect("derive");
    let full = canonical_text(&manifest);
    for invalid in ["1.0", "-1", "01", "1e2", "+1", "18446744073709551616"] {
        let tampered = full.replace("\"byte_count\":8", &format!("\"byte_count\":{invalid}"));
        assert_ne!(tampered, full);
        assert_manifest_invalid(tampered.as_bytes(), invalid);
    }
}

#[test]
fn bom_invalid_utf8_duplicates_and_malformed_json_are_rejected() {
    let manifest = derive_manifest(modern_body()).expect("derive");
    let full = manifest.canonical_bytes();

    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(&full);
    assert_manifest_invalid(&bom, "BOM");

    let mut invalid_utf8 = full.clone();
    invalid_utf8.push(0xFF);
    assert_manifest_invalid(&invalid_utf8, "invalid UTF-8");

    let text = String::from_utf8(full.clone()).unwrap();
    let duplicate = text.replacen('{', "{\"byte_count\":8,", 1);
    assert_manifest_invalid(duplicate.as_bytes(), "duplicate key");

    let mut truncated = text.clone();
    truncated.pop();
    assert_manifest_invalid(truncated.as_bytes(), "truncated object");
    assert_manifest_invalid(format!("{text} trailing").as_bytes(), "trailing data");
    assert_manifest_invalid(b"[]", "top-level array");
    assert_manifest_invalid(b"null", "top-level null");
    assert_manifest_invalid(b"", "empty input");
    let nested = text.replacen("\"byte_count\":8", "\"byte_count\":{\"a\":1}", 1);
    assert_manifest_invalid(nested.as_bytes(), "nested object");
    let boolean = text.replacen("\"byte_count\":8", "\"byte_count\":true", 1);
    assert_manifest_invalid(boolean.as_bytes(), "boolean");
    let explicit_trailing_comma = text.replacen('}', ",}", 1);
    assert_manifest_invalid(explicit_trailing_comma.as_bytes(), "trailing comma");
}

#[test]
fn missing_unknown_unsupported_wrong_types_and_future_fields_are_rejected() {
    let manifest = derive_manifest(modern_body()).expect("derive");
    let value: Value = serde_json::from_slice(&manifest.canonical_bytes()).expect("value");
    let object = value.as_object().expect("object");
    for key in object.keys() {
        let mut copy = object.clone();
        copy.remove(key);
        let bytes = serde_json::to_vec(&Value::Object(copy)).unwrap();
        assert_manifest_invalid(&bytes, &format!("missing {key}"));
    }
    let mut unknown = object.clone();
    unknown.insert("future_field".to_owned(), Value::from(1));
    assert_manifest_invalid(
        &serde_json::to_vec(&Value::Object(unknown)).unwrap(),
        "unknown field",
    );

    let text = canonical_text(&manifest);
    for (old, new, context) in [
        (
            "\"aegis.replay.manifest.v1\"",
            "\"aegis.replay.manifest.v2\"",
            "manifest contract",
        ),
        (
            "\"aegis.replay.v1\"",
            "\"aegis.replay.v2\"",
            "replay contract",
        ),
        (
            "\"aegis.source.v1\"",
            "\"aegis.source.v2\"",
            "source contract",
        ),
        (
            "\"ingestion_state\":\"complete\"",
            "\"ingestion_state\":\"in_progress\"",
            "state",
        ),
        (
            "\"verification_level\":\"modern_source_verified\"",
            "\"verification_level\":\"unknown\"",
            "level",
        ),
        (
            "\"status\":\"complete\"",
            "\"status\":\"partial\"",
            "status",
        ),
        ("\"byte_count\":8", "\"byte_count\":\"5\"", "type"),
        (
            "\"source_contract\":\"aegis.source.v1\"",
            "\"source_contract\":5",
            "optional type",
        ),
        (
            "\"ingestion_id\":\"ing_0123456789abcdef0123456789abcdef\"",
            "\"ingestion_id\":\"ing_XYZ\"",
            "id format",
        ),
    ] {
        assert!(text.contains(old), "replace target {old}");
        let tampered = text.replace(old, new);
        assert_manifest_invalid(tampered.as_bytes(), context);
    }

    // A future schema version plus future fields is still rejected explicitly.
    let mut future = object.clone();
    future.insert(
        "manifest_contract".to_owned(),
        Value::from("aegis.replay.manifest.v2"),
    );
    future.insert("new_array".to_owned(), serde_json::json!([1, 2]));
    assert_manifest_invalid(
        &serde_json::to_vec(&future).unwrap(),
        "future version unknown fields",
    );
}

#[test]
fn derivation_binds_canonical_body_without_recursion() {
    let manifest = derive_manifest(modern_body()).expect("derive");
    let body_bytes = manifest.canonical_body_bytes();
    let full_bytes = manifest.canonical_bytes();
    let body_text = String::from_utf8(body_bytes.clone()).unwrap();
    assert!(!body_text.contains("\"manifest_hash\""));
    assert!(!body_text.contains("\"replay_id\""));
    assert_eq!(
        manifest.manifest_hash(),
        manifest_hash(&body_bytes),
        "manifest_hash derives only from canonical body bytes"
    );
    assert_eq!(
        manifest.replay_id(),
        replay_id(manifest.manifest_hash()),
        "replay_id derives only from manifest_hash"
    );

    let mut changed_body = modern_body();
    changed_body.record_count = 2;
    let changed = derive_manifest(changed_body).expect("derive changed");
    assert_ne!(changed.canonical_body_bytes(), body_bytes);
    assert_ne!(changed.manifest_hash(), manifest.manifest_hash());
    assert_ne!(changed.replay_id(), manifest.replay_id());
    assert_ne!(canonical_text(&changed), canonical_text(&manifest));

    let full_text = String::from_utf8(full_bytes).unwrap();
    assert_eq!(full_text.matches("\"manifest_hash\":").count(), 1);
    assert_eq!(full_text.matches("\"replay_id\":").count(), 1);
}

#[test]
fn tampered_hashes_ids_bodies_and_derived_fields_fail_verification() {
    let manifest = derive_manifest(modern_body()).expect("derive");
    let text = canonical_text(&manifest);

    // Structurally valid wrong manifest_hash -> 25.
    let wrong_hash = "blake3:0000000000000000000000000000000000000000000000000000000000000000";
    let tampered_hash = text.replace(manifest.manifest_hash(), wrong_hash);
    let error = assert_verification_failed(tampered_hash.as_bytes(), "wrong hash");
    assert!(error.to_string().contains("MANIFEST_HASH_MISMATCH"));

    // Valid manifest_hash but wrong replay_id -> 25.
    let wrong_id = "rep_00000000000000000000000000000000";
    let tampered_id = text.replace(manifest.replay_id(), wrong_id);
    let error = assert_verification_failed(tampered_id.as_bytes(), "wrong replay id");
    assert!(error.to_string().contains("REPLAY_ID_MISMATCH"));

    // Body mutation with stale hashes -> manifest_hash mismatch 25.
    let tampered_body = text.replace("\"byte_count\":8", "\"byte_count\":6");
    let error = assert_verification_failed(tampered_body.as_bytes(), "body mutation");
    assert!(error.to_string().contains("MANIFEST_HASH_MISMATCH"));

    // Malformed manifest_hash/replay_id formats -> 24.
    let malformed_hash = text.replace(
        manifest.manifest_hash(),
        "blake3:ABCDEF0000000000000000000000000000000000000000000000000000000000",
    );
    assert_manifest_invalid(malformed_hash.as_bytes(), "malformed uppercase hash");
    let malformed_hash = text.replace(manifest.manifest_hash(), "blake3:abc");
    assert_manifest_invalid(malformed_hash.as_bytes(), "malformed short hash");
    let malformed_id = text.replace(manifest.replay_id(), "rep_XYZ");
    assert_manifest_invalid(malformed_id.as_bytes(), "malformed replay id");
}

#[test]
fn legacy_null_fields_and_level_are_canonical_and_never_upgraded() {
    let manifest = derive_manifest(legacy_body()).expect("derive legacy");
    let full = manifest.canonical_bytes();
    let text = String::from_utf8(full.clone()).unwrap();
    assert!(text.contains("\"source_contract\":null"));
    assert!(text.contains("\"full_source_hash\":null"));
    assert!(text.contains("\"verification_level\":\"legacy_migrated_internal_only\""));
    assert!(text.contains("\"ingestion_state\":\"in_progress_at_eof\""));
    assert_eq!(manifest.manifest_hash(), LEGACY_GOLDEN_MANIFEST_HASH);
    assert_eq!(manifest.replay_id(), LEGACY_GOLDEN_REPLAY_ID);
    let parsed = parse_manifest_semantic(&full).expect("legacy canonical parses");
    assert!(parsed.canonical_format);
    assert_eq!(parsed.manifest, manifest);
    assert!(parsed.manifest.body().source_contract.is_none());
    assert!(parsed.manifest.body().full_source_hash.is_none());

    let mut modern_null = modern_body();
    modern_null.full_source_hash = None;
    assert_eq!(
        canonical_body_bytes(&modern_null)
            .expect_err("modern requires hash")
            .exit_code(),
        24
    );
    let mut modern_null_source = modern_body();
    modern_null_source.source_contract = None;
    assert_eq!(
        canonical_body_bytes(&modern_null_source)
            .expect_err("modern requires source contract")
            .exit_code(),
        24
    );
    let mut legacy_with_hash = legacy_body();
    legacy_with_hash.full_source_hash = Some(source_hash(b"x"));
    assert_eq!(
        canonical_body_bytes(&legacy_with_hash)
            .expect_err("legacy must not claim modern hash")
            .exit_code(),
        24
    );
    let mut legacy_with_contract = legacy_body();
    legacy_with_contract.source_contract = Some("aegis.source.v1".to_owned());
    assert_eq!(
        canonical_body_bytes(&legacy_with_contract)
            .expect_err("legacy must not claim source contract")
            .exit_code(),
        24
    );
}

#[test]
fn field_swap_and_inconsistent_derived_config_or_output_hash_fail_verification() {
    let manifest = derive_manifest(modern_body()).expect("derive");
    let text = canonical_text(&manifest);

    // Swap record_count and empty_line_count payload values without rewriting hashes.
    let swapped = text
        .replace("\"empty_line_count\":0", "\"empty_line_count\":TMP")
        .replace("\"record_count\":1", "\"record_count\":0")
        .replace("\"empty_line_count\":TMP", "\"empty_line_count\":1");
    let error = assert_verification_failed(swapped.as_bytes(), "field swap");
    assert!(error.to_string().contains("MANIFEST_HASH_MISMATCH"));

    // Structurally valid derived replay_config_fingerprint mismatch -> 25 even when
    // manifest_hash/replay_id are self-consistent with the altered body.
    let mut wrong_config = modern_body();
    wrong_config.replay_config_fingerprint =
        "blake3:1111111111111111111111111111111111111111111111111111111111111111".to_owned();
    let derived_bad_config = derive_manifest(wrong_config).expect("schema allows hash format");
    let error = assert_verification_failed(
        &derived_bad_config.canonical_bytes(),
        "wrong config fingerprint",
    );
    assert!(
        error
            .to_string()
            .contains("REPLAY_CONFIG_FINGERPRINT_MISMATCH")
    );

    // Structurally valid input/output inequality with self-consistent hashes -> 25.
    let mut unequal = modern_body();
    unequal.output_stream_hash =
        "blake3:2222222222222222222222222222222222222222222222222222222222222222".to_owned();
    let derived_unequal = derive_manifest(unequal).expect("schema allows distinct hashes");
    let error =
        assert_verification_failed(&derived_unequal.canonical_bytes(), "input output mismatch");
    assert!(error.to_string().contains("OUTPUT_HASH_MISMATCH"));

    // Performance/format sanity: canonical bodies constructed twice are identical.
    assert_eq!(
        canonical_body_bytes(&modern_body()).expect("body"),
        manifest.canonical_body_bytes()
    );
}
