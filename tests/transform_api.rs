use aegisrange::experiment_contract::{
    ExperimentLimits, Selector, canonicalize_json_value, parse_json_value,
};
use aegisrange::hashing::{ExperimentStreamHasher, experiment_stream_hash};
use aegisrange::jsonl::Terminator;
use aegisrange::replay::ReplayRecord;
use aegisrange::transform::{
    DerivedWriter, InputFrame, OutputLimitKind, SourceEmptyLine, SourceRecord, TransformError,
    resolve_selector,
};
use std::fs;
use std::io::{self, Write};

fn limits() -> ExperimentLimits {
    ExperimentLimits {
        max_output_bytes: 1_048_576,
        max_output_records: 100_000,
        max_output_record_bytes: 1_048_576,
    }
}

fn record(index: u64, line: u64, payload: &[u8], terminator: Terminator) -> InputFrame {
    InputFrame::Record(
        SourceRecord::new(index, line, payload.to_vec(), terminator).expect("source record"),
    )
}

fn empty(line: u64, terminator: Terminator) -> InputFrame {
    InputFrame::EmptyLine(SourceEmptyLine::new(line, terminator).expect("empty line"))
}

fn assert_code(error: &TransformError, code: &str, exit: u8) {
    assert_eq!(error.code(), code, "{error}");
    assert_eq!(error.exit_code(), exit, "{error}");
}

#[test]
fn input_frame_keeps_record_and_empty_line_distinct_and_preserves_exact_bytes() {
    let payload = r#"{"a":1, "b":"á"}"#.as_bytes().to_vec();
    let source = SourceRecord::new(0, 1, payload.clone(), Terminator::CrLf).expect("record");
    assert_eq!(source.record_index(), 0);
    assert_eq!(source.line_number(), 1);
    assert_eq!(source.payload(), payload.as_slice());
    assert_eq!(source.terminator(), Terminator::CrLf);
    assert_eq!(
        source.payload_hash(),
        aegisrange::hashing::payload_hash(&payload)
    );
    assert_eq!(
        source.record_hash(),
        aegisrange::hashing::record_hash(&payload, Terminator::CrLf)
    );

    let record = ReplayRecord {
        record_index: Some(0),
        line_number: 1,
        payload: payload.clone(),
        terminator: Terminator::None,
    };
    let frame = InputFrame::from_replay_record(record).expect("record frame");
    match frame {
        InputFrame::Record(record) => {
            assert_eq!(record.payload(), payload.as_slice());
            assert_eq!(record.terminator(), Terminator::None);
        }
        InputFrame::EmptyLine(_) => panic!("record must not become an empty line"),
    }

    let empty_replay = ReplayRecord {
        record_index: None,
        line_number: 2,
        payload: Vec::new(),
        terminator: Terminator::Lf,
    };
    let frame = InputFrame::from_replay_record(empty_replay).expect("empty frame");
    match frame {
        InputFrame::EmptyLine(empty) => {
            assert_eq!(empty.line_number(), 2);
            assert_eq!(empty.terminator(), Terminator::Lf);
        }
        InputFrame::Record(_) => panic!("empty line must not become a record"),
    }

    // Empty lines never accept NONE; records never accept empty payload; line 0 rejected.
    assert!(SourceEmptyLine::new(1, Terminator::None).is_err());
    assert!(SourceEmptyLine::new(0, Terminator::Lf).is_err());
    assert!(SourceRecord::new(0, 1, Vec::new(), Terminator::Lf).is_err());
    assert!(SourceRecord::new(0, 0, b"{}".to_vec(), Terminator::Lf).is_err());
    assert!(SourceRecord::new(0, 1, b"a\nb".to_vec(), Terminator::Lf).is_err());
    assert!(SourceRecord::new(0, 1, b"a\rb".to_vec(), Terminator::Lf).is_err());

    let bad_record = ReplayRecord {
        record_index: Some(0),
        line_number: 1,
        payload: Vec::new(),
        terminator: Terminator::Lf,
    };
    assert_eq!(
        InputFrame::from_replay_record(bad_record)
            .expect_err("empty record rejected")
            .code(),
        "TRANSFORM_FRAME_INVALID"
    );
    let bad_empty = ReplayRecord {
        record_index: None,
        line_number: 1,
        payload: b"payload".to_vec(),
        terminator: Terminator::Lf,
    };
    assert_eq!(
        InputFrame::from_replay_record(bad_empty)
            .expect_err("payload empty line rejected")
            .code(),
        "TRANSFORM_FRAME_INVALID"
    );
    let bad_empty_none = ReplayRecord {
        record_index: None,
        line_number: 1,
        payload: Vec::new(),
        terminator: Terminator::None,
    };
    assert_eq!(
        InputFrame::from_replay_record(bad_empty_none)
            .expect_err("NONE empty line rejected")
            .code(),
        "TRANSFORM_FRAME_INVALID"
    );
}

