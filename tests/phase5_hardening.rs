use aegisrange::experiment::run_experiment;
use aegisrange::experiment_compare::compare_experiment;
use aegisrange::experiment_contract::{
    JsonNumber, JsonValue, canonicalize_json_value, parse_experiment_definition, parse_json_value,
};
use aegisrange::experiment_verify::verify_experiment;
use aegisrange::hashing::experiment_stream_hash;
use aegisrange::jsonl::{JsonlLimits, Terminator};
use aegisrange::safe_path::DatasetRoot;
use aegisrange::store::Store;
use aegisrange::transform::{
    InputFrame, SourceEmptyLine, SourceRecord, execute_experiment_definition,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::{TempDir, tempdir};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next() as usize) % upper
        }
    }
}

fn string_pool(rng: &mut Rng) -> String {
    let pool = [
        "",
        "plain",
        "quote\"slash\\",
        "tilde~/slash",
        "control\u{0001}\n\t",
        "unicode-ñ-漢-😀",
        "line\rreturn",
        "longer-value-abcdef",
    ];
    pool[rng.range(pool.len())].to_owned()
}

fn random_json(rng: &mut Rng, depth: usize) -> JsonValue {
    let leaf_limit = if depth >= 4 { 5 } else { 8 };
    match rng.range(leaf_limit) {
        0 => JsonValue::Null,
        1 => JsonValue::Bool(rng.range(2) == 0),
        2 => JsonValue::Number(JsonNumber::Unsigned(rng.next() % 10_000)),
        3 => {
            let magnitude = (rng.next() % 50_000) as i64 + 1;
            JsonValue::Number(JsonNumber::Signed(-magnitude))
        }
        4 => {
            let values = [0.0_f64, -0.0, 0.1, -1.5, 1.0e20];
            let value = values[rng.range(values.len())];
            JsonValue::Number(JsonNumber::Float {
                bits: value.to_bits(),
            })
        }
        5 | 6 => JsonValue::String(string_pool(rng)),
        7 => {
            let length = rng.range(4);
            JsonValue::Array((0..length).map(|_| random_json(rng, depth + 1)).collect())
        }
        _ => {
            let length = rng.range(4);
            let mut object = BTreeMap::new();
            for index in 0..length {
                let key = format!("{}{index}", string_pool(rng));
                object.insert(key, random_json(rng, depth + 1));
            }
            JsonValue::Object(object)
        }
    }
}

fn rng_frames(seed: u64, variant: usize) -> Vec<InputFrame> {
    let mut frames = Vec::new();
    let mut line = 1u64;
    let push_empty = |frames: &mut Vec<InputFrame>, line: &mut u64, crlf: bool| {
        let terminator = if crlf {
            Terminator::CrLf
        } else {
            Terminator::Lf
        };
        frames.push(InputFrame::EmptyLine(
            SourceEmptyLine::new(*line, terminator).expect("empty line"),
        ));
        *line += 1;
    };
    let push_record =
        |frames: &mut Vec<InputFrame>, line: &mut u64, index: u64, terminator: Terminator| {
            let payload = format!(
            "{{\"id\":{index},\"text\":\"abcdef\",\"ts\":\"2024-01-01T00:00:00Z\",\"value\":{}}}",
            index + seed % 7
        )
        .into_bytes();
            frames.push(InputFrame::Record(
                SourceRecord::new(index, *line, payload, terminator).expect("record"),
            ));
            *line += 1;
        };
    match variant % 4 {
        0 => {
            for index in 0..4 {
                push_record(&mut frames, &mut line, index, Terminator::Lf);
            }
        }
        1 => {
            push_empty(&mut frames, &mut line, true);
            for index in 0..4 {
                if index == 2 {
                    push_empty(&mut frames, &mut line, false);
                }
                let terminator = if index % 2 == 0 {
                    Terminator::Lf
                } else {
                    Terminator::CrLf
                };
                push_record(&mut frames, &mut line, index, terminator);
            }
        }
        2 => {
            push_empty(&mut frames, &mut line, false);
            for index in 0..4 {
                let terminator = if index == 3 {
                    Terminator::None
                } else {
                    Terminator::CrLf
                };
                push_record(&mut frames, &mut line, index, terminator);
            }
        }
        _ => {
            for index in 0..4 {
                if index > 0 {
                    push_empty(&mut frames, &mut line, index % 2 == 0);
                }
                let terminator = if index == 3 {
                    Terminator::None
                } else {
                    Terminator::Lf
                };
                push_record(&mut frames, &mut line, index, terminator);
            }
        }
    }
    frames
}

