use aegisrange::experiment_contract::{ExperimentDefinition, parse_experiment_definition};
use aegisrange::jsonl::Terminator;
use aegisrange::transform::{
    InputFrame, PipelineReport, SourceEmptyLine, SourceRecord, TransformError,
    execute_experiment_definition,
};
use tempfile::tempdir;

const LIMITS: (u64, u64, u64) = (1_048_576, 100_000, 1_048_576);

fn definition_with_limits(transformations: &str, limits: (u64, u64, u64)) -> ExperimentDefinition {
    let input = format!(
        r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Phase 5.3 test","seed":42,"source":{{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"}},"limits":{{"max_output_bytes":{},"max_output_records":{},"max_output_record_bytes":{}}},"transformations":{transformations}}}"#,
        limits.0, limits.1, limits.2
    );
    parse_experiment_definition(input.as_bytes()).expect("valid test definition")
}

fn definition(transformations: &str) -> ExperimentDefinition {
    definition_with_limits(transformations, LIMITS)
}

fn record(index: u64, line: u64, payload: &[u8], terminator: Terminator) -> InputFrame {
    InputFrame::Record(
        SourceRecord::new(index, line, payload.to_vec(), terminator).expect("record"),
    )
}

fn empty(line: u64, terminator: Terminator) -> InputFrame {
    InputFrame::EmptyLine(SourceEmptyLine::new(line, terminator).expect("empty line"))
}

fn run_definition(
    def: &ExperimentDefinition,
    frames: Vec<InputFrame>,
) -> (Result<PipelineReport, TransformError>, Vec<u8>) {
    let dir = tempdir().expect("tempdir");
    let mut output = Vec::new();
    let result =
        execute_experiment_definition(def, frames.into_iter().map(Ok), dir.path(), &mut output);
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .filter(|name| name.to_string_lossy().contains("aegis-spool"))
        .collect();
    assert!(leftovers.is_empty(), "spool files leaked: {leftovers:?}");
    (result, output)
}

fn single_payload(
    payload: &str,
    transformations: &str,
) -> (Result<PipelineReport, TransformError>, Vec<u8>) {
    let def = definition(transformations);
    let frames = vec![record(0, 1, payload.as_bytes(), Terminator::Lf)];
    run_definition(&def, frames)
}

fn assert_field_ok(transformations: &str, payload: &str, expected: &str) {
    let (result, output) = single_payload(payload, transformations);
    assert!(result.is_ok(), "expected success, got {result:?}");
    assert_eq!(String::from_utf8(output).expect("utf8"), expected);
}

fn assert_field_err(transformations: &str, payload: &str, expected_code: &str) {
    let (result, output) = single_payload(payload, transformations);
    let error = result.expect_err("expected operation failure");
    assert_eq!(error.code(), expected_code, "{error}");
    assert_eq!(error.exit_code(), 28, "{error}");
    assert_eq!(error.line_number(), Some(1), "{error}");
    assert!(output.is_empty(), "failed pipeline must not produce output");
}

fn ts_payload(value: &str) -> String {
    format!(
        "{{\"ts\":{}}}",
        serde_json::to_string(value).expect("json string")
    )
}

#[test]
fn remove_field_handles_json_pointer_escapes_unicode_nulls_arrays_and_missing_targets() {
    assert_field_ok(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/a~1b"}]"#,
        r#"{"a/b":1,"a~b":2}"#,
        "{\"a~b\":2}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/a~0b"}]"#,
        r#"{"a/b":1,"a~b":2}"#,
        "{\"a/b\":1}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/漢"}]"#,
        r#"{"漢":null,"keep":1}"#,
        "{\"keep\":1}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/nested/"}]"#,
        r#"{"nested":{"":null,"keep":4}}"#,
        "{\"nested\":{\"keep\":4}}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/arr/0/x"}]"#,
        r#"{"arr":[{"x":1,"y":2},{"x":3}]}"#,
        "{\"arr\":[{\"y\":2},{\"x\":3}]}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/"}]"#,
        r#"{"":1,"b":2}"#,
        "{\"b\":2}\n",
    );
    for pointer in ["/arr/0", "/arr/01/x", "/arr/2/x", "/missing"] {
        let transformations = format!(
            r#"[{{"id":"T-1","op":"remove_field","selector":{{"kind":"all"}},"pointer":"{pointer}"}}]"#
        );
        let expected = if pointer == "/arr/0" {
            "TRANSFORM_TYPE_MISMATCH"
        } else {
            "TRANSFORM_TARGET_MISSING"
        };
        assert_field_err(&transformations, r#"{"arr":[{"x":1}]}"#, expected);
    }
    assert_field_err(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/scalar/x"}]"#,
        r#"{"scalar":1}"#,
        "TRANSFORM_TYPE_MISMATCH",
    );
    // Null is an existing value, not an absent target, for remove_field.
    assert_field_ok(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/n"}]"#,
        r#"{"n":null,"keep":1}"#,
        "{\"keep\":1}\n",
    );
}

