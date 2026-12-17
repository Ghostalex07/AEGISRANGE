#![allow(dead_code)] // Internal engine/spool APIs are exercised by tests and consumed in Phase 5.3.

use crate::experiment_contract::{
    ExperimentDefinition, ExperimentLimits, JsonValue, MAX_JSON_DEPTH, Selector, Transformation,
    canonicalize_json_value, parse_json_value,
};
use crate::hashing::{
    ExperimentStreamHasher, experiment_selector_rank, is_valid_blake3_hash, payload_hash,
    record_hash,
};
use crate::jsonl::Terminator;
use crate::replay::ReplayRecord;
use crate::validation::{EXIT_IO, EXIT_TRANSFORMATION_FAILED};
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

const CODE_OUTPUT_IO_ERROR: &str = "OUTPUT_IO_ERROR";
const CODE_OUTPUT_LIMIT: &str = "TRANSFORM_OUTPUT_LIMIT";
const CODE_FRAME_INVALID: &str = "TRANSFORM_FRAME_INVALID";
const CODE_SELECTOR_INVALID: &str = "TRANSFORM_SELECTOR_INVALID";
const CODE_TARGET_MISSING: &str = "TRANSFORM_TARGET_MISSING";
const CODE_WRITER_STATE: &str = "TRANSFORM_WRITER_STATE";
const CODE_SPOOL_IO_ERROR: &str = "TRANSFORM_SPOOL_IO_ERROR";
const CODE_INTERNAL_STATE: &str = "TRANSFORM_INTERNAL_STATE";
const CODE_RECORD_JSON_INVALID: &str = "TRANSFORM_RECORD_JSON_INVALID";
const CODE_JSON_DEPTH_EXCEEDED: &str = "TRANSFORM_JSON_DEPTH_EXCEEDED";
const CODE_TYPE_MISMATCH: &str = "TRANSFORM_TYPE_MISMATCH";
const CODE_TARGET_EXISTS: &str = "TRANSFORM_TARGET_EXISTS";
const CODE_ORDER_INVALID: &str = "TRANSFORM_ORDER_INVALID";
const CODE_TIMESTAMP_INVALID: &str = "TRANSFORM_TIMESTAMP_INVALID";
const CODE_TIMESTAMP_OVERFLOW: &str = "TRANSFORM_TIMESTAMP_OVERFLOW";

const SPOOL_MAGIC: &[u8; 8] = b"AEGS5S01";
static NEXT_SPOOL_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputLimitKind {
    MaxOutputBytes,
    MaxOutputRecords,
    MaxOutputRecordBytes,
}

impl OutputLimitKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MaxOutputBytes => "max_output_bytes",
            Self::MaxOutputRecords => "max_output_records",
            Self::MaxOutputRecordBytes => "max_output_record_bytes",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WriteLocation {
    working_index: Option<u64>,
    source_record_index: Option<u64>,
    step_index: Option<u64>,
    transform_id: Option<String>,
}

