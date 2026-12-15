use aegisrange::ingest::{
    IngestError, IngestStatus, ParsedPayload, RecordIssueCode, ingest_bytes, interpret_payload,
};
use aegisrange::jsonl::{Frame, FrameError, JsonlLimits, JsonlReader, Terminator};
use aegisrange::validation::DocumentKind;
use serde_json::Value;
use std::io::{self, Cursor, Read};

const EVENT_MINIMAL: &str = include_str!("../fixtures/valid/event-minimal.json");

fn default_limits() -> JsonlLimits {
    JsonlLimits::default()
}

fn collect_frames(input: &[u8], limits: JsonlLimits) -> Result<Vec<Frame>, FrameError> {
    let mut reader = JsonlReader::new(Cursor::new(input), limits);
    let mut frames = Vec::new();
    while let Some(frame) = reader.next_frame()? {
        frames.push(frame);
    }
    Ok(frames)
}

#[test]
fn preserves_exact_payload_bytes_offsets_and_terminators() {
    let input = b"{\"a\":1,\"b\":2}\r\n\n{ \"b\": 2, \"a\": 1 }";
    let frames = collect_frames(input, default_limits()).expect("frames");

    assert_eq!(frames.len(), 3);
    let Frame::Record(first) = &frames[0] else {
        panic!("first frame must be a record");
    };
    assert_eq!(first.payload(), b"{\"a\":1,\"b\":2}");
    assert_eq!(first.payload_start(), 0);
    assert_eq!(first.payload_len(), 13);
    assert_eq!(first.payload_end(), 13);
    assert_eq!(first.terminator(), Terminator::CrLf);
    assert_eq!(first.terminator_len(), 2);
    assert_eq!(first.next_offset(), 15);
    assert_eq!(first.line_number(), 1);
    assert_eq!(first.record_index(), 0);
    assert_eq!(first.reader_sequence(), 0);

    let Frame::EmptyLine(empty) = &frames[1] else {
        panic!("second frame must be an empty line");
    };
    assert_eq!(empty.payload_start(), 15);
    assert_eq!(empty.next_offset(), 16);
    assert_eq!(empty.terminator(), Terminator::Lf);
    assert_eq!(empty.line_number(), 2);

    let Frame::Record(second) = &frames[2] else {
        panic!("third frame must be a record");
    };
    assert_eq!(second.payload(), b"{ \"b\": 2, \"a\": 1 }");
    assert_eq!(second.payload_start(), 16);
    assert_eq!(second.payload_len(), 18);
    assert_eq!(second.payload_end(), 34);
    assert_eq!(second.terminator(), Terminator::None);
    assert_eq!(second.terminator_len(), 0);
    assert_eq!(second.next_offset(), 34);
    assert_eq!(second.line_number(), 3);
    assert_eq!(second.record_index(), 1);
    assert_eq!(second.reader_sequence(), 1);

    // Same parsed value, different exact bytes: the reader never canonicalizes.
    let a: Value = serde_json::from_slice(first.payload()).expect("json");
    let b: Value = serde_json::from_slice(second.payload()).expect("json");
    assert_eq!(a, b);
    assert_ne!(first.payload(), second.payload());
}

#[test]
fn handles_lf_crlf_and_missing_final_terminator() {
    let input = b"a\nb\r\nc";
    let frames = collect_frames(input, default_limits()).expect("frames");
    let terms: Vec<_> = frames
        .iter()
        .map(|frame| match frame {
            Frame::Record(record) => (record.payload().to_vec(), record.terminator()),
            Frame::EmptyLine(_) => panic!("unexpected empty line"),
        })
        .collect();
    assert_eq!(
        terms,
        vec![
            (b"a".to_vec(), Terminator::Lf),
            (b"b".to_vec(), Terminator::CrLf),
            (b"c".to_vec(), Terminator::None),
        ]
    );
    let starts: Vec<_> = frames
        .iter()
        .map(|frame| match frame {
            Frame::Record(record) => (record.payload_start(), record.next_offset()),
            Frame::EmptyLine(_) => unreachable!(),
        })
        .collect();
    assert_eq!(starts, vec![(0, 2), (2, 5), (5, 6)]);
}