#[test]
fn selector_resolution_is_deterministic_ordered_and_fail_closed() {
    assert_eq!(
        resolve_selector(&Selector::All, 4, 42, 0).expect("all"),
        vec![0, 1, 2, 3]
    );
    let error = resolve_selector(&Selector::All, 0, 42, 0).expect_err("empty all");
    assert_code(&error, "TRANSFORM_TARGET_MISSING", 28);

    let indices = Selector::Indices(vec![0, 2, 4]);
    assert_eq!(
        resolve_selector(&indices, 5, 42, 0).expect("indices"),
        vec![0, 2, 4]
    );
    let error =
        resolve_selector(&Selector::Indices(vec![5]), 5, 42, 0).expect_err("out of range index");
    assert_code(&error, "TRANSFORM_TARGET_MISSING", 28);
    let error =
        resolve_selector(&Selector::Indices(Vec::new()), 5, 42, 0).expect_err("empty indices");
    assert_code(&error, "TRANSFORM_SELECTOR_INVALID", 28);
    let error =
        resolve_selector(&Selector::Indices(vec![2, 1]), 5, 42, 0).expect_err("descending indices");
    assert_code(&error, "TRANSFORM_SELECTOR_INVALID", 28);

    let sample = Selector::Sample { count: 3 };
    // Independently derived golden vectors with the versioned selector domain.
    assert_eq!(
        resolve_selector(&sample, 8, 42, 0).expect("sample"),
        vec![1, 3, 5]
    );
    assert_eq!(
        resolve_selector(&sample, 8, 7, 0).expect("different seed"),
        vec![3, 4, 7]
    );
    assert_eq!(
        resolve_selector(&sample, 8, 42, 1).expect("different step"),
        vec![1, 2, 5]
    );
    assert_eq!(
        resolve_selector(&Selector::Sample { count: 2 }, 4, u64::MAX, 0).expect("boundary seed"),
        vec![0, 3]
    );
    assert_eq!(
        resolve_selector(&sample, 8, 42, 0).expect("repeat"),
        resolve_selector(&sample, 8, 42, 0).expect("repeat2")
    );
    assert_eq!(
        resolve_selector(&Selector::Sample { count: 8 }, 8, 42, 0).expect("all sample"),
        vec![0, 1, 2, 3, 4, 5, 6, 7]
    );
    let error =
        resolve_selector(&Selector::Sample { count: 0 }, 8, 42, 0).expect_err("zero sample");
    assert_code(&error, "TRANSFORM_SELECTOR_INVALID", 28);
    let error =
        resolve_selector(&Selector::Sample { count: 9 }, 8, 42, 0).expect_err("sample too large");
    assert_code(&error, "TRANSFORM_TARGET_MISSING", 28);
}