fn definition_json(transformations: &str) -> String {
    format!(
        r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Hardening","seed":42,"source":{{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":{transformations}}}"#
    )
}

fn raw_frame_bytes(frames: &[InputFrame]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for frame in frames {
        match frame {
            InputFrame::Record(record) => {
                bytes.extend_from_slice(record.payload());
                bytes.extend_from_slice(record.terminator().as_bytes());
            }
            InputFrame::EmptyLine(empty) => {
                bytes.extend_from_slice(empty.terminator().as_bytes());
            }
        }
    }
    bytes
}

#[test]
fn property_canonical_json_roundtrip_is_idempotent_and_deterministic() {
    let mut rng = Rng(0x5eed_1234_abcd_9876);
    for _ in 0..250 {
        let value = random_json(&mut rng, 0);
        let canonical = canonicalize_json_value(&value).expect("canonical");
        let reparsed = parse_json_value(&canonical).expect("reparse canonical");
        assert_eq!(reparsed, value);
        let canonical_again = canonicalize_json_value(&reparsed).expect("canonical again");
        assert_eq!(canonical, canonical_again);
        assert!(!canonical.ends_with(b"\n"));
    }
}

#[test]
fn property_generated_transformations_are_deterministic_and_preserve_invariants() {
    let transformations = [
        r#"{"id":"O-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/value","value":"masked"}"#,
        r#"{"id":"O-2","op":"add_field","selector":{"kind":"all"},"pointer":"/extra","value":true}"#,
        r#"{"id":"O-3","op":"truncate_string","selector":{"kind":"all"},"pointer":"/text","max_bytes":3}"#,
        r#"{"id":"O-4","op":"rename_field","selector":{"kind":"all"},"from":"/text","to":"/txt"}"#,
        r#"{"id":"O-5","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":1000}"#,
        r#"{"id":"O-6","op":"duplicate_record","selector":{"kind":"indices","indices":[1]}}"#,
        r#"{"id":"O-7","op":"drop_record","selector":{"kind":"indices","indices":[3]}}"#,
        r#"{"id":"O-8","op":"reorder_records","order":[1,0]}"#,
    ];
    let spool_dir = tempdir().expect("spool dir");
    for case in 0..36 {
        let frames = rng_frames(case as u64, case);
        let input_empty_count = frames
            .iter()
            .filter(|frame| matches!(frame, InputFrame::EmptyLine(_)))
            .count() as u64;
        let raw = raw_frame_bytes(&frames);
        let baseline = parse_experiment_definition(definition_json("[]").as_bytes())
            .expect("baseline definition");
        let mut output = Vec::new();
        let report = execute_experiment_definition(
            &baseline,
            frames.clone().into_iter().map(Ok),
            spool_dir.path(),
            &mut output,
        )
        .expect("baseline pipeline");
        assert_eq!(output, raw, "baseline bytes must match original frames");
        assert_eq!(report.initial.byte_count, raw.len() as u64);
        assert_eq!(report.initial.stream_hash, experiment_stream_hash(&raw));
        assert_eq!(report.output, report.initial);
        assert_eq!(report.initial.empty_line_count, input_empty_count);

        let mut selected = Vec::new();
        for (index, transformation) in transformations.into_iter().enumerate() {
            if (case + index) % 3 != 0 || selected.is_empty() {
                selected.push(transformation);
            }
        }
        let selected_json = format!("[{}]", selected.join(","));
        let definition = parse_experiment_definition(definition_json(&selected_json).as_bytes())
            .expect("generated definition");
        let mut first_output = Vec::new();
        let first = execute_experiment_definition(
            &definition,
            frames.clone().into_iter().map(Ok),
            spool_dir.path(),
            &mut first_output,
        )
        .expect("first execution");
        let mut second_output = Vec::new();
        let second = execute_experiment_definition(
            &definition,
            frames.into_iter().map(Ok),
            spool_dir.path(),
            &mut second_output,
        )
        .expect("second execution");
        assert_eq!(first_output, second_output);
        assert_eq!(first, second);
        assert_eq!(first.initial.stream_hash, experiment_stream_hash(&raw));
        assert_eq!(first.output.byte_count, first_output.len() as u64);
        assert_eq!(
            first.output.stream_hash,
            experiment_stream_hash(&first_output)
        );
        assert_eq!(
            first.output.empty_line_count,
            first.initial.empty_line_count
        );
        assert_eq!(first.initial.empty_line_count, input_empty_count);
        for pair in first.steps.windows(2) {
            assert_eq!(pair[0].after_stream_hash, pair[1].before_stream_hash);
        }
        if let Some(last) = first.steps.last() {
            assert_eq!(last.after_stream_hash, first.output.stream_hash);
        }
        // Running again must leave no spool files behind.
        let leftover = fs::read_dir(spool_dir.path())
            .expect("read spool dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains("aegis-spool"))
            .count();
        assert_eq!(leftover, 0, "spool files remain for case {case}");
    }
}

#[test]
fn adversarial_parsers_reject_malformed_inputs_and_manifest_mutations_do_not_panic() {
    let invalid_json: &[&[u8]] = &[
        b"",
        b" ",
        b"{",
        b"[1,]",
        b"{\"a\":1} trailing",
        b"\xEF\xBB\xBF{}",
        b"\xFF",
        b"{\"a\":1,\"a\":2}",
        b"{\"a\":{\"b\":1,\"b\":2}}",
        b"18446744073709551616",
        b"-9223372036854775809",
        b"1e999",
        b"1e-999",
        b"01",
        b"\"\\uD800\"",
        b"\"control\x01\"",
    ];
    for bytes in invalid_json {
        assert!(
            parse_json_value(bytes).is_err(),
            "malformed JSON accepted: {bytes:?}"
        );
    }
    let depth127 = format!("{}1{}", "[".repeat(127), "]".repeat(127));
    assert!(parse_json_value(depth127.as_bytes()).is_ok());
    let depth128 = format!("{}1{}", "[".repeat(128), "]".repeat(128));
    assert!(parse_json_value(depth128.as_bytes()).is_err());

    let (dir, store, id) = setup_store(b"{\"s\":\"x\"}\n");
    let definition = dir.path().join("definition.json");
    fs::write(
        &definition,
        definition_json(
            r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"y"}]"#,
        )
        .replace("ing_0123456789abcdef0123456789abcdef", &id),
    )
    .expect("definition");
    let output = dir.path().join("output.jsonl");
    let manifest = dir.path().join("manifest.json");
    run_experiment(&definition, &store, &output, &manifest).expect("run");
    let original = fs::read(&manifest).expect("manifest");
    let output_before = fs::read(&output).expect("output before");
    let mut rng = Rng(0xdead_beef_1234_5678);
    let manifest_work = dir.path().join("mutated-manifest.json");
    let mut cases: Vec<Vec<u8>> = Vec::new();
    for length in [
        0,
        1,
        original.len() / 4,
        original.len() / 2,
        original.len() - 1,
    ] {
        cases.push(original[..length].to_vec());
    }
    for _ in 0..40 {
        let mut mutated = original.clone();
        let index = rng.range(mutated.len());
        *mutated.get_mut(index).expect("mutation index") ^= 1u8 << (rng.range(8) as u8);
        cases.push(mutated);
    }
    for mutated in cases {
        fs::write(&manifest_work, &mutated).expect("write mutated manifest");
        match verify_experiment(&manifest_work, &output, None) {
            Ok(report) => {
                if report.verified {
                    assert_eq!(report.canonical_format, Some(false));
                }
            }
            Err(error) => {
                assert_eq!(error.exit_code(), 29, "unexpected mutation error: {error}");
            }
        }
    }
    assert_eq!(fs::read(&output).expect("output after"), output_before);

    // FIFO store paths are rejected before SQLite open by verify/run/compare.
    let fifo = dir.path().join("store.fifo");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo");
    assert!(status.success());
    let verify_error =
        verify_experiment(&manifest, &output, Some(&fifo)).expect_err("fifo verify rejected");
    assert_eq!(verify_error.exit_code(), 3);
    let run_error = run_experiment(
        &definition,
        &fifo,
        &dir.path().join("fifo-out.jsonl"),
        &dir.path().join("fifo-manifest.json"),
    )
    .expect_err("fifo run rejected");
    assert_eq!(run_error.exit_code(), 3);
    let compare_error = compare_experiment(&fifo, &manifest).expect_err("fifo compare rejected");
    assert_eq!(compare_error.exit_code(), 3);
    for special in [Path::new("/dev/null"), dir.path()] {
        let error =
            verify_experiment(&manifest, &output, Some(special)).expect_err("special store path");
        assert_eq!(error.exit_code(), 3);
    }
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