#[test]
fn counts_consecutive_empty_lines_with_offsets_and_keeps_them_out_of_records() {
    let input = b"\n\r\n\n{\"ok\":true}\n";
    let frames = collect_frames(input, default_limits()).expect("frames");
    assert_eq!(frames.len(), 4);

    let empties: Vec<_> = frames
        .iter()
        .filter_map(|frame| match frame {
            Frame::EmptyLine(empty) => Some((
                empty.payload_start(),
                empty.next_offset(),
                empty.terminator(),
                empty.line_number(),
            )),
            Frame::Record(_) => None,
        })
        .collect();
    assert_eq!(
        empties,
        vec![
            (0, 1, Terminator::Lf, 1),
            (1, 3, Terminator::CrLf, 2),
            (3, 4, Terminator::Lf, 3),
        ]
    );

    let Frame::Record(record) = &frames[3] else {
        panic!("last frame must be a record");
    };
    assert_eq!(record.payload(), b"{\"ok\":true}");
    assert_eq!(record.payload_start(), 4);
    assert_eq!(record.line_number(), 4);
    assert_eq!(record.record_index(), 0);

    let report = ingest_bytes(input, default_limits()).expect("report");
    assert_eq!(report.status, IngestStatus::Complete);
    assert_eq!(report.records_found, 1);
    assert_eq!(report.records_valid, 1);
    assert_eq!(report.empty_lines, 3);
    assert_eq!(report.bytes_processed, input.len() as u64);
}

#[test]
fn empty_file_is_complete_with_zero_records() {
    let report = ingest_bytes(b"", default_limits()).expect("empty file");
    assert_eq!(report.status, IngestStatus::Complete);
    assert_eq!(report.records_found, 0);
    assert_eq!(report.records_valid, 0);
    assert_eq!(report.records_invalid, 0);
    assert_eq!(report.empty_lines, 0);
    assert_eq!(report.bytes_processed, 0);
    assert!(report.issues.is_empty());
    assert!(
        collect_frames(b"", default_limits())
            .expect("frames")
            .is_empty()
    );
}

#[test]
fn isolated_cr_is_payload_not_terminator() {
    let frames = collect_frames(b"{\"a\":1}\r", default_limits()).expect("frames");
    let Frame::Record(record) = &frames[0] else {
        panic!("record");
    };
    assert_eq!(record.payload(), b"{\"a\":1}\r");
    assert_eq!(record.terminator(), Terminator::None);
    assert_eq!(record.next_offset(), 8);

    let cr_only = collect_frames(b"\r", default_limits()).expect("frames");
    let Frame::Record(record) = &cr_only[0] else {
        panic!("cr-only line must be a record");
    };
    assert_eq!(record.payload(), b"\r");
    assert_eq!(record.terminator(), Terminator::None);
    assert_eq!(
        interpret_payload(record.payload())
            .expect_err("CR is not JSON")
            .code,
        RecordIssueCode::RecordJsonInvalid
    );
}

#[test]
fn record_limit_is_exact_and_crlf_does_not_count_as_payload() {
    let limits = JsonlLimits {
        max_record_bytes: 4,
        ..default_limits()
    };
    assert!(collect_frames(b"abcd\r\n", limits).is_ok());
    let err = collect_frames(b"abcde\n", limits).expect_err("too large");
    assert!(matches!(
        err,
        FrameError::RecordTooLarge {
            offset: 0,
            limit: 4,
            line_number: 1,
            record_index: 0,
            ..
        }
    ));
}

#[test]
fn record_too_large_becomes_a_visible_issue() {
    let limits = JsonlLimits {
        max_record_bytes: 4,
        ..default_limits()
    };
    let report = ingest_bytes(b"123456\n", limits).expect("report");
    assert_eq!(report.status, IngestStatus::Failed);
    assert_eq!(report.records_found, 1);
    assert_eq!(report.records_invalid, 1);
    assert_eq!(report.records_valid, 0);
    assert_eq!(report.bytes_processed, 0);
    assert_eq!(report.issues.len(), 1);
    let issue = &report.issues[0];
    assert_eq!(issue.code, RecordIssueCode::RecordTooLarge);
    assert_eq!(issue.record_index, 0);
    assert_eq!(issue.line_number, 1);
    assert_eq!(issue.payload_start, 0);
    assert_eq!(issue.terminator, None);
    assert_eq!(issue.next_offset, None);
}