#[test]
fn add_field_does_not_overwrite_or_create_intermediate_parents_and_preserves_value_numbers() {
    assert_field_ok(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/new","value":{"z":1,"a":null}}]"#,
        r#"{"a":1}"#,
        "{\"a\":1,\"new\":{\"a\":null,\"z\":1}}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/arr/0/new","value":12345678901234567890}]"#,
        r#"{"arr":[{"x":1}]}"#,
        "{\"arr\":[{\"new\":12345678901234567890,\"x\":1}]}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/","value":true}]"#,
        r#"{"a":1}"#,
        "{\"\":true,\"a\":1}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/f","value":-0.0}]"#,
        r#"{"a":1}"#,
        "{\"a\":1,\"f\":-0.0}\n",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/existing","value":2}]"#,
        r#"{"existing":null}"#,
        "TRANSFORM_TARGET_EXISTS",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/missing/child","value":2}]"#,
        r#"{"a":1}"#,
        "TRANSFORM_TARGET_MISSING",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/arr/0","value":2}]"#,
        r#"{"arr":[1]}"#,
        "TRANSFORM_TYPE_MISMATCH",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/scalar/x","value":2}]"#,
        r#"{"scalar":1}"#,
        "TRANSFORM_TYPE_MISMATCH",
    );
}

#[test]
fn rename_field_moves_values_atomically_and_rejects_collisions_and_descendants() {
    assert_field_ok(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/old","to":"/new"}]"#,
        r#"{"old":null,"keep":1}"#,
        "{\"keep\":1,\"new\":null}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/a~1b","to":"/a~0b"}]"#,
        r#"{"a/b":{"nested":[1,2]},"c":3}"#,
        "{\"a~b\":{\"nested\":[1,2]},\"c\":3}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/nested/keep","to":"/arr/1/y"}]"#,
        r#"{"arr":[{"x":1},{"x":2,"z":3}],"nested":{"keep":4}}"#,
        "{\"arr\":[{\"x\":1},{\"x\":2,\"y\":4,\"z\":3}],\"nested\":{}}\n",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/a","to":"/b"}]"#,
        r#"{"a":1,"b":2}"#,
        "TRANSFORM_TARGET_EXISTS",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/a","to":"/a"}]"#,
        r#"{"a":1}"#,
        "TRANSFORM_TARGET_EXISTS",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/missing","to":"/b"}]"#,
        r#"{"a":1}"#,
        "TRANSFORM_TARGET_MISSING",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/a","to":"/missing/b"}]"#,
        r#"{"a":1}"#,
        "TRANSFORM_TARGET_MISSING",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/a","to":"/a/b"}]"#,
        r#"{"a":{"x":1}}"#,
        "TRANSFORM_TYPE_MISMATCH",
    );
}

#[test]
fn replace_value_preserves_json_value_semantics_and_reports_target_errors() {
    assert_field_ok(
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/v","value":{"b":2,"a":1}}]"#,
        r#"{"adjacent":true,"v":"old"}"#,
        "{\"adjacent\":true,\"v\":{\"a\":1,\"b\":2}}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/n","value":null}]"#,
        r#"{"n":"old","keep":1}"#,
        "{\"keep\":1,\"n\":null}\n",
    );
    assert_field_ok(
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/n","value":-0.0}]"#,
        r#"{"n":1}"#,
        "{\"n\":-0.0}\n",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/missing","value":1}]"#,
        r#"{"a":1}"#,
        "TRANSFORM_TARGET_MISSING",
    );
    assert_field_err(
        r#"[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/arr/0","value":1}]"#,
        r#"{"arr":[1]}"#,
        "TRANSFORM_TYPE_MISMATCH",
    );
}

