//! Release-mode benchmark helper for the Phase 5 transformation engine.
//!
//! This example is tooling only; it is not part of the `aegis` binary and does
//! not alter production behavior. It generates deterministic synthetic frames
//! in memory, then measures `execute_experiment_definition` writing to a caller
//! supplied temporary output path. The benchmark runner reports peak RSS from
//! `/usr/bin/time` and parses the JSON line printed here.

use aegisrange::experiment_contract::parse_experiment_definition;
use aegisrange::jsonl::Terminator;
use aegisrange::transform::{
    InputFrame, SourceEmptyLine, SourceRecord, execute_experiment_definition,
};
use std::env;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

const LIMITS: &str = r#""limits":{"max_output_bytes":268435456,"max_output_records":100000,"max_output_record_bytes":1048576}"#;

fn definition_for(scenario: &str) -> Result<String, String> {
    let transformations = match scenario {
        "baseline" | "mixed_framing" | "empty_lines" => "[]",
        "multi" => {
            r#"[
            {"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/value","value":"masked"},
            {"id":"T-2","op":"add_field","selector":{"kind":"all"},"pointer":"/extra","value":true},
            {"id":"T-3","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":1000},
            {"id":"T-4","op":"truncate_string","selector":{"kind":"all"},"pointer":"/text","max_bytes":3},
            {"id":"T-5","op":"rename_field","selector":{"kind":"all"},"from":"/text","to":"/txt"}
        ]"#
        }
        "cardinality" => {
            r#"[
            {"id":"C-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0,1]}},
            {"id":"C-2","op":"drop_record","selector":{"kind":"indices","indices":[0,2,4]}},
            {"id":"C-3","op":"reorder_records","order":[1,0]}
        ]"#
        }
        "max_record" => {
            r#"[
            {"id":"M-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/a","value":"y"}
        ]"#
        }
        other => return Err(format!("unsupported scenario: {other}")),
    };
    Ok(format!(
        r#"{{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1","title":"Benchmark {scenario}","seed":42,"source":{{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"}},{LIMITS},"transformations":{transformations}}}"#
    ))
}

fn payload(index: u64) -> Vec<u8> {
    format!(
        "{{\"id\":{index},\"text\":\"abcdef\",\"ts\":\"2024-01-01T00:00:00Z\",\"value\":{index}}}"
    )
    .into_bytes()
}

fn max_record_payload() -> Vec<u8> {
    const TARGET: usize = 1_048_576;
    let prefix = br#"{"a":"x","pad":""#;
    let suffix = br#""}"#;
    let mut payload = Vec::with_capacity(TARGET);
    payload.extend_from_slice(prefix);
    payload.resize(TARGET - suffix.len(), b'a');
    payload.extend_from_slice(suffix);
    assert_eq!(payload.len(), TARGET);
    payload
}

fn build_frames(scenario: &str, count: u64) -> Result<Vec<InputFrame>, String> {
    let record = |index: u64, line: u64, payload: Vec<u8>, terminator: Terminator| {
        SourceRecord::new(index, line, payload, terminator)
            .map(InputFrame::Record)
            .map_err(|error| error.to_string())
    };
    let empty = |line: u64, terminator: Terminator| {
        SourceEmptyLine::new(line, terminator)
            .map(InputFrame::EmptyLine)
            .map_err(|error| error.to_string())
    };
    match scenario {
        "empty_lines" => {
            let mut frames = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
            for index in 0..count {
                let terminator = if index % 2 == 0 {
                    Terminator::Lf
                } else {
                    Terminator::CrLf
                };
                frames.push(empty(index + 1, terminator)?);
            }
            Ok(frames)
        }
        "mixed_framing" => {
            let mut frames = Vec::new();
            let mut line = 1u64;
            for index in 0..count {
                if index % 7 == 0 {
                    let terminator = if (index / 7) % 2 == 0 {
                        Terminator::CrLf
                    } else {
                        Terminator::Lf
                    };
                    frames.push(empty(line, terminator)?);
                    line += 1;
                }
                let terminator = if index == count.saturating_sub(1) {
                    Terminator::None
                } else if index % 2 == 0 {
                    Terminator::Lf
                } else {
                    Terminator::CrLf
                };
                frames.push(record(index, line, payload(index), terminator)?);
                line += 1;
            }
            Ok(frames)
        }
        "max_record" => {
            if count == 0 {
                return Ok(Vec::new());
            }
            let mut frames = Vec::new();
            for record_index in 0..count {
                frames.push(record(
                    record_index,
                    record_index + 1,
                    max_record_payload(),
                    Terminator::Lf,
                )?);
            }
            Ok(frames)
        }
        "baseline" | "multi" | "cardinality" => {
            if scenario == "cardinality" && count < 5 {
                return Err("cardinality scenario requires at least 5 input records".to_owned());
            }
            let mut frames = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
            for index in 0..count {
                frames.push(record(index, index + 1, payload(index), Terminator::Lf)?);
            }
            Ok(frames)
        }
        other => Err(format!("unsupported scenario: {other}")),
    }
}

fn run() -> Result<(), String> {
    let args = env::args().collect::<Vec<_>>();
    if args.len() != 4 {
        return Err(
            "usage: bench_phase5_engine <baseline|multi|cardinality|mixed_framing|empty_lines|max_record> <count> <output-file>"
                .to_owned(),
        );
    }
    let scenario = args[1].as_str();
    let count: u64 = args[2]
        .parse()
        .map_err(|_| "count must be a non-negative integer".to_owned())?;
    let output_path = PathBuf::from(&args[3]);
    let spool_dir = output_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let definition_json = definition_for(scenario)?;
    let definition =
        parse_experiment_definition(definition_json.as_bytes()).map_err(|e| e.to_string())?;
    let frames = build_frames(scenario, count)?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output_path)
        .map_err(|e| format!("refusing to overwrite output path: {e}"))?;
    let started = Instant::now();
    let report = execute_experiment_definition(
        &definition,
        frames.into_iter().map(Ok),
        &spool_dir,
        &mut output,
    )
    .map_err(|e| e.to_string())?;
    let engine_wall_s = started.elapsed().as_secs_f64();
    output.flush().map_err(|e| e.to_string())?;
    drop(output);
    let output_size = std::fs::metadata(&output_path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    println!(
        "{{\"scenario\":\"{}\",\"engine_wall_s\":{:.9},\"input_byte_count\":{},\"input_record_count\":{},\"input_empty_line_count\":{},\"output_byte_count\":{},\"output_record_count\":{},\"output_empty_line_count\":{},\"output_file_bytes\":{},\"output_stream_hash\":\"{}\"}}",
        scenario,
        engine_wall_s,
        report.initial.byte_count,
        report.initial.record_count,
        report.initial.empty_line_count,
        report.output.byte_count,
        report.output.record_count,
        report.output.empty_line_count,
        output_size,
        report.output.stream_hash
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bench_phase5_engine error: {error}");
            ExitCode::FAILURE
        }
    }
}
