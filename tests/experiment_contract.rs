use aegisrange::experiment_contract::{
    CANONICAL_JSON_CONTRACT, EXPERIMENT_SCHEMA_VERSION, MAX_EXPERIMENT_DEFINITION_BYTES,
    MAX_OUTPUT_BYTES, MAX_OUTPUT_RECORD_BYTES, MAX_OUTPUT_RECORDS, MAX_SEED, MAX_TRANSFORMATIONS,
    TRANSFORM_CONTRACT, Transformation, parse_experiment_definition, validate_experiment_file,
};
use std::fs;
use tempfile::tempdir;

const GOLDEN_FULL_BODY: &str = r#"{"description":"Controls\t\u0001 and Unicode 漢字","limits":{"max_output_bytes":1048576,"max_output_record_bytes":1048576,"max_output_records":100000},"schema_version":"aegis.experiment/v0.2","seed":9007199254740991,"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},"title":"Golden definition — á/\"quoted\"\nline","transform_contract":"aegis.transform.v1","transformations":[{"id":"T-001","op":"remove_field","pointer":"/process/command_line","selector":{"indices":[0,2],"kind":"indices"}},{"id":"T-002","op":"replace_value","pointer":"/score","selector":{"count":1,"kind":"sample"},"value":-0.0},{"id":"T-003","op":"replace_value","pointer":"/n","selector":{"indices":[1],"kind":"indices"},"value":12345678901234567890},{"id":"T-004","op":"reorder_records","order":[1,0]},{"id":"T-005","op":"drop_record","selector":{"kind":"all"}}]}"#;
const GOLDEN_FULL_HASH: &str =
    "blake3:8dd02018a7d81b25c3cea576cdb8211f3b7fa0e25c4b33a58d79f866a9d095ce";
const GOLDEN_FULL_ID: &str = "exp_411750af9ae4d8461ae6e4127704595f";

const GOLDEN_MINIMAL_BODY: &str = r#"{"limits":{"max_output_bytes":0,"max_output_record_bytes":1,"max_output_records":0},"schema_version":"aegis.experiment/v0.2","seed":0,"source":{"ingestion_id":"ing_fedcba9876543210fedcba9876543210"},"title":"Minimal baseline","transform_contract":"aegis.transform.v1","transformations":[]}"#;
const GOLDEN_MINIMAL_HASH: &str =
    "blake3:544804185f9d72a9f2e879f77352ffec6086d411ba10ccc72ef0cbc2ba6647c0";
const GOLDEN_MINIMAL_ID: &str = "exp_f5bc313eb8d3326e6990e881b91be5fe";

const GOLDEN_FULL_INPUT: &str = r#"{
  "title": "Golden definition — á/\"quoted\"\nline",
  "transformations": [
    {
      "pointer": "/process/command_line",
      "op": "remove_field",
      "selector": {"indices": [0, 2], "kind": "indices"},
      "id": "T-001"
    },
    {
      "value": -0.0,
      "selector": {"count": 1, "kind": "sample"},
      "pointer": "/score",
      "op": "replace_value",
      "id": "T-002"
    },
    {
      "id": "T-003",
      "op": "replace_value",
      "selector": {"kind": "indices", "indices": [1]},
      "pointer": "/n",
      "value": 12345678901234567890
    },
    {"id": "T-004", "order": [1, 0], "op": "reorder_records"},
    {"selector": {"kind": "all"}, "op": "drop_record", "id": "T-005"}
  ],
  "description": "Controls\t\u0001 and Unicode 漢字",
  "transform_contract": "aegis.transform.v1",
  "seed": 9007199254740991,
  "source": {"ingestion_id": "ing_0123456789abcdef0123456789abcdef"},
  "limits": {
    "max_output_records": 100000,
    "max_output_record_bytes": 1048576,
    "max_output_bytes": 1048576
  },
  "schema_version": "aegis.experiment/v0.2"
}"#;

fn minimal_input() -> String {
    GOLDEN_MINIMAL_BODY.to_owned()
}

fn definition_with_value(raw_value: &str) -> String {
    format!(
        r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Numeric value","seed":0,"source":{{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":[{{"id":"T-001","op":"replace_value","selector":{{"kind":"all"}},"pointer":"/value","value":{raw_value}}}]}}"#
    )
}