#[test]
fn truncate_string_respects_utf8_scalar_boundaries_and_no_normalization() {
    let transformations = |max_bytes: u64| {
        format!(
            r#"[{{"id":"T-1","op":"truncate_string","selector":{{"kind":"all"}},"pointer":"/s","max_bytes":{max_bytes}}}]"#
        )
    };
    let cases: &[(&str, u64, &str)] = &[
        (r#"{"s":"abcdef"}"#, 4, "{\"s\":\"abcd\"}\n"),
        (r#"{"s":"abcdef"}"#, 6, "{\"s\":\"abcdef\"}\n"),
        (r#"{"s":"abcdef"}"#, 10, "{\"s\":\"abcdef\"}\n"),
        (r#"{"s":"abcdef"}"#, 0, "{\"s\":\"\"}\n"),
        (r#"{"s":""}"#, 3, "{\"s\":\"\"}\n"),
        (r#"{"s":"éa"}"#, 1, "{\"s\":\"\"}\n"),
        (r#"{"s":"éa"}"#, 2, "{\"s\":\"é\"}\n"),
        (r#"{"s":"😀a"}"#, 3, "{\"s\":\"\"}\n"),
        (r#"{"s":"😀a"}"#, 4, "{\"s\":\"😀\"}\n"),
        (r#"{"s":"😀a"}"#, 5, "{\"s\":\"😀a\"}\n"),
        (r#"{"s":"e\u0301x"}"#, 1, "{\"s\":\"e\"}\n"),
        (r#"{"s":"e\u0301x"}"#, 2, "{\"s\":\"e\"}\n"),
        (r#"{"s":"e\u0301x"}"#, 3, "{\"s\":\"e\u{0301}\"}\n"),
        (r#"{"s":"e\u0301x"}"#, 4, "{\"s\":\"e\u{0301}x\"}\n"),
    ];
    for (payload, max_bytes, expected) in cases {
        assert_field_ok(&transformations(*max_bytes), payload, expected);
    }
    // Selecting a field rewrites the record canonically even when no truncation occurs.
    assert_field_ok(
        &transformations(10),
        r#"{ "b" : 2, "s" : "abc" }"#,
        "{\"b\":2,\"s\":\"abc\"}\n",
    );
    assert_field_err(
        &transformations(2),
        r#"{"s":123}"#,
        "TRANSFORM_TYPE_MISMATCH",
    );
    assert_field_err(
        &transformations(2),
        r#"{"other":"x"}"#,
        "TRANSFORM_TARGET_MISSING",
    );
}

fn shift_one(input: &str, delta_ms: i64) -> (Result<PipelineReport, TransformError>, Vec<u8>) {
    let transformations = format!(
        r#"[{{"id":"T-1","op":"shift_timestamp","selector":{{"kind":"all"}},"pointer":"/ts","delta_ms":{delta_ms}}}]"#
    );
    single_payload(&ts_payload(input), &transformations)
}

#[test]
fn shift_timestamp_golden_vectors_cover_offsets_fractions_calendars_and_overflows() {
    let golden: &[(&str, i64, &str)] = &[
        ("2026-12-15T10:00:00Z", 0, "2026-12-15T10:00:00Z"),
        ("2026-12-15T10:00:00Z", 1000, "2026-12-15T10:00:01Z"),
        ("2026-12-15T10:00:00Z", -1000, "2026-12-15T09:59:59Z"),
        ("2026-12-15T10:00:00+02:00", 0, "2026-12-15T08:00:00Z"),
        (
            "2026-12-15T10:00:00+02:00",
            -3_600_000,
            "2026-12-15T07:00:00Z",
        ),
        ("2026-12-15T10:00:00-05:30", 0, "2026-12-15T15:30:00Z"),
        ("2024-03-01T00:00:00.000Z", -1, "2024-02-29T23:59:59.999Z"),
        ("2025-01-01T00:00:00.000Z", -1, "2024-12-31T23:59:59.999Z"),
        ("2024-02-29T12:00:00Z", 0, "2024-02-29T12:00:00Z"),
        ("2000-02-29T00:00:00Z", 0, "2000-02-29T00:00:00Z"),
        ("2026-12-15T10:00:00.5Z", 100, "2026-12-15T10:00:00.6Z"),
        ("2026-12-15T10:00:00.5Z", 2500, "2026-12-15T10:00:03.0Z"),
        (
            "2026-12-15T10:00:00.123456789Z",
            1,
            "2026-12-15T10:00:00.124456789Z",
        ),
        (
            "2026-12-15T10:00:00.123456789Z",
            -1,
            "2026-12-15T10:00:00.122456789Z",
        ),
        ("2026-12-15T10:00:00.005Z", 1, "2026-12-15T10:00:00.006Z"),
        ("2026-12-15T10:00:00.123Z", 1234, "2026-12-15T10:00:01.357Z"),
        (
            "2026-12-15T10:00:00.1234Z",
            1234,
            "2026-12-15T10:00:01.3574Z",
        ),
        (
            "2026-12-15T10:00:00.12345Z",
            1234,
            "2026-12-15T10:00:01.35745Z",
        ),
        (
            "2026-12-15T10:00:00.123456Z",
            1234,
            "2026-12-15T10:00:01.357456Z",
        ),
        (
            "2026-12-15T10:00:00.1234567Z",
            1234,
            "2026-12-15T10:00:01.3574567Z",
        ),
        (
            "2026-12-15T10:00:00.12345678Z",
            1234,
            "2026-12-15T10:00:01.35745678Z",
        ),
        (
            "2026-12-15T10:00:00.123456789Z",
            1234,
            "2026-12-15T10:00:01.357456789Z",
        ),
        ("2026-12-15T10:00:00+00:01", 0, "2026-12-15T09:59:00Z"),
        ("2026-12-15T10:00:00+00:00", 0, "2026-12-15T10:00:00Z"),
        ("9999-12-31T23:59:59.999Z", 0, "9999-12-31T23:59:59.999Z"),
    ];
    for (input, delta_ms, expected) in golden {
        let (result, output) = shift_one(input, *delta_ms);
        result.unwrap_or_else(|error| panic!("{input} {delta_ms}: {error}"));
        assert_eq!(
            String::from_utf8(output).expect("utf8"),
            format!("{}\n", ts_payload(expected)),
            "{input} {delta_ms}"
        );
    }
    let invalid = [
        ("2026-12-15 10:00:00Z", "space separator"),
        ("2026-12-15t10:00:00z", "lowercase"),
        ("2026-12-15T10:00:00", "missing offset"),
        ("2026-12-15", "date only"),
        ("2025-02-29T00:00:00Z", "non-leap Feb 29"),
        ("1900-02-29T00:00:00Z", "non-leap century Feb 29"),
        ("2026-13-01T00:00:00Z", "month 13"),
        ("2026-12-15T24:00:00Z", "hour 24"),
        ("2026-12-15T10:00:60Z", "leap second"),
        ("2026-12-15T10:00:00+24:00", "offset hour 24"),
        ("2026-12-15T10:00:00+01:60", "offset minute 60"),
        (
            "2026-12-15T10:00:00-00:00",
            "ambiguous negative zero offset",
        ),
        ("2026-12-15T10:00:00.1234567890Z", "10 fractional digits"),
        ("2026-12-15T10:00:00.Z", "empty fraction"),
        ("0000-01-01T00:00:00Z", "year 0000"),
        ("10000-01-01T00:00:00Z", "year 10000"),
    ];
    for (input, label) in invalid {
        let (result, output) = shift_one(input, 0);
        let error = result.expect_err(label);
        assert_eq!(
            error.code(),
            "TRANSFORM_TIMESTAMP_INVALID",
            "{label}: {error}"
        );
        assert_eq!(error.exit_code(), 28);
        assert!(output.is_empty());
    }

    let overflow = [
        ("9999-12-31T23:59:59.999Z", 1),
        ("0001-01-01T00:00:00.000Z", -1),
    ];
    for (input, delta) in overflow {
        let (result, output) = shift_one(input, delta);
        let error = result.expect_err("overflow");
        assert_eq!(error.code(), "TRANSFORM_TIMESTAMP_OVERFLOW");
        assert_eq!(error.exit_code(), 28);
        assert!(output.is_empty());
    }
    // Exact nanosecond arithmetic cannot be represented in a narrower input width.
    for (input, delta) in [
        ("2026-12-15T10:00:00Z", 1),
        ("2026-12-15T10:00:00.5Z", 1),
        ("2026-12-15T10:00:00.12Z", 1),
        ("2026-12-15T10:00:00Z", -1),
    ] {
        let (result, output) = shift_one(input, delta);
        let error = result.expect_err("precision");
        assert_eq!(error.code(), "TRANSFORM_TIMESTAMP_INVALID");
        assert!(output.is_empty());
    }
    let transformations = r#"[{"id":"T-1","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":0}]"#;
    assert_field_err(transformations, r#"{"ts":123}"#, "TRANSFORM_TYPE_MISMATCH");
    assert_field_err(
        transformations,
        r#"{"other":"2026-12-15T10:00:00Z"}"#,
        "TRANSFORM_TARGET_MISSING",
    );
}

#[test]
fn drop_record_handles_mixed_framing_none_empty_lines_and_limits() {
    let frames = || {
        vec![
            record(0, 1, b"{\"a\":1}", Terminator::Lf),
            empty(2, Terminator::CrLf),
            record(1, 3, b"{\"b\":2}", Terminator::CrLf),
            record(2, 4, b"{\"c\":3}", Terminator::None),
        ]
    };
    let run = |definition: &ExperimentDefinition| run_definition(definition, frames());

    let def = definition(
        r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[0]}}]"#,
    );
    let (result, output) = run(&def);
    let report = result.expect("drop first");
    assert_eq!(output, b"\r\n{\"b\":2}\r\n{\"c\":3}");
    assert_eq!(report.steps[0].affected_record_count, 1);

    let def = definition(
        r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[2]}}]"#,
    );
    let (result, output) = run(&def);
    result.expect("drop final NONE");
    assert_eq!(output, b"{\"a\":1}\n\r\n{\"b\":2}\r\n");

    let def = definition(
        r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[1]}}]"#,
    );
    let (result, output) = run(&def);
    result.expect("drop middle");
    assert_eq!(output, b"{\"a\":1}\n\r\n{\"c\":3}");

    let def = definition(r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"all"}}]"#);
    let (result, output) = run(&def);
    let report = result.expect("drop all");
    assert_eq!(output, b"\r\n");
    assert_eq!(report.output.record_count, 0);
    assert_eq!(report.output.empty_line_count, 1);

    let only_empty = vec![empty(1, Terminator::Lf)];
    let def = definition(r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"all"}}]"#);
    let (result, output) = run_definition(&def, only_empty);
    assert_eq!(
        result.expect_err("empty stream target").code(),
        "TRANSFORM_TARGET_MISSING"
    );
    assert!(output.is_empty());

    let def = definition(
        r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[3]}}]"#,
    );
    let (result, output) = run(&def);
    assert_eq!(
        result.expect_err("out of range").code(),
        "TRANSFORM_TARGET_MISSING"
    );
    assert!(output.is_empty());
}