#[test]
fn run_over_duplicate_limit_fails_closed_without_targets_or_temporary_residue() {
    let (dir, store, id) = setup_store(b"{\"v\":0}\n{\"v\":1}\n{\"v\":2}\n");
    let definition = dir.path().join("limit-definition.json");
    fs::write(
        &definition,
        format!(
            r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Limit test","seed":1,"source":{{"ingestion_id":"{id}"}},"limits":{{"max_output_bytes":1048576,"max_output_records":5,"max_output_record_bytes":1048576}},"transformations":[{{"id":"D-1","op":"duplicate_record","selector":{{"kind":"all"}}}}]}}"#
        ),
    )
    .expect("definition");
    let output = dir.path().join("out.jsonl");
    let manifest = dir.path().join("manifest.json");
    let store_before = fs::read(&store).expect("store before");
    let error = run_experiment(&definition, &store, &output, &manifest)
        .expect_err("duplicate amplification must exceed limit");
    assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
    assert_eq!(error.exit_code(), 28);
    assert!(!output.exists());
    assert!(!manifest.exists());
    assert_eq!(fs::read(&store).expect("store after"), store_before);
    for entry in fs::read_dir(dir.path()).expect("read dir") {
        let name = entry
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        assert!(
            !name.contains(".aegis-tmp") && !name.contains("aegis-spool"),
            "temporary residue remains: {name}"
        );
    }
}