impl WriteLocation {
    fn from_record(working_index: u64, record: &WorkingRecord) -> Self {
        let application = record.lineage.last_application.as_ref();
        Self {
            working_index: Some(working_index),
            source_record_index: Some(record.lineage.source_record_index),
            step_index: application.map(|app| app.step_index),
            transform_id: application.map(|app| app.transform_id.clone()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TransformError {
    #[error("I/O error: {source}")]
    Write {
        #[source]
        source: io::Error,
    },
    #[error("spool I/O error: {message}")]
    SpoolIo { message: String },
    #[error("selector error: {message}")]
    Selector { code: &'static str, message: String },
    #[error("frame error: {message}")]
    Frame {
        record_index: Option<u64>,
        line_number: Option<u64>,
        message: String,
    },
    #[error("output limit exceeded: {message}")]
    OutputLimit {
        kind: OutputLimitKind,
        limit: u64,
        attempted: u64,
        message: String,
        step_index: Option<u64>,
        transform_id: Option<String>,
        working_index: Option<u64>,
        source_record_index: Option<u64>,
    },
    #[error("operation failed: {code}: {message}")]
    Operation {
        code: &'static str,
        message: String,
        step_index: u64,
        transform_id: String,
        working_index: Option<u64>,
        source_record_index: Option<u64>,
        line_number: Option<u64>,
    },
    #[error("writer state error: {message}")]
    WriterState { message: String },
    #[error("evidence stream error: {message}")]
    Evidence {
        code: &'static str,
        exit_code: u8,
        message: Box<str>,
    },
}

impl TransformError {
    pub fn code(&self) -> &str {
        match self {
            Self::Write { .. } => CODE_OUTPUT_IO_ERROR,
            Self::SpoolIo { .. } => CODE_SPOOL_IO_ERROR,
            Self::Selector { code, .. } => code,
            Self::Frame { .. } => CODE_FRAME_INVALID,
            Self::OutputLimit { .. } => CODE_OUTPUT_LIMIT,
            Self::Operation { code, .. } => code,
            Self::WriterState { .. } => CODE_WRITER_STATE,
            Self::Evidence { code, .. } => code,
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Write { .. } | Self::SpoolIo { .. } => EXIT_IO,
            Self::Evidence { exit_code, .. } => *exit_code,
            Self::Selector { .. }
            | Self::Frame { .. }
            | Self::OutputLimit { .. }
            | Self::Operation { .. }
            | Self::WriterState { .. } => EXIT_TRANSFORMATION_FAILED,
        }
    }

    pub fn write_error_kind(&self) -> Option<io::ErrorKind> {
        match self {
            Self::Write { source } => Some(source.kind()),
            _ => None,
        }
    }

    pub fn step_index(&self) -> Option<u64> {
        match self {
            Self::OutputLimit { step_index, .. } => *step_index,
            Self::Operation { step_index, .. } => Some(*step_index),
            _ => None,
        }
    }

    pub fn transform_id(&self) -> Option<&str> {
        match self {
            Self::OutputLimit { transform_id, .. } => transform_id.as_deref(),
            Self::Operation { transform_id, .. } => Some(transform_id),
            _ => None,
        }
    }

    pub fn working_index(&self) -> Option<u64> {
        match self {
            Self::OutputLimit { working_index, .. } | Self::Operation { working_index, .. } => {
                *working_index
            }
            _ => None,
        }
    }

    pub fn source_record_index(&self) -> Option<u64> {
        match self {
            Self::OutputLimit {
                source_record_index,
                ..
            }
            | Self::Operation {
                source_record_index,
                ..
            } => *source_record_index,
            Self::Frame { record_index, .. } => *record_index,
            _ => None,
        }
    }

    pub fn line_number(&self) -> Option<u64> {
        match self {
            Self::Operation { line_number, .. } => *line_number,
            Self::Frame { line_number, .. } => *line_number,
            _ => None,
        }
    }

    pub fn output_limit_kind(&self) -> Option<OutputLimitKind> {
        match self {
            Self::OutputLimit { kind, .. } => Some(*kind),
            _ => None,
        }
    }

    pub fn output_limit_limit(&self) -> Option<u64> {
        match self {
            Self::OutputLimit { limit, .. } => Some(*limit),
            _ => None,
        }
    }

    pub fn output_limit_attempted(&self) -> Option<u64> {
        match self {
            Self::OutputLimit { attempted, .. } => Some(*attempted),
            _ => None,
        }
    }

    fn frame(
        record_index: Option<u64>,
        line_number: Option<u64>,
        message: impl Into<String>,
    ) -> Self {
        Self::Frame {
            record_index,
            line_number,
            message: message.into(),
        }
    }

    fn spool_io(message: impl Into<String>) -> Self {
        Self::SpoolIo {
            message: message.into(),
        }
    }

    fn writer_state(message: impl Into<String>) -> Self {
        Self::WriterState {
            message: message.into(),
        }
    }

    fn output_limit(
        kind: OutputLimitKind,
        limit: u64,
        attempted: u64,
        location: Option<&WriteLocation>,
    ) -> Self {
        let message = format!(
            "{} limit {limit} exceeded by attempted value {attempted}",
            kind.as_str()
        );
        Self::OutputLimit {
            kind,
            limit,
            attempted,
            message,
            step_index: location.and_then(|loc| loc.step_index),
            transform_id: location.and_then(|loc| loc.transform_id.clone()),
            working_index: location.and_then(|loc| loc.working_index),
            source_record_index: location.and_then(|loc| loc.source_record_index),
        }
    }
}

fn spool_error(error: io::Error) -> TransformError {
    TransformError::spool_io(error.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRecord {
    record_index: u64,
    line_number: u64,
    payload: Vec<u8>,
    terminator: Terminator,
    payload_hash: String,
    record_hash: String,
}

impl SourceRecord {
    pub fn new(
        record_index: u64,
        line_number: u64,
        payload: Vec<u8>,
        terminator: Terminator,
    ) -> Result<Self, TransformError> {
        if line_number == 0 {
            return Err(TransformError::frame(
                Some(record_index),
                Some(line_number),
                "record line number must be >= 1",
            ));
        }
        if payload.is_empty() {
            return Err(TransformError::frame(
                Some(record_index),
                Some(line_number),
                "empty-line frames must not be represented as records",
            ));
        }
        if payload.iter().any(|byte| matches!(byte, b'\n' | b'\r')) {
            return Err(TransformError::frame(
                Some(record_index),
                Some(line_number),
                "record payload must not contain raw LF or CR bytes; framing belongs to the terminator",
            ));
        }
        let payload_digest = payload_hash(&payload);
        let record_digest = record_hash(&payload, terminator);
        Ok(Self {
            record_index,
            line_number,
            payload,
            terminator,
            payload_hash: payload_digest,
            record_hash: record_digest,
        })
    }

    pub fn record_index(&self) -> u64 {
        self.record_index
    }

    pub fn line_number(&self) -> u64 {
        self.line_number
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub fn terminator(&self) -> Terminator {
        self.terminator
    }

    pub fn payload_hash(&self) -> &str {
        &self.payload_hash
    }

    pub fn record_hash(&self) -> &str {
        &self.record_hash
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceEmptyLine {
    line_number: u64,
    terminator: Terminator,
}

impl SourceEmptyLine {
    pub fn new(line_number: u64, terminator: Terminator) -> Result<Self, TransformError> {
        if line_number == 0 {
            return Err(TransformError::frame(
                None,
                Some(line_number),
                "empty-line line number must be >= 1",
            ));
        }
        if terminator == Terminator::None {
            return Err(TransformError::frame(
                None,
                Some(line_number),
                "empty-line frame requires LF or CRLF terminator",
            ));
        }
        Ok(Self {
            line_number,
            terminator,
        })
    }

    pub fn line_number(&self) -> u64 {
        self.line_number
    }

    pub fn terminator(&self) -> Terminator {
        self.terminator
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputFrame {
    Record(SourceRecord),
    EmptyLine(SourceEmptyLine),
}

impl InputFrame {
    /// Convert one verified replay frame into the transformation input model.
    /// Empty lines remain empty lines; they are never coerced into records.
    pub fn from_replay_record(record: ReplayRecord) -> Result<Self, TransformError> {
        match record.record_index {
            Some(record_index) => Ok(Self::Record(SourceRecord::new(
                record_index,
                record.line_number,
                record.payload,
                record.terminator,
            )?)),
            None => {
                if !record.payload.is_empty() {
                    return Err(TransformError::frame(
                        None,
                        Some(record.line_number),
                        "empty-line replay frame must not contain payload bytes",
                    ));
                }
                Ok(Self::EmptyLine(SourceEmptyLine::new(
                    record.line_number,
                    record.terminator,
                )?))
            }
        }
    }
}

impl TryFrom<ReplayRecord> for InputFrame {
    type Error = TransformError;

    fn try_from(record: ReplayRecord) -> Result<Self, Self::Error> {
        Self::from_replay_record(record)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadState {
    Original,
    Canonical,
}

impl PayloadState {
    pub const fn is_modified(self) -> bool {
        matches!(self, Self::Canonical)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Canonical => "canonical",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordApplication {
    step_index: u64,
    transform_id: String,
    op: String,
}

impl RecordApplication {
    pub fn step_index(&self) -> u64 {
        self.step_index
    }

    pub fn transform_id(&self) -> &str {
        &self.transform_id
    }

    pub fn op(&self) -> &str {
        &self.op
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordLineage {
    source_record_index: u64,
    source_line_number: u64,
    copy_ordinal: u64,
    original_terminator: Terminator,
    original_payload_hash: String,
    original_record_hash: String,
    last_application: Option<RecordApplication>,
}

impl RecordLineage {
    pub fn source_record_index(&self) -> u64 {
        self.source_record_index
    }

    pub fn source_line_number(&self) -> u64 {
        self.source_line_number
    }

    pub fn copy_ordinal(&self) -> u64 {
        self.copy_ordinal
    }

    pub fn original_terminator(&self) -> Terminator {
        self.original_terminator
    }

    pub fn original_payload_hash(&self) -> &str {
        &self.original_payload_hash
    }

    pub fn original_record_hash(&self) -> &str {
        &self.original_record_hash
    }

    pub fn last_application(&self) -> Option<&RecordApplication> {
        self.last_application.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkingRecord {
    lineage: RecordLineage,
    payload: Vec<u8>,
    state: PayloadState,
}

impl WorkingRecord {
    fn from_source(source: SourceRecord) -> Self {
        let lineage = RecordLineage {
            source_record_index: source.record_index,
            source_line_number: source.line_number,
            copy_ordinal: 0,
            original_terminator: source.terminator,
            original_payload_hash: source.payload_hash,
            original_record_hash: source.record_hash,
            last_application: None,
        };
        Self {
            lineage,
            payload: source.payload,
            state: PayloadState::Original,
        }
    }

    pub(crate) fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub(crate) fn state(&self) -> PayloadState {
        self.state
    }

    pub(crate) fn lineage(&self) -> &RecordLineage {
        &self.lineage
    }

    pub(crate) fn apply_canonical(
        &mut self,
        payload: Vec<u8>,
        application: RecordApplication,
    ) -> Result<(), TransformError> {
        if payload.is_empty() {
            return Err(TransformError::frame(
                Some(self.lineage.source_record_index),
                Some(self.lineage.source_line_number),
                "canonical record payload must not be empty",
            ));
        }
        self.payload = payload;
        self.state = PayloadState::Canonical;
        self.lineage.last_application = Some(application);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecordFrame {
    pub(crate) slot_terminator: Terminator,
    pub(crate) record: WorkingRecord,
}

impl RecordFrame {
    fn from_source(source: SourceRecord) -> Self {
        let slot_terminator = source.terminator;
        Self {
            slot_terminator,
            record: WorkingRecord::from_source(source),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmptyLineFrame {
    pub(crate) source_line_number: u64,
    pub(crate) terminator: Terminator,
}

impl EmptyLineFrame {
    fn from_source(source: SourceEmptyLine) -> Self {
        Self {
            source_line_number: source.line_number,
            terminator: source.terminator,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorkingFrame {
    Record(RecordFrame),
    EmptyLine(EmptyLineFrame),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SelectionEntry {
    key: [u8; 32],
    index: u64,
}

impl PartialOrd for SelectionEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SelectionEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key
            .cmp(&other.key)
            .then_with(|| self.index.cmp(&other.index))
    }
}

fn resolve_selector_raw(
    selector: &Selector,
    record_count: u64,
    seed: u64,
    step_index: u64,
) -> Result<Vec<u64>, (&'static str, String)> {
    match selector {
        Selector::All => {
            if record_count == 0 {
                return Err((
                    CODE_TARGET_MISSING,
                    "selector 'all' matched no records".to_owned(),
                ));
            }
            let count = usize::try_from(record_count).map_err(|_| {
                (
                    CODE_SELECTOR_INVALID,
                    "record count cannot be represented on this platform".to_owned(),
                )
            })?;
            let mut selected = Vec::new();
            selected.try_reserve_exact(count).map_err(|_| {
                (
                    CODE_SELECTOR_INVALID,
                    "record count exceeds available selector capacity".to_owned(),
                )
            })?;
            selected.extend(0..record_count);
            Ok(selected)
        }
        Selector::Indices(indices) => {
            if indices.is_empty() {
                return Err((
                    CODE_SELECTOR_INVALID,
                    "selector 'indices' must not be empty".to_owned(),
                ));
            }
            for pair in indices.windows(2) {
                if pair[1] <= pair[0] {
                    return Err((
                        CODE_SELECTOR_INVALID,
                        "selector 'indices' must be unique and strictly ascending".to_owned(),
                    ));
                }
            }
            for &index in indices {
                if index >= record_count {
                    return Err((
                        CODE_TARGET_MISSING,
                        format!(
                            "selector index {index} is out of range for {record_count} records"
                        ),
                    ));
                }
            }
            Ok(indices.clone())
        }
        Selector::Sample { count } => {
            if *count == 0 {
                return Err((
                    CODE_SELECTOR_INVALID,
                    "selector 'sample' count must be >= 1".to_owned(),
                ));
            }
            if *count > record_count {
                return Err((
                    CODE_TARGET_MISSING,
                    format!(
                        "selector sample count {} exceeds available records {record_count}",
                        *count
                    ),
                ));
            }
            let count_usize = usize::try_from(*count).map_err(|_| {
                (
                    CODE_SELECTOR_INVALID,
                    "sample count cannot be represented on this platform".to_owned(),
                )
            })?;
            let mut heap: BinaryHeap<SelectionEntry> = BinaryHeap::new();
            heap.try_reserve(count_usize).map_err(|_| {
                (
                    CODE_SELECTOR_INVALID,
                    "sample count exceeds available selector capacity".to_owned(),
                )
            })?;
            for working_index in 0..record_count {
                let entry = SelectionEntry {
                    key: experiment_selector_rank(seed, step_index, working_index),
                    index: working_index,
                };
                if heap.len() < count_usize {
                    heap.push(entry);
                } else if let Some(largest) = heap.peek()
                    && entry < *largest
                {
                    heap.pop();
                    heap.push(entry);
                }
            }
            let mut selected: Vec<u64> = heap.into_iter().map(|entry| entry.index).collect();
            selected.sort_unstable();
            Ok(selected)
        }
    }
}

/// Deterministically resolve a definition selector against the current record stream.
/// Returned indices are in ascending current-record-position order.
pub fn resolve_selector(
    selector: &Selector,
    record_count: u64,
    seed: u64,
    step_index: u64,
) -> Result<Vec<u64>, TransformError> {
    resolve_selector_raw(selector, record_count, seed, step_index)
        .map_err(|(code, message)| TransformError::Selector { code, message })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StreamStats {
    pub byte_count: u64,
    pub record_count: u64,
    pub empty_line_count: u64,
    pub stream_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepSummary {
    pub step_index: u64,
    pub transform_id: String,
    pub op: String,
    pub affected_record_count: u64,
    pub before_stream_hash: String,
    pub after_stream_hash: String,
    pub output_byte_count: u64,
    pub output_record_count: u64,
    pub output_empty_line_count: u64,
}

/// Incremental writer for derived JSONL streams with strict framing and output limits.
pub struct DerivedWriter<W: Write> {
    writer: W,
    limits: ExperimentLimits,
    byte_count: u64,
    record_count: u64,
    empty_line_count: u64,
    hasher: ExperimentStreamHasher,
    last_was_none: bool,
    failed: bool,
}

impl<W: Write> DerivedWriter<W> {
    pub fn new(writer: W, limits: ExperimentLimits) -> Self {
        Self {
            writer,
            limits,
            byte_count: 0,
            record_count: 0,
            empty_line_count: 0,
            hasher: ExperimentStreamHasher::new(),
            last_was_none: false,
            failed: false,
        }
    }

    pub fn limits(&self) -> ExperimentLimits {
        self.limits
    }

    pub fn stats(&self) -> Result<StreamStats, TransformError> {
        if self.failed {
            return Err(TransformError::writer_state(
                "writer statistics are unavailable after an error",
            ));
        }
        Ok(StreamStats {
            byte_count: self.byte_count,
            record_count: self.record_count,
            empty_line_count: self.empty_line_count,
            stream_hash: self.hasher.finalize(),
        })
    }

    pub fn write_record(
        &mut self,
        payload: &[u8],
        terminator: Terminator,
    ) -> Result<(), TransformError> {
        self.write_record_located(payload, terminator, None)
    }

    pub fn write_input_frame(&mut self, frame: &InputFrame) -> Result<(), TransformError> {
        match frame {
            InputFrame::Record(record) => self.write_record(record.payload(), record.terminator()),
            InputFrame::EmptyLine(empty) => self.write_empty_line(empty.terminator()),
        }
    }

    pub fn write_empty_line(&mut self, terminator: Terminator) -> Result<(), TransformError> {
        if self.failed {
            return Err(TransformError::writer_state(
                "writer cannot accept input after an earlier error",
            ));
        }
        let result = self.write_empty_line_inner(terminator);
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn write_record_located(
        &mut self,
        payload: &[u8],
        terminator: Terminator,
        location: Option<&WriteLocation>,
    ) -> Result<(), TransformError> {
        if self.failed {
            return Err(TransformError::writer_state(
                "writer cannot accept input after an earlier error",
            ));
        }
        let result = self.write_record_inner(payload, terminator, location);
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn write_record_inner(
        &mut self,
        payload: &[u8],
        terminator: Terminator,
        location: Option<&WriteLocation>,
    ) -> Result<(), TransformError> {
        if self.last_was_none {
            return Err(TransformError::frame(
                location.and_then(|loc| loc.source_record_index),
                None,
                "record frame cannot follow a NONE-terminated record",
            ));
        }
        if payload.is_empty() {
            return Err(TransformError::frame(
                location.and_then(|loc| loc.source_record_index),
                None,
                "record payload must not be empty",
            ));
        }
        if payload.iter().any(|byte| matches!(byte, b'\n' | b'\r')) {
            return Err(TransformError::frame(
                location.and_then(|loc| loc.source_record_index),
                None,
                "record payload must not contain raw CR or LF bytes",
            ));
        }
        let payload_len = u64::try_from(payload.len()).map_err(|_| {
            TransformError::output_limit(
                OutputLimitKind::MaxOutputRecordBytes,
                self.limits.max_output_record_bytes,
                u64::MAX,
                location,
            )
        })?;
        if payload_len > self.limits.max_output_record_bytes {
            return Err(TransformError::output_limit(
                OutputLimitKind::MaxOutputRecordBytes,
                self.limits.max_output_record_bytes,
                payload_len,
                location,
            ));
        }
        let next_records = self.record_count.checked_add(1).ok_or_else(|| {
            TransformError::output_limit(
                OutputLimitKind::MaxOutputRecords,
                self.limits.max_output_records,
                u64::MAX,
                location,
            )
        })?;
        if next_records > self.limits.max_output_records {
            return Err(TransformError::output_limit(
                OutputLimitKind::MaxOutputRecords,
                self.limits.max_output_records,
                next_records,
                location,
            ));
        }
        let terminator_len = terminator.len();
        let frame_bytes = payload_len.checked_add(terminator_len).ok_or_else(|| {
            TransformError::output_limit(
                OutputLimitKind::MaxOutputBytes,
                self.limits.max_output_bytes,
                u64::MAX,
                location,
            )
        })?;
        let next_bytes = self.byte_count.checked_add(frame_bytes).ok_or_else(|| {
            TransformError::output_limit(
                OutputLimitKind::MaxOutputBytes,
                self.limits.max_output_bytes,
                u64::MAX,
                location,
            )
        })?;
        if next_bytes > self.limits.max_output_bytes {
            return Err(TransformError::output_limit(
                OutputLimitKind::MaxOutputBytes,
                self.limits.max_output_bytes,
                next_bytes,
                location,
            ));
        }
        self.writer
            .write_all(payload)
            .map_err(|source| TransformError::Write { source })?;
        if !terminator.is_empty() {
            self.writer
                .write_all(terminator.as_bytes())
                .map_err(|source| TransformError::Write { source })?;
        }
        self.hasher.update(payload);
        self.hasher.update(terminator.as_bytes());
        self.byte_count = next_bytes;
        self.record_count = next_records;
        self.last_was_none = terminator == Terminator::None;
        Ok(())
    }

    fn write_empty_line_inner(&mut self, terminator: Terminator) -> Result<(), TransformError> {
        if self.last_was_none {
            return Err(TransformError::frame(
                None,
                None,
                "empty-line frame cannot follow a NONE-terminated record",
            ));
        }
        if terminator == Terminator::None {
            return Err(TransformError::frame(
                None,
                None,
                "empty-line frame requires LF or CRLF terminator",
            ));
        }
        let terminator_len = terminator.len();
        let next_bytes = self.byte_count.checked_add(terminator_len).ok_or_else(|| {
            TransformError::output_limit(
                OutputLimitKind::MaxOutputBytes,
                self.limits.max_output_bytes,
                u64::MAX,
                None,
            )
        })?;
        if next_bytes > self.limits.max_output_bytes {
            return Err(TransformError::output_limit(
                OutputLimitKind::MaxOutputBytes,
                self.limits.max_output_bytes,
                next_bytes,
                None,
            ));
        }
        let next_empty_lines = self
            .empty_line_count
            .checked_add(1)
            .ok_or_else(|| TransformError::writer_state("empty-line counter overflow"))?;
        self.writer
            .write_all(terminator.as_bytes())
            .map_err(|source| TransformError::Write { source })?;
        self.hasher.update(terminator.as_bytes());
        self.byte_count = next_bytes;
        self.empty_line_count = next_empty_lines;
        Ok(())
    }

    pub fn finish(mut self) -> Result<StreamStats, TransformError> {
        if self.failed {
            return Err(TransformError::writer_state(
                "writer cannot finish after an earlier error",
            ));
        }
        self.writer
            .flush()
            .map_err(|source| TransformError::Write { source })?;
        Ok(StreamStats {
            byte_count: self.byte_count,
            record_count: self.record_count,
            empty_line_count: self.empty_line_count,
            stream_hash: self.hasher.finalize(),
        })
    }
}

pub(crate) struct TempSpool {
    path: PathBuf,
    file: File,
    limits: Option<ExperimentLimits>,
    byte_count: u64,
    record_count: u64,
    empty_line_count: u64,
    last_was_none: bool,
    max_payload_len: usize,
}

impl TempSpool {
    fn create(directory: &Path) -> Result<Self, TransformError> {
        Self::create_with_limits(directory, None)
    }

    fn create_limited(directory: &Path, limits: ExperimentLimits) -> Result<Self, TransformError> {
        Self::create_with_limits(directory, Some(limits))
    }

    fn create_with_limits(
        directory: &Path,
        limits: Option<ExperimentLimits>,
    ) -> Result<Self, TransformError> {
        let directory = directory.canonicalize().map_err(|error| {
            TransformError::spool_io(format!(
                "cannot resolve spool directory '{}': {error}",
                directory.display()
            ))
        })?;
        let random = {
            use std::io::Read as _;
            std::fs::File::open("/dev/urandom")
                .ok()
                .and_then(|mut file| {
                    let mut bytes = [0u8; 8];
                    file.read_exact(&mut bytes).ok()?;
                    Some(u64::from_ne_bytes(bytes))
                })
        };
        for _ in 0..1_000u32 {
            let id = NEXT_SPOOL_ID.fetch_add(1, AtomicOrdering::Relaxed);
            let path = match random {
                Some(random) => directory.join(format!(
                    ".aegis-spool-{}-{id}-{random:016x}.tmp",
                    std::process::id()
                )),
                None => directory.join(format!(".aegis-spool-{}-{id}.tmp", std::process::id())),
            };
            let mut options = OpenOptions::new();
            options.read(true).write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(SPOOL_MAGIC) {
                        let _ = std::fs::remove_file(&path);
                        return Err(spool_error(error));
                    }
                    return Ok(Self {
                        path,
                        file,
                        limits,
                        byte_count: 0,
                        record_count: 0,
                        empty_line_count: 0,
                        last_was_none: false,
                        max_payload_len: 0,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(TransformError::spool_io(format!(
                        "cannot create temporary spool in '{}': {error}",
                        directory.display()
                    )));
                }
            }
        }
        Err(TransformError::spool_io(
            "could not allocate a unique temporary spool file",
        ))
    }

    pub(crate) fn append(&mut self, frame: &WorkingFrame) -> Result<(), TransformError> {
        if self.last_was_none {
            return Err(TransformError::frame(
                None,
                None,
                "spool frame cannot follow a NONE-terminated record",
            ));
        }
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                if empty.terminator == Terminator::None {
                    return Err(TransformError::frame(
                        None,
                        Some(empty.source_line_number),
                        "spool empty-line frame requires LF or CRLF terminator",
                    ));
                }
                let next_bytes = self.check_limited_bytes(empty.terminator.len(), None)?;
                let next_empty = self
                    .empty_line_count
                    .checked_add(1)
                    .ok_or_else(|| TransformError::spool_io("empty-line counter overflow"))?;
                self.write_bytes(&[0])?;
                self.write_u64(empty.source_line_number)?;
                self.write_bytes(&[empty.terminator.code()])?;
                self.byte_count = next_bytes;
                self.empty_line_count = next_empty;
                self.last_was_none = false;
            }
            WorkingFrame::Record(record) => {
                let payload = record.record.payload();
                if payload.is_empty() {
                    return Err(TransformError::frame(
                        Some(record.record.lineage.source_record_index),
                        Some(record.record.lineage.source_line_number),
                        "spool record payload must not be empty",
                    ));
                }
                if payload.iter().any(|byte| matches!(byte, b'\n' | b'\r')) {
                    return Err(TransformError::frame(
                        Some(record.record.lineage.source_record_index),
                        Some(record.record.lineage.source_line_number),
                        "record payload must not contain raw CR or LF bytes",
                    ));
                }
                let location = WriteLocation::from_record(self.record_count, &record.record);
                let payload_len = u64::try_from(payload.len()).map_err(|_| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecordBytes,
                        self.limits
                            .map_or(u64::MAX, |limits| limits.max_output_record_bytes),
                        u64::MAX,
                        Some(&location),
                    )
                })?;
                if let Some(limits) = self.limits
                    && payload_len > limits.max_output_record_bytes
                {
                    return Err(TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecordBytes,
                        limits.max_output_record_bytes,
                        payload_len,
                        Some(&location),
                    ));
                }
                let next_records = self.record_count.checked_add(1).ok_or_else(|| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecords,
                        self.limits
                            .map_or(u64::MAX, |limits| limits.max_output_records),
                        u64::MAX,
                        Some(&location),
                    )
                })?;
                if let Some(limits) = self.limits
                    && next_records > limits.max_output_records
                {
                    return Err(TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecords,
                        limits.max_output_records,
                        next_records,
                        Some(&location),
                    ));
                }
                let frame_bytes = payload_len
                    .checked_add(record.slot_terminator.len())
                    .ok_or_else(|| {
                        TransformError::output_limit(
                            OutputLimitKind::MaxOutputBytes,
                            self.limits
                                .map_or(u64::MAX, |limits| limits.max_output_bytes),
                            u64::MAX,
                            Some(&location),
                        )
                    })?;
                let next_bytes = self.byte_count.checked_add(frame_bytes).ok_or_else(|| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputBytes,
                        self.limits
                            .map_or(u64::MAX, |limits| limits.max_output_bytes),
                        u64::MAX,
                        Some(&location),
                    )
                })?;
                if let Some(limits) = self.limits
                    && next_bytes > limits.max_output_bytes
                {
                    return Err(TransformError::output_limit(
                        OutputLimitKind::MaxOutputBytes,
                        limits.max_output_bytes,
                        next_bytes,
                        Some(&location),
                    ));
                }
                self.write_bytes(&[1])?;
                self.write_bytes(&[record.slot_terminator.code()])?;
                self.write_bytes(&[match record.record.state {
                    PayloadState::Original => 0,
                    PayloadState::Canonical => 1,
                }])?;
                self.write_u64(payload_len)?;
                self.write_bytes(payload)?;
                let lineage = &record.record.lineage;
                self.write_u64(lineage.source_record_index)?;
                self.write_u64(lineage.source_line_number)?;
                self.write_u64(lineage.copy_ordinal)?;
                self.write_bytes(&[lineage.original_terminator.code()])?;
                self.write_string(&lineage.original_payload_hash)?;
                self.write_string(&lineage.original_record_hash)?;
                match &lineage.last_application {
                    None => self.write_bytes(&[0])?,
                    Some(application) => {
                        self.write_bytes(&[1])?;
                        self.write_u64(application.step_index)?;
                        self.write_string(&application.transform_id)?;
                        self.write_string(&application.op)?;
                    }
                }
                self.byte_count = next_bytes;
                self.record_count = next_records;
                self.last_was_none = record.slot_terminator == Terminator::None;
                self.max_payload_len = self.max_payload_len.max(payload.len());
            }
        }
        Ok(())
    }

    fn check_limited_bytes(
        &self,
        added_bytes: u64,
        location: Option<&WriteLocation>,
    ) -> Result<u64, TransformError> {
        let Some(limits) = self.limits else {
            return self
                .byte_count
                .checked_add(added_bytes)
                .ok_or_else(|| TransformError::spool_io("byte counter overflow"));
        };
        let next_bytes = self.byte_count.checked_add(added_bytes).ok_or_else(|| {
            TransformError::output_limit(
                OutputLimitKind::MaxOutputBytes,
                limits.max_output_bytes,
                u64::MAX,
                location,
            )
        })?;
        if next_bytes > limits.max_output_bytes {
            return Err(TransformError::output_limit(
                OutputLimitKind::MaxOutputBytes,
                limits.max_output_bytes,
                next_bytes,
                location,
            ));
        }
        Ok(next_bytes)
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), TransformError> {
        self.file.write_all(bytes).map_err(spool_error)
    }

    fn write_u64(&mut self, value: u64) -> Result<(), TransformError> {
        self.write_bytes(&value.to_be_bytes())
    }

    fn write_string(&mut self, value: &str) -> Result<(), TransformError> {
        let bytes = value.as_bytes();
        let len = u16::try_from(bytes.len())
            .map_err(|_| TransformError::spool_io("spool string exceeds length bound"))?;
        self.write_bytes(&len.to_be_bytes())?;
        self.write_bytes(bytes)
    }

    pub(crate) fn reader(&self) -> Result<SpoolReader, TransformError> {
        let file = self.file.try_clone().map_err(spool_error)?;
        let mut reader = SpoolReader {
            file,
            offset: 0,
            max_payload_len: self.max_payload_len,
        };
        let mut magic = [0u8; 8];
        reader.read_exact(&mut magic)?;
        if &magic != SPOOL_MAGIC {
            return Err(TransformError::spool_io("invalid spool magic"));
        }
        Ok(reader)
    }

    pub(crate) fn reader_at(&self, offset: u64) -> Result<SpoolReader, TransformError> {
        let file = self.file.try_clone().map_err(spool_error)?;
        Ok(SpoolReader {
            file,
            offset,
            max_payload_len: self.max_payload_len,
        })
    }
}

impl Drop for TempSpool {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(crate) struct SpoolReader {
    file: File,
    offset: u64,
    max_payload_len: usize,
}

impl SpoolReader {
    pub(crate) fn offset(&self) -> u64 {
        self.offset
    }

    fn read_exact(&mut self, buffer: &mut [u8]) -> Result<(), TransformError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            let mut filled = 0usize;
            while filled < buffer.len() {
                match self.file.read_at(&mut buffer[filled..], self.offset) {
                    Ok(0) => {
                        return Err(TransformError::spool_io(
                            "unexpected end of temporary spool",
                        ));
                    }
                    Ok(count) => {
                        filled += count;
                        self.offset = self.offset.checked_add(count as u64).ok_or_else(|| {
                            TransformError::spool_io("spool read offset overflow")
                        })?;
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(spool_error(error)),
                }
            }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            use std::io::{Seek, SeekFrom};
            self.file
                .seek(SeekFrom::Start(self.offset))
                .map_err(spool_error)?;
            self.file.read_exact(buffer).map_err(spool_error)?;
            self.offset = self
                .offset
                .checked_add(buffer.len() as u64)
                .ok_or_else(|| TransformError::spool_io("spool read offset overflow"))?;
            Ok(())
        }
    }

    fn read_optional_byte(&mut self) -> Result<Option<u8>, TransformError> {
        let mut byte = [0u8; 1];
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            loop {
                match self.file.read_at(&mut byte, self.offset) {
                    Ok(0) => return Ok(None),
                    Ok(1) => {
                        self.offset = self.offset.checked_add(1).ok_or_else(|| {
                            TransformError::spool_io("spool read offset overflow")
                        })?;
                        return Ok(Some(byte[0]));
                    }
                    Ok(_) => {
                        return Err(TransformError::spool_io("unexpected spool read length"));
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(spool_error(error)),
                }
            }
        }
        #[cfg(not(unix))]
        {
            use std::io::{Read, Seek, SeekFrom};
            self.file
                .seek(SeekFrom::Start(self.offset))
                .map_err(spool_error)?;
            loop {
                match self.file.read(&mut byte) {
                    Ok(0) => return Ok(None),
                    Ok(_) => {
                        self.offset = self.offset.checked_add(1).ok_or_else(|| {
                            TransformError::spool_io("spool read offset overflow")
                        })?;
                        return Ok(Some(byte[0]));
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(spool_error(error)),
                }
            }
        }
    }

    fn read_u8(&mut self) -> Result<u8, TransformError> {
        let mut byte = [0u8; 1];
        self.read_exact(&mut byte)?;
        Ok(byte[0])
    }

    fn read_u64(&mut self) -> Result<u64, TransformError> {
        let mut buffer = [0u8; 8];
        self.read_exact(&mut buffer)?;
        Ok(u64::from_be_bytes(buffer))
    }

    fn read_string(&mut self) -> Result<String, TransformError> {
        let mut length = [0u8; 2];
        self.read_exact(&mut length)?;
        let length = usize::from(u16::from_be_bytes(length));
        let mut bytes = vec![0u8; length];
        self.read_exact(&mut bytes)?;
        String::from_utf8(bytes)
            .map_err(|_| TransformError::spool_io("spool string is not valid UTF-8"))
    }

    fn read_terminator(&mut self, allow_none: bool) -> Result<Terminator, TransformError> {
        let code = self.read_u8()?;
        match code {
            0 if allow_none => Ok(Terminator::None),
            1 => Ok(Terminator::Lf),
            2 => Ok(Terminator::CrLf),
            _ => Err(TransformError::spool_io("invalid terminator code in spool")),
        }
    }

    pub(crate) fn next_frame(&mut self) -> Result<Option<WorkingFrame>, TransformError> {
        let Some(tag) = self.read_optional_byte()? else {
            return Ok(None);
        };
        match tag {
            0 => {
                let line_number = self.read_u64()?;
                if line_number == 0 {
                    return Err(TransformError::spool_io(
                        "spool empty-line line number is zero",
                    ));
                }
                let terminator = self.read_terminator(false)?;
                Ok(Some(WorkingFrame::EmptyLine(EmptyLineFrame {
                    source_line_number: line_number,
                    terminator,
                })))
            }
            1 => {
                let slot_terminator = self.read_terminator(true)?;
                let state = match self.read_u8()? {
                    0 => PayloadState::Original,
                    1 => PayloadState::Canonical,
                    _ => {
                        return Err(TransformError::spool_io("invalid payload state in spool"));
                    }
                };
                let payload_len = self.read_u64()?;
                if payload_len == 0 {
                    return Err(TransformError::spool_io(
                        "spool record payload length is zero",
                    ));
                }
                if payload_len
                    > u64::try_from(self.max_payload_len)
                        .map_err(|_| TransformError::spool_io("spool payload bound overflow"))?
                {
                    return Err(TransformError::spool_io(
                        "spool payload length exceeds known frame bound",
                    ));
                }
                let payload_len = usize::try_from(payload_len).map_err(|_| {
                    TransformError::spool_io("spool payload length exceeds platform range")
                })?;
                let mut payload = Vec::new();
                payload
                    .try_reserve_exact(payload_len)
                    .map_err(|_| TransformError::spool_io("spool payload allocation failed"))?;
                payload.resize(payload_len, 0);
                self.read_exact(&mut payload)?;
                let source_record_index = self.read_u64()?;
                let source_line_number = self.read_u64()?;
                let copy_ordinal = self.read_u64()?;
                let original_terminator = self.read_terminator(true)?;
                let original_payload_hash = self.read_string()?;
                let original_record_hash = self.read_string()?;
                if !is_valid_blake3_hash(&original_payload_hash)
                    || !is_valid_blake3_hash(&original_record_hash)
                {
                    return Err(TransformError::spool_io(
                        "spool lineage contains invalid BLAKE3 hash format",
                    ));
                }
                let last_application = match self.read_u8()? {
                    0 => None,
                    1 => {
                        let step_index = self.read_u64()?;
                        let transform_id = self.read_string()?;
                        let op = self.read_string()?;
                        Some(RecordApplication {
                            step_index,
                            transform_id,
                            op,
                        })
                    }
                    _ => {
                        return Err(TransformError::spool_io(
                            "invalid application flag in spool",
                        ));
                    }
                };
                Ok(Some(WorkingFrame::Record(RecordFrame {
                    slot_terminator,
                    record: WorkingRecord {
                        lineage: RecordLineage {
                            source_record_index,
                            source_line_number,
                            copy_ordinal,
                            original_terminator,
                            original_payload_hash,
                            original_record_hash,
                            last_application,
                        },
                        payload,
                        state,
                    },
                })))
            }
            _ => Err(TransformError::spool_io("unknown frame tag in spool")),
        }
    }
}

fn checked_frame_counter(
    value: u64,
    delta: u64,
    name: &str,
    record_index: Option<u64>,
    line_number: Option<u64>,
) -> Result<u64, TransformError> {
    value
        .checked_add(delta)
        .ok_or_else(|| TransformError::frame(record_index, line_number, format!("{name} overflow")))
}

fn load_input<I>(frames: I, spool_dir: &Path) -> Result<(TempSpool, StreamStats), TransformError>
where
    I: IntoIterator<Item = Result<InputFrame, TransformError>>,
{
    let mut spool = TempSpool::create(spool_dir)?;
    let mut hasher = ExperimentStreamHasher::new();
    let mut byte_count = 0u64;
    let mut record_count = 0u64;
    let mut empty_line_count = 0u64;
    let mut expected_line = 1u64;
    let mut expected_record_index = 0u64;
    let mut last_was_none = false;
    for frame in frames {
        let frame = frame?;
        if last_was_none {
            return Err(TransformError::frame(
                None,
                None,
                "input frame cannot follow a NONE-terminated record",
            ));
        }
        match frame {
            InputFrame::EmptyLine(empty) => {
                if empty.line_number != expected_line {
                    return Err(TransformError::frame(
                        None,
                        Some(empty.line_number),
                        format!(
                            "empty-line line {} does not match expected line {expected_line}",
                            empty.line_number
                        ),
                    ));
                }
                if empty.terminator == Terminator::None {
                    return Err(TransformError::frame(
                        None,
                        Some(empty.line_number),
                        "empty-line frame requires LF or CRLF terminator",
                    ));
                }
                let terminator_bytes = empty.terminator.as_bytes();
                byte_count = checked_frame_counter(
                    byte_count,
                    terminator_bytes.len() as u64,
                    "input byte counter",
                    None,
                    Some(empty.line_number),
                )?;
                empty_line_count = checked_frame_counter(
                    empty_line_count,
                    1,
                    "input empty-line counter",
                    None,
                    Some(empty.line_number),
                )?;
                hasher.update(terminator_bytes);
                let working = WorkingFrame::EmptyLine(EmptyLineFrame::from_source(empty));
                spool.append(&working)?;
                expected_line = checked_frame_counter(
                    expected_line,
                    1,
                    "expected input line counter",
                    None,
                    Some(expected_line),
                )?;
            }
            InputFrame::Record(record) => {
                if record.record_index != expected_record_index {
                    return Err(TransformError::frame(
                        Some(record.record_index),
                        Some(record.line_number),
                        format!(
                            "record index {} does not match expected index {expected_record_index}",
                            record.record_index
                        ),
                    ));
                }
                if record.line_number != expected_line {
                    return Err(TransformError::frame(
                        Some(record.record_index),
                        Some(record.line_number),
                        format!(
                            "record line {} does not match expected line {expected_line}",
                            record.line_number
                        ),
                    ));
                }
                let terminator_bytes = record.terminator.as_bytes();
                let payload_len = u64::try_from(record.payload.len()).map_err(|_| {
                    TransformError::frame(
                        Some(record.record_index),
                        Some(record.line_number),
                        "record payload length overflow",
                    )
                })?;
                byte_count = checked_frame_counter(
                    byte_count,
                    payload_len,
                    "input byte counter",
                    Some(record.record_index),
                    Some(record.line_number),
                )?;
                byte_count = checked_frame_counter(
                    byte_count,
                    terminator_bytes.len() as u64,
                    "input byte counter",
                    Some(record.record_index),
                    Some(record.line_number),
                )?;
                record_count = checked_frame_counter(
                    record_count,
                    1,
                    "input record counter",
                    Some(record.record_index),
                    Some(record.line_number),
                )?;
                hasher.update(record.payload());
                hasher.update(terminator_bytes);
                last_was_none = record.terminator == Terminator::None;
                let working = WorkingFrame::Record(RecordFrame::from_source(record));
                spool.append(&working)?;
                expected_line = checked_frame_counter(
                    expected_line,
                    1,
                    "expected input line counter",
                    None,
                    Some(expected_line),
                )?;
                expected_record_index = checked_frame_counter(
                    expected_record_index,
                    1,
                    "expected input record counter",
                    None,
                    None,
                )?;
            }
        }
    }
    Ok((
        spool,
        StreamStats {
            byte_count,
            record_count,
            empty_line_count,
            stream_hash: hasher.finalize(),
        },
    ))
}

fn scan_spool(spool: &TempSpool) -> Result<StreamStats, TransformError> {
    let mut reader = spool.reader()?;
    let mut hasher = ExperimentStreamHasher::new();
    let mut byte_count = 0u64;
    let mut record_count = 0u64;
    let mut empty_line_count = 0u64;
    let mut last_was_none = false;
    while let Some(frame) = reader.next_frame()? {
        if last_was_none {
            return Err(TransformError::frame(
                None,
                None,
                "spool frame follows a NONE-terminated record",
            ));
        }
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                if empty.terminator == Terminator::None {
                    return Err(TransformError::frame(
                        None,
                        Some(empty.source_line_number),
                        "spool empty-line frame requires LF or CRLF terminator",
                    ));
                }
                let bytes = empty.terminator.as_bytes();
                byte_count = checked_frame_counter(
                    byte_count,
                    bytes.len() as u64,
                    "stream byte counter",
                    None,
                    Some(empty.source_line_number),
                )?;
                empty_line_count = checked_frame_counter(
                    empty_line_count,
                    1,
                    "stream empty-line counter",
                    None,
                    Some(empty.source_line_number),
                )?;
                hasher.update(bytes);
            }
            WorkingFrame::Record(record) => {
                let payload = record.record.payload();
                if payload.is_empty() {
                    return Err(TransformError::frame(
                        Some(record.record.lineage.source_record_index),
                        Some(record.record.lineage.source_line_number),
                        "spool record payload must not be empty",
                    ));
                }
                let payload_len = u64::try_from(payload.len()).map_err(|_| {
                    TransformError::frame(
                        Some(record.record.lineage.source_record_index),
                        Some(record.record.lineage.source_line_number),
                        "stream payload length overflow",
                    )
                })?;
                byte_count = checked_frame_counter(
                    byte_count,
                    payload_len,
                    "stream byte counter",
                    Some(record.record.lineage.source_record_index),
                    Some(record.record.lineage.source_line_number),
                )?;
                byte_count = checked_frame_counter(
                    byte_count,
                    record.slot_terminator.len(),
                    "stream byte counter",
                    Some(record.record.lineage.source_record_index),
                    Some(record.record.lineage.source_line_number),
                )?;
                record_count = checked_frame_counter(
                    record_count,
                    1,
                    "stream record counter",
                    Some(record.record.lineage.source_record_index),
                    Some(record.record.lineage.source_line_number),
                )?;
                hasher.update(payload);
                hasher.update(record.slot_terminator.as_bytes());
                last_was_none = record.slot_terminator == Terminator::None;
            }
        }
    }
    Ok(StreamStats {
        byte_count,
        record_count,
        empty_line_count,
        stream_hash: hasher.finalize(),
    })
}

fn validate_output_limits(
    spool: &TempSpool,
    limits: ExperimentLimits,
) -> Result<(), TransformError> {
    let mut reader = spool.reader()?;
    let mut byte_count = 0u64;
    let mut record_count = 0u64;
    let mut last_was_none = false;
    let mut working_index = 0u64;
    while let Some(frame) = reader.next_frame()? {
        if last_was_none {
            return Err(TransformError::frame(
                None,
                None,
                "spool frame follows a NONE-terminated record",
            ));
        }
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                if empty.terminator == Terminator::None {
                    return Err(TransformError::frame(
                        None,
                        Some(empty.source_line_number),
                        "spool empty-line frame requires LF or CRLF terminator",
                    ));
                }
                let next_bytes =
                    byte_count
                        .checked_add(empty.terminator.len())
                        .ok_or_else(|| {
                            TransformError::output_limit(
                                OutputLimitKind::MaxOutputBytes,
                                limits.max_output_bytes,
                                u64::MAX,
                                None,
                            )
                        })?;
                if next_bytes > limits.max_output_bytes {
                    return Err(TransformError::output_limit(
                        OutputLimitKind::MaxOutputBytes,
                        limits.max_output_bytes,
                        next_bytes,
                        None,
                    ));
                }
                byte_count = next_bytes;
            }
            WorkingFrame::Record(record) => {
                let location = WriteLocation::from_record(working_index, &record.record);
                let payload = record.record.payload();
                if payload.is_empty() {
                    return Err(TransformError::frame(
                        Some(record.record.lineage.source_record_index),
                        Some(record.record.lineage.source_line_number),
                        "spool record payload must not be empty",
                    ));
                }
                let payload_len = u64::try_from(payload.len()).map_err(|_| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecordBytes,
                        limits.max_output_record_bytes,
                        u64::MAX,
                        Some(&location),
                    )
                })?;
                if payload_len > limits.max_output_record_bytes {
                    return Err(TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecordBytes,
                        limits.max_output_record_bytes,
                        payload_len,
                        Some(&location),
                    ));
                }
                let next_records = record_count.checked_add(1).ok_or_else(|| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecords,
                        limits.max_output_records,
                        u64::MAX,
                        Some(&location),
                    )
                })?;
                if next_records > limits.max_output_records {
                    return Err(TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecords,
                        limits.max_output_records,
                        next_records,
                        Some(&location),
                    ));
                }
                let frame_bytes = payload_len
                    .checked_add(record.slot_terminator.len())
                    .ok_or_else(|| {
                        TransformError::output_limit(
                            OutputLimitKind::MaxOutputBytes,
                            limits.max_output_bytes,
                            u64::MAX,
                            Some(&location),
                        )
                    })?;
                let next_bytes = byte_count.checked_add(frame_bytes).ok_or_else(|| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputBytes,
                        limits.max_output_bytes,
                        u64::MAX,
                        Some(&location),
                    )
                })?;
                if next_bytes > limits.max_output_bytes {
                    return Err(TransformError::output_limit(
                        OutputLimitKind::MaxOutputBytes,
                        limits.max_output_bytes,
                        next_bytes,
                        Some(&location),
                    ));
                }
                byte_count = next_bytes;
                record_count = next_records;
                last_was_none = record.slot_terminator == Terminator::None;
                working_index = working_index.checked_add(1).ok_or_else(|| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecords,
                        limits.max_output_records,
                        u64::MAX,
                        Some(&location),
                    )
                })?;
            }
        }
    }
    Ok(())
}

pub(crate) struct StepContext<'a> {
    pub(crate) step_index: u64,
    pub(crate) transform_id: &'a str,
    pub(crate) op: &'static str,
    pub(crate) seed: u64,
    pub(crate) limits: ExperimentLimits,
    pub(crate) record_count: u64,
    pub(crate) empty_line_count: u64,
}

impl StepContext<'_> {
    pub(crate) fn resolve_selector(&self, selector: &Selector) -> Result<Vec<u64>, TransformError> {
        resolve_selector_raw(selector, self.record_count, self.seed, self.step_index)
            .map_err(|(code, message)| self.error(None, None, code, message))
    }

    pub(crate) fn application(&self) -> RecordApplication {
        RecordApplication {
            step_index: self.step_index,
            transform_id: self.transform_id.to_owned(),
            op: self.op.to_owned(),
        }
    }

    pub(crate) fn error(
        &self,
        working_index: Option<u64>,
        source_record_index: Option<u64>,
        code: &'static str,
        message: impl Into<String>,
    ) -> TransformError {
        TransformError::Operation {
            code,
            message: message.into(),
            step_index: self.step_index,
            transform_id: self.transform_id.to_owned(),
            working_index,
            source_record_index,
            line_number: None,
        }
    }

    pub(crate) fn error_with_line(
        &self,
        working_index: Option<u64>,
        source_record_index: Option<u64>,
        line_number: Option<u64>,
        code: &'static str,
        message: impl Into<String>,
    ) -> TransformError {
        TransformError::Operation {
            code,
            message: message.into(),
            step_index: self.step_index,
            transform_id: self.transform_id.to_owned(),
            working_index,
            source_record_index,
            line_number,
        }
    }
}

pub(crate) trait TransformOperation {
    fn transform_id(&self) -> &str;
    fn op(&self) -> &'static str;
    fn apply(
        &self,
        context: &StepContext<'_>,
        input: &TempSpool,
        output: &mut TempSpool,
    ) -> Result<u64, TransformError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PipelineReport {
    pub initial: StreamStats,
    pub steps: Vec<StepSummary>,
    pub output: StreamStats,
}

fn wrap_step_error(error: TransformError, context: &StepContext<'_>) -> TransformError {
    match error {
        TransformError::Frame {
            record_index,
            line_number,
            message,
        } => context.error_with_line(None, record_index, line_number, CODE_FRAME_INVALID, message),
        TransformError::OutputLimit {
            kind,
            limit,
            attempted,
            message,
            working_index,
            source_record_index,
            ..
        } => TransformError::OutputLimit {
            kind,
            limit,
            attempted,
            message,
            step_index: Some(context.step_index),
            transform_id: Some(context.transform_id.to_owned()),
            working_index,
            source_record_index,
        },
        other => other,
    }
}

pub(crate) fn run_pipeline<I, S, W>(
    frames: I,
    steps: &[S],
    limits: ExperimentLimits,
    seed: u64,
    spool_dir: &Path,
    output: &mut W,
) -> Result<PipelineReport, TransformError>
where
    I: IntoIterator<Item = Result<InputFrame, TransformError>>,
    S: TransformOperation,
    W: Write,
{
    let (mut spool, mut current_stats) = load_input(frames, spool_dir)?;
    let initial = current_stats.clone();
    let mut summaries = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let step_index = u64::try_from(index)
            .map_err(|_| TransformError::writer_state("step index overflow"))?;
        let context = StepContext {
            step_index,
            transform_id: step.transform_id(),
            op: step.op(),
            seed,
            limits,
            record_count: current_stats.record_count,
            empty_line_count: current_stats.empty_line_count,
        };
        let mut next_spool = TempSpool::create_limited(spool_dir, limits)?;
        let before_hash = current_stats.stream_hash.clone();
        let affected = step
            .apply(&context, &spool, &mut next_spool)
            .map_err(|error| wrap_step_error(error, &context))?;
        let next_stats =
            scan_spool(&next_spool).map_err(|error| wrap_step_error(error, &context))?;
        summaries.push(StepSummary {
            step_index,
            transform_id: step.transform_id().to_owned(),
            op: step.op().to_owned(),
            affected_record_count: affected,
            before_stream_hash: before_hash,
            after_stream_hash: next_stats.stream_hash.clone(),
            output_byte_count: next_stats.byte_count,
            output_record_count: next_stats.record_count,
            output_empty_line_count: next_stats.empty_line_count,
        });
        spool = next_spool;
        current_stats = next_stats;
    }
    validate_output_limits(&spool, limits)?;
    let mut writer = DerivedWriter::new(output, limits);
    let mut reader = spool.reader()?;
    let mut working_index = 0u64;
    while let Some(frame) = reader.next_frame()? {
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                writer.write_empty_line(empty.terminator)?;
            }
            WorkingFrame::Record(record) => {
                let location = WriteLocation::from_record(working_index, &record.record);
                writer.write_record_located(
                    record.record.payload(),
                    record.slot_terminator,
                    Some(&location),
                )?;
                working_index = working_index.checked_add(1).ok_or_else(|| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecords,
                        limits.max_output_records,
                        u64::MAX,
                        Some(&location),
                    )
                })?;
            }
        }
    }
    let output_stats = writer.finish()?;
    if output_stats != current_stats {
        return Err(TransformError::writer_state(
            "output writer statistics do not match the final transformed stream",
        ));
    }
    Ok(PipelineReport {
        initial,
        steps: summaries,
        output: output_stats,
    })
}

#[derive(Debug, Clone)]
pub(crate) struct TraceRecord {
    pub(crate) working_index: u64,
    pub(crate) lineage: RecordLineage,
    pub(crate) slot_terminator: Terminator,
    pub(crate) state: PayloadState,
    pub(crate) payload_hash: String,
    pub(crate) original_position: Option<u64>,
    pub(crate) applied_steps_mask: u64,
    pub(crate) observable_steps_mask: u64,
    pub(crate) payload_change_steps_mask: u64,
    pub(crate) framing_change_steps_mask: u64,
    pub(crate) reorder_move_steps_mask: u64,
    pub(crate) added_step: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct TraceRemoved {
    pub(crate) source_record_index: u64,
    pub(crate) copy_ordinal: u64,
    pub(crate) source_line_number: u64,
    pub(crate) original_position: Option<u64>,
    pub(crate) step_index: u64,
    pub(crate) transform_id: String,
    pub(crate) op: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ExperimentTrace {
    pub(crate) report: PipelineReport,
    pub(crate) final_records: Vec<TraceRecord>,
    pub(crate) removed_originals: Vec<TraceRemoved>,
    pub(crate) removed_copy_count: u64,
    pub(crate) first_removed_copy: Option<TraceRemoved>,
    pub(crate) removed_by_step: Vec<u64>,
}

#[derive(Debug, Clone)]
struct SpoolRecordMeta {
    position: u64,
    slot_terminator: Terminator,
    state: PayloadState,
    payload_hash: String,
    lineage: RecordLineage,
}

#[derive(Debug, Clone)]
struct KeyTraceState {
    lineage: RecordLineage,
    original_position: Option<u64>,
    applied_steps_mask: u64,
    observable_steps_mask: u64,
    payload_change_steps_mask: u64,
    framing_change_steps_mask: u64,
    reorder_move_steps_mask: u64,
    added_step: Option<u64>,
    final_position: u64,
    final_slot_terminator: Terminator,
    final_state: PayloadState,
    final_payload_hash: String,
}

fn record_key(meta: &SpoolRecordMeta) -> (u64, u64) {
    (
        meta.lineage.source_record_index(),
        meta.lineage.copy_ordinal(),
    )
}

fn record_bit(step_index: u64) -> u64 {
    if step_index < 64 {
        1u64 << step_index
    } else {
        0
    }
}

fn scan_spool_records(
    spool: &TempSpool,
) -> Result<(StreamStats, Vec<SpoolRecordMeta>), TransformError> {
    let mut reader = spool.reader()?;
    let mut hasher = ExperimentStreamHasher::new();
    let mut byte_count = 0u64;
    let mut record_count = 0u64;
    let mut empty_line_count = 0u64;
    let mut working_index = 0u64;
    let mut last_was_none = false;
    let mut records = Vec::new();
    while let Some(frame) = reader.next_frame()? {
        if last_was_none {
            return Err(TransformError::frame(
                None,
                None,
                "spool frame follows a NONE-terminated record",
            ));
        }
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                if empty.terminator == Terminator::None {
                    return Err(TransformError::frame(
                        None,
                        Some(empty.source_line_number),
                        "spool empty-line frame requires LF or CRLF terminator",
                    ));
                }
                let bytes = empty.terminator.as_bytes();
                byte_count = checked_frame_counter(
                    byte_count,
                    bytes.len() as u64,
                    "stream byte counter",
                    None,
                    Some(empty.source_line_number),
                )?;
                empty_line_count = checked_frame_counter(
                    empty_line_count,
                    1,
                    "stream empty-line counter",
                    None,
                    Some(empty.source_line_number),
                )?;
                hasher.update(bytes);
            }
            WorkingFrame::Record(record) => {
                let payload = record.record.payload();
                if payload.is_empty() {
                    return Err(TransformError::frame(
                        Some(record.record.lineage.source_record_index),
                        Some(record.record.lineage.source_line_number),
                        "spool record payload must not be empty",
                    ));
                }
                let payload_len = u64::try_from(payload.len()).map_err(|_| {
                    TransformError::frame(
                        Some(record.record.lineage.source_record_index),
                        Some(record.record.lineage.source_line_number),
                        "stream payload length overflow",
                    )
                })?;
                byte_count = checked_frame_counter(
                    byte_count,
                    payload_len,
                    "stream byte counter",
                    Some(record.record.lineage.source_record_index),
                    Some(record.record.lineage.source_line_number),
                )?;
                byte_count = checked_frame_counter(
                    byte_count,
                    record.slot_terminator.len(),
                    "stream byte counter",
                    Some(record.record.lineage.source_record_index),
                    Some(record.record.lineage.source_line_number),
                )?;
                record_count = checked_frame_counter(
                    record_count,
                    1,
                    "stream record counter",
                    Some(record.record.lineage.source_record_index),
                    Some(record.record.lineage.source_line_number),
                )?;
                hasher.update(payload);
                hasher.update(record.slot_terminator.as_bytes());
                last_was_none = record.slot_terminator == Terminator::None;
                records.push(SpoolRecordMeta {
                    position: working_index,
                    slot_terminator: record.slot_terminator,
                    state: record.record.state(),
                    payload_hash: payload_hash(payload),
                    lineage: record.record.lineage().clone(),
                });
                working_index = checked_frame_counter(
                    working_index,
                    1,
                    "stream working index",
                    Some(record.record.lineage.source_record_index),
                    Some(record.record.lineage.source_line_number),
                )?;
            }
        }
    }
    Ok((
        StreamStats {
            byte_count,
            record_count,
            empty_line_count,
            stream_hash: hasher.finalize(),
        },
        records,
    ))
}

fn spool_map(records: Vec<SpoolRecordMeta>) -> BTreeMap<(u64, u64), SpoolRecordMeta> {
    let mut map = BTreeMap::new();
    for record in records {
        map.insert(record_key(&record), record);
    }
    map
}

pub(crate) fn execute_experiment_definition_with_trace<I, W>(
    definition: &ExperimentDefinition,
    frames: I,
    spool_dir: &Path,
    output: &mut W,
) -> Result<ExperimentTrace, TransformError>
where
    I: IntoIterator<Item = Result<InputFrame, TransformError>>,
    W: Write,
{
    let operations: Vec<Operation> = definition
        .transformations()
        .iter()
        .map(Operation::from_transformation)
        .collect();
    let (mut spool, mut current_stats) = load_input(frames, spool_dir)?;
    let initial = current_stats.clone();
    let (_, initial_records) = scan_spool_records(&spool)?;
    let mut input_map = spool_map(initial_records);
    let mut key_state: BTreeMap<(u64, u64), KeyTraceState> = BTreeMap::new();
    for (key, meta) in &input_map {
        key_state.insert(
            *key,
            KeyTraceState {
                lineage: meta.lineage.clone(),
                original_position: Some(meta.position),
                applied_steps_mask: 0,
                observable_steps_mask: 0,
                payload_change_steps_mask: 0,
                framing_change_steps_mask: 0,
                reorder_move_steps_mask: 0,
                added_step: None,
                final_position: meta.position,
                final_slot_terminator: meta.slot_terminator,
                final_state: meta.state,
                final_payload_hash: meta.payload_hash.clone(),
            },
        );
    }
    let limits = definition.limits();
    let seed = definition.seed();
    let mut summaries = Vec::with_capacity(operations.len());
    let mut removed_originals = Vec::new();
    let mut removed_copy_count = 0u64;
    let mut first_removed_copy = None;
    let mut removed_by_step = vec![0u64; operations.len()];
    for (index, step) in operations.iter().enumerate() {
        let step_index = u64::try_from(index)
            .map_err(|_| TransformError::writer_state("step index overflow"))?;
        let context = StepContext {
            step_index,
            transform_id: step.transform_id(),
            op: step.op(),
            seed,
            limits,
            record_count: current_stats.record_count,
            empty_line_count: current_stats.empty_line_count,
        };
        let mut next_spool = TempSpool::create_limited(spool_dir, limits)?;
        let before_hash = current_stats.stream_hash.clone();
        let affected = step
            .apply(&context, &spool, &mut next_spool)
            .map_err(|error| wrap_step_error(error, &context))?;
        let (next_stats, next_records) = scan_spool_records(&next_spool)?;
        let next_map = spool_map(next_records);
        let bit = record_bit(step_index);
        for (key, next_meta) in &next_map {
            if let Some(input_meta) = input_map.get(key) {
                if let Some(entry) = key_state.get_mut(key) {
                    if next_meta
                        .lineage
                        .last_application()
                        .is_some_and(|app| app.step_index() == step_index)
                    {
                        entry.applied_steps_mask |= bit;
                    }
                    let payload_changed = next_meta.payload_hash != input_meta.payload_hash;
                    let framing_changed = next_meta.slot_terminator != input_meta.slot_terminator;
                    let reorder_moved =
                        step.op() == "reorder_records" && next_meta.position != input_meta.position;
                    if payload_changed {
                        entry.payload_change_steps_mask |= bit;
                        entry.observable_steps_mask |= bit;
                    }
                    if framing_changed {
                        entry.framing_change_steps_mask |= bit;
                        entry.observable_steps_mask |= bit;
                    }
                    if reorder_moved {
                        entry.reorder_move_steps_mask |= bit;
                        entry.observable_steps_mask |= bit;
                    }
                    entry.lineage = next_meta.lineage.clone();
                    entry.final_position = next_meta.position;
                    entry.final_slot_terminator = next_meta.slot_terminator;
                    entry.final_state = next_meta.state;
                    entry.final_payload_hash = next_meta.payload_hash.clone();
                }
            } else {
                key_state.insert(
                    *key,
                    KeyTraceState {
                        lineage: next_meta.lineage.clone(),
                        original_position: None,
                        applied_steps_mask: bit,
                        observable_steps_mask: bit,
                        payload_change_steps_mask: bit,
                        framing_change_steps_mask: bit,
                        reorder_move_steps_mask: 0,
                        added_step: Some(step_index),
                        final_position: next_meta.position,
                        final_slot_terminator: next_meta.slot_terminator,
                        final_state: next_meta.state,
                        final_payload_hash: next_meta.payload_hash.clone(),
                    },
                );
            }
        }
        for (key, input_meta) in &input_map {
            if next_map.contains_key(key) {
                continue;
            }
            let entry = key_state.get(key);
            let removed = TraceRemoved {
                source_record_index: input_meta.lineage.source_record_index(),
                copy_ordinal: input_meta.lineage.copy_ordinal(),
                source_line_number: input_meta.lineage.source_line_number(),
                original_position: entry.and_then(|state| state.original_position),
                step_index,
                transform_id: step.transform_id().to_owned(),
                op: step.op().to_owned(),
            };
            if let Some(count) = removed_by_step.get_mut(index) {
                *count = count.saturating_add(1);
            }
            if removed.copy_ordinal == 0 {
                removed_originals.push(removed);
            } else {
                removed_copy_count = removed_copy_count.saturating_add(1);
                if first_removed_copy.is_none() {
                    first_removed_copy = Some(removed);
                }
            }
        }
        summaries.push(StepSummary {
            step_index,
            transform_id: step.transform_id().to_owned(),
            op: step.op().to_owned(),
            affected_record_count: affected,
            before_stream_hash: before_hash,
            after_stream_hash: next_stats.stream_hash.clone(),
            output_byte_count: next_stats.byte_count,
            output_record_count: next_stats.record_count,
            output_empty_line_count: next_stats.empty_line_count,
        });
        input_map = next_map;
        spool = next_spool;
        current_stats = next_stats;
    }
    validate_output_limits(&spool, limits)?;
    let mut final_records = Vec::with_capacity(input_map.len());
    for meta in input_map.values() {
        let Some(state) = key_state.get(&record_key(meta)) else {
            return Err(TransformError::writer_state(
                "comparison trace lost record lineage",
            ));
        };
        final_records.push(TraceRecord {
            working_index: meta.position,
            lineage: meta.lineage.clone(),
            slot_terminator: meta.slot_terminator,
            state: meta.state,
            payload_hash: meta.payload_hash.clone(),
            original_position: state.original_position,
            applied_steps_mask: state.applied_steps_mask,
            observable_steps_mask: state.observable_steps_mask,
            payload_change_steps_mask: state.payload_change_steps_mask,
            framing_change_steps_mask: state.framing_change_steps_mask,
            reorder_move_steps_mask: state.reorder_move_steps_mask,
            added_step: state.added_step,
        });
    }
    final_records.sort_by_key(|record| record.working_index);
    let mut writer = DerivedWriter::new(output, limits);
    let mut reader = spool.reader()?;
    let mut working_index = 0u64;
    while let Some(frame) = reader.next_frame()? {
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                writer.write_empty_line(empty.terminator)?;
            }
            WorkingFrame::Record(record) => {
                let location = WriteLocation::from_record(working_index, &record.record);
                writer.write_record_located(
                    record.record.payload(),
                    record.slot_terminator,
                    Some(&location),
                )?;
                working_index = working_index.checked_add(1).ok_or_else(|| {
                    TransformError::output_limit(
                        OutputLimitKind::MaxOutputRecords,
                        limits.max_output_records,
                        u64::MAX,
                        Some(&location),
                    )
                })?;
            }
        }
    }
    let output_stats = writer.finish()?;
    if output_stats != current_stats {
        return Err(TransformError::writer_state(
            "output writer statistics do not match the final transformed stream",
        ));
    }
    Ok(ExperimentTrace {
        report: PipelineReport {
            initial,
            steps: summaries,
            output: output_stats,
        },
        final_records,
        removed_originals,
        removed_copy_count,
        first_removed_copy,
        removed_by_step,
    })
}