#[test]
fn duplicate_record_handles_terminators_empty_lines_limits_and_copy_trace() {
    let frames = || {
        vec![
            record(0, 1, b"{\"a\":1}", Terminator::Lf),
            empty(2, Terminator::Lf),
            record(1, 3, b"{\"b\":2}", Terminator::CrLf),
            record(2, 4, b"{\"c\":3}", Terminator::None),
        ]
    };
    let run = |definition: &ExperimentDefinition| run_definition(definition, frames());

    let def = definition(
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}}]"#,
    );
    let (result, output) = run(&def);
    let report = result.expect("duplicate first");
    assert_eq!(output, b"{\"a\":1}\n{\"a\":1}\n\n{\"b\":2}\r\n{\"c\":3}");
    assert_eq!(report.output.record_count, 4);
    assert_eq!(report.output.empty_line_count, 1);

    let def = definition(
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"indices","indices":[1]}}]"#,
    );
    let (result, output) = run(&def);
    result.expect("duplicate middle");
    assert_eq!(output, b"{\"a\":1}\n\n{\"b\":2}\r\n{\"b\":2}\r\n{\"c\":3}");

    let def = definition(
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"indices","indices":[2]}}]"#,
    );
    let (result, output) = run(&def);
    result.expect("duplicate final NONE");
    assert_eq!(output, b"{\"a\":1}\n\n{\"b\":2}\r\n{\"c\":3}\n{\"c\":3}");

    let def = definition(
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0,1,2]}}]"#,
    );
    let (result, output) = run(&def);
    let report = result.expect("duplicate all");
    assert_eq!(
        output,
        b"{\"a\":1}\n{\"a\":1}\n\n{\"b\":2}\r\n{\"b\":2}\r\n{\"c\":3}\n{\"c\":3}"
    );
    assert_eq!(report.output.record_count, 6);
    assert_eq!(report.steps[0].affected_record_count, 3);

    let def = definition(
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"indices","indices":[9]}}]"#,
    );
    let (result, output) = run(&def);
    assert_eq!(
        result.expect_err("out of range").code(),
        "TRANSFORM_TARGET_MISSING"
    );
    assert!(output.is_empty());

    let def = definition_with_limits(
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"all"}}]"#,
        (1000, 3, 1000),
    );
    let (result, output) = run_definition(&def, frames());
    let error = result.expect_err("record limit");
    assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
    assert_eq!(
        error.output_limit_kind(),
        Some(aegisrange::transform::OutputLimitKind::MaxOutputRecords)
    );
    assert_eq!(error.step_index(), Some(0));
    assert_eq!(error.transform_id(), Some("T-1"));
    assert_eq!(error.source_record_index(), Some(1));
    assert!(error.working_index().is_some());
    assert!(output.is_empty());
}