#[test]
fn canonical_definition_expansion_over_cap_is_rejected_consistently() {
    let numbers = vec!["1e3"; 15_000].join(",");
    let definition = format!(
        r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Canonical expansion","seed":0,"source":{{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":[{{"id":"T-1","op":"replace_value","selector":{{"kind":"all"}},"pointer":"/x","value":[{numbers}]}}]}}"#
    );
    assert!(definition.len() <= aegisrange::experiment_contract::MAX_EXPERIMENT_DEFINITION_BYTES);
    let error = parse_experiment_definition(definition.as_bytes())
        .expect_err("canonical expansion must exceed cap");
    assert_eq!(error.code(), "EXPERIMENT_BODY_TOO_LARGE");
    assert_eq!(error.exit_code(), 27);
}

#[test]
fn definition_reader_rejects_fifo_without_blocking() {
    let dir = tempdir().expect("tempdir");
    let fifo = dir.path().join("definition.fifo");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo");
    assert!(status.success());
    let error = aegisrange::experiment_contract::validate_experiment_file(&fifo)
        .expect_err("FIFO definition must be rejected");
    assert_eq!(error.exit_code(), 3, "{error}");
}

#[test]
fn derived_writer_rejects_raw_line_break_payloads() {
    use aegisrange::experiment_contract::ExperimentLimits;
    use aegisrange::transform::DerivedWriter;
    let limits = ExperimentLimits {
        max_output_bytes: 1024,
        max_output_records: 10,
        max_output_record_bytes: 64,
    };
    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(&mut output, limits);
    let error = writer
        .write_record(b"{\"a\":\"bad\nline\"}", Terminator::Lf)
        .expect_err("raw LF payload rejected");
    assert_eq!(error.code(), "TRANSFORM_FRAME_INVALID");
    let poisoned = writer
        .write_record(b"{}", Terminator::Lf)
        .expect_err("writer poisons after payload error");
    assert_eq!(poisoned.code(), "TRANSFORM_WRITER_STATE");
    assert!(output.is_empty());

    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(&mut output, limits);
    let error = writer
        .write_record(b"{\"a\":\"bad\rline\"}", Terminator::Lf)
        .expect_err("raw CR payload rejected");
    assert_eq!(error.code(), "TRANSFORM_FRAME_INVALID");
    assert!(output.is_empty());
}

#[test]
fn runtime_pointer_errors_escape_control_characters() {
    let definition = parse_experiment_definition(
        definition_json(
            r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/missing\u0001/x"}]"#,
        )
        .as_bytes(),
    )
    .expect("definition with control character pointer");
    let frame = InputFrame::Record(
        SourceRecord::new(0, 1, b"{}".to_vec(), Terminator::Lf).expect("record"),
    );
    let dir = tempdir().expect("tempdir");
    let mut output = Vec::new();
    let error = execute_experiment_definition(
        &definition,
        vec![frame].into_iter().map(Ok),
        dir.path(),
        &mut output,
    )
    .expect_err("missing target");
    let rendered = error.to_string();
    assert!(!rendered.contains('\u{0001}'), "{rendered:?}");
    assert!(rendered.contains("\\u{1}"), "{rendered:?}");
    assert!(output.is_empty());
}
