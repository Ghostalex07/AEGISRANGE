use aegisrange::hashing::{
    HASH_ALGORITHM, HASH_CONTRACT, PrefixHasher, SOURCE_CONTRACT, SourceHasher, config_fingerprint,
    ingestion_id, payload_hash, prefix_hash, record_hash, source_hash,
};
use aegisrange::jsonl::{JsonlLimits, Terminator};

#[test]
fn raw_blake3_matches_the_known_empty_vector() {
    assert_eq!(HASH_ALGORITHM, "blake3-256");
    assert_eq!(HASH_CONTRACT, "aegis.raw.v1");
    assert_eq!(
        blake3::hash(b"").to_hex().as_str(),
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    );
}

#[test]
fn domain_hashes_are_versioned_hex_and_payload_is_exact() {
    let payload = payload_hash(br#"{"a":1}"#);
    assert!(payload.starts_with("blake3:"));
    assert_eq!(payload.len(), "blake3:".len() + 64);
    let lower = payload.trim_start_matches("blake3:");
    assert!(
        lower
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );

    let spaced = payload_hash(br#"{ "a": 1 }"#);
    assert_ne!(payload, spaced, "whitespace changes the payload hash");
    assert_eq!(payload, payload_hash(br#"{"a":1}"#));
}

#[test]
fn record_hash_depends_on_payload_and_terminator_but_payload_hash_does_not() {
    let raw = br#"{"a":1}"#;
    let lf = record_hash(raw, Terminator::Lf);
    let crlf = record_hash(raw, Terminator::CrLf);
    let none = record_hash(raw, Terminator::None);
    assert_ne!(lf, crlf);
    assert_ne!(lf, none);
    assert_ne!(crlf, none);
    assert_eq!(payload_hash(raw), payload_hash(raw));
    assert_ne!(
        record_hash(b"x", Terminator::Lf),
        record_hash(b"xx", Terminator::Lf)
    );
}

#[test]
fn prefix_hash_is_incremental_and_covers_all_bytes() {
    let input = b"{\"a\":1}\r\n\n{ \"b\": 2 }";
    let direct = prefix_hash(input);
    let mut hasher = PrefixHasher::new();
    hasher.update(&input[..3]);
    hasher.update(&input[3..9]);
    hasher.update(&input[9..]);
    assert_eq!(direct, hasher.finalize());

    let mut different = input.to_vec();
    different[0] = b' ';
    assert_ne!(direct, prefix_hash(&different));
    assert_ne!(prefix_hash(b""), payload_hash(b""));
    assert_ne!(prefix_hash(b""), record_hash(b"", Terminator::None));
}

#[test]
fn config_fingerprint_is_stable_and_depends_only_on_semantic_limits() {
    let limits = JsonlLimits::default();
    let first = config_fingerprint(&limits);
    assert!(first.starts_with("blake3:"));
    assert_eq!(first, config_fingerprint(&limits));

    let different_buffer = JsonlLimits {
        read_buffer_bytes: 1,
        ..limits
    };
    assert_eq!(
        first,
        config_fingerprint(&different_buffer),
        "read buffering is not part of semantic configuration"
    );
    for changed in [
        JsonlLimits {
            max_file_bytes: limits.max_file_bytes - 1,
            ..limits
        },
        JsonlLimits {
            max_record_bytes: limits.max_record_bytes - 1,
            ..limits
        },
        JsonlLimits {
            max_records: limits.max_records - 1,
            ..limits
        },
    ] {
        assert_ne!(first, config_fingerprint(&changed));
    }
}

#[test]
fn ingestion_id_is_deterministic_and_depends_on_path_and_config() {
    let limits = JsonlLimits::default();
    let config = config_fingerprint(&limits);
    let first = ingestion_id("logs/data.jsonl", &config);
    assert!(first.starts_with("ing_"));
    assert_eq!(first.len(), 4 + 32);
    assert_eq!(first, ingestion_id("logs/data.jsonl", &config));
    assert_ne!(first, ingestion_id("logs/other.jsonl", &config));
    assert_ne!(
        first,
        ingestion_id(
            "logs/data.jsonl",
            &config_fingerprint(&JsonlLimits {
                max_records: 1,
                ..limits
            })
        )
    );
}

#[test]
fn source_hash_uses_its_own_domain_and_is_incremental() {
    assert_eq!(SOURCE_CONTRACT, "aegis.source.v1");
    let input = b"{\"a\":1}\r\n\n{\"b\":2}";
    let direct = source_hash(input);
    assert!(direct.starts_with("blake3:"));
    assert_eq!(direct.len(), "blake3:".len() + 64);
    let mut hasher = SourceHasher::new();
    hasher.update(&input[..4]);
    hasher.update(&input[4..]);
    assert_eq!(direct, hasher.finalize());
    assert_ne!(direct, prefix_hash(input));
    assert_ne!(direct, payload_hash(input));
    assert_ne!(source_hash(b""), prefix_hash(b""));
    let mut changed = input.to_vec();
    let last = changed.len() - 1;
    changed[last] = b'3';
    assert_ne!(direct, source_hash(&changed));
}

#[test]
fn golden_domain_vectors_are_pinned() {
    let empty_payload = payload_hash(b"");
    let empty_record_lf = record_hash(b"", Terminator::Lf);
    let empty_prefix = prefix_hash(b"");
    let sample_payload = payload_hash(br#"{"a":1}"#);
    let sample_record_none = record_hash(br#"{"a":1}"#, Terminator::None);
    let sample_prefix = prefix_hash(b"x\n");
    assert_eq!(
        empty_payload,
        "blake3:20bb4e377fc8217b7cc0aa41722653fba1579e504945762723b049d56833e7d5"
    );
    assert_eq!(
        empty_record_lf,
        "blake3:d061f091f404a8fc35271e68603a4b8e30f995de43ad68895916731cc47b925a"
    );
    assert_eq!(
        empty_prefix,
        "blake3:29ede5e36c4850e0e47b70bb1f089588a8d213f75b420203501b73946be22be9"
    );
    assert_eq!(
        sample_payload,
        "blake3:8b05ec84830144959bef9cccec3bbe3002a45fc411877653e18054971312d799"
    );
    assert_eq!(
        sample_record_none,
        "blake3:5552b71dd15e1baea0c284762916317add9111cf1d77b587af979c2d46bf7af1"
    );
    assert_eq!(
        sample_prefix,
        "blake3:5fee848aafcf1e62f4021a34ca2fa17170f9d2d6c1e74f83508c0b1899cadee4"
    );
}