#[derive(Debug)]
struct OperationFailure {
    code: &'static str,
    message: String,
}

impl OperationFailure {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn target_missing(message: impl Into<String>) -> Self {
        Self::new(CODE_TARGET_MISSING, message)
    }

    fn type_mismatch(message: impl Into<String>) -> Self {
        Self::new(CODE_TYPE_MISMATCH, message)
    }
}

fn ensure_json_depth(value: &JsonValue) -> Result<(), OperationFailure> {
    let mut stack = vec![(value, 1usize)];
    while let Some((current, depth)) = stack.pop() {
        if depth > MAX_JSON_DEPTH {
            return Err(OperationFailure::new(
                CODE_JSON_DEPTH_EXCEEDED,
                format!("derived record JSON exceeds maximum depth of {MAX_JSON_DEPTH} containers"),
            ));
        }
        let next_depth = depth.saturating_add(1);
        match current {
            JsonValue::Array(items) => {
                for item in items {
                    if matches!(item, JsonValue::Array(_) | JsonValue::Object(_)) {
                        stack.push((item, next_depth));
                    }
                }
            }
            JsonValue::Object(object) => {
                for item in object.values() {
                    if matches!(item, JsonValue::Array(_) | JsonValue::Object(_)) {
                        stack.push((item, next_depth));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn decode_pointer(pointer: &str) -> Result<(Vec<String>, String), OperationFailure> {
    if pointer.is_empty() || !pointer.starts_with('/') {
        return Err(OperationFailure::target_missing(
            "malformed JSON Pointer for mutation target",
        ));
    }
    let mut tokens = Vec::new();
    for raw in pointer[1..].split('/') {
        let mut decoded = String::new();
        let mut chars = raw.chars();
        while let Some(character) = chars.next() {
            if character == '~' {
                match chars.next() {
                    Some('0') => decoded.push('~'),
                    Some('1') => decoded.push('/'),
                    _ => {
                        return Err(OperationFailure::target_missing(
                            "malformed JSON Pointer escape",
                        ));
                    }
                }
            } else {
                decoded.push(character);
            }
        }
        tokens.push(decoded);
    }
    let final_token = tokens.pop().ok_or_else(|| {
        OperationFailure::target_missing("JSON Pointer must identify an object member")
    })?;
    Ok((tokens, final_token))
}

fn display_pointer_token(token: &str) -> String {
    let mut shown = String::new();
    for character in token.chars().take(64) {
        shown.extend(character.escape_default());
    }
    if token.chars().count() > 64 {
        shown.push_str("...");
    }
    shown
}

fn parse_array_index(token: &str) -> Result<usize, OperationFailure> {
    let bytes = token.as_bytes();
    let malformed = bytes.is_empty()
        || (bytes.len() > 1 && bytes[0] == b'0')
        || !bytes.iter().all(u8::is_ascii_digit);
    if malformed {
        return Err(OperationFailure::target_missing(format!(
            "array index '{}' is malformed",
            display_pointer_token(token)
        )));
    }
    token.parse::<usize>().map_err(|_| {
        OperationFailure::target_missing(format!(
            "array index '{}' is out of range",
            display_pointer_token(token)
        ))
    })
}

fn resolve_parent_mut<'a>(
    current: &'a mut JsonValue,
    tokens: &[String],
) -> Result<&'a mut JsonValue, OperationFailure> {
    let Some((first, rest)) = tokens.split_first() else {
        return Ok(current);
    };
    match current {
        JsonValue::Object(object) => {
            let next = object.get_mut(first).ok_or_else(|| {
                OperationFailure::target_missing(format!(
                    "object member '{}' does not exist on pointer path",
                    display_pointer_token(first)
                ))
            })?;
            resolve_parent_mut(next, rest)
        }
        JsonValue::Array(items) => {
            let index = parse_array_index(first)?;
            let next = items.get_mut(index).ok_or_else(|| {
                OperationFailure::target_missing(format!(
                    "array index {} is out of range on pointer path",
                    display_pointer_token(first)
                ))
            })?;
            resolve_parent_mut(next, rest)
        }
        _ => Err(OperationFailure::target_missing(
            "pointer path traverses a scalar or null value",
        )),
    }
}

fn resolve_parent_ref<'a>(
    current: &'a JsonValue,
    tokens: &[String],
) -> Result<&'a JsonValue, OperationFailure> {
    let Some((first, rest)) = tokens.split_first() else {
        return Ok(current);
    };
    match current {
        JsonValue::Object(object) => {
            let next = object.get(first).ok_or_else(|| {
                OperationFailure::target_missing(format!(
                    "object member '{}' does not exist on pointer path",
                    display_pointer_token(first)
                ))
            })?;
            resolve_parent_ref(next, rest)
        }
        JsonValue::Array(items) => {
            let index = parse_array_index(first)?;
            let next = items.get(index).ok_or_else(|| {
                OperationFailure::target_missing(format!(
                    "array index {} is out of range on pointer path",
                    display_pointer_token(first)
                ))
            })?;
            resolve_parent_ref(next, rest)
        }
        _ => Err(OperationFailure::target_missing(
            "pointer path traverses a scalar or null value",
        )),
    }
}

fn get_member_mut<'a>(
    root: &'a mut JsonValue,
    pointer: &str,
) -> Result<&'a mut JsonValue, OperationFailure> {
    let (parent_tokens, key) = decode_pointer(pointer)?;
    let parent = resolve_parent_mut(root, &parent_tokens)?;
    match parent {
        JsonValue::Object(object) => object
            .get_mut(&key)
            .ok_or_else(|| OperationFailure::target_missing("target object member does not exist")),
        _ => Err(OperationFailure::type_mismatch(
            "JSON Pointer endpoint must identify an object member",
        )),
    }
}