#[test]
fn reorder_records_permutes_slots_terminators_and_preserves_empty_lines_and_records() {
    let frames = || {
        vec![
            record(0, 1, b"{ \"a\" : 1 }", Terminator::Lf),
            empty(2, Terminator::Lf),
            record(1, 3, b"{\"b\":2}", Terminator::CrLf),
            record(2, 4, b"{\"c\":3}", Terminator::None),
        ]
    };
    let run = |definition: &ExperimentDefinition| run_definition(definition, frames());

    let def = definition(r#"[{"id":"T-1","op":"reorder_records","order":[2,0,1]}]"#);
    let (result, output) = run(&def);
    let report = result.expect("reorder all");
    assert_eq!(output, b"{\"c\":3}\n\n{ \"a\" : 1 }\r\n{\"b\":2}");
    assert_eq!(report.output.record_count, 3);
    assert_eq!(report.output.empty_line_count, 1);
    assert_eq!(report.steps[0].affected_record_count, 3);

    let def = definition(r#"[{"id":"T-1","op":"reorder_records","order":[2,0]}]"#);
    let (result, output) = run(&def);
    result.expect("reorder subset");
    assert_eq!(output, b"{\"c\":3}\n\n{\"b\":2}\r\n{ \"a\" : 1 }");

    let def = definition(r#"[{"id":"T-1","op":"reorder_records","order":[0,1,2]}]"#);
    let (result, output) = run(&def);
    result.expect("identity reorder");
    assert_eq!(output, b"{ \"a\" : 1 }\n\n{\"b\":2}\r\n{\"c\":3}");

    let def = definition(r#"[{"id":"T-1","op":"reorder_records","order":[0,3]}]"#);
    let (result, output) = run(&def);
    assert_eq!(
        result.expect_err("out of range").code(),
        "TRANSFORM_TARGET_MISSING"
    );
    assert!(output.is_empty());

    let only_empty = vec![empty(1, Terminator::Lf)];
    let def = definition(r#"[{"id":"T-1","op":"reorder_records","order":[0,1]}]"#);
    let (result, output) = run_definition(&def, only_empty);
    assert_eq!(
        result.expect_err("no records").code(),
        "TRANSFORM_TARGET_MISSING"
    );
    assert!(output.is_empty());
}

#[test]
fn composition_rename_then_replace_new_name_and_reverse_remove_rename() {
    assert_field_ok(
        r#"[
          {"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/old","to":"/new"},
          {"id":"T-2","op":"replace_value","selector":{"kind":"all"},"pointer":"/new","value":9}
        ]"#,
        r#"{"old":1,"keep":2}"#,
        "{\"keep\":2,\"new\":9}\n",
    );
    // Removing /b first makes renaming /a to /b possible; ordering is binding.
    assert_field_ok(
        r#"[
          {"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/b"},
          {"id":"T-2","op":"rename_field","selector":{"kind":"all"},"from":"/a","to":"/b"}
        ]"#,
        r#"{"a":1,"b":2}"#,
        "{\"b\":1}\n",
    );
    assert_field_err(
        r#"[
          {"id":"T-1","op":"rename_field","selector":{"kind":"all"},"from":"/a","to":"/b"},
          {"id":"T-2","op":"remove_field","selector":{"kind":"all"},"pointer":"/b"}
        ]"#,
        r#"{"a":1,"b":2}"#,
        "TRANSFORM_TARGET_EXISTS",
    );
}

#[test]
fn composition_add_then_remove_and_replace_then_truncate() {
    assert_field_ok(
        r#"[
          {"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/x","value":{"v":1}},
          {"id":"T-2","op":"remove_field","selector":{"kind":"all"},"pointer":"/x"}
        ]"#,
        r#"{ "a" : 1 }"#,
        "{\"a\":1}\n",
    );
    assert_field_ok(
        r#"[
          {"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/s","value":"abcdefgh"},
          {"id":"T-2","op":"truncate_string","selector":{"kind":"all"},"pointer":"/s","max_bytes":4}
        ]"#,
        r#"{"s":"x"}"#,
        "{\"s\":\"abcd\"}\n",
    );
}