fn definition_with_transformations(transformations: &str) -> String {
    format!(
        r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Transformations","seed":0,"source":{{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"}},"limits":{{"max_output_bytes":1048576,"max_output_records":100000,"max_output_record_bytes":1048576}},"transformations":{transformations}}}"#
    )
}

fn definition_error(input: &[u8]) -> aegisrange::experiment_contract::ExperimentDefinitionError {
    parse_experiment_definition(input).expect_err("definition must be rejected")
}

fn assert_invalid(input: &[u8], code: &str) {
    let error = definition_error(input);
    assert_eq!(error.code(), code, "{error}");
    assert_eq!(error.exit_code(), 27, "{error}");
}

fn assert_invalid_text(input: &str, code: &str) {
    assert_invalid(input.as_bytes(), code);
}

fn canonical_text(def: &aegisrange::experiment_contract::ExperimentDefinition) -> String {
    String::from_utf8(def.canonical_bytes().to_vec()).expect("canonical bytes are UTF-8")
}

// Golden vectors were independently derived from the explicit canonical JSON bytes
// and versioned BLAKE3 domains using a standalone Python BLAKE3 reference
// implementation (verified against the official empty-input vector and existing
// repository golden vectors), not by calling the functions under test.
#[test]
fn golden_full_definition_canonical_bytes_hash_and_id() {
    let def = parse_experiment_definition(GOLDEN_FULL_INPUT.as_bytes()).expect("valid golden full");
    assert_eq!(
        canonical_text(&def),
        GOLDEN_FULL_BODY,
        "canonical bytes differ from independent golden"
    );
    assert_eq!(def.definition_hash(), GOLDEN_FULL_HASH);
    assert_eq!(def.experiment_id(), GOLDEN_FULL_ID);
    assert_eq!(def.schema_version(), EXPERIMENT_SCHEMA_VERSION);
    assert_eq!(def.transform_contract(), TRANSFORM_CONTRACT);
    assert_eq!(CANONICAL_JSON_CONTRACT, "aegis.canonical-json.v1");
    assert_eq!(def.seed(), MAX_SEED);
    assert_eq!(
        def.source_ingestion_id(),
        "ing_0123456789abcdef0123456789abcdef"
    );
    assert_eq!(def.transformation_count(), 5);
    assert_eq!(def.transformations().len(), 5);
    assert!(matches!(
        &def.transformations()[0],
        Transformation::RemoveField { id, pointer, .. }
            if id == "T-001" && pointer == "/process/command_line"
    ));
    assert!(matches!(
        &def.transformations()[1],
        Transformation::ReplaceValue { id, .. } if id == "T-002"
    ));
    assert!(matches!(
        &def.transformations()[3],
        Transformation::ReorderRecords { order, .. } if order == &vec![1, 0]
    ));
}

#[test]
fn golden_minimal_definition_canonical_bytes_hash_and_id() {
    let def = parse_experiment_definition(GOLDEN_MINIMAL_BODY.as_bytes()).expect("valid minimal");
    assert_eq!(canonical_text(&def), GOLDEN_MINIMAL_BODY);
    assert_eq!(def.definition_hash(), GOLDEN_MINIMAL_HASH);
    assert_eq!(def.experiment_id(), GOLDEN_MINIMAL_ID);
    assert_eq!(def.transformation_count(), 0);
    assert!(def.description().is_none());
    let limits = def.limits();
    assert_eq!(limits.max_output_bytes, 0);
    assert_eq!(limits.max_output_records, 0);
    assert_eq!(limits.max_output_record_bytes, 1);
}

#[test]
fn whitespace_and_key_order_do_not_change_canonical_bytes_hash_or_id() {
    let canonical = parse_experiment_definition(GOLDEN_MINIMAL_BODY.as_bytes()).expect("canonical");
    let pretty = format!(
        "  \n\t{}\n",
        GOLDEN_MINIMAL_BODY.replace(':', " : ").replace(',', " , ")
    );
    let parsed_pretty = parse_experiment_definition(pretty.as_bytes()).expect("pretty");
    assert_eq!(parsed_pretty.canonical_bytes(), canonical.canonical_bytes());
    assert_eq!(parsed_pretty.definition_hash(), canonical.definition_hash());
    assert_eq!(parsed_pretty.experiment_id(), canonical.experiment_id());

    let full_a = parse_experiment_definition(GOLDEN_FULL_INPUT.as_bytes()).expect("full input");
    let full_b = parse_experiment_definition(GOLDEN_FULL_BODY.as_bytes()).expect("full canonical");
    assert_eq!(full_a.canonical_bytes(), full_b.canonical_bytes());
    assert_eq!(full_a.definition_hash(), full_b.definition_hash());
    assert_eq!(full_a.experiment_id(), full_b.experiment_id());
}