#[test]
fn dataset_size_limit_is_fatal_and_exact_at_boundary() {
    let input = b"{\"a\":1}\n";
    let exact = JsonlLimits {
        max_file_bytes: input.len() as u64,
        ..default_limits()
    };
    assert_eq!(
        ingest_bytes(input, exact).expect("exact limit").status,
        IngestStatus::Complete
    );

    let smaller = JsonlLimits {
        max_file_bytes: input.len() as u64 - 1,
        ..default_limits()
    };
    let err = ingest_bytes(input, smaller).expect_err("over file limit");
    assert_eq!(err.code(), "DATASET_TOO_LARGE");

    // The limit is checked even when the oversized byte is only a terminator.
    let almost = JsonlLimits {
        max_file_bytes: 7,
        ..default_limits()
    };
    assert_eq!(
        ingest_bytes(b"1234567\n", almost)
            .expect_err("terminator exceeds")
            .code(),
        "DATASET_TOO_LARGE"
    );
}

#[test]
fn record_count_limit_is_checked_and_empty_lines_do_not_count() {
    let input = b"\n{\"n\":1}\n{\"n\":2}\n";
    let two = JsonlLimits {
        max_records: 2,
        ..default_limits()
    };
    let report = ingest_bytes(input, two).expect("two records allowed");
    assert_eq!(report.records_found, 2);
    assert_eq!(report.empty_lines, 1);

    let one = JsonlLimits {
        max_records: 1,
        ..default_limits()
    };
    let err = ingest_bytes(input, one).expect_err("third record exceeds");
    assert_eq!(err.code(), "DATASET_TOO_MANY_RECORDS");
}

#[test]
fn partial_reads_produce_identical_frames() {
    struct OneByteAtATime<'a>(&'a [u8]);
    impl Read for OneByteAtATime<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() || buf.is_empty() {
                return Ok(0);
            }
            buf[0] = self.0[0];
            self.0 = &self.0[1..];
            Ok(1)
        }
    }

    let input = b"{\"a\":1}\r\n\n{\"b\":2}";
    let mut reader = JsonlReader::new(OneByteAtATime(input), default_limits());
    let mut frames = Vec::new();
    while let Some(frame) = reader.next_frame().expect("frame") {
        frames.push(frame);
    }
    assert_eq!(
        frames,
        collect_frames(input, default_limits()).expect("frames")
    );
    assert_eq!(frames.len(), 3);
}

#[test]
fn io_error_is_not_confused_with_clean_eof() {
    struct FailingReader {
        data: &'static [u8],
        fail_after: usize,
    }
    impl Read for FailingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.data.is_empty() {
                return Err(io::Error::other("simulated disk error"));
            }
            let n = self.data.len().min(buf.len()).min(self.fail_after);
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            Ok(n)
        }
    }
    // The first read returns bytes; the next read (when the buffer is exhausted)
    // fails with a non-EOF error.
    let reader = FailingReader {
        data: b"{\"a\":1}",
        fail_after: 3,
    };
    let mut jsonl = JsonlReader::new(reader, default_limits());
    let err = jsonl.next_frame().expect_err("read error must surface");
    assert!(matches!(err, FrameError::Io { .. }));

    let reader = FailingReader {
        data: b"{\"a\":1}",
        fail_after: 3,
    };
    let err: IngestError = aegisrange::ingest::ingest_reader(reader, default_limits())
        .expect_err("ingest must not treat I/O error as partial success");
    assert_eq!(err.code(), "READ_IO_ERROR");
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn interprets_plain_json_and_validates_aegis_envelope_through_existing_boundary() {
    assert_eq!(
        interpret_payload(b"{\"a\":1}").expect("plain json"),
        ParsedPayload::Json(serde_json::json!({"a": 1}))
    );

    let payload = EVENT_MINIMAL.trim_end().as_bytes();
    let parsed = interpret_payload(payload).expect("aegis envelope");
    let ParsedPayload::Validated(document) = parsed else {
        panic!("aegis envelope must go through ValidDocument");
    };
    assert_eq!(document.kind(), DocumentKind::Event);
    assert_eq!(document.schema_version(), "aegis.event/v0.1");
    assert!(document.event().is_some());
    assert!(document.experiment().is_none());

    let compact =
        serde_json::to_string(&serde_json::from_str::<Value>(EVENT_MINIMAL).expect("json"))
            .expect("compact json");
    let input = format!("{compact}\n");
    let report = ingest_bytes(input.as_bytes(), default_limits()).expect("report");
    assert_eq!(report.status, IngestStatus::Complete, "{:?}", report.issues);
    assert_eq!(report.records_valid, 1);
}