#[test]
fn composition_duplicate_then_reorder_and_drop_then_reorder() {
    let frames = vec![
        record(0, 1, b"{\"name\":\"a\"}", Terminator::Lf),
        record(1, 2, b"{\"name\":\"b\"}", Terminator::Lf),
    ];
    let def = definition(
        r#"[
          {"id":"T-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}},
          {"id":"T-2","op":"reorder_records","order":[2,0,1]}
        ]"#,
    );
    let (result, output) = run_definition(&def, frames);
    result.expect("duplicate then reorder");
    assert_eq!(
        output,
        b"{\"name\":\"b\"}\n{\"name\":\"a\"}\n{\"name\":\"a\"}\n"
    );

    let frames = vec![
        record(0, 1, b"{\"name\":\"a\"}", Terminator::Lf),
        record(1, 2, b"{\"name\":\"b\"}", Terminator::Lf),
        record(2, 3, b"{\"name\":\"c\"}", Terminator::Lf),
    ];
    let def = definition(
        r#"[
          {"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[1]}},
          {"id":"T-2","op":"reorder_records","order":[1,0]}
        ]"#,
    );
    let (result, output) = run_definition(&def, frames);
    let report = result.expect("drop then reorder");
    assert_eq!(output, b"{\"name\":\"c\"}\n{\"name\":\"a\"}\n");
    assert_eq!(report.steps.len(), 2);
    assert_eq!(
        report.steps[1].before_stream_hash,
        report.steps[0].after_stream_hash
    );
}