fn remove_member(root: &mut JsonValue, pointer: &str) -> Result<JsonValue, OperationFailure> {
    let (parent_tokens, key) = decode_pointer(pointer)?;
    let parent = resolve_parent_mut(root, &parent_tokens)?;
    match parent {
        JsonValue::Object(object) => object
            .remove(&key)
            .ok_or_else(|| OperationFailure::target_missing("target object member does not exist")),
        _ => Err(OperationFailure::type_mismatch(
            "JSON Pointer endpoint must identify an object member",
        )),
    }
}

fn insert_member(
    root: &mut JsonValue,
    pointer: &str,
    value: JsonValue,
) -> Result<(), OperationFailure> {
    let (parent_tokens, key) = decode_pointer(pointer)?;
    let parent = resolve_parent_mut(root, &parent_tokens)?;
    match parent {
        JsonValue::Object(object) => {
            if object.contains_key(&key) {
                return Err(OperationFailure::new(
                    CODE_TARGET_EXISTS,
                    "target object member already exists",
                ));
            }
            object.insert(key, value);
            Ok(())
        }
        _ => Err(OperationFailure::type_mismatch(
            "JSON Pointer endpoint must identify an object member",
        )),
    }
}

fn rename_member(root: &mut JsonValue, from: &str, to: &str) -> Result<(), OperationFailure> {
    let (source_parent_tokens, source_key) = decode_pointer(from)?;
    let (destination_parent_tokens, destination_key) = decode_pointer(to)?;
    let source_parent = resolve_parent_ref(root, &source_parent_tokens)?;
    match source_parent {
        JsonValue::Object(object) => {
            if !object.contains_key(&source_key) {
                return Err(OperationFailure::target_missing(
                    "rename source object member does not exist",
                ));
            }
        }
        _ => {
            return Err(OperationFailure::type_mismatch(
                "rename source endpoint must identify an object member",
            ));
        }
    }
    let destination_parent = resolve_parent_ref(root, &destination_parent_tokens)?;
    match destination_parent {
        JsonValue::Object(object) => {
            if object.contains_key(&destination_key) {
                return Err(OperationFailure::new(
                    CODE_TARGET_EXISTS,
                    "rename destination object member already exists",
                ));
            }
        }
        _ => {
            return Err(OperationFailure::type_mismatch(
                "rename destination endpoint must identify an object member",
            ));
        }
    }
    let mut source_tokens = source_parent_tokens;
    source_tokens.push(source_key);
    if destination_parent_tokens.starts_with(&source_tokens) {
        return Err(OperationFailure::type_mismatch(
            "rename destination cannot be inside the value being moved",
        ));
    }
    let mut candidate = root.clone();
    let moved = remove_member(&mut candidate, from)?;
    insert_member(&mut candidate, to, moved)?;
    *root = candidate;
    Ok(())
}