#[test]
fn stream_hash_golden_vectors_are_stable() {
    assert_eq!(
        experiment_stream_hash(&[]),
        "blake3:bc8e6fc57202a43583b3382ef7a19bd249f43a974eb2bf672403a1b03c7d9923"
    );
    assert_eq!(
        experiment_stream_hash(b"{\"a\":1}\n"),
        "blake3:044c5efc54836fce77d281003def8c5f8a2f5320399f894921cd18aee204bb70"
    );
    let mut hasher = ExperimentStreamHasher::new();
    hasher.update(b"{\"a\":1}");
    hasher.update(b"\n");
    assert_eq!(
        hasher.finalize(),
        "blake3:044c5efc54836fce77d281003def8c5f8a2f5320399f894921cd18aee204bb70"
    );
}

#[test]
fn writer_preserves_framing_and_does_not_add_a_trailing_newline() {
    let frames = vec![
        record(0, 1, b"{ \"b\" : 2, \"a\" : 1 }", Terminator::Lf),
        empty(2, Terminator::CrLf),
        record(1, 3, "{\"unicode\":\"漢字\"}".as_bytes(), Terminator::CrLf),
        record(2, 4, b"{\"final\":true}", Terminator::None),
    ];
    let expected = b"{ \"b\" : 2, \"a\" : 1 }\n\r\n{\"unicode\":\"\xE6\xBC\xA2\xE5\xAD\x97\"}\r\n{\"final\":true}";
    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(&mut output, limits());
    for frame in &frames {
        writer.write_input_frame(frame).expect("write frame");
    }
    let stats = writer.finish().expect("finish");
    assert_eq!(output, expected);
    assert!(!output.ends_with(b"\n"));
    assert_eq!(stats.byte_count, expected.len() as u64);
    assert_eq!(stats.record_count, 3);
    assert_eq!(stats.empty_line_count, 1);
    assert_eq!(stats.stream_hash, experiment_stream_hash(expected));

    let mut empty_output = Vec::new();
    let writer = DerivedWriter::new(&mut empty_output, limits());
    let stats = writer.finish().expect("empty finish");
    assert!(empty_output.is_empty());
    assert_eq!(stats.byte_count, 0);
    assert_eq!(stats.record_count, 0);
    assert_eq!(stats.empty_line_count, 0);
    assert_eq!(stats.stream_hash, experiment_stream_hash(&[]));

    let mut single = Vec::new();
    let mut writer = DerivedWriter::new(&mut single, limits());
    writer
        .write_record(b"{\"x\":1}", Terminator::None)
        .expect("single NONE record");
    let stats = writer.finish().expect("finish single");
    assert_eq!(single, b"{\"x\":1}");
    assert_eq!(stats.byte_count, 7);
    assert_eq!(stats.record_count, 1);
    assert_eq!(stats.empty_line_count, 0);
}

#[test]
fn writer_rejects_invalid_framing_and_poisons_failed_state() {
    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(&mut output, limits());
    writer
        .write_record(b"{}", Terminator::None)
        .expect("write NONE");
    let committed = writer.stats().expect("stats before error");
    assert_eq!(committed.byte_count, 2);
    let error = writer
        .write_record(b"{}", Terminator::Lf)
        .expect_err("frame after NONE");
    assert_code(&error, "TRANSFORM_FRAME_INVALID", 28);
    let error = writer
        .stats()
        .expect_err("stats unavailable after writer error");
    assert_code(&error, "TRANSFORM_WRITER_STATE", 28);
    let error = writer
        .write_empty_line(Terminator::Lf)
        .expect_err("writer failed");
    assert_code(&error, "TRANSFORM_WRITER_STATE", 28);
    assert_code(
        &writer.finish().expect_err("finish failed"),
        "TRANSFORM_WRITER_STATE",
        28,
    );
    assert_eq!(output, b"{}");

    let mut writer_with_empty = DerivedWriter::new(Vec::new(), limits());
    writer_with_empty
        .write_record(b"{}", Terminator::None)
        .expect("NONE");
    let error = writer_with_empty
        .write_empty_line(Terminator::Lf)
        .expect_err("empty after NONE");
    assert_code(&error, "TRANSFORM_FRAME_INVALID", 28);

    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(&mut output, limits());
    let error = writer
        .write_record(b"", Terminator::Lf)
        .expect_err("empty payload");
    assert_code(&error, "TRANSFORM_FRAME_INVALID", 28);
    assert!(output.is_empty());

    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(&mut output, limits());
    let error = writer
        .write_empty_line(Terminator::None)
        .expect_err("NONE empty line");
    assert_code(&error, "TRANSFORM_FRAME_INVALID", 28);
    assert!(output.is_empty());
}