#[test]
fn composition_shift_twice_and_same_record_sequential_ops() {
    let transformations = r#"[
      {"id":"T-1","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":1000},
      {"id":"T-2","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":2000}
    ]"#;
    assert_field_ok(
        transformations,
        &ts_payload("2026-12-15T10:00:00.000Z"),
        "{\"ts\":\"2026-12-15T10:00:03.000Z\"}\n",
    );
    assert_field_ok(
        r#"[
          {"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/a","value":2},
          {"id":"T-2","op":"replace_value","selector":{"kind":"all"},"pointer":"/a","value":3}
        ]"#,
        r#"{"a":1,"b":4}"#,
        "{\"a\":3,\"b\":4}\n",
    );
}

#[test]
fn composition_selector_mismatch_and_failure_after_previous_transformation() {
    let frames = || {
        vec![
            record(0, 1, b"{\"name\":\"a\"}", Terminator::Lf),
            record(1, 2, b"{\"name\":\"b\"}", Terminator::None),
        ]
    };
    // After dropping the first record, index [1] no longer exists; no output is returned.
    let def = definition(
        r#"[
          {"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[0]}},
          {"id":"T-2","op":"replace_value","selector":{"kind":"indices","indices":[1]},"pointer":"/name","value":"x"}
        ]"#,
    );
    let (result, output) = run_definition(&def, frames());
    let error = result.expect_err("selector no longer matches");
    assert_eq!(error.code(), "TRANSFORM_TARGET_MISSING");
    assert_eq!(error.step_index(), Some(1));
    assert_eq!(error.transform_id(), Some("T-2"));
    assert!(output.is_empty());

    // Selector index [0] now targets the record that used to be at index 1.
    let def = definition(
        r#"[
          {"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[0]}},
          {"id":"T-2","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/name","value":"changed"}
        ]"#,
    );
    let (result, output) = run_definition(&def, frames());
    result.expect("current-position selector");
    assert_eq!(output, b"{\"name\":\"changed\"}");

    // A failure in a later step discards all work from earlier successful steps.
    let def = definition(
        r#"[
          {"id":"T-1","op":"replace_value","selector":{"kind":"indices","indices":[0]},"pointer":"/name","value":"ok"},
          {"id":"T-2","op":"remove_field","selector":{"kind":"indices","indices":[0]},"pointer":"/missing"}
        ]"#,
    );
    let (result, output) = run_definition(&def, frames());
    let error = result.expect_err("second step fails");
    assert_eq!(error.code(), "TRANSFORM_TARGET_MISSING");
    assert_eq!(error.step_index(), Some(1));
    assert_eq!(error.transform_id(), Some("T-2"));
    assert_eq!(error.working_index(), Some(0));
    assert_eq!(error.source_record_index(), Some(0));
    assert_eq!(error.line_number(), Some(1));
    assert!(output.is_empty());
}

#[test]
fn operations_report_invalid_json_duplicate_keys_and_output_limit_context() {
    let transformations =
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/a"}]"#;
    for payload in [
        b"not-json".as_slice(),
        b"{\"a\":1,\"a\":2}".as_slice(),
        &[0xff, 0xfe],
    ] {
        let def = definition(transformations);
        let frames = vec![record(0, 1, payload, Terminator::Lf)];
        let (result, output) = run_definition(&def, frames);
        let error = result.expect_err("invalid JSON boundary");
        assert_eq!(error.code(), "TRANSFORM_RECORD_JSON_INVALID");
        assert_eq!(error.exit_code(), 28);
        assert_eq!(error.step_index(), Some(0));
        assert_eq!(error.transform_id(), Some("T-1"));
        assert!(output.is_empty());
    }

    let def = definition_with_limits(
        r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/big","value":"abcdefghij"}]"#,
        (1000, 100, 8),
    );
    let frames = vec![record(0, 1, b"{\"a\":1}", Terminator::Lf)];
    let (result, output) = run_definition(&def, frames);
    let error = result.expect_err("record output limit");
    assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
    assert_eq!(
        error.output_limit_kind(),
        Some(aegisrange::transform::OutputLimitKind::MaxOutputRecordBytes)
    );
    assert_eq!(error.step_index(), Some(0));
    assert_eq!(error.transform_id(), Some("T-1"));
    assert_eq!(error.working_index(), Some(0));
    assert_eq!(error.source_record_index(), Some(0));
    assert!(output.is_empty());
}