fn apply_field_operation<F>(
    context: &StepContext<'_>,
    input: &TempSpool,
    output: &mut TempSpool,
    selector: &Selector,
    mut mutate: F,
) -> Result<u64, TransformError>
where
    F: FnMut(&mut JsonValue) -> Result<(), OperationFailure>,
{
    let selected = context.resolve_selector(selector)?;
    let mut reader = input.reader()?;
    let mut working_index = 0u64;
    let mut selected_position = 0usize;
    while let Some(frame) = reader.next_frame()? {
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                output.append(&WorkingFrame::EmptyLine(empty))?;
            }
            WorkingFrame::Record(mut frame) => {
                let source_line_number = frame.record.lineage().source_line_number();
                let selected_here = selected.get(selected_position) == Some(&working_index);
                if selected_here {
                    selected_position += 1;
                    let source_record_index = frame.record.lineage().source_record_index();
                    let mut value = parse_json_value(frame.record.payload()).map_err(|error| {
                        context.error_with_line(
                            Some(working_index),
                            Some(source_record_index),
                            Some(source_line_number),
                            CODE_RECORD_JSON_INVALID,
                            error.to_string(),
                        )
                    })?;
                    mutate(&mut value).map_err(|failure| {
                        context.error_with_line(
                            Some(working_index),
                            Some(source_record_index),
                            Some(source_line_number),
                            failure.code,
                            failure.message,
                        )
                    })?;
                    ensure_json_depth(&value).map_err(|failure| {
                        context.error_with_line(
                            Some(working_index),
                            Some(source_record_index),
                            Some(source_line_number),
                            failure.code,
                            failure.message,
                        )
                    })?;
                    let bytes = canonicalize_json_value(&value).map_err(|error| {
                        context.error_with_line(
                            Some(working_index),
                            Some(source_record_index),
                            Some(source_line_number),
                            CODE_RECORD_JSON_INVALID,
                            error.to_string(),
                        )
                    })?;
                    frame
                        .record
                        .apply_canonical(bytes, context.application())
                        .map_err(|error| {
                            context.error_with_line(
                                Some(working_index),
                                Some(source_record_index),
                                Some(source_line_number),
                                CODE_FRAME_INVALID,
                                error.to_string(),
                            )
                        })?;
                }
                output.append(&WorkingFrame::Record(frame))?;
                working_index = working_index.checked_add(1).ok_or_else(|| {
                    context.error_with_line(
                        Some(working_index),
                        None,
                        Some(source_line_number),
                        CODE_INTERNAL_STATE,
                        "working record index overflow",
                    )
                })?;
            }
        }
    }
    if selected_position != selected.len() {
        return Err(context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "selector target was not reached in the working stream",
        ));
    }
    u64::try_from(selected.len()).map_err(|_| {
        context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "affected record count overflow",
        )
    })
}

fn apply_drop_record(
    context: &StepContext<'_>,
    input: &TempSpool,
    output: &mut TempSpool,
    selector: &Selector,
) -> Result<u64, TransformError> {
    let selected = context.resolve_selector(selector)?;
    let mut reader = input.reader()?;
    let mut working_index = 0u64;
    let mut selected_position = 0usize;
    while let Some(frame) = reader.next_frame()? {
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                output.append(&WorkingFrame::EmptyLine(empty))?;
            }
            WorkingFrame::Record(frame) => {
                let source_line_number = frame.record.lineage().source_line_number();
                let selected_here = selected.get(selected_position) == Some(&working_index);
                if selected_here {
                    selected_position += 1;
                } else {
                    output.append(&WorkingFrame::Record(frame))?;
                }
                working_index = working_index.checked_add(1).ok_or_else(|| {
                    context.error_with_line(
                        Some(working_index),
                        None,
                        Some(source_line_number),
                        CODE_INTERNAL_STATE,
                        "working record index overflow",
                    )
                })?;
            }
        }
    }
    if selected_position != selected.len() {
        return Err(context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "selector target was not reached in the working stream",
        ));
    }
    u64::try_from(selected.len()).map_err(|_| {
        context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "affected record count overflow",
        )
    })
}

fn apply_duplicate_record(
    context: &StepContext<'_>,
    input: &TempSpool,
    output: &mut TempSpool,
    selector: &Selector,
) -> Result<u64, TransformError> {
    let selected = context.resolve_selector(selector)?;
    let mut max_ordinals: BTreeMap<u64, u64> = BTreeMap::new();
    {
        let mut reader = input.reader()?;
        while let Some(frame) = reader.next_frame()? {
            if let WorkingFrame::Record(frame) = frame {
                let lineage = frame.record.lineage();
                let entry = max_ordinals
                    .entry(lineage.source_record_index())
                    .or_insert(0);
                *entry = (*entry).max(lineage.copy_ordinal());
            }
        }
    }
    let mut reader = input.reader()?;
    let mut working_index = 0u64;
    let mut selected_position = 0usize;
    while let Some(frame) = reader.next_frame()? {
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                output.append(&WorkingFrame::EmptyLine(empty))?;
            }
            WorkingFrame::Record(frame) => {
                let source_line_number = frame.record.lineage().source_line_number();
                let selected_here = selected.get(selected_position) == Some(&working_index);
                if selected_here {
                    selected_position += 1;
                    let terminator = frame.slot_terminator;
                    let source_index = frame.record.lineage().source_record_index();
                    let next_ordinal = {
                        let entry = max_ordinals.get_mut(&source_index).ok_or_else(|| {
                            context.error_with_line(
                                Some(working_index),
                                Some(source_index),
                                Some(source_line_number),
                                CODE_INTERNAL_STATE,
                                "duplicate source was not present in the pre-scan",
                            )
                        })?;
                        let next = entry.checked_add(1).ok_or_else(|| {
                            context.error_with_line(
                                Some(working_index),
                                Some(source_index),
                                Some(source_line_number),
                                CODE_INTERNAL_STATE,
                                "copy ordinal overflow",
                            )
                        })?;
                        *entry = next;
                        next
                    };
                    let mut copy = frame.clone();
                    copy.record.lineage.copy_ordinal = next_ordinal;
                    copy.record.lineage.last_application = Some(context.application());
                    if terminator == Terminator::None {
                        let mut original = frame;
                        original.slot_terminator = Terminator::Lf;
                        original.record.lineage.last_application = Some(context.application());
                        output.append(&WorkingFrame::Record(original))?;
                        copy.slot_terminator = Terminator::None;
                        output.append(&WorkingFrame::Record(copy))?;
                    } else {
                        output.append(&WorkingFrame::Record(frame))?;
                        copy.slot_terminator = terminator;
                        output.append(&WorkingFrame::Record(copy))?;
                    }
                } else {
                    output.append(&WorkingFrame::Record(frame))?;
                }
                working_index = working_index.checked_add(1).ok_or_else(|| {
                    context.error_with_line(
                        Some(working_index),
                        None,
                        Some(source_line_number),
                        CODE_INTERNAL_STATE,
                        "working record index overflow",
                    )
                })?;
            }
        }
    }
    if selected_position != selected.len() {
        return Err(context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "selector target was not reached in the working stream",
        ));
    }
    u64::try_from(selected.len()).map_err(|_| {
        context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "affected record count overflow",
        )
    })
}