#[test]
fn meaningful_field_changes_change_identity_and_invalid_has_no_identity() {
    let base_input = minimal_input();
    let base = parse_experiment_definition(base_input.as_bytes()).expect("base");
    let changed = minimal_input().replace("Minimal baseline", "Minimal baseline 2");
    let changed_def = parse_experiment_definition(changed.as_bytes()).expect("changed");
    assert_ne!(base.canonical_bytes(), changed_def.canonical_bytes());
    assert_ne!(base.definition_hash(), changed_def.definition_hash());
    assert_ne!(base.experiment_id(), changed_def.experiment_id());

    let error = definition_error(b"{}");
    assert_eq!(error.exit_code(), 27);
}

fn field_error_code(input: &str, code: &str) {
    assert_invalid_text(input, code);
}

#[test]
fn schema_and_contract_versions_are_strict() {
    field_error_code(
        &minimal_input().replace("aegis.experiment/v0.2", "aegis.experiment/v0.1"),
        "UNSUPPORTED_EXPERIMENT_SCHEMA",
    );
    field_error_code(
        &minimal_input().replace("aegis.experiment/v0.2", "aegis.experiment/v0.3"),
        "UNSUPPORTED_EXPERIMENT_SCHEMA",
    );
    field_error_code(
        &minimal_input().replace("aegis.transform.v1", "aegis.transform.v2"),
        "UNSUPPORTED_TRANSFORM_CONTRACT",
    );
    field_error_code(
        &minimal_input().replace(r#""schema_version":"aegis.experiment/v0.2","#, ""),
        "EXPERIMENT_FIELD_MISSING",
    );
    field_error_code(
        &minimal_input().replace(
            r#""schema_version":"aegis.experiment/v0.2""#,
            r#""schema_version":1"#,
        ),
        "EXPERIMENT_FIELD_INVALID",
    );
    field_error_code(
        &minimal_input().replace(r#""transform_contract":"aegis.transform.v1","#, ""),
        "EXPERIMENT_FIELD_MISSING",
    );
}

#[test]
fn required_optional_unknown_null_and_type_rules_are_enforced() {
    for field in [
        r#""title":"Minimal baseline","#,
        r#""seed":0,"#,
        r#""source":{"ingestion_id":"ing_fedcba9876543210fedcba9876543210"},"#,
        r#""limits":{"max_output_bytes":0,"max_output_record_bytes":1,"max_output_records":0},"#,
    ] {
        field_error_code(
            &minimal_input().replace(field, ""),
            "EXPERIMENT_FIELD_MISSING",
        );
    }
    let missing_transformations = minimal_input().replace(r#","transformations":[]"#, "");
    field_error_code(&missing_transformations, "EXPERIMENT_FIELD_MISSING");
    let missing_seed = r#"{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"T","source":{"ingestion_id":"ing_fedcba9876543210fedcba9876543210"},"limits":{"max_output_bytes":0,"max_output_record_bytes":1,"max_output_records":0},"transformations":[]}"#;
    field_error_code(missing_seed, "EXPERIMENT_FIELD_MISSING");

    let unknown_root = minimal_input().replace(r#""seed":0,"#, r#""seed":0,"unknown":true,"#);
    field_error_code(&unknown_root, "EXPERIMENT_FIELD_UNKNOWN");

    let unknown_source = minimal_input().replace(
        r#""ingestion_id":"ing_fedcba9876543210fedcba9876543210""#,
        r#""ingestion_id":"ing_fedcba9876543210fedcba9876543210","extra":1"#,
    );
    field_error_code(&unknown_source, "EXPERIMENT_FIELD_UNKNOWN");

    let unknown_limits = minimal_input().replace(
        r#""max_output_bytes":0,"#,
        r#""max_output_bytes":0,"extra":0,"#,
    );
    field_error_code(&unknown_limits, "EXPERIMENT_FIELD_UNKNOWN");

    let null_description = minimal_input().replace(
        r#""title":"Minimal baseline","#,
        r#""title":"Minimal baseline","description":null,"#,
    );
    field_error_code(&null_description, "EXPERIMENT_FIELD_INVALID");

    let empty_title = minimal_input().replace("Minimal baseline", "");
    field_error_code(&empty_title, "EXPERIMENT_FIELD_INVALID");

    let long_title = "x".repeat(201);
    field_error_code(
        &minimal_input().replace("Minimal baseline", &long_title),
        "EXPERIMENT_FIELD_INVALID",
    );
    let long_description = "x".repeat(2001);
    let bad_desc = minimal_input().replace(
        r#""title":"Minimal baseline","#,
        &format!(r#""title":"Minimal baseline","description":"{long_description}","#),
    );
    field_error_code(&bad_desc, "EXPERIMENT_FIELD_INVALID");
    let valid_200_title = "x".repeat(200);
    let parsed = parse_experiment_definition(
        minimal_input()
            .replace("Minimal baseline", &valid_200_title)
            .as_bytes(),
    )
    .expect("200-character title accepted");
    assert_eq!(parsed.title(), valid_200_title);

    let null_title = r#"{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":null,"seed":0,"source":{"ingestion_id":"ing_fedcba9876543210fedcba9876543210"},"limits":{"max_output_bytes":0,"max_output_record_bytes":1,"max_output_records":0},"transformations":[]}"#;
    field_error_code(null_title, "EXPERIMENT_FIELD_INVALID");
}

#[test]
fn seed_source_and_limits_are_bounded_and_exact() {
    for bad_seed in ["-1", "1.0", "1e3", "true", "9007199254740992"] {
        let input = minimal_input().replace(r#""seed":0"#, &format!(r#""seed":{bad_seed}"#));
        assert_invalid_text(&input, "EXPERIMENT_FIELD_INVALID");
    }
    for bad_id in [
        "ing_0123456789abcdef0123456789abcde",
        "ing_0123456789ABCDEF0123456789abcdef",
        "bad_0123456789abcdef0123456789abcdef",
        "ing_fedcba9876543210fedcba9876543210x",
    ] {
        let input = minimal_input().replace("ing_fedcba9876543210fedcba9876543210", bad_id);
        assert_invalid_text(&input, "EXPERIMENT_FIELD_INVALID");
    }
    let bad_limits =
        minimal_input().replace(r#""max_output_bytes":0"#, r#""max_output_bytes":268435457"#);
    assert_invalid_text(&bad_limits, "EXPERIMENT_LIMIT_EXCEEDED");
    let zero_record = minimal_input().replace(
        r#""max_output_record_bytes":1"#,
        r#""max_output_record_bytes":0"#,
    );
    assert_invalid_text(&zero_record, "EXPERIMENT_FIELD_INVALID");
    let float_limit =
        minimal_input().replace(r#""max_output_records":0"#, r#""max_output_records":1.0"#);
    assert_invalid_text(&float_limit, "EXPERIMENT_FIELD_INVALID");
    let negative_limit =
        minimal_input().replace(r#""max_output_bytes":0"#, r#""max_output_bytes":-1"#);
    assert_invalid_text(&negative_limit, "EXPERIMENT_FIELD_INVALID");
}

#[test]
fn all_nine_operations_validate_structurally() {
    let transformations = r#"[
      {"id":"T-remove","op":"remove_field","selector":{"kind":"all"},"pointer":"/a"},
      {"id":"T-add","op":"add_field","selector":{"kind":"indices","indices":[0,3]},"pointer":"/b","value":{"nested":[1,null,true]}},
      {"id":"T-rename","op":"rename_field","selector":{"kind":"sample","count":2},"from":"/from","to":"/to"},
      {"id":"T-replace","op":"replace_value","selector":{"kind":"all"},"pointer":"/c","value":"x"},
      {"id":"T-trunc","op":"truncate_string","selector":{"kind":"all"},"pointer":"/d","max_bytes":8},
      {"id":"T-time","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":-60000},
      {"id":"T-drop","op":"drop_record","selector":{"kind":"all"}},
      {"id":"T-dup","op":"duplicate_record","selector":{"kind":"indices","indices":[0]}},
      {"id":"T-order","op":"reorder_records","order":[2,0,1]}
    ]"#;
    let def =
        parse_experiment_definition(definition_with_transformations(transformations).as_bytes())
            .expect("all operations structurally valid");
    assert_eq!(def.transformation_count(), 9);
    assert_eq!(def.transformations()[1].op(), "add_field");
    assert_eq!(def.transformations()[4].op(), "truncate_string");
    assert_eq!(def.transformations()[5].op(), "shift_timestamp");
    assert_eq!(def.transformations()[8].op(), "reorder_records");
}

#[test]
fn transformation_structural_errors_have_deterministic_categories() {
    let cases: &[(&str, &str)] = &[
        (
            r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/a","unknown":1}]"#,
            "EXPERIMENT_FIELD_UNKNOWN",
        ),
        (
            r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"}}]"#,
            "EXPERIMENT_FIELD_MISSING",
        ),
        (
            r#"[{"id":"1bad","op":"drop_record","selector":{"kind":"all"}}]"#,
            "INVALID_TRANSFORM_ID",
        ),
        (
            r#"[{"id":"bad id","op":"drop_record","selector":{"kind":"all"}}]"#,
            "INVALID_TRANSFORM_ID",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"all"}},{"id":"T-1","op":"drop_record","selector":{"kind":"all"}}]"#,
            "DUPLICATE_TRANSFORM_ID",
        ),
        (
            r#"[{"id":"T-1","op":"drop_event","selector":{"kind":"all"}}]"#,
            "UNKNOWN_TRANSFORM_OP",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"all","extra":1}}]"#,
            "INVALID_SELECTOR",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[]}}]"#,
            "INVALID_SELECTOR",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[1,1]}}]"#,
            "INVALID_SELECTOR",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[2,1]}}]"#,
            "INVALID_SELECTOR",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"indices","indices":[-1]}}]"#,
            "INVALID_SELECTOR",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"sample","count":0}}]"#,
            "INVALID_SELECTOR",
        ),
        (
            r#"[{"id":"T-1","op":"drop_record","selector":{"kind":"sample","count":1.0}}]"#,
            "INVALID_SELECTOR",
        ),
        (
            r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":""}]"#,
            "INVALID_JSON_POINTER",
        ),
        (
            r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"a/b"}]"#,
            "INVALID_JSON_POINTER",
        ),
        (
            r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/a~2b"}]"#,
            "INVALID_JSON_POINTER",
        ),
        (
            r#"[{"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/a~"}]"#,
            "INVALID_JSON_POINTER",
        ),
        (
            r#"[{"id":"T-1","op":"truncate_string","selector":{"kind":"all"},"pointer":"/a","max_bytes":1048577}]"#,
            "INVALID_TRANSFORM_PARAMETER",
        ),
        (
            r#"[{"id":"T-1","op":"truncate_string","selector":{"kind":"all"},"pointer":"/a","max_bytes":-1}]"#,
            "INVALID_TRANSFORM_PARAMETER",
        ),
        (
            r#"[{"id":"T-1","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/a","delta_ms":1.0}]"#,
            "INVALID_TRANSFORM_PARAMETER",
        ),
        (
            r#"[{"id":"T-1","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/a","delta_ms":9223372036854775808}]"#,
            "INVALID_TRANSFORM_PARAMETER",
        ),
        (
            r#"[{"id":"T-1","op":"reorder_records","order":[0]}]"#,
            "INVALID_TRANSFORM_PARAMETER",
        ),
        (
            r#"[{"id":"T-1","op":"reorder_records","order":[0,0]}]"#,
            "INVALID_TRANSFORM_PARAMETER",
        ),
        (
            r#"[{"id":"T-1","op":"reorder_records","order":[0,-1]}]"#,
            "INVALID_TRANSFORM_PARAMETER",
        ),
        (
            r#"[{"id":"T-1","op":"reorder_records","order":[1,0],"selector":{"kind":"all"}}]"#,
            "EXPERIMENT_FIELD_UNKNOWN",
        ),
        (
            r#"[{"id":"T-1","op":"add_field","selector":{"kind":"all"},"pointer":"/a"}]"#,
            "EXPERIMENT_FIELD_MISSING",
        ),
        (
            r#"[{"id":"T-1","op":"rename_field","selector":{"kind":"all"},"to":"/b"}]"#,
            "EXPERIMENT_FIELD_MISSING",
        ),
    ];
    for (transformations, code) in cases {
        assert_invalid_text(&definition_with_transformations(transformations), code);
    }
    // Valid escaped/empty/nested pointers and signed delta boundary values.
    let valid = r#"[
      {"id":"T-1","op":"remove_field","selector":{"kind":"all"},"pointer":"/"},
      {"id":"T-2","op":"remove_field","selector":{"kind":"all"},"pointer":"/a~1b/c~0d/0/e"},
      {"id":"T-3","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":-9223372036854775808},
      {"id":"T-4","op":"truncate_string","selector":{"kind":"all"},"pointer":"/s","max_bytes":0}
    ]"#;
    parse_experiment_definition(definition_with_transformations(valid).as_bytes())
        .expect("valid pointers and boundary values accepted");
}