#[test]
fn field_operations_reject_results_exceeding_json_depth_limit() {
    fn nested_arrays(containers: usize) -> String {
        format!("{}0{}", "[".repeat(containers), "]".repeat(containers))
    }
    let max_valid_literal = nested_arrays(123);
    let too_deep_literal = nested_arrays(124);
    for (literal, accepted) in [(&max_valid_literal, true), (&too_deep_literal, false)] {
        let transformations = format!(
            r#"[{{"id":"T-1","op":"replace_value","selector":{{"kind":"all"}},"pointer":"/a/b/c/leaf","value":{literal}}}]"#
        );
        let def = definition(&transformations);
        let frames = vec![record(
            0,
            1,
            b"{\"a\":{\"b\":{\"c\":{\"leaf\":0}}}}",
            Terminator::Lf,
        )];
        let (result, output) = run_definition(&def, frames);
        if accepted {
            let report = result.expect("depth 127 result accepted");
            assert_eq!(report.output.record_count, 1);
            let text = String::from_utf8(output).expect("utf8");
            assert!(text.starts_with("{\"a\":{\"b\":{\"c\":{\"leaf\":[[["));
        } else {
            let error = result.expect_err("depth 128 result rejected");
            assert_eq!(error.code(), "TRANSFORM_JSON_DEPTH_EXCEEDED");
            assert_eq!(error.exit_code(), 28);
            assert_eq!(error.step_index(), Some(0));
            assert_eq!(error.transform_id(), Some("T-1"));
            assert_eq!(error.working_index(), Some(0));
            assert_eq!(error.source_record_index(), Some(0));
            assert_eq!(error.line_number(), Some(1));
            assert!(output.is_empty());
        }
    }

    let transformations = format!(
        r#"[{{"id":"T-1","op":"add_field","selector":{{"kind":"all"}},"pointer":"/a/b/c/leaf","value":{too_deep_literal}}}]"#
    );
    let def = definition(&transformations);
    let frames = vec![record(0, 1, b"{\"a\":{\"b\":{\"c\":{}}}}", Terminator::Lf)];
    let (result, output) = run_definition(&def, frames);
    let error = result.expect_err("add_field depth rejected");
    assert_eq!(error.code(), "TRANSFORM_JSON_DEPTH_EXCEEDED");
    assert_eq!(error.exit_code(), 28);
    assert_eq!(error.line_number(), Some(1));
    assert!(output.is_empty());
}

#[test]
fn field_operations_modify_only_selected_records_and_preserve_unselected_framing() {
    let frames = vec![
        record(0, 1, b"{\"a\":1,\"b\":2}", Terminator::Lf),
        record(1, 2, b"{ \"untouched\" : true }", Terminator::CrLf),
    ];
    let def = definition(
        r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"indices","indices":[0]},"pointer":"/a"}]"#,
    );
    let (result, output) = run_definition(&def, frames);
    let report = result.expect("remove selected");
    assert_eq!(report.steps[0].affected_record_count, 1);
    assert_eq!(output, b"{\"b\":2}\n{ \"untouched\" : true }\r\n");
}

#[test]
fn operations_are_deterministic_and_preserve_cardinality_properties() {
    let frames = || {
        (0..8u64)
            .map(|index| {
                let payload = format!("{{\"n\":{index}}}");
                record(
                    index,
                    index + 1,
                    payload.as_bytes(),
                    if index == 7 {
                        Terminator::None
                    } else {
                        Terminator::Lf
                    },
                )
            })
            .collect::<Vec<_>>()
    };
    let duplicated = definition(
        r#"[{"id":"T-1","op":"duplicate_record","selector":{"kind":"sample","count":3}}]"#,
    );
    let (first, first_out) = run_definition(&duplicated, frames());
    let (second, second_out) = run_definition(&duplicated, frames());
    let first_report = first.expect("dup1");
    assert_eq!(first_report.output, second.expect("dup2").output);
    assert_eq!(first_out, second_out);
    assert_eq!(first_report.output.record_count, 11);
    assert!(first_out.starts_with(b"{\"n\":0}"));

    let dropped =
        definition(r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"sample","count":3}}]"#);
    let (result, output) = run_definition(&dropped, frames());
    let report = result.expect("drop sample");
    assert_eq!(report.output.record_count, 5);
    assert!(report.output.record_count <= 8);
    assert!(!output.is_empty());

    let reordered =
        definition(r#"[{"id":"T-1","op":"reorder_records","order":[7,0,6,1,5,2,4,3]}]"#);
    let (result, output) = run_definition(&reordered, frames());
    let report = result.expect("reorder");
    assert_eq!(report.output.record_count, 8);
    assert!(!output.ends_with(b"\n"));
    let mut line_payloads: Vec<&[u8]> = output
        .split(|byte| *byte == b'\n')
        .map(|part| part.strip_suffix(b"\r").unwrap_or(part))
        .collect();
    line_payloads.sort();
    let mut original_payloads: Vec<Vec<u8>> = (0..8u64)
        .map(|index| format!("{{\"n\":{index}}}").into_bytes())
        .collect();
    original_payloads.sort();
    let borrowed: Vec<&[u8]> = original_payloads.iter().map(Vec::as_slice).collect();
    assert_eq!(line_payloads, borrowed);
}