#[test]
fn invalid_utf8_and_bom_are_reported_without_losing_bytes() {
    let invalid = b"{\"x\":\"\xff\"}\n";
    let report = ingest_bytes(invalid, default_limits()).expect("report");
    assert_eq!(report.status, IngestStatus::Failed);
    assert_eq!(report.issues.len(), 1);
    let issue = &report.issues[0];
    assert_eq!(issue.code, RecordIssueCode::RecordUtf8Invalid);
    assert_eq!(issue.payload_len, 9);
    assert_eq!(issue.terminator, Some(Terminator::Lf));
    assert_eq!(issue.payload_start, 0);

    let frames = collect_frames(invalid, default_limits()).expect("frames");
    let Frame::Record(record) = &frames[0] else {
        panic!("record");
    };
    assert_eq!(record.payload(), b"{\"x\":\"\xff\"}");

    let bom = b"\xef\xbb\xbf{\"a\":1}\n";
    let report = ingest_bytes(bom, default_limits()).expect("report");
    assert_eq!(report.issues[0].code, RecordIssueCode::RecordUtf8Invalid);
}

#[test]
fn malformed_json_and_invalid_aegis_envelopes_keep_their_issue_codes() {
    let malformed = ingest_bytes(b"{bad}\n", default_limits()).expect("report");
    assert_eq!(malformed.issues[0].code, RecordIssueCode::RecordJsonInvalid);

    let schema = ingest_bytes(
        br#"{"schema_version":"aegis.event/v0.1","event_id":"bad"}"#,
        default_limits(),
    )
    .expect("report");
    assert_eq!(schema.issues[0].code, RecordIssueCode::RecordSchemaInvalid);
    assert_eq!(schema.issues[0].payload_start, 0);

    let unsupported = ingest_bytes(
        br#"{"schema_version":"aegis.event/v9.9"}"#,
        default_limits(),
    )
    .expect("report");
    assert_eq!(
        unsupported.issues[0].code,
        RecordIssueCode::RecordSchemaInvalid
    );
}

#[test]
fn duplicate_keys_are_rejected_in_root_nested_arrays_and_escaped_forms() {
    let cases: &[&[u8]] = &[
        br#"{"a":1,"a":2}"#,
        br#"{"outer":{"a":1,"a":2}}"#,
        br#"[{"a":1,"a":2}]"#,
        br#"{"a":1,"\u0061":2}"#,
        br#"{"schema_version":"aegis.event/v9.9","schema_version":"aegis.event/v0.1"}"#,
    ];
    for case in cases {
        let report = ingest_bytes(case, default_limits()).expect("report");
        assert_eq!(report.status, IngestStatus::Failed, "case {case:?}");
        assert_eq!(
            report.issues[0].code,
            RecordIssueCode::RecordDuplicateKey,
            "case {case:?}"
        );
        assert_eq!(report.issues[0].payload_len, case.len() as u64);
    }
}

#[test]
fn json_depth_limit_is_enforced_during_ingestion() {
    let make = |depth: usize| {
        let mut json = String::from("{\"deep\":");
        json.push_str(&"[".repeat(depth));
        json.push('0');
        json.push_str(&"]".repeat(depth));
        json.push('}');
        json
    };
    let ok = ingest_bytes(make(126).as_bytes(), default_limits()).expect("126 levels");
    assert_eq!(ok.status, IngestStatus::Complete, "{:?}", ok.issues);
    let too_deep = ingest_bytes(make(127).as_bytes(), default_limits()).expect("report");
    assert_eq!(too_deep.status, IngestStatus::Failed);
    assert_eq!(
        too_deep.issues[0].code,
        RecordIssueCode::RecordResourceLimit
    );
}