fn apply_reorder_records(
    context: &StepContext<'_>,
    input: &TempSpool,
    output: &mut TempSpool,
    order: &[u64],
) -> Result<u64, TransformError> {
    if order.len() < 2 {
        return Err(context.error(
            None,
            None,
            CODE_ORDER_INVALID,
            "reorder order must contain at least 2 unique indices",
        ));
    }
    let mut seen = BTreeSet::new();
    for &source_index in order {
        if !seen.insert(source_index) {
            return Err(context.error(
                None,
                None,
                CODE_ORDER_INVALID,
                "reorder order entries must be unique",
            ));
        }
        if source_index >= context.record_count {
            return Err(context.error(
                None,
                None,
                CODE_TARGET_MISSING,
                format!(
                    "reorder index {source_index} is out of range for {} records",
                    context.record_count
                ),
            ));
        }
    }
    let mut slots = order.to_vec();
    slots.sort_unstable();
    let mut slot_to_source = BTreeMap::new();
    for (&slot, &source_index) in slots.iter().zip(order.iter()) {
        slot_to_source.insert(slot, source_index);
    }
    let mut record_offsets: Vec<u64> = Vec::new();
    record_offsets
        .try_reserve_exact(usize::try_from(context.record_count).map_err(|_| {
            context.error(
                None,
                None,
                CODE_INTERNAL_STATE,
                "record count cannot be represented for reorder",
            )
        })?)
        .map_err(|_| {
            context.error(
                None,
                None,
                CODE_INTERNAL_STATE,
                "record offset index capacity unavailable for reorder",
            )
        })?;
    {
        let mut reader = input.reader()?;
        loop {
            let frame_offset = reader.offset();
            let Some(frame) = reader.next_frame()? else {
                break;
            };
            if matches!(frame, WorkingFrame::Record(_)) {
                record_offsets.push(frame_offset);
            }
        }
    }
    if record_offsets.len() as u64 != context.record_count {
        return Err(context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "record offset index does not match working record count",
        ));
    }
    let mut reader = input.reader()?;
    let mut working_index = 0u64;
    while let Some(frame) = reader.next_frame()? {
        match frame {
            WorkingFrame::EmptyLine(empty) => {
                output.append(&WorkingFrame::EmptyLine(empty))?;
            }
            WorkingFrame::Record(current_frame) => {
                let source_line_number = current_frame.record.lineage().source_line_number();
                if let Some(&source_index) = slot_to_source.get(&working_index) {
                    let source_offset =
                        *record_offsets.get(source_index as usize).ok_or_else(|| {
                            context.error_with_line(
                                None,
                                None,
                                Some(source_line_number),
                                CODE_INTERNAL_STATE,
                                "reorder source record offset missing",
                            )
                        })?;
                    let mut source_reader = input.reader_at(source_offset)?;
                    let Some(WorkingFrame::Record(mut source_frame)) =
                        source_reader.next_frame()?
                    else {
                        return Err(context.error_with_line(
                            None,
                            None,
                            Some(source_line_number),
                            CODE_INTERNAL_STATE,
                            "reorder source offset did not point to a record frame",
                        ));
                    };
                    source_frame.slot_terminator = current_frame.slot_terminator;
                    source_frame.record.lineage.last_application = Some(context.application());
                    output.append(&WorkingFrame::Record(source_frame))?;
                } else {
                    output.append(&WorkingFrame::Record(current_frame))?;
                }
                working_index = working_index.checked_add(1).ok_or_else(|| {
                    context.error_with_line(
                        Some(working_index),
                        None,
                        Some(source_line_number),
                        CODE_INTERNAL_STATE,
                        "working record index overflow",
                    )
                })?;
            }
        }
    }
    if working_index != context.record_count {
        return Err(context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "reorder did not traverse all records",
        ));
    }
    u64::try_from(order.len()).map_err(|_| {
        context.error(
            None,
            None,
            CODE_INTERNAL_STATE,
            "affected record count overflow",
        )
    })
}

fn parse_timestamp_digits(bytes: &[u8], start: usize, length: usize) -> Option<u32> {
    let end = start.checked_add(length)?;
    let slice = bytes.get(start..end)?;
    let mut value = 0u32;
    for &byte in slice {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
    }
    Some(value)
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = year - i64::from(month <= 2);
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = shifted_month + if shifted_month < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

fn parse_timestamp(input: &str) -> Result<(i128, u32), OperationFailure> {
    let invalid = || {
        OperationFailure::new(
            CODE_TIMESTAMP_INVALID,
            "timestamp does not match the strict supported RFC 3339 subset",
        )
    };
    let bytes = input.as_bytes();
    if bytes.len() < 20 || bytes.len() > 40 {
        return Err(invalid());
    }
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(invalid());
    }
    let year = parse_timestamp_digits(bytes, 0, 4).ok_or_else(invalid)?;
    let month = parse_timestamp_digits(bytes, 5, 2).ok_or_else(invalid)?;
    let day = parse_timestamp_digits(bytes, 8, 2).ok_or_else(invalid)?;
    let hour = parse_timestamp_digits(bytes, 11, 2).ok_or_else(invalid)?;
    let minute = parse_timestamp_digits(bytes, 14, 2).ok_or_else(invalid)?;
    let second = parse_timestamp_digits(bytes, 17, 2).ok_or_else(invalid)?;
    let year = i64::from(year);
    let month = i64::from(month);
    let day = i64::from(day);
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(invalid());
    }
    let mut position = 19usize;
    let mut fraction_width = 0u32;
    let mut fraction_ns = 0u32;
    if bytes.get(position) == Some(&b'.') {
        position += 1;
        let fraction_start = position;
        while position < bytes.len() && bytes[position].is_ascii_digit() {
            position += 1;
        }
        let width = position - fraction_start;
        if !(1..=9).contains(&width) {
            return Err(invalid());
        }
        let mut value = parse_timestamp_digits(bytes, fraction_start, width).ok_or_else(invalid)?;
        for _ in width..9 {
            value = value.checked_mul(10).ok_or_else(invalid)?;
        }
        fraction_width = u32::try_from(width).map_err(|_| invalid())?;
        fraction_ns = value;
    }
    let offset_seconds: i64 = match bytes.get(position).copied() {
        Some(b'Z') => {
            position += 1;
            0
        }
        Some(sign @ (b'+' | b'-')) => {
            if position + 6 != bytes.len() || bytes[position + 3] != b':' {
                return Err(invalid());
            }
            let offset_hour = parse_timestamp_digits(bytes, position + 1, 2).ok_or_else(invalid)?;
            let offset_minute =
                parse_timestamp_digits(bytes, position + 4, 2).ok_or_else(invalid)?;
            if offset_hour > 23 || offset_minute > 59 {
                return Err(invalid());
            }
            if sign == b'-' && offset_hour == 0 && offset_minute == 0 {
                return Err(invalid());
            }
            position += 6;
            let magnitude = i64::from(offset_hour) * 3600 + i64::from(offset_minute) * 60;
            if sign == b'+' { magnitude } else { -magnitude }
        }
        _ => return Err(invalid()),
    };
    if position != bytes.len() {
        return Err(OperationFailure::new(
            CODE_TIMESTAMP_INVALID,
            "timestamp has trailing data after the RFC 3339 value",
        ));
    }
    let days = i128::from(days_from_civil(year, month, day));
    let local_seconds = days
        .checked_mul(86_400)
        .and_then(|value| value.checked_add(i128::from(hour * 3600 + minute * 60 + second)))
        .ok_or_else(|| {
            OperationFailure::new(CODE_TIMESTAMP_OVERFLOW, "timestamp arithmetic overflow")
        })?;
    let utc_seconds = local_seconds
        .checked_sub(i128::from(offset_seconds))
        .ok_or_else(|| {
            OperationFailure::new(CODE_TIMESTAMP_OVERFLOW, "timestamp arithmetic overflow")
        })?;
    let utc_ns = utc_seconds
        .checked_mul(1_000_000_000)
        .and_then(|value| value.checked_add(i128::from(fraction_ns)))
        .ok_or_else(|| {
            OperationFailure::new(CODE_TIMESTAMP_OVERFLOW, "timestamp arithmetic overflow")
        })?;
    Ok((utc_ns, fraction_width))
}

fn shift_timestamp_value(input: &str, delta_ms: i64) -> Result<String, OperationFailure> {
    let (utc_ns, fraction_width) = parse_timestamp(input)?;
    let delta_ns = i128::from(delta_ms).checked_mul(1_000_000).ok_or_else(|| {
        OperationFailure::new(CODE_TIMESTAMP_OVERFLOW, "timestamp delta overflow")
    })?;
    let shifted_ns = utc_ns.checked_add(delta_ns).ok_or_else(|| {
        OperationFailure::new(CODE_TIMESTAMP_OVERFLOW, "timestamp arithmetic overflow")
    })?;
    let seconds = shifted_ns.div_euclid(1_000_000_000);
    let nanosecond_remainder = shifted_ns.rem_euclid(1_000_000_000) as u64;
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400) as i64;
    let days_i64 = i64::try_from(days).map_err(|_| {
        OperationFailure::new(CODE_TIMESTAMP_OVERFLOW, "timestamp result is out of range")
    })?;
    let (year, month, day) = civil_from_days(days_i64);
    if !(1..=9999).contains(&year) {
        return Err(OperationFailure::new(
            CODE_TIMESTAMP_OVERFLOW,
            "timestamp result is outside years 0001..=9999",
        ));
    }
    let divisor = 10u64.pow(9 - fraction_width);
    if !nanosecond_remainder.is_multiple_of(divisor) {
        return Err(OperationFailure::new(
            CODE_TIMESTAMP_INVALID,
            "shifted timestamp cannot be represented with the input fractional digit width",
        ));
    }
    let hour = second_of_day / 3600;
    let minute = (second_of_day % 3600) / 60;
    let second = second_of_day % 60;
    let fraction_digits = format!("{nanosecond_remainder:09}");
    let fraction = if fraction_width == 0 {
        String::new()
    } else {
        format!(".{}", &fraction_digits[..fraction_width as usize])
    };
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{fraction}Z"
    ))
}

#[derive(Debug, Clone)]
enum Operation {
    RemoveField {
        id: String,
        selector: Selector,
        pointer: String,
    },
    AddField {
        id: String,
        selector: Selector,
        pointer: String,
        value: JsonValue,
    },
    RenameField {
        id: String,
        selector: Selector,
        from: String,
        to: String,
    },
    ReplaceValue {
        id: String,
        selector: Selector,
        pointer: String,
        value: JsonValue,
    },
    TruncateString {
        id: String,
        selector: Selector,
        pointer: String,
        max_bytes: u64,
    },
    ShiftTimestamp {
        id: String,
        selector: Selector,
        pointer: String,
        delta_ms: i64,
    },
    DropRecord {
        id: String,
        selector: Selector,
    },
    DuplicateRecord {
        id: String,
        selector: Selector,
    },
    ReorderRecords {
        id: String,
        order: Vec<u64>,
    },
}

impl Operation {
    fn from_transformation(transformation: &Transformation) -> Self {
        match transformation {
            Transformation::RemoveField {
                id,
                selector,
                pointer,
            } => Self::RemoveField {
                id: id.clone(),
                selector: selector.clone(),
                pointer: pointer.clone(),
            },
            Transformation::AddField {
                id,
                selector,
                pointer,
                value,
            } => Self::AddField {
                id: id.clone(),
                selector: selector.clone(),
                pointer: pointer.clone(),
                value: value.clone(),
            },
            Transformation::RenameField {
                id,
                selector,
                from,
                to,
            } => Self::RenameField {
                id: id.clone(),
                selector: selector.clone(),
                from: from.clone(),
                to: to.clone(),
            },
            Transformation::ReplaceValue {
                id,
                selector,
                pointer,
                value,
            } => Self::ReplaceValue {
                id: id.clone(),
                selector: selector.clone(),
                pointer: pointer.clone(),
                value: value.clone(),
            },
            Transformation::TruncateString {
                id,
                selector,
                pointer,
                max_bytes,
            } => Self::TruncateString {
                id: id.clone(),
                selector: selector.clone(),
                pointer: pointer.clone(),
                max_bytes: *max_bytes,
            },
            Transformation::ShiftTimestamp {
                id,
                selector,
                pointer,
                delta_ms,
            } => Self::ShiftTimestamp {
                id: id.clone(),
                selector: selector.clone(),
                pointer: pointer.clone(),
                delta_ms: *delta_ms,
            },
            Transformation::DropRecord { id, selector } => Self::DropRecord {
                id: id.clone(),
                selector: selector.clone(),
            },
            Transformation::DuplicateRecord { id, selector } => Self::DuplicateRecord {
                id: id.clone(),
                selector: selector.clone(),
            },
            Transformation::ReorderRecords { id, order } => Self::ReorderRecords {
                id: id.clone(),
                order: order.clone(),
            },
        }
    }
}

impl TransformOperation for Operation {
    fn transform_id(&self) -> &str {
        match self {
            Self::RemoveField { id, .. }
            | Self::AddField { id, .. }
            | Self::RenameField { id, .. }
            | Self::ReplaceValue { id, .. }
            | Self::TruncateString { id, .. }
            | Self::ShiftTimestamp { id, .. }
            | Self::DropRecord { id, .. }
            | Self::DuplicateRecord { id, .. }
            | Self::ReorderRecords { id, .. } => id,
        }
    }

    fn op(&self) -> &'static str {
        match self {
            Self::RemoveField { .. } => "remove_field",
            Self::AddField { .. } => "add_field",
            Self::RenameField { .. } => "rename_field",
            Self::ReplaceValue { .. } => "replace_value",
            Self::TruncateString { .. } => "truncate_string",
            Self::ShiftTimestamp { .. } => "shift_timestamp",
            Self::DropRecord { .. } => "drop_record",
            Self::DuplicateRecord { .. } => "duplicate_record",
            Self::ReorderRecords { .. } => "reorder_records",
        }
    }

    fn apply(
        &self,
        context: &StepContext<'_>,
        input: &TempSpool,
        output: &mut TempSpool,
    ) -> Result<u64, TransformError> {
        match self {
            Self::RemoveField {
                selector, pointer, ..
            } => apply_field_operation(context, input, output, selector, |value| {
                remove_member(value, pointer)?;
                Ok(())
            }),
            Self::AddField {
                selector,
                pointer,
                value,
                ..
            } => apply_field_operation(context, input, output, selector, |record| {
                insert_member(record, pointer, value.clone())
            }),
            Self::RenameField {
                selector, from, to, ..
            } => apply_field_operation(context, input, output, selector, |record| {
                rename_member(record, from, to)
            }),
            Self::ReplaceValue {
                selector,
                pointer,
                value,
                ..
            } => apply_field_operation(context, input, output, selector, |record| {
                let member = get_member_mut(record, pointer)?;
                *member = value.clone();
                Ok(())
            }),
            Self::TruncateString {
                selector,
                pointer,
                max_bytes,
                ..
            } => apply_field_operation(context, input, output, selector, |record| {
                let member = get_member_mut(record, pointer)?;
                let JsonValue::String(text) = member else {
                    return Err(OperationFailure::type_mismatch(
                        "truncate_string target must be a JSON string",
                    ));
                };
                let limit = usize::try_from(*max_bytes).unwrap_or(usize::MAX);
                if text.len() > limit {
                    if limit == 0 {
                        text.clear();
                    } else {
                        let mut end = limit;
                        while !text.is_char_boundary(end) {
                            end -= 1;
                        }
                        text.truncate(end);
                    }
                }
                Ok(())
            }),
            Self::ShiftTimestamp {
                selector,
                pointer,
                delta_ms,
                ..
            } => apply_field_operation(context, input, output, selector, |record| {
                let member = get_member_mut(record, pointer)?;
                let JsonValue::String(text) = member else {
                    return Err(OperationFailure::type_mismatch(
                        "shift_timestamp target must be a JSON string",
                    ));
                };
                let shifted = shift_timestamp_value(text, *delta_ms)?;
                *text = shifted;
                Ok(())
            }),
            Self::DropRecord { selector, .. } => {
                apply_drop_record(context, input, output, selector)
            }
            Self::DuplicateRecord { selector, .. } => {
                apply_duplicate_record(context, input, output, selector)
            }
            Self::ReorderRecords { order, .. } => {
                apply_reorder_records(context, input, output, order)
            }
        }
    }
}

