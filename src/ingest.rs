use crate::jsonl::{Frame, FrameError, JsonlLimits, JsonlReader, RawRecord, Terminator};
use crate::validation::{
    ErrorKind, ValidDocument, ValidationError, parse_unique_json, validate_value,
};
use serde::Serialize;
use serde_json::Value;
use std::io::Read;

pub const EXIT_INGEST_RECORD_PROBLEM: u8 = 11;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IngestStatus {
    Complete,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RecordIssueCode {
    RecordUtf8Invalid,
    RecordJsonInvalid,
    RecordDuplicateKey,
    RecordResourceLimit,
    RecordSchemaInvalid,
    RecordTooLarge,
}

impl RecordIssueCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RecordUtf8Invalid => "RECORD_UTF8_INVALID",
            Self::RecordJsonInvalid => "RECORD_JSON_INVALID",
            Self::RecordDuplicateKey => "RECORD_DUPLICATE_KEY",
            Self::RecordResourceLimit => "RECORD_RESOURCE_LIMIT",
            Self::RecordSchemaInvalid => "RECORD_SCHEMA_INVALID",
            Self::RecordTooLarge => "RECORD_TOO_LARGE",
        }
    }

    pub const fn exit_code(self) -> u8 {
        match self {
            Self::RecordTooLarge => crate::validation::EXIT_TOO_LARGE,
            Self::RecordDuplicateKey => crate::validation::EXIT_DUPLICATE_KEY,
            Self::RecordResourceLimit => crate::validation::EXIT_RESOURCE_LIMIT,
            Self::RecordUtf8Invalid | Self::RecordJsonInvalid | Self::RecordSchemaInvalid => {
                EXIT_INGEST_RECORD_PROBLEM
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordProblem {
    pub code: RecordIssueCode,
    pub message: String,
}

impl RecordProblem {
    fn new(code: RecordIssueCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Successful interpretation of one payload. A plain JSON document is not an
/// AEGIS event; an AEGIS envelope is validated through `ValidDocument`.
#[derive(Debug, Clone, PartialEq)]
pub enum ParsedPayload {
    Validated(ValidDocument),
    Json(Value),
}

/// One record-level problem with the byte location needed to inspect the input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IngestIssue {
    pub code: RecordIssueCode,
    pub message: String,
    pub record_index: u64,
    pub line_number: u64,
    pub payload_start: u64,
    pub payload_len: u64,
    pub payload_end: u64,
    pub terminator: Option<Terminator>,
    pub terminator_len: u64,
    pub next_offset: Option<u64>,
}

impl IngestIssue {
    pub(crate) fn from_problem(record: &RawRecord, problem: RecordProblem) -> Self {
        Self {
            code: problem.code,
            message: problem.message,
            record_index: record.record_index(),
            line_number: record.line_number(),
            payload_start: record.payload_start(),
            payload_len: record.payload_len(),
            payload_end: record.payload_end(),
            terminator: Some(record.terminator()),
            terminator_len: record.terminator_len(),
            next_offset: Some(record.next_offset()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IngestReport {
    pub status: IngestStatus,
    pub records_found: u64,
    pub records_valid: u64,
    pub records_invalid: u64,
    pub empty_lines: u64,
    pub bytes_processed: u64,
    pub issues: Vec<IngestIssue>,
}

impl IngestReport {
    pub(crate) fn new() -> Self {
        Self {
            status: IngestStatus::Complete,
            records_found: 0,
            records_valid: 0,
            records_invalid: 0,
            empty_lines: 0,
            bytes_processed: 0,
            issues: Vec::new(),
        }
    }

    pub fn exit_code(&self) -> u8 {
        self.issues
            .first()
            .map_or(0, |issue| issue.code.exit_code())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("{0}")]
    Frame(#[from] FrameError),
}

impl IngestError {
    pub fn code(&self) -> &'static str {
        self.frame().code()
    }

    pub fn exit_code(&self) -> u8 {
        match self.frame() {
            FrameError::Io { .. } => crate::validation::EXIT_IO,
            FrameError::RecordTooLarge { .. }
            | FrameError::DatasetTooLarge { .. }
            | FrameError::TooManyRecords { .. } => crate::validation::EXIT_TOO_LARGE,
        }
    }

    fn frame(&self) -> &FrameError {
        match self {
            Self::Frame(frame) => frame,
        }
    }
}

/// Interprets one raw payload. UTF-8 is checked before JSON parsing so invalid
/// bytes are reported as such; JSON parsing keeps duplicate-key and depth
/// checks; AEGIS envelopes go through the existing validation boundary.
pub fn interpret_payload(payload: &[u8]) -> Result<ParsedPayload, RecordProblem> {
    if payload.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(RecordProblem::new(
            RecordIssueCode::RecordUtf8Invalid,
            "UTF-8 BOM is not accepted",
        ));
    }
    if let Err(error) = std::str::from_utf8(payload) {
        return Err(RecordProblem::new(
            RecordIssueCode::RecordUtf8Invalid,
            format!("payload is not valid UTF-8: {error}"),
        ));
    }

    let value = parse_unique_json(payload).map_err(map_parse_error)?;
    if is_aegis_envelope(&value) {
        validate_value(value)
            .map(ParsedPayload::Validated)
            .map_err(map_validation_error)
    } else {
        Ok(ParsedPayload::Json(value))
    }
}

fn is_aegis_envelope(value: &Value) -> bool {
    value
        .get("schema_version")
        .and_then(Value::as_str)
        .is_some_and(|version| {
            version.starts_with("aegis.event/") || version.starts_with("aegis.experiment/")
        })
}

fn map_parse_error(error: ValidationError) -> RecordProblem {
    let code = match error.kind() {
        ErrorKind::DuplicateKey => RecordIssueCode::RecordDuplicateKey,
        ErrorKind::ResourceLimit => RecordIssueCode::RecordResourceLimit,
        _ => RecordIssueCode::RecordJsonInvalid,
    };
    RecordProblem::new(code, error.to_string())
}

fn map_validation_error(error: ValidationError) -> RecordProblem {
    let code = match error.kind() {
        ErrorKind::DuplicateKey => RecordIssueCode::RecordDuplicateKey,
        ErrorKind::ResourceLimit => RecordIssueCode::RecordResourceLimit,
        _ => RecordIssueCode::RecordSchemaInvalid,
    };
    RecordProblem::new(code, error.to_string())
}

/// Consumes frames fail-fast. Record-level problems are returned in the
/// report; read/dataset/resource failures are fatal `IngestError`s.
pub fn ingest_reader<R: Read>(reader: R, limits: JsonlLimits) -> Result<IngestReport, IngestError> {
    let mut jsonl = JsonlReader::new(reader, limits);
    let mut report = IngestReport::new();

    loop {
        match jsonl.next_frame() {
            Ok(Some(Frame::EmptyLine(empty))) => {
                report.empty_lines = report.empty_lines.saturating_add(1);
                report.bytes_processed = empty.next_offset();
            }
            Ok(Some(Frame::Record(record))) => {
                report.records_found = report.records_found.saturating_add(1);
                report.bytes_processed = record.next_offset();
                match interpret_payload(record.payload()) {
                    Ok(_) => {
                        report.records_valid = report.records_valid.saturating_add(1);
                    }
                    Err(problem) => {
                        report.records_invalid = report.records_invalid.saturating_add(1);
                        report
                            .issues
                            .push(IngestIssue::from_problem(&record, problem));
                        report.status = IngestStatus::Failed;
                        break;
                    }
                }
            }
            Ok(None) => break,
            Err(FrameError::RecordTooLarge {
                offset,
                limit,
                line_number,
                record_index,
                bytes_seen,
            }) => {
                report.records_found = report.records_found.saturating_add(1);
                report.records_invalid = report.records_invalid.saturating_add(1);
                report.status = IngestStatus::Failed;
                report.issues.push(IngestIssue {
                    code: RecordIssueCode::RecordTooLarge,
                    message: format!("record exceeds the limit of {limit} bytes"),
                    record_index,
                    line_number,
                    payload_start: offset,
                    payload_len: bytes_seen,
                    payload_end: offset.saturating_add(bytes_seen),
                    terminator: None,
                    terminator_len: 0,
                    next_offset: None,
                });
                break;
            }
            Err(error) => return Err(IngestError::from(error)),
        }
    }

    Ok(report)
}

pub fn ingest_bytes(input: &[u8], limits: JsonlLimits) -> Result<IngestReport, IngestError> {
    ingest_reader(input, limits)
}