#[test]
fn writer_enforces_limits_before_writing_offending_frame() {
    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(
        &mut output,
        ExperimentLimits {
            max_output_record_bytes: 2,
            max_output_records: 10,
            max_output_bytes: 100,
        },
    );
    writer
        .write_record(b"ab", Terminator::CrLf)
        .expect("record payload exactly at record limit; CRLF excluded");
    let error = writer
        .write_record(b"abc", Terminator::Lf)
        .expect_err("record bytes over limit");
    assert_code(&error, "TRANSFORM_OUTPUT_LIMIT", 28);
    assert_eq!(
        error.output_limit_kind(),
        Some(OutputLimitKind::MaxOutputRecordBytes)
    );
    assert_eq!(error.output_limit_limit(), Some(2));
    assert_eq!(error.output_limit_attempted(), Some(3));
    assert_eq!(output, b"ab\r\n");

    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(
        &mut output,
        ExperimentLimits {
            max_output_record_bytes: 100,
            max_output_records: 1,
            max_output_bytes: 100,
        },
    );
    writer
        .write_record(b"a", Terminator::Lf)
        .expect("first record");
    let error = writer
        .write_record(b"b", Terminator::Lf)
        .expect_err("records over limit");
    assert_code(&error, "TRANSFORM_OUTPUT_LIMIT", 28);
    assert_eq!(
        error.output_limit_kind(),
        Some(OutputLimitKind::MaxOutputRecords)
    );
    assert_eq!(error.output_limit_attempted(), Some(2));
    assert_eq!(output, b"a\n");

    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(
        &mut output,
        ExperimentLimits {
            max_output_record_bytes: 100,
            max_output_records: 100,
            max_output_bytes: 4,
        },
    );
    writer
        .write_record(b"ab", Terminator::CrLf)
        .expect("exact byte limit");
    let error = writer
        .write_empty_line(Terminator::Lf)
        .expect_err("bytes over limit");
    assert_code(&error, "TRANSFORM_OUTPUT_LIMIT", 28);
    assert_eq!(
        error.output_limit_kind(),
        Some(OutputLimitKind::MaxOutputBytes)
    );
    assert_eq!(error.output_limit_limit(), Some(4));
    assert_eq!(error.output_limit_attempted(), Some(5));
    assert_eq!(output, b"ab\r\n");

    let mut output = Vec::new();
    let mut writer = DerivedWriter::new(
        &mut output,
        ExperimentLimits {
            max_output_record_bytes: 100,
            max_output_records: 100,
            max_output_bytes: 1,
        },
    );
    writer
        .write_empty_line(Terminator::Lf)
        .expect("one byte empty line");
    let error = writer
        .write_empty_line(Terminator::Lf)
        .expect_err("empty line over byte limit");
    assert_code(&error, "TRANSFORM_OUTPUT_LIMIT", 28);
    assert_eq!(output, b"\n");
}

struct FailingWriter {
    kind: io::ErrorKind,
    allow: usize,
}