/// Apply the transformations declared in a validated experiment definition to an
/// input frame stream and write the derived stream incrementally.
///
/// This is a library-only Phase 5.3 integration point: it does not open SQLite,
/// publish files, create manifests, verify output or expose a CLI `experiment run`
/// command. The caller supplies the verified input frames and a trusted spool
/// directory; `PipelineReport` exposes step summaries/stream hashes for later
/// Phase 5.4 integration.
pub fn execute_experiment_definition<I, W>(
    definition: &ExperimentDefinition,
    frames: I,
    spool_dir: &Path,
    output: &mut W,
) -> Result<PipelineReport, TransformError>
where
    I: IntoIterator<Item = Result<InputFrame, TransformError>>,
    W: Write,
{
    let operations: Vec<Operation> = definition
        .transformations()
        .iter()
        .map(Operation::from_transformation)
        .collect();
    run_pipeline(
        frames,
        &operations,
        definition.limits(),
        definition.seed(),
        spool_dir,
        output,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment_contract::{Selector, canonicalize_json_value, parse_json_value};
    use crate::hashing::experiment_stream_hash;
    use std::collections::BTreeSet;
    use tempfile::tempdir;

    fn limits() -> ExperimentLimits {
        ExperimentLimits {
            max_output_bytes: 1_048_576,
            max_output_records: 100_000,
            max_output_record_bytes: 1_048_576,
        }
    }

    fn record(index: u64, line: u64, payload: &[u8], terminator: Terminator) -> InputFrame {
        InputFrame::Record(
            SourceRecord::new(index, line, payload.to_vec(), terminator).expect("record"),
        )
    }

    fn empty(line: u64, terminator: Terminator) -> InputFrame {
        InputFrame::EmptyLine(SourceEmptyLine::new(line, terminator).expect("empty line"))
    }

    fn mixed_frames() -> Vec<InputFrame> {
        vec![
            record(0, 1, b"{ \"b\" : 2, \"a\" : 1 }", Terminator::Lf),
            empty(2, Terminator::CrLf),
            record(1, 3, b"{ \"z\" : 3 }", Terminator::CrLf),
            record(2, 4, b"{\"x\":4}", Terminator::None),
        ]
    }

    #[derive(Clone)]
    enum TestOp {
        Canonicalize {
            id: &'static str,
            selector: Selector,
        },
        Fail {
            id: &'static str,
            selector: Selector,
        },
    }

    impl TransformOperation for TestOp {
        fn transform_id(&self) -> &str {
            match self {
                Self::Canonicalize { id, .. } | Self::Fail { id, .. } => id,
            }
        }

        fn op(&self) -> &'static str {
            match self {
                Self::Canonicalize { .. } => "test_canonicalize",
                Self::Fail { .. } => "test_fail",
            }
        }

        fn apply(
            &self,
            context: &StepContext<'_>,
            input: &TempSpool,
            output: &mut TempSpool,
        ) -> Result<u64, TransformError> {
            match self {
                Self::Canonicalize { selector, .. } => {
                    let selected = context.resolve_selector(selector)?;
                    let selected_set: BTreeSet<u64> = selected.iter().copied().collect();
                    let mut reader = input.reader()?;
                    let mut working_index = 0u64;
                    while let Some(frame) = reader.next_frame()? {
                        match frame {
                            WorkingFrame::EmptyLine(empty) => {
                                output.append(&WorkingFrame::EmptyLine(empty))?;
                            }
                            WorkingFrame::Record(mut frame) => {
                                let source_record_index =
                                    frame.record.lineage().source_record_index();
                                if selected_set.contains(&working_index) {
                                    let value = parse_json_value(frame.record.payload()).map_err(
                                        |error| {
                                            context.error(
                                                Some(working_index),
                                                Some(source_record_index),
                                                "TRANSFORM_RECORD_JSON_INVALID",
                                                error.to_string(),
                                            )
                                        },
                                    )?;
                                    let bytes =
                                        canonicalize_json_value(&value).map_err(|error| {
                                            context.error(
                                                Some(working_index),
                                                Some(source_record_index),
                                                "TRANSFORM_RECORD_JSON_INVALID",
                                                error.to_string(),
                                            )
                                        })?;
                                    frame
                                        .record
                                        .apply_canonical(bytes, context.application())
                                        .map_err(|error| {
                                            context.error(
                                                Some(working_index),
                                                Some(source_record_index),
                                                CODE_FRAME_INVALID,
                                                error.to_string(),
                                            )
                                        })?;
                                }
                                output.append(&WorkingFrame::Record(frame))?;
                                working_index = working_index.checked_add(1).ok_or_else(|| {
                                    context.error(
                                        Some(working_index),
                                        Some(source_record_index),
                                        CODE_INTERNAL_STATE,
                                        "working index overflow",
                                    )
                                })?;
                            }
                        }
                    }
                    u64::try_from(selected.len()).map_err(|_| {
                        context.error(None, None, CODE_INTERNAL_STATE, "affected count overflow")
                    })
                }
                Self::Fail { selector, .. } => {
                    let selected = context.resolve_selector(selector)?;
                    let target = *selected.first().ok_or_else(|| {
                        context.error(None, None, CODE_TARGET_MISSING, "no target")
                    })?;
                    let mut reader = input.reader()?;
                    let mut working_index = 0u64;
                    while let Some(frame) = reader.next_frame()? {
                        if let WorkingFrame::Record(frame) = frame {
                            if working_index == target {
                                return Err(context.error(
                                    Some(working_index),
                                    Some(frame.record.lineage().source_record_index()),
                                    "TRANSFORM_TEST_FAILURE",
                                    "injected test operation failure",
                                ));
                            }
                            working_index = working_index.checked_add(1).ok_or_else(|| {
                                context.error(
                                    Some(working_index),
                                    None,
                                    CODE_INTERNAL_STATE,
                                    "working index overflow",
                                )
                            })?;
                        }
                    }
                    Err(context.error(
                        Some(target),
                        None,
                        CODE_TARGET_MISSING,
                        "selected record missing from working stream",
                    ))
                }
            }
        }
    }

    fn run_engine(
        frames: Vec<InputFrame>,
        ops: &[TestOp],
        limits: ExperimentLimits,
        seed: u64,
    ) -> (Result<PipelineReport, TransformError>, Vec<u8>, Vec<String>) {
        let dir = tempdir().expect("tempdir");
        let mut output = Vec::new();
        let result = run_pipeline(
            frames.into_iter().map(Ok),
            ops,
            limits,
            seed,
            dir.path(),
            &mut output,
        );
        let leftovers = std::fs::read_dir(dir.path())
            .expect("read spool dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| name.contains("aegis-spool"))
            .collect();
        (result, output, leftovers)
    }

    #[test]
    fn baseline_pipeline_preserves_exact_bytes_and_stats() {
        let frames = mixed_frames();
        let expected = b"{ \"b\" : 2, \"a\" : 1 }\n\r\n{ \"z\" : 3 }\r\n{\"x\":4}";
        let (result, output, leftovers) = run_engine(frames.clone(), &[], limits(), 42);
        let report = result.expect("baseline pipeline");
        assert!(leftovers.is_empty(), "spool files leaked: {leftovers:?}");
        assert_eq!(output, expected);
        assert!(report.steps.is_empty());
        assert_eq!(report.initial, report.output);
        assert_eq!(report.output.byte_count, expected.len() as u64);
        assert_eq!(report.output.record_count, 3);
        assert_eq!(report.output.empty_line_count, 1);
        assert_eq!(report.output.stream_hash, experiment_stream_hash(expected));

        let (result2, output2, _) = run_engine(frames, &[], limits(), 42);
        let report2 = result2.expect("repeat baseline");
        assert_eq!(output2, output);
        assert_eq!(report2, report);
    }

    #[test]
    fn ordered_steps_are_sequential_and_summaries_chain_hashes() {
        let frames = mixed_frames();
        let ops = vec![
            TestOp::Canonicalize {
                id: "T-1",
                selector: Selector::Indices(vec![0]),
            },
            TestOp::Canonicalize {
                id: "T-2",
                selector: Selector::Indices(vec![0, 2]),
            },
        ];
        let (result, output, leftovers) = run_engine(frames, &ops, limits(), 42);
        let report = result.expect("two steps");
        assert!(leftovers.is_empty());
        let expected = b"{\"a\":1,\"b\":2}\n\r\n{ \"z\" : 3 }\r\n{\"x\":4}";
        assert_eq!(output, expected);
        assert_eq!(report.steps.len(), 2);
        assert_eq!(report.steps[0].step_index, 0);
        assert_eq!(report.steps[0].transform_id, "T-1");
        assert_eq!(report.steps[0].op, "test_canonicalize");
        assert_eq!(report.steps[0].affected_record_count, 1);
        assert_eq!(
            report.steps[0].before_stream_hash,
            report.initial.stream_hash
        );
        assert_eq!(
            report.steps[0].output_byte_count,
            // record 0 canonical + LF + empty line CRLF + untouched record1 + CRLF + record2
            expected.len() as u64
        );
        assert_eq!(report.steps[1].step_index, 1);
        assert_eq!(report.steps[1].transform_id, "T-2");
        assert_eq!(report.steps[1].affected_record_count, 2);
        assert_eq!(
            report.steps[1].before_stream_hash,
            report.steps[0].after_stream_hash
        );
        assert_eq!(report.steps[1].after_stream_hash, report.output.stream_hash);
        assert_eq!(report.output.stream_hash, experiment_stream_hash(expected));
    }

    #[test]
    fn working_provenance_preserves_original_identity_and_updates_last_application() {
        let dir = tempdir().expect("tempdir");
        let frames = mixed_frames();
        let original_payloads: Vec<Vec<u8>> = frames
            .iter()
            .filter_map(|frame| match frame {
                InputFrame::Record(record) => Some(record.payload().to_vec()),
                InputFrame::EmptyLine(_) => None,
            })
            .collect();
        let (first, stats) = load_input(frames.into_iter().map(Ok), dir.path()).expect("load");
        let mut first_out = TempSpool::create(dir.path()).expect("spool");
        let ctx1 = StepContext {
            step_index: 0,
            transform_id: "T-1",
            op: "test_canonicalize",
            seed: 42,
            limits: limits(),
            record_count: stats.record_count,
            empty_line_count: stats.empty_line_count,
        };
        let op1 = TestOp::Canonicalize {
            id: "T-1",
            selector: Selector::Indices(vec![0]),
        };
        assert_eq!(op1.apply(&ctx1, &first, &mut first_out).expect("step1"), 1);
        let ctx2 = StepContext {
            step_index: 1,
            transform_id: "T-2",
            op: "test_canonicalize",
            seed: 42,
            limits: limits(),
            record_count: stats.record_count,
            empty_line_count: stats.empty_line_count,
        };
        let op2 = TestOp::Canonicalize {
            id: "T-2",
            selector: Selector::Indices(vec![0]),
        };
        let mut second_out = TempSpool::create(dir.path()).expect("spool2");
        assert_eq!(
            op2.apply(&ctx2, &first_out, &mut second_out)
                .expect("step2"),
            1
        );

        let mut reader = second_out.reader().expect("reader");
        let mut index = 0usize;
        let mut record_ordinal = 0usize;
        while let Some(frame) = reader.next_frame().expect("frame") {
            match frame {
                WorkingFrame::EmptyLine(empty) => {
                    assert_eq!(empty.source_line_number, 2);
                    assert_eq!(empty.terminator, Terminator::CrLf);
                }
                WorkingFrame::Record(frame) => {
                    let lineage = frame.record.lineage();
                    assert_eq!(lineage.source_record_index(), record_ordinal as u64);
                    assert_eq!(lineage.copy_ordinal(), 0);
                    assert_eq!(
                        lineage.source_line_number(),
                        match record_ordinal {
                            0 => 1,
                            1 => 3,
                            _ => 4,
                        }
                    );
                    assert_eq!(
                        lineage.original_payload_hash(),
                        payload_hash(&original_payloads[record_ordinal])
                    );
                    let original_terminator = match record_ordinal {
                        0 => Terminator::Lf,
                        1 => Terminator::CrLf,
                        _ => Terminator::None,
                    };
                    assert_eq!(lineage.original_terminator(), original_terminator);
                    assert_eq!(
                        lineage.original_record_hash(),
                        record_hash(&original_payloads[record_ordinal], original_terminator)
                    );
                    if record_ordinal == 0 {
                        assert_eq!(frame.record.state(), PayloadState::Canonical);
                        let application = lineage.last_application().expect("application");
                        assert_eq!(application.step_index(), 1);
                        assert_eq!(application.transform_id(), "T-2");
                        assert_eq!(application.op(), "test_canonicalize");
                        assert_eq!(frame.record.payload(), b"{\"a\":1,\"b\":2}");
                    } else if record_ordinal == 1 {
                        assert_eq!(frame.record.state(), PayloadState::Original);
                        assert!(lineage.last_application().is_none());
                        assert_eq!(frame.record.payload(), original_payloads[1].as_slice());
                    } else {
                        assert_eq!(frame.record.state(), PayloadState::Original);
                        assert!(lineage.last_application().is_none());
                        assert_eq!(frame.record.payload(), original_payloads[2].as_slice());
                    }
                    record_ordinal += 1;
                }
            }
            index += 1;
        }
        assert_eq!(index, 4);
        assert_eq!(record_ordinal, 3);
    }

    #[test]
    fn pipeline_errors_include_step_and_record_context_and_no_output() {
        let ops = vec![
            TestOp::Canonicalize {
                id: "T-1",
                selector: Selector::Indices(vec![0]),
            },
            TestOp::Fail {
                id: "T-fail",
                selector: Selector::Indices(vec![1]),
            },
        ];
        let (result, output, leftovers) = run_engine(mixed_frames(), &ops, limits(), 42);
        assert!(output.is_empty(), "failed pipeline must not write output");
        let error = result.expect_err("fail operation");
        assert_eq!(error.code(), "TRANSFORM_TEST_FAILURE");
        assert_eq!(error.exit_code(), 28);
        assert_eq!(error.step_index(), Some(1));
        assert_eq!(error.transform_id(), Some("T-fail"));
        assert_eq!(error.working_index(), Some(1));
        assert_eq!(error.source_record_index(), Some(1));
        assert!(leftovers.is_empty());

        let mut invalid_frames = mixed_frames();
        invalid_frames[0] = record(0, 1, b"not-json", Terminator::Lf);
        let ops = vec![TestOp::Canonicalize {
            id: "T-json",
            selector: Selector::Indices(vec![0]),
        }];
        let (result, output, leftovers) = run_engine(invalid_frames, &ops, limits(), 42);
        assert!(output.is_empty());
        let error = result.expect_err("invalid record JSON in test operation");
        assert_eq!(error.code(), "TRANSFORM_RECORD_JSON_INVALID");
        assert_eq!(error.step_index(), Some(0));
        assert_eq!(error.transform_id(), Some("T-json"));
        assert_eq!(error.working_index(), Some(0));
        assert_eq!(error.source_record_index(), Some(0));
        assert!(leftovers.is_empty());
    }

    #[test]
    fn pipeline_preflights_output_limits_before_writing_any_output() {
        let frames = vec![
            record(0, 1, b"ab", Terminator::Lf),
            record(1, 2, b"cd", Terminator::Lf),
        ];
        let exact = ExperimentLimits {
            max_output_bytes: 6,
            max_output_records: 2,
            max_output_record_bytes: 2,
        };
        let (result, output, _) = run_engine(frames.clone(), &[], exact, 42);
        let report = result.expect("exact limits");
        assert_eq!(output, b"ab\ncd\n");
        assert_eq!(report.output.byte_count, 6);

        let bytes_over = ExperimentLimits {
            max_output_bytes: 5,
            ..exact
        };
        let (result, output, _) = run_engine(frames.clone(), &[], bytes_over, 42);
        assert!(
            output.is_empty(),
            "limit failure must not write partial output"
        );
        let error = result.expect_err("bytes over");
        assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputBytes)
        );
        assert_eq!(error.output_limit_limit(), Some(5));
        assert_eq!(error.output_limit_attempted(), Some(6));
        assert_eq!(error.working_index(), Some(1));
        assert_eq!(error.source_record_index(), Some(1));

        let records_over = ExperimentLimits {
            max_output_records: 1,
            ..exact
        };
        let (result, output, _) = run_engine(frames.clone(), &[], records_over, 42);
        assert!(
            output.is_empty(),
            "limit failure must not write partial output"
        );
        let error = result.expect_err("records over");
        assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputRecords)
        );
        assert_eq!(error.output_limit_limit(), Some(1));
        assert_eq!(error.output_limit_attempted(), Some(2));
        assert_eq!(error.working_index(), Some(1));

        let record_bytes_over = ExperimentLimits {
            max_output_record_bytes: 1,
            ..exact
        };
        let (result, output, _) = run_engine(frames.clone(), &[], record_bytes_over, 42);
        assert!(
            output.is_empty(),
            "limit failure must not write partial output"
        );
        let error = result.expect_err("record bytes over");
        assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputRecordBytes)
        );
        assert_eq!(error.output_limit_attempted(), Some(2));
        assert_eq!(error.working_index(), Some(0));

        let ops = vec![TestOp::Canonicalize {
            id: "T-limit",
            selector: Selector::Indices(vec![0]),
        }];
        let transformed_limit = ExperimentLimits {
            max_output_bytes: 7,
            ..limits()
        };
        let (result, output, _) = run_engine(
            vec![record(0, 1, b"{ \"a\" : 1 }", Terminator::Lf)],
            &ops,
            transformed_limit,
            42,
        );
        assert!(
            output.is_empty(),
            "limit failure must not write partial output"
        );
        let error = result.expect_err("limit error carries transformation context");
        assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
        assert_eq!(error.step_index(), Some(0));
        assert_eq!(error.transform_id(), Some("T-limit"));
        assert_eq!(error.working_index(), Some(0));
        assert_eq!(error.source_record_index(), Some(0));

        let zero_frames = Vec::new();
        let zero_limits = ExperimentLimits {
            max_output_bytes: 0,
            max_output_records: 0,
            max_output_record_bytes: 1,
        };
        let (result, output, _) = run_engine(zero_frames, &[], zero_limits, 42);
        let report = result.expect("empty input with zero output limits");
        assert!(output.is_empty());
        assert_eq!(report.output.byte_count, 0);
        assert_eq!(report.output.record_count, 0);
    }

    #[test]
    fn pipeline_rejects_bad_input_sequences_and_cleans_spools() {
        let cases: Vec<(Vec<InputFrame>, &str)> = vec![
            (
                vec![record(1, 1, b"{}", Terminator::Lf)],
                "record index gap",
            ),
            (vec![record(0, 2, b"{}", Terminator::Lf)], "line gap"),
            (
                vec![
                    record(0, 1, b"{}", Terminator::None),
                    empty(2, Terminator::Lf),
                ],
                "frame after NONE",
            ),
            (
                vec![
                    empty(1, Terminator::Lf),
                    record(0, 3, b"{}", Terminator::Lf),
                ],
                "line gap after empty",
            ),
        ];
        for (frames, label) in cases {
            let (result, output, leftovers) = run_engine(frames, &[], limits(), 42);
            assert!(output.is_empty(), "{label}: output must remain empty");
            let error = result.expect_err(label);
            assert_eq!(error.code(), "TRANSFORM_FRAME_INVALID", "{label}: {error}");
            assert_eq!(error.exit_code(), 28, "{label}: {error}");
            assert!(leftovers.is_empty(), "{label}: {leftovers:?}");
        }

        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("missing");
        let mut output = Vec::new();
        let error = run_pipeline(
            vec![Ok(record(0, 1, b"{}", Terminator::Lf))],
            &[] as &[TestOp],
            limits(),
            42,
            &missing,
            &mut output,
        )
        .expect_err("missing spool directory");
        assert_eq!(error.code(), "TRANSFORM_SPOOL_IO_ERROR");
        assert_eq!(error.exit_code(), 3);
        assert!(output.is_empty());
    }

    #[test]
    fn writer_and_spool_counter_overflow_fail_closed() {
        let error = checked_frame_counter(u64::MAX, 1, "test counter", None, None)
            .expect_err("counter overflow");
        assert_eq!(error.code(), "TRANSFORM_FRAME_INVALID");

        let mut writer = DerivedWriter {
            writer: Vec::new(),
            limits: ExperimentLimits {
                max_output_bytes: u64::MAX,
                max_output_records: 1,
                max_output_record_bytes: 1,
            },
            byte_count: u64::MAX,
            record_count: 0,
            empty_line_count: 0,
            hasher: ExperimentStreamHasher::new(),
            last_was_none: false,
            failed: false,
        };
        let error = writer
            .write_record(b"x", Terminator::Lf)
            .expect_err("byte overflow");
        assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputBytes)
        );

        let mut writer = DerivedWriter {
            writer: Vec::new(),
            limits: ExperimentLimits {
                max_output_bytes: 100,
                max_output_records: u64::MAX,
                max_output_record_bytes: 1,
            },
            byte_count: 0,
            record_count: u64::MAX,
            empty_line_count: 0,
            hasher: ExperimentStreamHasher::new(),
            last_was_none: false,
            failed: false,
        };
        let error = writer
            .write_record(b"x", Terminator::Lf)
            .expect_err("record overflow");
        assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputRecords)
        );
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
    fn pipeline_processes_large_stream_incrementally_and_deterministically() {
        fn run_once(seed: u64) -> (PipelineReport, u64) {
            let dir = tempdir().expect("tempdir");
            let frames = (0..10_000u64).map(|index| {
                let payload = format!("{{\"i\":{index}}}").into_bytes();
                let terminator = if index == 9_999 {
                    Terminator::None
                } else {
                    Terminator::Lf
                };
                Ok(InputFrame::Record(
                    SourceRecord::new(index, index + 1, payload, terminator).expect("record"),
                ))
            });
            let ops = vec![TestOp::Canonicalize {
                id: "T-sample",
                selector: Selector::Sample { count: 5 },
            }];
            let limits = ExperimentLimits {
                max_output_bytes: 1_000_000,
                max_output_records: 10_000,
                max_output_record_bytes: 64,
            };
            let mut sink = CountingSink {
                bytes: 0,
                write_calls: 0,
            };
            let report = run_pipeline(frames, &ops, limits, seed, dir.path(), &mut sink)
                .expect("large pipeline");
            let leftovers: Vec<_> = std::fs::read_dir(dir.path())
                .expect("dir")
                .map(|entry| entry.expect("entry").file_name())
                .filter(|name| name.to_string_lossy().contains("aegis-spool"))
                .collect();
            assert!(leftovers.is_empty());
            assert_eq!(report.output.byte_count, sink.bytes);
            assert_eq!(report.output.record_count, 10_000);
            assert!(sink.write_calls >= 10_000);
            (report, sink.bytes)
        }
        let (first, first_bytes) = run_once(42);
        let (second, second_bytes) = run_once(42);
        assert_eq!(first, second);
        assert_eq!(first_bytes, second_bytes);
    }

    #[test]
    fn limited_spool_enforces_limits_incrementally_before_writing_offending_frame() {
        let dir = tempdir().expect("tempdir");
        let limits = ExperimentLimits {
            max_output_bytes: 4,
            max_output_records: 10,
            max_output_record_bytes: 3,
        };
        let mut spool = TempSpool::create_limited(dir.path(), limits).expect("spool");
        let frame1 = WorkingFrame::Record(RecordFrame::from_source(
            SourceRecord::new(0, 1, b"ab".to_vec(), Terminator::Lf).expect("record1"),
        ));
        let frame2 = WorkingFrame::Record(RecordFrame::from_source(
            SourceRecord::new(1, 2, b"cd".to_vec(), Terminator::Lf).expect("record2"),
        ));
        spool.append(&frame1).expect("first frame");
        let before = spool.file.metadata().expect("metadata").len();
        let error = spool.append(&frame2).expect_err("byte limit");
        assert_eq!(error.code(), "TRANSFORM_OUTPUT_LIMIT");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputBytes)
        );
        assert_eq!(error.working_index(), Some(1));
        assert_eq!(error.source_record_index(), Some(1));
        assert_eq!(
            spool.file.metadata().expect("metadata").len(),
            before,
            "limited spool must not write offending frame"
        );

        let limits = ExperimentLimits {
            max_output_bytes: 100,
            max_output_records: 1,
            max_output_record_bytes: 10,
        };
        let mut spool = TempSpool::create_limited(dir.path(), limits).expect("spool2");
        spool.append(&frame1).expect("first frame");
        let before = spool.file.metadata().expect("metadata").len();
        let error = spool.append(&frame2).expect_err("record limit");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputRecords)
        );
        assert_eq!(spool.file.metadata().expect("metadata").len(), before);

        let limits = ExperimentLimits {
            max_output_bytes: 100,
            max_output_records: 10,
            max_output_record_bytes: 1,
        };
        let mut spool = TempSpool::create_limited(dir.path(), limits).expect("spool3");
        let before = spool.file.metadata().expect("metadata").len();
        let error = spool.append(&frame1).expect_err("record bytes limit");
        assert_eq!(
            error.output_limit_kind(),
            Some(OutputLimitKind::MaxOutputRecordBytes)
        );
        assert_eq!(spool.file.metadata().expect("metadata").len(), before);
    }

    #[test]
    fn wrap_step_error_preserves_frame_context_and_adds_step_context() {
        let context = StepContext {
            step_index: 3,
            transform_id: "T-3",
            op: "test_fail",
            seed: 1,
            limits: limits(),
            record_count: 1,
            empty_line_count: 0,
        };
        let wrapped = wrap_step_error(
            TransformError::Frame {
                record_index: Some(7),
                line_number: Some(9),
                message: "bad frame".to_owned(),
            },
            &context,
        );
        assert_eq!(wrapped.code(), "TRANSFORM_FRAME_INVALID");
        assert_eq!(wrapped.step_index(), Some(3));
        assert_eq!(wrapped.transform_id(), Some("T-3"));
        assert_eq!(wrapped.source_record_index(), Some(7));
        assert_eq!(wrapped.line_number(), Some(9));

        let wrapped_limit = wrap_step_error(
            TransformError::OutputLimit {
                kind: OutputLimitKind::MaxOutputBytes,
                limit: 5,
                attempted: 6,
                message: "limit".to_owned(),
                step_index: None,
                transform_id: None,
                working_index: Some(2),
                source_record_index: Some(4),
            },
            &context,
        );
        assert_eq!(wrapped_limit.step_index(), Some(3));
        assert_eq!(wrapped_limit.transform_id(), Some("T-3"));
        assert_eq!(wrapped_limit.working_index(), Some(2));
        assert_eq!(wrapped_limit.source_record_index(), Some(4));
    }

    #[cfg(unix)]
    #[test]
    fn spool_reader_uses_the_original_descriptor_not_a_replaced_path() {
        let dir = tempdir().expect("tempdir");
        let mut spool = TempSpool::create(dir.path()).expect("spool");
        let frame = WorkingFrame::Record(RecordFrame::from_source(
            SourceRecord::new(0, 1, b"{}".to_vec(), Terminator::Lf).expect("record"),
        ));
        spool.append(&frame).expect("append");
        let original_path = spool.path.clone();
        let backup_path = dir.path().join("original-spool-backup.tmp");
        std::fs::rename(&original_path, &backup_path).expect("move spool");
        let decoy = dir.path().join("decoy.tmp");
        std::fs::write(&decoy, b"NOT-SPOOL-DATA-FOR-TEST").expect("decoy");
        std::os::unix::fs::symlink(&decoy, &original_path).expect("symlink decoy");
        // If reader reopened the path, it would follow the symlink to the decoy.
        let mut reader = spool.reader().expect("reader from held descriptor");
        assert!(matches!(
            reader.next_frame().expect("frame"),
            Some(WorkingFrame::Record(_))
        ));
        assert!(reader.next_frame().expect("eof").is_none());
        drop(spool);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&decoy);
    }

    #[test]
    fn spool_files_are_removed_on_drop() {
        let dir = tempdir().expect("tempdir");
        let path;
        {
            let spool = TempSpool::create(dir.path()).expect("spool");
            path = spool.path.clone();
            assert!(path.exists());
        }
        assert!(!path.exists(), "spool file must be removed on drop");
    }

    #[test]
    fn real_duplicate_and_reorder_operations_preserve_lineage_and_copy_ordinals() {
        let dir = tempdir().expect("tempdir");
        let payloads: [&[u8]; 2] = [b"{\"a\":1}", b"{\"b\":2}"];
        let frames = vec![
            record(0, 1, payloads[0], Terminator::Lf),
            record(1, 2, payloads[1], Terminator::Lf),
        ];
        let (input, input_stats) =
            load_input(frames.into_iter().map(Ok), dir.path()).expect("load input");
        let dup_context = StepContext {
            step_index: 0,
            transform_id: "T-dup",
            op: "duplicate_record",
            seed: 42,
            limits: limits(),
            record_count: input_stats.record_count,
            empty_line_count: input_stats.empty_line_count,
        };
        let dup_operation = Operation::DuplicateRecord {
            id: "T-dup".to_owned(),
            selector: Selector::All,
        };
        let mut duplicate_spool =
            TempSpool::create_limited(dir.path(), limits()).expect("duplicate spool");
        assert_eq!(
            dup_operation
                .apply(&dup_context, &input, &mut duplicate_spool)
                .expect("duplicate"),
            2
        );
        let duplicate_stats = scan_spool(&duplicate_spool).expect("scan duplicate");
        assert_eq!(duplicate_stats.record_count, 4);
        let mut reader = duplicate_spool.reader().expect("reader");
        let mut identities = Vec::new();
        while let Some(frame) = reader.next_frame().expect("duplicate frame") {
            let WorkingFrame::Record(frame) = frame else {
                panic!("expected record");
            };
            let lineage = frame.record.lineage();
            identities.push((
                lineage.source_record_index(),
                lineage.copy_ordinal(),
                lineage
                    .last_application()
                    .map(|app| app.transform_id().to_owned()),
            ));
            assert_eq!(
                lineage.original_payload_hash(),
                payload_hash(payloads[lineage.source_record_index() as usize])
            );
            assert_eq!(
                lineage.original_record_hash(),
                record_hash(
                    payloads[lineage.source_record_index() as usize],
                    Terminator::Lf
                )
            );
            assert_eq!(frame.record.state(), PayloadState::Original);
        }
        assert_eq!(
            identities,
            vec![
                (0, 0, None),
                (0, 1, Some("T-dup".to_owned())),
                (1, 0, None),
                (1, 1, Some("T-dup".to_owned())),
            ]
        );

        let reorder_context = StepContext {
            step_index: 1,
            transform_id: "T-reorder",
            op: "reorder_records",
            seed: 42,
            limits: limits(),
            record_count: duplicate_stats.record_count,
            empty_line_count: duplicate_stats.empty_line_count,
        };
        let reorder_operation = Operation::ReorderRecords {
            id: "T-reorder".to_owned(),
            order: vec![3, 0, 2, 1],
        };
        let mut reordered =
            TempSpool::create_limited(dir.path(), limits()).expect("reordered spool");
        assert_eq!(
            reorder_operation
                .apply(&reorder_context, &duplicate_spool, &mut reordered)
                .expect("reorder"),
            4
        );
        let mut reader = reordered.reader().expect("reader");
        let mut order = Vec::new();
        while let Some(frame) = reader.next_frame().expect("reorder frame") {
            let WorkingFrame::Record(frame) = frame else {
                panic!("expected record");
            };
            let lineage = frame.record.lineage();
            order.push((lineage.source_record_index(), lineage.copy_ordinal()));
            assert_eq!(
                lineage.last_application().map(|app| app.transform_id()),
                Some("T-reorder")
            );
            assert_eq!(frame.record.state(), PayloadState::Original);
        }
        assert_eq!(order, vec![(1, 1), (0, 0), (1, 0), (0, 1)]);
    }

    #[test]
    fn reorder_rejects_short_and_duplicate_order_lists_at_runtime() {
        let dir = tempdir().expect("tempdir");
        let frames = vec![
            record(0, 1, b"{\"a\":1}", Terminator::Lf),
            record(1, 2, b"{\"b\":2}", Terminator::Lf),
        ];
        let (input, stats) =
            load_input(frames.into_iter().map(Ok), dir.path()).expect("load input");
        let context = StepContext {
            step_index: 0,
            transform_id: "T-reorder",
            op: "reorder_records",
            seed: 42,
            limits: limits(),
            record_count: stats.record_count,
            empty_line_count: stats.empty_line_count,
        };
        for order in [vec![0], vec![0, 0]] {
            let operation = Operation::ReorderRecords {
                id: "T-reorder".to_owned(),
                order,
            };
            let mut output = TempSpool::create_limited(dir.path(), limits()).expect("output spool");
            let error = operation
                .apply(&context, &input, &mut output)
                .expect_err("invalid order");
            assert_eq!(error.code(), "TRANSFORM_ORDER_INVALID");
            assert_eq!(error.exit_code(), 28);
            let stats = scan_spool(&output).expect("scan rejected output");
            assert_eq!(stats.record_count, 0);
            assert_eq!(stats.byte_count, 0);
        }
    }
}