#[test]
fn transformation_count_limit_is_64() {
    let one = r#"{"id":"T-XX","op":"drop_record","selector":{"kind":"all"}}"#;
    let mut items = Vec::new();
    for index in 0..=MAX_TRANSFORMATIONS {
        items.push(one.replace("T-XX", &format!("T-{index:03}")));
    }
    let valid = format!("[{}]", items[..MAX_TRANSFORMATIONS].join(","));
    let def = parse_experiment_definition(definition_with_transformations(&valid).as_bytes())
        .expect("64 transformations accepted");
    assert_eq!(def.transformation_count(), MAX_TRANSFORMATIONS);
    let too_many = format!("[{}]", items.join(","));
    assert_invalid_text(
        &definition_with_transformations(&too_many),
        "EXPERIMENT_LIMIT_EXCEEDED",
    );
}

#[test]
fn numeric_canonicalization_golden_vectors_and_rejections() {
    let accepted: &[(&str, &str)] = &[
        ("0", "0"),
        ("-0", "0"),
        ("42", "42"),
        ("-1", "-1"),
        ("9007199254740993", "9007199254740993"),
        ("12345678901234567890", "12345678901234567890"),
        ("18446744073709551615", "18446744073709551615"),
        ("-9223372036854775808", "-9223372036854775808"),
        ("-9223372036854775807", "-9223372036854775807"),
        ("1.0", "1.0"),
        ("1.00", "1.0"),
        ("1e0", "1.0"),
        ("1E0", "1.0"),
        ("1.50", "1.5"),
        ("1e3", "1000.0"),
        ("1.0e3", "1000.0"),
        ("1e20", "1e+20"),
        ("1e-6", "1e-6"),
        ("1e-7", "1e-7"),
        ("1.7976931348623157e308", "1.7976931348623157e+308"),
        ("5e-324", "5e-324"),
        ("0.0", "0.0"),
        ("0e0", "0.0"),
        ("-0.0", "-0.0"),
        ("-0e0", "-0.0"),
        ("-0.000", "-0.0"),
    ];
    for (raw, expected) in accepted {
        let def = parse_experiment_definition(definition_with_value(raw).as_bytes())
            .unwrap_or_else(|error| panic!("{raw} should be accepted: {error}"));
        let canonical = canonical_text(&def);
        let needle = format!(r#""value":{expected}"#);
        assert!(
            canonical.contains(&needle),
            "{raw} canonical bytes {canonical} should contain {needle}"
        );
    }
    for raw in [
        "18446744073709551616",
        "-9223372036854775809",
        "999999999999999999999999999999999999999999999999999999",
        "1e400",
        "-1e400",
        "1e-400",
        "-1e-400",
    ] {
        assert_invalid_text(
            &definition_with_value(raw),
            "EXPERIMENT_NUMBER_OUT_OF_RANGE",
        );
    }
    let max_numeric = definition_with_value("1.0");
    let parsed = parse_experiment_definition(max_numeric.as_bytes()).expect("valid float");
    assert!(!canonical_text(&parsed).contains(r#""value":1,"#));
    let int_def = parse_experiment_definition(definition_with_value("1").as_bytes()).expect("int");
    let float_def =
        parse_experiment_definition(definition_with_value("1.0").as_bytes()).expect("float");
    assert_ne!(int_def.canonical_bytes(), float_def.canonical_bytes());
    assert_ne!(int_def.experiment_id(), float_def.experiment_id());
}

#[test]
fn syntax_utf8_bom_duplicate_and_resource_limits_are_rejected() {
    assert_invalid(b"\xEF\xBB\xBF{}", "EXPERIMENT_UTF8_INVALID");
    assert_invalid(b"{\"a\":\xff}", "EXPERIMENT_UTF8_INVALID");
    for bad in [
        "",
        "   ",
        "{",
        "{} trailing",
        "{} {}",
        r#"{"a":1,}"#,
        r#"{"a":01}"#,
        r#"{"a":+1}"#,
        r#"{"a":NaN}"#,
        r#"{"a":Infinity}"#,
        r#"{"a":"unterminated}"#,
        r#"{"a":"\q"}"#,
        r#"{"a":"\ud800"}"#,
        r#"{"a":"\u12"}"#,
        "{'a':1}",
        r#"{"a":1 // comment
}"#,
    ] {
        let error = definition_error(bad.as_bytes());
        assert_eq!(error.exit_code(), 27, "{bad:?} -> {error}");
        assert!(
            matches!(
                error.code(),
                "EXPERIMENT_SYNTAX_ERROR" | "EXPERIMENT_UTF8_INVALID" | "EXPERIMENT_DUPLICATE_KEY"
            ),
            "{bad:?} -> {}",
            error.code()
        );
    }
    // Duplicate keys at root, nested source, and inside arbitrary value with escapes.
    assert_invalid_text(
        &format!(
            "{},\"seed\":0}}",
            &minimal_input()[..minimal_input().len() - 1]
        ),
        "EXPERIMENT_DUPLICATE_KEY",
    );
    let escaped_duplicate = definition_with_value(r#"{"a":1,"\u0062":2,"b":3}"#);
    assert_invalid_text(&escaped_duplicate, "EXPERIMENT_DUPLICATE_KEY");
    let nested_duplicate = minimal_input().replace(
        r#""source":{"ingestion_id":"ing_fedcba9876543210fedcba9876543210"}"#,
        r#""source":{"ingestion_id":"ing_fedcba9876543210fedcba9876543210","x":1,"\u0078":2}"#,
    );
    assert_invalid_text(&nested_duplicate, "EXPERIMENT_DUPLICATE_KEY");

    // 127 containers accepted, 128 rejected (root object + transformations array
    // + transform object + nested value arrays).
    let value_124 = format!("{}0{}", "[".repeat(124), "]".repeat(124));
    parse_experiment_definition(definition_with_value(&value_124).as_bytes())
        .expect("127 total containers accepted");
    let value_125 = format!("{}0{}", "[".repeat(125), "]".repeat(125));
    assert_invalid_text(
        &definition_with_value(&value_125),
        "EXPERIMENT_RESOURCE_LIMIT",
    );
}

#[test]
fn definition_size_limit_boundaries_and_bounded_regular_file_reader() {
    let base = minimal_input();
    let with_spaces = |total: usize| {
        let mut text = base.clone();
        while text.len() < total {
            text.push(' ');
        }
        text
    };
    let exact = with_spaces(MAX_EXPERIMENT_DEFINITION_BYTES);
    assert_eq!(exact.len(), 65_536);
    parse_experiment_definition(exact.as_bytes()).expect("exact 65,536 bytes accepted");
    let over = with_spaces(MAX_EXPERIMENT_DEFINITION_BYTES + 1);
    assert_eq!(over.len(), 65_537);
    assert_invalid_text(&over, "EXPERIMENT_BODY_TOO_LARGE");

    let dir = tempdir().expect("tempdir");
    let valid_path = dir.path().join("valid.json");
    fs::write(&valid_path, &base).expect("write valid");
    let def = validate_experiment_file(&valid_path).expect("valid file");
    assert_eq!(def.experiment_id(), GOLDEN_MINIMAL_ID);

    let exact_path = dir.path().join("exact.json");
    fs::write(&exact_path, &exact).expect("write exact");
    validate_experiment_file(&exact_path).expect("exact size file accepted");
    let over_path = dir.path().join("over.json");
    fs::write(&over_path, &over).expect("write over");
    let error = validate_experiment_file(&over_path).expect_err("over size rejected");
    assert_eq!(error.code(), "EXPERIMENT_BODY_TOO_LARGE");
    assert_eq!(error.exit_code(), 27);

    let sparse_path = dir.path().join("sparse.json");
    let sparse = fs::File::create(&sparse_path).expect("sparse create");
    sparse.set_len(16 * 1024 * 1024).expect("sparse len");
    let error = validate_experiment_file(&sparse_path).expect_err("sparse oversized rejected");
    assert_eq!(error.code(), "EXPERIMENT_BODY_TOO_LARGE");
    assert_eq!(error.exit_code(), 27);

    let missing_path = dir.path().join("missing.json");
    let error = validate_experiment_file(&missing_path).expect_err("missing file");
    assert_eq!(error.code(), "FILE_NOT_FOUND");
    assert_eq!(error.exit_code(), 3);

    let error = validate_experiment_file(dir.path()).expect_err("directory rejected");
    assert_eq!(error.code(), "IO_ERROR");
    assert_eq!(error.exit_code(), 3);

    // Bounded parse size and file validation do not create or modify files.
    let before: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    let _ = validate_experiment_file(&missing_path);
    let after: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(before.len(), after.len());
}

#[test]
fn empty_strings_long_ids_and_huge_arrays_strings_are_rejected() {
    field_error_code(
        &minimal_input().replace(
            r#""title":"Minimal baseline","#,
            r#""title":"Minimal baseline","description":"","#,
        ),
        "EXPERIMENT_FIELD_INVALID",
    );
    let long_id = "T".repeat(65);
    let long_id_input = definition_with_transformations(&format!(
        r#"[{{"id":"{long_id}","op":"drop_record","selector":{{"kind":"all"}}}}]"#
    ));
    assert_invalid_text(&long_id_input, "INVALID_TRANSFORM_ID");
    let empty_id_input = definition_with_transformations(
        r#"[{"id":"","op":"drop_record","selector":{"kind":"all"}}]"#,
    );
    assert_invalid_text(&empty_id_input, "INVALID_TRANSFORM_ID");

    let huge_array = format!("[{}]", vec!["0"; 40_000].join(","));
    assert!(huge_array.len() > MAX_EXPERIMENT_DEFINITION_BYTES);
    assert_invalid_text(
        &definition_with_value(&huge_array),
        "EXPERIMENT_BODY_TOO_LARGE",
    );

    let huge_string = format!("\"{}\"", "a".repeat(70_000));
    assert_invalid_text(
        &definition_with_value(&huge_string),
        "EXPERIMENT_BODY_TOO_LARGE",
    );

    let long_pointer = format!("/{}", "a".repeat(1_025));
    let bad_pointer = definition_with_transformations(&format!(
        r#"[{{"id":"T-1","op":"remove_field","selector":{{"kind":"all"}},"pointer":"{long_pointer}"}}]"#
    ));
    assert_invalid_text(&bad_pointer, "INVALID_JSON_POINTER");
}

#[test]
fn arbitrary_json_values_and_max_signed_delta_are_supported() {
    let value = r#"[null,true,false,"text\n",-1,0.5,{"b":[1,2],"a":{}}]"#;
    let input = definition_with_transformations(&format!(
        r#"[{{"id":"T-add","op":"add_field","selector":{{"kind":"all"}},"pointer":"/v","value":{value}}}]"#
    ));
    let def = parse_experiment_definition(input.as_bytes()).expect("arbitrary value accepted");
    assert_eq!(def.transformation_count(), 1);
    let canonical = canonical_text(&def);
    assert!(canonical.contains(r#""value":[null,true,false,"text\n",-1,0.5,{"a":{},"b":[1,2]}]"#));
    assert_eq!(MAX_OUTPUT_BYTES, 268_435_456);
    assert_eq!(MAX_OUTPUT_RECORDS, 100_000);
    assert_eq!(MAX_OUTPUT_RECORD_BYTES, 1_048_576);
}