impl Write for FailingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.allow == 0 {
            return Err(io::Error::new(self.kind, "simulated write failure"));
        }
        let accepted = self.allow.min(buf.len());
        self.allow -= accepted;
        Ok(accepted)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.allow == 0 {
            return Err(io::Error::new(self.kind, "simulated flush failure"));
        }
        Ok(())
    }
}

#[test]
fn writer_propagates_write_errors_partial_writes_and_broken_pipe() {
    let mut writer = DerivedWriter::new(
        FailingWriter {
            kind: io::ErrorKind::BrokenPipe,
            allow: 0,
        },
        limits(),
    );
    let error = writer
        .write_record(b"{}", Terminator::Lf)
        .expect_err("broken pipe");
    assert_code(&error, "OUTPUT_IO_ERROR", 3);
    assert_eq!(error.write_error_kind(), Some(io::ErrorKind::BrokenPipe));
    assert_code(
        &writer.finish().expect_err("failed finish"),
        "TRANSFORM_WRITER_STATE",
        28,
    );

    let mut writer = DerivedWriter::new(
        FailingWriter {
            kind: io::ErrorKind::Other,
            allow: 1,
        },
        limits(),
    );
    let error = writer
        .write_record(b"abcd", Terminator::Lf)
        .expect_err("partial write then error");
    assert_code(&error, "OUTPUT_IO_ERROR", 3);
    assert_eq!(error.write_error_kind(), Some(io::ErrorKind::Other));
    assert_code(
        &writer
            .write_record(b"x", Terminator::Lf)
            .expect_err("poisoned writer"),
        "TRANSFORM_WRITER_STATE",
        28,
    );
}

#[cfg(unix)]
#[test]
fn writer_reports_dev_full_write_failure() {
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full");
    let mut writer = DerivedWriter::new(full, limits());
    let error = writer
        .write_record(b"{}", Terminator::Lf)
        .expect_err("dev full failure");
    assert_code(&error, "OUTPUT_IO_ERROR", 3);
}

struct CountingSink {
    bytes: u64,
    write_calls: u64,
}

impl Write for CountingSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.bytes += buf.len() as u64;
        self.write_calls += 1;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn writer_is_incremental_for_a_large_generated_stream() {
    let mut sink = CountingSink {
        bytes: 0,
        write_calls: 0,
    };
    let mut writer = DerivedWriter::new(
        &mut sink,
        ExperimentLimits {
            max_output_bytes: 2_000_000,
            max_output_records: 20_000,
            max_output_record_bytes: 64,
        },
    );
    for index in 0..15_000u64 {
        let payload = format!("{{\"i\":{index}}}");
        writer
            .write_record(payload.as_bytes(), Terminator::Lf)
            .expect("write generated record");
    }
    let stats = writer.finish().expect("finish large");
    assert_eq!(stats.record_count, 15_000);
    assert_eq!(stats.byte_count, sink.bytes);
    assert!(sink.write_calls >= 15_000);
    assert!(stats.stream_hash.starts_with("blake3:"));
    assert_eq!(stats.stream_hash.len(), 71);
}

#[test]
fn shared_canonical_json_codec_is_reusable_and_strict() {
    let value =
        parse_json_value(r#" { "b" : -0.0, "a" : 12345678901234567890, "u":"漢字" } "#.as_bytes())
            .expect("parse JSON value");
    let canonical = canonicalize_json_value(&value).expect("canonicalize");
    assert_eq!(
        String::from_utf8(canonical).expect("utf8"),
        r#"{"a":12345678901234567890,"b":-0.0,"u":"漢字"}"#
    );
    let error = parse_json_value(b"{").expect_err("syntax error");
    assert_eq!(error.exit_code(), 27);
    assert_eq!(error.code(), "EXPERIMENT_SYNTAX_ERROR");
    let error = parse_json_value(&[0xEF, 0xBB, 0xBF, b'{', b'}']).expect_err("BOM rejected");
    assert_eq!(error.code(), "EXPERIMENT_UTF8_INVALID");
}