#[test]
fn fail_fast_stops_at_the_first_bad_record_and_reports_location() {
    let input = b"{\"ok\":true}\nnot-json\n{\"never\":1}\n";
    let report = ingest_bytes(input, default_limits()).expect("report");
    assert_eq!(report.status, IngestStatus::Failed);
    assert_eq!(report.records_found, 2);
    assert_eq!(report.records_valid, 1);
    assert_eq!(report.records_invalid, 1);
    assert_eq!(report.issues.len(), 1);
    let issue = &report.issues[0];
    assert_eq!(issue.code, RecordIssueCode::RecordJsonInvalid);
    assert_eq!(issue.record_index, 1);
    assert_eq!(issue.line_number, 2);
    assert_eq!(issue.payload_start, 12);
    assert_eq!(issue.payload_len, 8);
    assert_eq!(issue.payload_end, 20);
    assert_eq!(issue.terminator, Some(Terminator::Lf));
    assert_eq!(issue.terminator_len, 1);
    assert_eq!(issue.next_offset, Some(21));
    assert_eq!(report.bytes_processed, 21);
}

#[test]
fn ingestion_is_deterministic_across_runs() {
    let input = b"{\"a\":1,\"b\":2}\r\n\n{ \"b\": 2, \"a\": 1 }\n";
    let first = ingest_bytes(input, default_limits()).expect("first");
    let second = ingest_bytes(input, default_limits()).expect("second");
    assert_eq!(first, second);
    let first_json = serde_json::to_string(&first).expect("json");
    let second_json = serde_json::to_string(&second).expect("json");
    assert_eq!(first_json, second_json);
}

#[test]
fn ingestion_offsets_are_bytes_not_unicode_scalar_values() {
    let input = "{\"t\":\"áé漢\"}\n".as_bytes();
    let report = ingest_bytes(input, default_limits()).expect("report");
    assert_eq!(report.status, IngestStatus::Complete);
    let frames = collect_frames(input, default_limits()).expect("frames");
    let Frame::Record(record) = &frames[0] else {
        panic!("record");
    };
    assert_eq!(record.payload(), "{\"t\":\"áé漢\"}".as_bytes());
    assert_eq!(record.payload_len() as usize, "{\"t\":\"áé漢\"}".len());
    assert_eq!(record.next_offset() as usize, input.len());
    assert_eq!(report.bytes_processed as usize, input.len());
    assert_eq!(
        interpret_payload(record.payload()).expect("unicode json"),
        ParsedPayload::Json(serde_json::json!({"t": "áé漢"}))
    );
}

#[test]
fn oversized_record_after_previous_frames_preserves_processed_offset() {
    let limits = JsonlLimits {
        max_record_bytes: 7,
        ..default_limits()
    };
    let input = b"{\"a\":1}\n\n12345678\n{\"never\":1}\n";
    let report = ingest_bytes(input, limits).expect("report");
    assert_eq!(report.status, IngestStatus::Failed);
    assert_eq!(report.records_found, 2);
    assert_eq!(report.records_valid, 1);
    assert_eq!(report.records_invalid, 1);
    assert_eq!(report.empty_lines, 1);
    assert_eq!(report.bytes_processed, 9);
    let issue = &report.issues[0];
    assert_eq!(issue.code, RecordIssueCode::RecordTooLarge);
    assert_eq!(issue.record_index, 1);
    assert_eq!(issue.line_number, 3);
    assert_eq!(issue.payload_start, 9);
    assert_eq!(issue.terminator, None);
    assert_eq!(issue.next_offset, None);
}

#[test]
fn trailing_empty_lines_after_the_last_allowed_record_are_still_framed() {
    let limits = JsonlLimits {
        max_records: 1,
        ..default_limits()
    };
    let input = b"{\"n\":1}\n\n";
    let report = ingest_bytes(input, limits).expect("one record and trailing empty line");
    assert_eq!(report.status, IngestStatus::Complete);
    assert_eq!(report.records_found, 1);
    assert_eq!(report.empty_lines, 1);
    assert_eq!(report.bytes_processed, input.len() as u64);
}

#[test]
fn one_byte_buffer_handles_crlf_boundaries_and_exact_record_limit() {
    for (input, expected_status) in [
        (b"{\"a\":1}\r\n".as_slice(), IngestStatus::Complete),
        (b"{\"a\":1}\n".as_slice(), IngestStatus::Complete),
        (b"{\"a\":1}".as_slice(), IngestStatus::Complete),
    ] {
        let limits = JsonlLimits {
            max_record_bytes: 7,
            read_buffer_bytes: 1,
            ..default_limits()
        };
        let report = ingest_bytes(input, limits).expect("report");
        assert_eq!(report.status, expected_status);
        assert_eq!(report.records_valid, 1);
        assert_eq!(report.bytes_processed, input.len() as u64);
    }
}
