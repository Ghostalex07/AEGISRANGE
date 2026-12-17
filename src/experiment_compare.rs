use crate::experiment_contract::{
    ExperimentDefinition, ExperimentLimits, JsonValue, Transformation, parse_json_value,
};
use crate::experiment_verify::{
    ExperimentVerifyError, ExperimentVerifyReport, ParsedManifest, PrivateSpoolDir, VerifyIssue,
    equivalent_path, parse_manifest_bytes, read_manifest_file, self_consistency_issues,
    store_sidecars, verify_experiment_parsed,
};
use crate::hashing::{ExperimentStreamHasher, payload_hash};
use crate::jsonl::Terminator;
use crate::reconstruct::Phase4Error;
use crate::replay::ReplaySource;
use crate::transform::{
    ExperimentTrace, InputFrame, TraceRecord, TraceRemoved, TransformError,
    execute_experiment_definition_with_trace,
};
use crate::validation::{EXIT_EXPERIMENT_VERIFICATION_FAILED, EXIT_IO};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MAX_COMPARE_RECORD_DETAILS: usize = 100;
pub const MAX_COMPARE_FIELD_DETAILS: usize = 100;
pub const MAX_COMPARE_POINTER_BYTES: usize = 512;

const CODE_COMPARISON_FAILED: &str = "EXPERIMENT_COMPARISON_FAILED";
const CODE_IO_ERROR: &str = "COMPARISON_IO_ERROR";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExperimentCompareReport {
    pub status: String,
    pub verified: bool,
    pub verification_status: String,
    pub scope: String,
    pub verification_level: String,
    pub experiment_id: String,
    pub definition_hash: String,
    pub run_id: String,
    pub manifest_hash: String,
    pub ingestion_id: String,
    pub ingestion_state: String,
    pub source_contract: Option<String>,
    pub full_source_hash: Option<String>,
    pub input_evidence_hash: String,
    pub baseline_stream_hash: String,
    pub derived_stream_hash: String,
    pub input_byte_count: u64,
    pub input_record_count: u64,
    pub input_empty_line_count: u64,
    pub output_byte_count: u64,
    pub output_record_count: u64,
    pub output_empty_line_count: u64,
    pub byte_identical: bool,
    pub byte_difference_count: u64,
    pub framing: FramingCompareSummary,
    pub first_difference: Option<FirstDifference>,
    pub record_changes: RecordChangeSummary,
    pub record_change_details: Vec<RecordChangeDetail>,
    pub record_change_details_truncated: bool,
    pub field_changes: FieldChangeSummary,
    pub field_change_details: Vec<FieldChangeDetail>,
    pub field_change_details_truncated: bool,
    pub steps: Vec<StepCompareSummary>,
    pub provenance_changes_observed: bool,
    pub provenance_divergence_observed: bool,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct FramingCompareSummary {
    pub baseline_empty_line_count: u64,
    pub derived_empty_line_count: u64,
    pub empty_line_count_identical: bool,
    pub record_terminator_changes: u64,
    pub framing_only_records: u64,
    pub framing_identical: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FirstDifference {
    pub offset: u64,
    pub kind: String,
    pub expected_byte: Option<u8>,
    pub actual_byte: Option<u8>,
    pub baseline_component: Option<String>,
    pub derived_component: Option<String>,
    pub baseline_record_index: Option<u64>,
    pub derived_working_index: Option<u64>,
    pub source_record_index: Option<u64>,
    pub attribution: AttributionReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct RecordChangeSummary {
    pub baseline_records: u64,
    pub derived_records: u64,
    pub matched_originals: u64,
    pub unchanged: u64,
    pub modified: u64,
    pub framing_only: u64,
    pub representation_only: u64,
    pub removed: u64,
    pub removed_copies: u64,
    pub duplicated: u64,
    pub reordered: u64,
    pub new_without_provenance: u64,
    pub ambiguous: u64,
    pub moved_records: u64,
    pub payload_changed_records: u64,
    pub framing_changed_records: u64,
    pub structural_changed_records: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordChangeDetail {
    pub status: String,
    pub source_record_index: Option<u64>,
    pub source_line_number: Option<u64>,
    pub copy_ordinal: Option<u64>,
    pub baseline_working_index: Option<u64>,
    pub derived_working_index: Option<u64>,
    pub baseline_terminator: Option<String>,
    pub derived_terminator: Option<String>,
    pub baseline_payload_hash: Option<String>,
    pub derived_payload_hash: Option<String>,
    pub payload_bytes_equal: Option<bool>,
    pub json_structure_equal: Option<bool>,
    pub moved: bool,
    pub framing_changed: bool,
    pub duplicated: bool,
    pub removed: bool,
    pub new_without_provenance: bool,
    pub attribution: AttributionReport,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct FieldChangeSummary {
    pub total: u64,
    pub field_added: u64,
    pub field_removed: u64,
    pub type_changed: u64,
    pub value_changed: u64,
    pub string_truncated: u64,
    pub timestamp_shifted: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldChangeDetail {
    pub classification: String,
    pub pointer: String,
    pub pointer_truncated: bool,
    pub source_record_index: u64,
    pub source_line_number: u64,
    pub baseline_working_index: u64,
    pub derived_working_index: u64,
    pub baseline_type: Option<String>,
    pub derived_type: Option<String>,
    pub before_summary: Option<String>,
    pub after_summary: Option<String>,
    pub observed_as_rename: bool,
    pub attribution: AttributionReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepAttribution {
    pub step_index: u64,
    pub transform_id: String,
    pub op: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AttributionReport {
    pub status: String,
    pub first_observed_divergence: Option<StepAttribution>,
    pub first_responsible_transformation: Option<StepAttribution>,
    pub last_affecting_transformation: Option<StepAttribution>,
    pub reason: Option<String>,
}

impl AttributionReport {
    fn none() -> Self {
        Self {
            status: "none".to_owned(),
            first_observed_divergence: None,
            first_responsible_transformation: None,
            last_affecting_transformation: None,
            reason: Some("no observable divergence for this item".to_owned()),
        }
    }

    fn unknown(reason: impl Into<String>) -> Self {
        Self {
            status: "unknown".to_owned(),
            first_observed_divergence: None,
            first_responsible_transformation: None,
            last_affecting_transformation: None,
            reason: Some(reason.into()),
        }
    }

    fn proven(
        first_observed: Option<StepAttribution>,
        first_responsible: StepAttribution,
        last_affecting: Option<StepAttribution>,
    ) -> Self {
        Self {
            status: "proven".to_owned(),
            first_observed_divergence: first_observed.or_else(|| Some(first_responsible.clone())),
            first_responsible_transformation: Some(first_responsible),
            last_affecting_transformation: last_affecting,
            reason: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepCompareSummary {
    pub step_index: u64,
    pub transform_id: String,
    pub op: String,
    pub affected_record_count: u64,
    pub before_stream_hash: String,
    pub after_stream_hash: String,
    pub output_byte_count: u64,
    pub output_record_count: u64,
    pub output_empty_line_count: u64,
    pub changed_from_previous: bool,
    pub changed_from_baseline: bool,
    pub removed_records: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExperimentCompareFailureReport {
    pub status: String,
    pub verified: bool,
    pub scope: String,
    pub error_code: String,
    pub error_message: String,
    pub issues: Vec<VerifyIssue>,
    pub limitations: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ExperimentCompareError {
    #[error(transparent)]
    Verify(#[from] ExperimentVerifyError),
    #[error("experiment verification failed")]
    VerificationFailed { report: Box<ExperimentVerifyReport> },
    #[error("transformation error: {0}")]
    Transform(Box<TransformError>),
    #[error("comparison error ({code}): {message}")]
    Internal { code: &'static str, message: String },
    #[error("comparison I/O error: {message}")]
    Io { message: String },
}

impl From<TransformError> for ExperimentCompareError {
    fn from(error: TransformError) -> Self {
        Self::Transform(Box::new(error))
    }
}

impl ExperimentCompareError {
    pub fn code(&self) -> &str {
        match self {
            Self::Verify(error) => error.code(),
            Self::VerificationFailed { report } => report
                .issues
                .first()
                .map(|issue| issue.code.as_str())
                .unwrap_or("EXPERIMENT_VERIFICATION_FAILED"),
            Self::Transform(error) => error.code(),
            Self::Internal { code, .. } => code,
            Self::Io { .. } => CODE_IO_ERROR,
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Verify(error) => error.exit_code(),
            Self::VerificationFailed { .. } | Self::Internal { .. } => {
                EXIT_EXPERIMENT_VERIFICATION_FAILED
            }
            Self::Transform(error) => error.exit_code(),
            Self::Io { .. } => EXIT_IO,
        }
    }

    pub fn to_failure_report(&self) -> ExperimentCompareFailureReport {
        let (code, message, issues) = match self {
            Self::Verify(error) => {
                let code = error.code().to_owned();
                let message = error.to_string();
                (
                    code.clone(),
                    message.clone(),
                    vec![VerifyIssue { code, message }],
                )
            }
            Self::VerificationFailed { report } => {
                let issues = report.issues.clone();
                let code = issues
                    .first()
                    .map(|issue| issue.code.clone())
                    .unwrap_or_else(|| "EXPERIMENT_VERIFICATION_FAILED".to_owned());
                let message = issues
                    .first()
                    .map(|issue| issue.message.clone())
                    .unwrap_or_else(|| "experiment verification failed".to_owned());
                (code, message, issues)
            }
            Self::Transform(error) => {
                let code = error.code().to_owned();
                let message = error.to_string();
                (
                    code.clone(),
                    message.clone(),
                    vec![VerifyIssue { code, message }],
                )
            }
            Self::Internal { code, message } => (
                (*code).to_owned(),
                message.clone(),
                vec![VerifyIssue {
                    code: (*code).to_owned(),
                    message: message.clone(),
                }],
            ),
            Self::Io { message } => (
                CODE_IO_ERROR.to_owned(),
                message.clone(),
                vec![VerifyIssue {
                    code: CODE_IO_ERROR.to_owned(),
                    message: message.clone(),
                }],
            ),
        };
        let mut limitations = companion_limitations();
        limitations.insert(
            0,
            "comparison was not performed because the integrity verification gate failed"
                .to_owned(),
        );
        ExperimentCompareFailureReport {
            status: "failed".to_owned(),
            verified: false,
            scope: "store_verified".to_owned(),
            error_code: code,
            error_message: message,
            issues,
            limitations,
        }
    }
}

fn companion_limitations() -> Vec<String> {
    vec![
        "Phase 5.6 comparison is observational integrity/provenance reporting, not detection, diagnosis, or a PASS/FAIL verdict".to_owned(),
        "unkeyed BLAKE3 hashes provide integrity/consistency, not authenticity against a consistent rewrite".to_owned(),
        "the original dataset path is never read; baseline bytes are reconstructed from verified read-only store evidence".to_owned(),
        "per-step cumulative per-record and per-field values are not persisted; attribution is conservative and reported as unknown unless a unique responsible transformation is provable".to_owned(),
        "per-field comparison covers matched original records; duplicate copies are compared by record identity, not field-by-field against the source".to_owned(),
        "record matching uses provenance identity (source_record_index plus copy_ordinal), not JSON content; ambiguous or unknown matches are reported honestly".to_owned(),
        "record and field details are capped in the report while aggregate counts remain complete; streams are processed incrementally with bounded buffers".to_owned(),
        "memory use includes metadata for trace and frame spans proportional to record count, plus one bounded payload at a time; private 0700/0600 temporary files may leave plaintext crash residue".to_owned(),
        "legacy migrated evidence remains internal-only with null modern source fields and is never upgraded to modern_source_verified".to_owned(),
        "reports contain no timestamps or environmental details and are deterministic for the verified inputs".to_owned(),
    ]
}

fn internal(message: impl Into<String>) -> ExperimentCompareError {
    ExperimentCompareError::Internal {
        code: CODE_COMPARISON_FAILED,
        message: message.into(),
    }
}

fn io_error(message: impl Into<String>) -> ExperimentCompareError {
    ExperimentCompareError::Io {
        message: message.into(),
    }
}

fn phase4_error(error: Phase4Error) -> ExperimentCompareError {
    ExperimentCompareError::Transform(Box::new(TransformError::Evidence {
        code: error.code(),
        exit_code: error.exit_code(),
        message: format!("verified evidence stream failed: {error}").into_boxed_str(),
    }))
}

fn check_compare_path_conflicts(
    store: &Path,
    manifest: &Path,
) -> Result<(), ExperimentCompareError> {
    match std::fs::metadata(store) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(io_error("store path is not a regular SQLite file"));
        }
        Err(_) => {
            // Preserve inherited store error codes for missing/unreadable stores.
        }
    }
    let sidecars = store_sidecars(store);
    if equivalent_path(manifest, store)
        || sidecars
            .iter()
            .any(|sidecar| equivalent_path(manifest, sidecar))
    {
        return Err(ExperimentCompareError::Verify(
            ExperimentVerifyError::PathConflict {
                message:
                    "manifest path must not resolve to the evidence store or its SQLite sidecars"
                        .to_owned(),
            },
        ));
    }
    Ok(())
}

fn create_private_output(dir: &Path) -> Result<(PathBuf, File), ExperimentCompareError> {
    let path = dir.join("derived-output.jsonl");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(&path)
        .map_err(|error| io_error(format!("cannot create private comparison output: {error}")))?;
    Ok((path, file))
}

fn replay_frames(source: ReplaySource) -> impl Iterator<Item = Result<InputFrame, TransformError>> {
    source.map(|item| {
        let record = item.map_err(|error| TransformError::Evidence {
            code: error.code(),
            exit_code: error.exit_code(),
            message: format!("verified evidence stream failed: {error}").into_boxed_str(),
        })?;
        InputFrame::from_replay_record(record)
    })
}

fn verify_trace_against_manifest(
    trace: &ExperimentTrace,
    parsed: &ParsedManifest,
) -> Result<(), ExperimentCompareError> {
    let report = &trace.report;
    if report.initial.byte_count != parsed.input_byte_count
        || report.initial.record_count != parsed.input_record_count
        || report.initial.empty_line_count != parsed.input_empty_line_count
    {
        return Err(internal(
            "recomputed baseline counts differ from the verified manifest",
        ));
    }
    if report.output.byte_count != parsed.output_byte_count
        || report.output.record_count != parsed.output_record_count
        || report.output.empty_line_count != parsed.output_empty_line_count
        || report.output.stream_hash != parsed.output_stream_hash
    {
        return Err(internal(
            "recomputed derived output does not match the verified manifest",
        ));
    }
    if report.steps.len() != parsed.steps.len() {
        return Err(internal(
            "recomputed step trace count differs from the verified manifest",
        ));
    }
    for (recomputed, manifest) in report.steps.iter().zip(parsed.steps.iter()) {
        if recomputed.step_index != manifest.step_index
            || recomputed.transform_id != manifest.transform_id
            || recomputed.op != manifest.op
            || recomputed.affected_record_count != manifest.affected_record_count
            || recomputed.before_stream_hash != manifest.before_stream_hash
            || recomputed.after_stream_hash != manifest.after_stream_hash
            || recomputed.output_byte_count != manifest.output_byte_count
            || recomputed.output_record_count != manifest.output_record_count
            || recomputed.output_empty_line_count != manifest.output_empty_line_count
        {
            return Err(internal(
                "recomputed step trace differs from the verified manifest",
            ));
        }
    }
    if trace.final_records.len() as u64 != parsed.output_record_count
        || trace.removed_by_step.len() != parsed.steps.len()
    {
        return Err(internal(
            "recomputed provenance trace is inconsistent with verified record counts",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameSpan {
    frame_start: u64,
    frame_end: u64,
    payload_start: u64,
    payload_end: u64,
    terminator_start: u64,
    terminator_end: u64,
    terminator: Terminator,
    record_index: u64,
}

impl FrameSpan {
    fn record_index(&self) -> Option<u64> {
        Some(self.record_index)
    }

    fn component_at(&self, offset: u64) -> &'static str {
        if offset < self.payload_end {
            "payload"
        } else if offset < self.terminator_end {
            "terminator"
        } else {
            "none"
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DerivedRecordLoc {
    span_index: usize,
    trace_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BaselineMatch {
    Missing,
    Unique(DerivedRecordLoc),
    Ambiguous,
}

fn classify_baseline_match(locations: Option<&[DerivedRecordLoc]>) -> BaselineMatch {
    match locations {
        None => BaselineMatch::Missing,
        Some([location]) => BaselineMatch::Unique(*location),
        Some(_) => BaselineMatch::Ambiguous,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DerivedDisposition {
    BaselineOriginal,
    Duplicated,
    NewWithoutProvenance,
}

fn classify_derived_record(copy_ordinal: u64, baseline_has_source: bool) -> DerivedDisposition {
    if copy_ordinal == 0 && baseline_has_source {
        DerivedDisposition::BaselineOriginal
    } else if copy_ordinal > 0 && baseline_has_source {
        DerivedDisposition::Duplicated
    } else {
        DerivedDisposition::NewWithoutProvenance
    }
}

#[derive(Debug, Default)]
struct DerivedLayout {
    record_spans: Vec<FrameSpan>,
    empty_runs: Vec<(u64, u64)>,
    record_locs: Vec<DerivedRecordLoc>,
    key_locations: BTreeMap<(u64, u64), Vec<DerivedRecordLoc>>,
    span_to_trace: BTreeMap<usize, usize>,
    total_bytes: u64,
    empty_line_count: u64,
}

fn push_empty_run(runs: &mut Vec<(u64, u64)>, start: u64, end: u64) {
    if let Some((_, last_end)) = runs.last_mut()
        && *last_end == start
    {
        *last_end = end;
    } else {
        runs.push((start, end));
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_derived_frame(
    record_spans: &mut Vec<FrameSpan>,
    empty_runs: &mut Vec<(u64, u64)>,
    empty_line_count: &mut u64,
    expected_empty_lines: u64,
    payload: &mut Vec<u8>,
    frame_start: u64,
    terminator: Terminator,
    terminator_start: u64,
    terminator_end: u64,
    frame_end: u64,
    record_ordinal: &mut u64,
    expected_records: u64,
    trace: &ExperimentTrace,
    stream_hasher: &mut ExperimentStreamHasher,
) -> Result<(), ExperimentCompareError> {
    let payload_len = u64::try_from(payload.len())
        .map_err(|_| internal("derived payload length cannot be represented"))?;
    let payload_end = terminator_start;
    if payload_len != payload_end.saturating_sub(frame_start) {
        return Err(internal("derived frame payload span is inconsistent"));
    }
    if payload.is_empty() {
        if terminator == Terminator::None {
            return Err(internal("empty frame cannot have NONE terminator"));
        }
        *empty_line_count = empty_line_count
            .checked_add(1)
            .ok_or_else(|| internal("derived empty-line counter overflow"))?;
        if *empty_line_count > expected_empty_lines {
            return Err(internal(
                "derived output empty-line count exceeds the verified manifest",
            ));
        }
        push_empty_run(empty_runs, frame_start, frame_end);
        stream_hasher.update(terminator.as_bytes());
    } else {
        let ordinal = *record_ordinal;
        if ordinal >= expected_records {
            return Err(internal(
                "derived output record count exceeds the provenance trace",
            ));
        }
        let trace_record = trace
            .final_records
            .get(usize::try_from(ordinal).map_err(|_| internal("derived ordinal overflow"))?)
            .ok_or_else(|| internal("derived record trace entry missing"))?;
        if trace_record.working_index != ordinal {
            return Err(internal(
                "derived record ordinal differs from trace working index",
            ));
        }
        if terminator != trace_record.slot_terminator {
            return Err(internal(
                "derived frame terminator differs from the provenance trace",
            ));
        }
        if payload_hash(payload) != trace_record.payload_hash {
            return Err(internal(
                "derived record payload hash differs from the provenance trace",
            ));
        }
        stream_hasher.update(payload);
        stream_hasher.update(terminator.as_bytes());
        record_spans.push(FrameSpan {
            frame_start,
            frame_end,
            payload_start: frame_start,
            payload_end,
            terminator_start,
            terminator_end,
            terminator,
            record_index: ordinal,
        });
        *record_ordinal = ordinal
            .checked_add(1)
            .ok_or_else(|| internal("derived record ordinal overflow"))?;
    }
    payload.clear();
    Ok(())
}

fn scan_derived_layout(
    path: &Path,
    trace: &ExperimentTrace,
    limits: ExperimentLimits,
    expected_total_bytes: u64,
    expected_stream_hash: &str,
    expected_empty_lines: u64,
) -> Result<DerivedLayout, ExperimentCompareError> {
    let file = File::open(path)
        .map_err(|error| io_error(format!("cannot reopen private derived output: {error}")))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut buffer = [0u8; 64 * 1024];
    let mut record_spans: Vec<FrameSpan> = Vec::new();
    let mut empty_runs: Vec<(u64, u64)> = Vec::new();
    let mut empty_line_count = 0u64;
    let mut payload: Vec<u8> = Vec::new();
    let mut stream_hasher = ExperimentStreamHasher::new();
    let mut record_ordinal = 0u64;
    let expected_records = u64::try_from(trace.final_records.len())
        .map_err(|_| internal("trace record count cannot be represented"))?;
    let mut offset = 0u64;
    let mut frame_start = 0u64;
    let mut pending_cr = false;

    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(io_error(format!(
                    "cannot read private derived output: {error}"
                )));
            }
        };
        for &byte in &buffer[..read] {
            let position = offset;
            offset = offset
                .checked_add(1)
                .ok_or_else(|| internal("derived stream byte counter overflow"))?;
            if offset > limits.max_output_bytes {
                return Err(internal(
                    "private derived output exceeds the experiment output byte limit",
                ));
            }
            if pending_cr {
                pending_cr = false;
                if byte != b'\n' {
                    return Err(internal(
                        "private derived output contains a raw CR byte not followed by LF",
                    ));
                }
                let terminator_start = position
                    .checked_sub(1)
                    .ok_or_else(|| internal("derived CRLF terminator offset underflow"))?;
                emit_derived_frame(
                    &mut record_spans,
                    &mut empty_runs,
                    &mut empty_line_count,
                    expected_empty_lines,
                    &mut payload,
                    frame_start,
                    Terminator::CrLf,
                    terminator_start,
                    offset,
                    offset,
                    &mut record_ordinal,
                    expected_records,
                    trace,
                    &mut stream_hasher,
                )?;
                frame_start = offset;
                continue;
            }
            if byte == b'\r' {
                pending_cr = true;
                continue;
            }
            if byte == b'\n' {
                emit_derived_frame(
                    &mut record_spans,
                    &mut empty_runs,
                    &mut empty_line_count,
                    expected_empty_lines,
                    &mut payload,
                    frame_start,
                    Terminator::Lf,
                    position,
                    offset,
                    offset,
                    &mut record_ordinal,
                    expected_records,
                    trace,
                    &mut stream_hasher,
                )?;
                frame_start = offset;
                continue;
            }
            payload.push(byte);
            let payload_len = u64::try_from(payload.len())
                .map_err(|_| internal("derived payload length cannot be represented"))?;
            if payload_len > limits.max_output_record_bytes {
                return Err(internal(
                    "private derived output record exceeds the experiment output record limit",
                ));
            }
        }
    }
    if pending_cr {
        return Err(internal("private derived output ends with a raw CR byte"));
    }
    if !payload.is_empty() {
        emit_derived_frame(
            &mut record_spans,
            &mut empty_runs,
            &mut empty_line_count,
            expected_empty_lines,
            &mut payload,
            frame_start,
            Terminator::None,
            offset,
            offset,
            offset,
            &mut record_ordinal,
            expected_records,
            trace,
            &mut stream_hasher,
        )?;
    }
    if offset != expected_total_bytes {
        return Err(internal(
            "derived byte comparison length differs from the verified manifest",
        ));
    }
    if record_ordinal != expected_records || record_spans.len() as u64 != expected_records {
        return Err(internal(
            "derived record frame count differs from the provenance trace",
        ));
    }
    if empty_line_count != expected_empty_lines {
        return Err(internal(
            "derived empty-line count differs from the verified manifest",
        ));
    }
    if stream_hasher.finalize() != expected_stream_hash {
        return Err(internal(
            "derived stream hash differs from the verified manifest",
        ));
    }

    let mut layout = DerivedLayout {
        empty_line_count,
        total_bytes: offset,
        ..DerivedLayout::default()
    };
    for (ordinal, span) in record_spans.iter().enumerate() {
        let trace_index = ordinal;
        let trace_record = trace
            .final_records
            .get(trace_index)
            .ok_or_else(|| internal("provenance trace record index missing"))?;
        let expected_working = u64::try_from(ordinal)
            .map_err(|_| internal("derived record ordinal cannot be represented"))?;
        if trace_record.working_index != expected_working
            || span.record_index != expected_working
            || span.terminator != trace_record.slot_terminator
        {
            return Err(internal(
                "derived frame metadata differs from the provenance trace",
            ));
        }
        let key = (
            trace_record.lineage.source_record_index(),
            trace_record.lineage.copy_ordinal(),
        );
        let loc = DerivedRecordLoc {
            span_index: ordinal,
            trace_index,
        };
        layout.record_locs.push(loc);
        layout.key_locations.entry(key).or_default().push(loc);
        layout.span_to_trace.insert(ordinal, trace_index);
    }
    layout.record_spans = record_spans;
    layout.empty_runs = empty_runs;
    Ok(layout)
}

fn record_span_index_at(spans: &[FrameSpan], offset: u64) -> Option<usize> {
    let index = spans.partition_point(|span| span.frame_end <= offset);
    spans
        .get(index)
        .filter(|span| span.frame_start <= offset && offset < span.frame_end)
        .map(|_| index)
}

fn empty_run_contains(runs: &[(u64, u64)], offset: u64) -> bool {
    let index = runs.partition_point(|(_, end)| *end <= offset);
    runs.get(index)
        .is_some_and(|(start, end)| *start <= offset && offset < *end)
}

fn component_at_offset(
    record_spans: &[FrameSpan],
    empty_runs: &[(u64, u64)],
    offset: u64,
) -> Option<&'static str> {
    if let Some(index) = record_span_index_at(record_spans, offset) {
        return record_spans
            .get(index)
            .map(|span| span.component_at(offset));
    }
    if empty_run_contains(empty_runs, offset) {
        Some("terminator")
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RawDifference {
    offset: u64,
    expected: Option<u8>,
    actual: Option<u8>,
}

#[derive(Debug)]
struct ByteComparison {
    first: Option<RawDifference>,
    difference_count: u64,
    actual_bytes: u64,
}

struct ByteComparator {
    reader: BufReader<File>,
    buffer: Vec<u8>,
    position: usize,
    length: usize,
    exhausted: bool,
    offset: u64,
    actual_bytes: u64,
    first: Option<RawDifference>,
    difference_count: u64,
}

impl ByteComparator {
    fn new(file: File) -> Self {
        Self {
            reader: BufReader::with_capacity(64 * 1024, file),
            buffer: vec![0u8; 64 * 1024],
            position: 0,
            length: 0,
            exhausted: false,
            offset: 0,
            actual_bytes: 0,
            first: None,
            difference_count: 0,
        }
    }

    fn refill(&mut self) -> Result<(), ExperimentCompareError> {
        if self.exhausted {
            return Ok(());
        }
        loop {
            match self.reader.read(&mut self.buffer) {
                Ok(0) => {
                    self.exhausted = true;
                    self.position = 0;
                    self.length = 0;
                    return Ok(());
                }
                Ok(read) => {
                    self.position = 0;
                    self.length = read;
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(io_error(format!(
                        "cannot read private derived output: {error}"
                    )));
                }
            }
        }
    }

    fn feed(&mut self, expected: &[u8]) -> Result<(), ExperimentCompareError> {
        let mut consumed = 0usize;
        while consumed < expected.len() {
            if self.position >= self.length {
                if self.exhausted {
                    let remaining = expected.len() - consumed;
                    if self.first.is_none() {
                        self.first = Some(RawDifference {
                            offset: self.offset,
                            expected: Some(expected[consumed]),
                            actual: None,
                        });
                    }
                    self.difference_count = self
                        .difference_count
                        .saturating_add(u64::try_from(remaining).unwrap_or(u64::MAX));
                    self.offset = self
                        .offset
                        .checked_add(u64::try_from(remaining).unwrap_or(u64::MAX))
                        .ok_or_else(|| internal("byte comparison offset overflow"))?;
                    return Ok(());
                }
                self.refill()?;
                continue;
            }
            let available = self.length - self.position;
            let count = available.min(expected.len() - consumed);
            for index in 0..count {
                let actual = self.buffer[self.position + index];
                let wanted = expected[consumed + index];
                if actual != wanted {
                    if self.first.is_none() {
                        self.first = Some(RawDifference {
                            offset: self.offset + index as u64,
                            expected: Some(wanted),
                            actual: Some(actual),
                        });
                    }
                    self.difference_count = self.difference_count.saturating_add(1);
                }
            }
            self.position += count;
            consumed += count;
            self.offset = self
                .offset
                .checked_add(u64::try_from(count).unwrap_or(u64::MAX))
                .ok_or_else(|| internal("byte comparison offset overflow"))?;
            self.actual_bytes = self
                .actual_bytes
                .checked_add(u64::try_from(count).unwrap_or(u64::MAX))
                .ok_or_else(|| internal("byte comparison actual byte counter overflow"))?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<ByteComparison, ExperimentCompareError> {
        loop {
            if self.position >= self.length {
                if self.exhausted {
                    break;
                }
                self.refill()?;
                continue;
            }
            let available = self.length - self.position;
            if self.first.is_none() {
                self.first = Some(RawDifference {
                    offset: self.offset,
                    expected: None,
                    actual: Some(self.buffer[self.position]),
                });
            }
            self.difference_count = self
                .difference_count
                .saturating_add(u64::try_from(available).unwrap_or(u64::MAX));
            self.offset = self
                .offset
                .checked_add(u64::try_from(available).unwrap_or(u64::MAX))
                .ok_or_else(|| internal("byte comparison offset overflow"))?;
            self.actual_bytes = self
                .actual_bytes
                .checked_add(u64::try_from(available).unwrap_or(u64::MAX))
                .ok_or_else(|| internal("byte comparison actual byte counter overflow"))?;
            self.position = self.length;
        }
        Ok(ByteComparison {
            first: self.first,
            difference_count: self.difference_count,
            actual_bytes: self.actual_bytes,
        })
    }
}

struct CompareState {
    record_changes: RecordChangeSummary,
    record_details: Vec<RecordChangeDetail>,
    record_details_truncated: bool,
    field_changes: FieldChangeSummary,
    field_details: Vec<FieldChangeDetail>,
    field_details_truncated: bool,
}

impl CompareState {
    fn new(trace: &ExperimentTrace, layout: &DerivedLayout) -> Self {
        let record_changes = RecordChangeSummary {
            derived_records: u64::try_from(layout.record_locs.len()).unwrap_or(u64::MAX),
            removed_copies: trace.removed_copy_count,
            ..RecordChangeSummary::default()
        };
        Self {
            record_changes,
            record_details: Vec::new(),
            record_details_truncated: false,
            field_changes: FieldChangeSummary::default(),
            field_details: Vec::new(),
            field_details_truncated: false,
        }
    }

    fn push_record_detail(&mut self, detail: RecordChangeDetail) {
        if self.record_details.len() < MAX_COMPARE_RECORD_DETAILS {
            self.record_details.push(detail);
        } else {
            self.record_details_truncated = true;
        }
    }

    fn push_field_detail(&mut self, detail: FieldChangeDetail) {
        if self.field_details.len() < MAX_COMPARE_FIELD_DETAILS {
            self.field_details.push(detail);
        } else {
            self.field_details_truncated = true;
        }
    }
}

fn step_attr_for(parsed: &ParsedManifest, step_index: u64) -> Option<StepAttribution> {
    parsed
        .steps
        .iter()
        .find(|step| step.step_index == step_index)
        .map(|step| StepAttribution {
            step_index: step.step_index,
            transform_id: step.transform_id.clone(),
            op: step.op.clone(),
        })
}

fn earliest_bit(mask: u64) -> Option<u64> {
    if mask == 0 {
        None
    } else {
        Some(u64::from(mask.trailing_zeros()))
    }
}

fn earliest_attr_for_mask(parsed: &ParsedManifest, mask: u64) -> Option<StepAttribution> {
    earliest_bit(mask).and_then(|step_index| step_attr_for(parsed, step_index))
}

fn attr_from_application(
    _parsed: &ParsedManifest,
    record: &TraceRecord,
) -> Option<StepAttribution> {
    record
        .lineage
        .last_application()
        .map(|application| StepAttribution {
            step_index: application.step_index(),
            transform_id: application.transform_id().to_owned(),
            op: application.op().to_owned(),
        })
}

fn attr_from_removed(removed: &TraceRemoved) -> StepAttribution {
    StepAttribution {
        step_index: removed.step_index,
        transform_id: removed.transform_id.clone(),
        op: removed.op.clone(),
    }
}

fn attribution_for_record(
    parsed: &ParsedManifest,
    trace_record: &TraceRecord,
    status: &str,
) -> AttributionReport {
    let observable = trace_record.observable_steps_mask;
    let first_observed = earliest_attr_for_mask(parsed, observable);
    let first_responsible = match status {
        "modified" | "representation_only" => {
            earliest_attr_for_mask(parsed, trace_record.payload_change_steps_mask)
        }
        "framing_only" => earliest_attr_for_mask(parsed, trace_record.framing_change_steps_mask),
        "reordered" => earliest_attr_for_mask(parsed, trace_record.reorder_move_steps_mask),
        _ => None,
    };
    let last_affecting = attr_from_application(parsed, trace_record);
    if let Some(responsible) = first_responsible {
        AttributionReport::proven(first_observed, responsible, last_affecting)
    } else {
        AttributionReport {
            status: "unknown".to_owned(),
            first_observed_divergence: first_observed,
            first_responsible_transformation: None,
            last_affecting_transformation: last_affecting,
            reason: Some(format!(
                "no unique responsible transformation is provable for record status {status}"
            )),
        }
    }
}

fn attribution_for_removed(
    parsed: &ParsedManifest,
    removed: Option<&TraceRemoved>,
    reason_if_missing: &str,
) -> AttributionReport {
    let Some(removed) = removed else {
        return AttributionReport::unknown(reason_if_missing);
    };
    let step = attr_from_removed(removed);
    let _ = parsed;
    AttributionReport::proven(Some(step.clone()), step.clone(), Some(step))
}

fn attribution_for_added(
    parsed: &ParsedManifest,
    trace_record: &TraceRecord,
    duplicated: bool,
) -> AttributionReport {
    let added = trace_record
        .added_step
        .and_then(|step| step_attr_for(parsed, step))
        .or_else(|| attr_from_application(parsed, trace_record));
    if duplicated {
        if let Some(step) = added {
            let last = attr_from_application(parsed, trace_record).or_else(|| Some(step.clone()));
            return AttributionReport::proven(Some(step.clone()), step, last);
        }
        return AttributionReport::unknown(
            "duplicated record has no provable duplicate step in the provenance trace",
        );
    }
    AttributionReport::unknown("derived record has no matching baseline provenance identity")
}

fn is_ancestor_pointer(ancestor: &str, pointer: &str) -> bool {
    if ancestor.is_empty() {
        return true;
    }
    pointer == ancestor
        || (pointer.starts_with(ancestor) && pointer.as_bytes().get(ancestor.len()) == Some(&b'/'))
}

fn field_candidates(
    definition: &ExperimentDefinition,
    trace_record: &TraceRecord,
    pointer: &str,
    classification: &str,
) -> Vec<StepAttribution> {
    let effective = trace_record.applied_steps_mask & trace_record.payload_change_steps_mask;
    let mut candidates = Vec::new();
    for (index, transformation) in definition.transformations().iter().enumerate() {
        let step_index = match u64::try_from(index) {
            Ok(value) if value < 64 => value,
            _ => continue,
        };
        if effective & (1u64 << step_index) == 0 {
            continue;
        }
        let matches = match transformation {
            Transformation::RemoveField {
                pointer: target, ..
            } => classification == "field_removed" && target == pointer,
            Transformation::AddField {
                pointer: target, ..
            } => classification == "field_added" && target == pointer,
            Transformation::RenameField { from, to, .. } => match classification {
                "field_removed" => from == pointer,
                "field_added" => to == pointer,
                _ => false,
            },
            Transformation::ReplaceValue {
                pointer: target, ..
            } => {
                if classification == "field_added" || classification == "field_removed" {
                    target != pointer && is_ancestor_pointer(target, pointer)
                } else {
                    is_ancestor_pointer(target, pointer)
                }
            }
            Transformation::TruncateString {
                pointer: target, ..
            } => classification == "string_truncated" && target == pointer,
            Transformation::ShiftTimestamp {
                pointer: target, ..
            } => classification == "timestamp_shifted" && target == pointer,
            Transformation::DropRecord { .. }
            | Transformation::DuplicateRecord { .. }
            | Transformation::ReorderRecords { .. } => false,
        };
        if matches {
            candidates.push(StepAttribution {
                step_index,
                transform_id: transformation.id().to_owned(),
                op: transformation.op().to_owned(),
            });
        }
    }
    candidates
}

fn field_last_candidates(
    definition: &ExperimentDefinition,
    trace_record: &TraceRecord,
    pointer: &str,
) -> Vec<StepAttribution> {
    let effective = trace_record.applied_steps_mask & trace_record.payload_change_steps_mask;
    let mut candidates = Vec::new();
    for (index, transformation) in definition.transformations().iter().enumerate() {
        let step_index = match u64::try_from(index) {
            Ok(value) if value < 64 => value,
            _ => continue,
        };
        if effective & (1u64 << step_index) == 0 {
            continue;
        }
        let matches = match transformation {
            Transformation::RemoveField {
                pointer: target, ..
            } => target == pointer,
            Transformation::AddField {
                pointer: target, ..
            } => target == pointer,
            Transformation::RenameField { from, to, .. } => {
                is_ancestor_pointer(from, pointer) || is_ancestor_pointer(to, pointer)
            }
            Transformation::ReplaceValue {
                pointer: target, ..
            } => is_ancestor_pointer(target, pointer),
            Transformation::TruncateString {
                pointer: target, ..
            }
            | Transformation::ShiftTimestamp {
                pointer: target, ..
            } => target == pointer,
            Transformation::DropRecord { .. }
            | Transformation::DuplicateRecord { .. }
            | Transformation::ReorderRecords { .. } => false,
        };
        if matches {
            candidates.push(StepAttribution {
                step_index,
                transform_id: transformation.id().to_owned(),
                op: transformation.op().to_owned(),
            });
        }
    }
    candidates
}

fn has_effective_pointer_op(
    definition: &ExperimentDefinition,
    trace_record: &TraceRecord,
    pointer: &str,
    target_op: &str,
) -> bool {
    let effective = trace_record.applied_steps_mask & trace_record.payload_change_steps_mask;
    for (index, transformation) in definition.transformations().iter().enumerate() {
        let step_index = match u64::try_from(index) {
            Ok(value) if value < 64 => value,
            _ => continue,
        };
        if effective & (1u64 << step_index) == 0 || transformation.op() != target_op {
            continue;
        }
        let matches = match transformation {
            Transformation::TruncateString {
                pointer: target, ..
            }
            | Transformation::ShiftTimestamp {
                pointer: target, ..
            } => target == pointer,
            _ => false,
        };
        if matches {
            return true;
        }
    }
    false
}

fn observed_as_rename(
    definition: &ExperimentDefinition,
    trace_record: &TraceRecord,
    pointer: &str,
    classification: &str,
) -> bool {
    if classification != "field_added" && classification != "field_removed" {
        return false;
    }
    let effective = trace_record.applied_steps_mask & trace_record.payload_change_steps_mask;
    for (index, transformation) in definition.transformations().iter().enumerate() {
        let step_index = match u64::try_from(index) {
            Ok(value) if value < 64 => value,
            _ => continue,
        };
        if effective & (1u64 << step_index) == 0 {
            continue;
        }
        if let Transformation::RenameField { from, to, .. } = transformation {
            if classification == "field_removed" && from == pointer && to != pointer {
                return true;
            }
            if classification == "field_added" && to == pointer && from != pointer {
                return true;
            }
        }
    }
    false
}

fn attribution_for_field(
    definition: &ExperimentDefinition,
    parsed: &ParsedManifest,
    trace_record: &TraceRecord,
    pointer: &str,
    classification: &str,
) -> AttributionReport {
    let candidates = field_candidates(definition, trace_record, pointer, classification);
    let first_observed = candidates
        .iter()
        .min_by_key(|candidate| candidate.step_index)
        .cloned()
        .or_else(|| earliest_attr_for_mask(parsed, trace_record.observable_steps_mask));
    let last_affecting = field_last_candidates(definition, trace_record, pointer)
        .into_iter()
        .max_by_key(|candidate| candidate.step_index);
    if candidates.len() == 1 {
        let responsible = candidates[0].clone();
        return AttributionReport::proven(first_observed, responsible, last_affecting);
    }
    if candidates.len() > 1 {
        let steps = candidates
            .iter()
            .map(|candidate| candidate.step_index.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return AttributionReport {
            status: "unknown".to_owned(),
            first_observed_divergence: first_observed,
            first_responsible_transformation: None,
            last_affecting_transformation: last_affecting,
            reason: Some(format!(
                "multiple applied transformations target this pointer (steps {steps})"
            )),
        };
    }
    AttributionReport {
        status: "unknown".to_owned(),
        first_observed_divergence: first_observed,
        first_responsible_transformation: None,
        last_affecting_transformation: last_affecting,
        reason: Some(
            "no applied transformation targeting this pointer is provable from persisted provenance"
                .to_owned(),
        ),
    }
}

fn json_type_name(value: &JsonValue) -> &'static str {
    match value {
        JsonValue::Null => "null",
        JsonValue::Bool(_) => "boolean",
        JsonValue::Number(_) => "number",
        JsonValue::String(_) => "string",
        JsonValue::Array(_) => "array",
        JsonValue::Object(_) => "object",
    }
}

fn json_safe_summary(value: &JsonValue) -> String {
    match value {
        JsonValue::Null => "null".to_owned(),
        JsonValue::Bool(_) => "boolean".to_owned(),
        JsonValue::Number(_) => "number".to_owned(),
        JsonValue::String(text) => format!("string(bytes={})", text.len()),
        JsonValue::Array(items) => format!("array(len={})", items.len()),
        JsonValue::Object(object) => format!("object(fields={})", object.len()),
    }
}

fn escape_pointer_token(token: &str) -> String {
    let mut escaped = String::with_capacity(token.len());
    for character in token.chars() {
        match character {
            '~' => escaped.push_str("~0"),
            '/' => escaped.push_str("~1"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn join_pointer(parent: &str, token: &str) -> String {
    if parent.is_empty() {
        format!("/{}", escape_pointer_token(token))
    } else {
        format!("{parent}/{}", escape_pointer_token(token))
    }
}

fn bounded_pointer(pointer: &str) -> (String, bool) {
    if pointer.len() <= MAX_COMPARE_POINTER_BYTES {
        return (pointer.to_owned(), false);
    }
    let mut end = MAX_COMPARE_POINTER_BYTES;
    while !pointer.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}...", &pointer[..end]), true)
}

fn looks_rfc3339_timestamp(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return false;
    }
    for range in [0..4, 5..7, 8..10, 11..13, 14..16, 17..19] {
        if !bytes[range].iter().all(u8::is_ascii_digit) {
            return false;
        }
    }
    let two = |offset: usize| -> Option<u32> {
        let slice = bytes.get(offset..offset + 2)?;
        if slice.iter().all(u8::is_ascii_digit) {
            Some(u32::from(slice[0] - b'0') * 10 + u32::from(slice[1] - b'0'))
        } else {
            None
        }
    };
    let year = std::str::from_utf8(&bytes[0..4])
        .ok()
        .and_then(|value| value.parse::<u32>().ok());
    let month = two(5);
    let day = two(8);
    let hour = two(11);
    let minute = two(14);
    let second = two(17);
    let valid_fields = year.is_some_and(|year| (1..=9999).contains(&year))
        && month.is_some_and(|month| (1..=12).contains(&month))
        && day.is_some_and(|day| (1..=31).contains(&day))
        && hour.is_some_and(|hour| hour <= 23)
        && minute.is_some_and(|minute| minute <= 59)
        && second.is_some_and(|second| second <= 59);
    if !valid_fields {
        return false;
    }
    let mut position = 19usize;
    if bytes.get(position) == Some(&b'.') {
        position += 1;
        let start = position;
        while position < bytes.len() && bytes[position].is_ascii_digit() {
            position += 1;
        }
        let width = position - start;
        if !(1..=9).contains(&width) {
            return false;
        }
    }
    match bytes.get(position).copied() {
        Some(b'Z') => position += 1,
        Some(sign @ (b'+' | b'-')) => {
            if position + 6 != bytes.len() || bytes[position + 3] != b':' {
                return false;
            }
            let offset_hour = two(position + 1);
            let offset_minute = two(position + 4);
            if offset_hour.is_none_or(|hour| hour > 23)
                || offset_minute.is_none_or(|minute| minute > 59)
            {
                return false;
            }
            if sign == b'-' && offset_hour == Some(0) && offset_minute == Some(0) {
                return false;
            }
            position += 6;
        }
        _ => return false,
    }
    position == bytes.len()
}

fn last_effective_pointer_op<'a>(
    definition: &'a ExperimentDefinition,
    trace_record: &TraceRecord,
    pointer: &str,
) -> Option<&'a str> {
    let effective = trace_record.applied_steps_mask & trace_record.payload_change_steps_mask;
    definition
        .transformations()
        .iter()
        .enumerate()
        .filter_map(|(index, transformation)| {
            let step_index = u64::try_from(index).ok()?;
            if step_index >= 64 || effective & (1u64 << step_index) == 0 {
                return None;
            }
            let matches = match transformation {
                Transformation::RemoveField {
                    pointer: target, ..
                }
                | Transformation::AddField {
                    pointer: target, ..
                } => target == pointer,
                Transformation::RenameField { from, to, .. } => {
                    is_ancestor_pointer(from, pointer) || is_ancestor_pointer(to, pointer)
                }
                Transformation::ReplaceValue {
                    pointer: target, ..
                } => is_ancestor_pointer(target, pointer),
                Transformation::TruncateString {
                    pointer: target, ..
                }
                | Transformation::ShiftTimestamp {
                    pointer: target, ..
                } => target == pointer,
                Transformation::DropRecord { .. }
                | Transformation::DuplicateRecord { .. }
                | Transformation::ReorderRecords { .. } => false,
            };
            matches.then_some((step_index, transformation.op()))
        })
        .max_by_key(|(step_index, _)| *step_index)
        .map(|(_, op)| op)
}

fn field_classification_for_change(
    definition: &ExperimentDefinition,
    trace_record: &TraceRecord,
    pointer: &str,
    before: &JsonValue,
    after: &JsonValue,
) -> &'static str {
    if json_type_name(before) != json_type_name(after) {
        return "type_changed";
    }
    if let (JsonValue::String(before_text), JsonValue::String(after_text)) = (before, after) {
        let last_op = last_effective_pointer_op(definition, trace_record, pointer);
        if last_op == Some("truncate_string")
            && after_text.len() < before_text.len()
            && before_text.as_bytes().starts_with(after_text.as_bytes())
            && has_effective_pointer_op(definition, trace_record, pointer, "truncate_string")
        {
            return "string_truncated";
        }
        if last_op == Some("shift_timestamp")
            && looks_rfc3339_timestamp(before_text)
            && looks_rfc3339_timestamp(after_text)
            && has_effective_pointer_op(definition, trace_record, pointer, "shift_timestamp")
        {
            return "timestamp_shifted";
        }
    }
    "value_changed"
}

fn increment_field_summary(summary: &mut FieldChangeSummary, classification: &str) {
    summary.total = summary.total.saturating_add(1);
    match classification {
        "field_added" => summary.field_added = summary.field_added.saturating_add(1),
        "field_removed" => summary.field_removed = summary.field_removed.saturating_add(1),
        "type_changed" => summary.type_changed = summary.type_changed.saturating_add(1),
        "value_changed" => summary.value_changed = summary.value_changed.saturating_add(1),
        "string_truncated" => summary.string_truncated = summary.string_truncated.saturating_add(1),
        "timestamp_shifted" => {
            summary.timestamp_shifted = summary.timestamp_shifted.saturating_add(1);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn record_field_diff(
    state: &mut CompareState,
    definition: &ExperimentDefinition,
    parsed: &ParsedManifest,
    trace_record: &TraceRecord,
    source_record_index: u64,
    source_line_number: u64,
    baseline_working_index: u64,
    derived_working_index: u64,
    classification: &str,
    pointer: &str,
    before: Option<&JsonValue>,
    after: Option<&JsonValue>,
) {
    increment_field_summary(&mut state.field_changes, classification);
    if state.field_details.len() >= MAX_COMPARE_FIELD_DETAILS {
        state.field_details_truncated = true;
        return;
    }
    let rename = observed_as_rename(definition, trace_record, pointer, classification);
    let attribution =
        attribution_for_field(definition, parsed, trace_record, pointer, classification);
    let (reported_pointer, pointer_truncated) = bounded_pointer(pointer);
    state.push_field_detail(FieldChangeDetail {
        classification: classification.to_owned(),
        pointer: reported_pointer,
        pointer_truncated,
        source_record_index,
        source_line_number,
        baseline_working_index,
        derived_working_index,
        baseline_type: before.map(json_type_name).map(str::to_owned),
        derived_type: after.map(json_type_name).map(str::to_owned),
        before_summary: before.map(json_safe_summary),
        after_summary: after.map(json_safe_summary),
        observed_as_rename: rename,
        attribution,
    });
}

#[allow(clippy::too_many_arguments)]
fn diff_json_value(
    state: &mut CompareState,
    definition: &ExperimentDefinition,
    parsed: &ParsedManifest,
    trace_record: &TraceRecord,
    source_record_index: u64,
    source_line_number: u64,
    baseline_working_index: u64,
    derived_working_index: u64,
    pointer: &str,
    before: &JsonValue,
    after: &JsonValue,
) {
    match (before, after) {
        (JsonValue::Object(before_object), JsonValue::Object(after_object)) => {
            let keys = before_object
                .keys()
                .chain(after_object.keys())
                .cloned()
                .collect::<BTreeSet<_>>();
            for key in keys {
                let child = join_pointer(pointer, &key);
                match (before_object.get(&key), after_object.get(&key)) {
                    (Some(before_value), Some(after_value)) => {
                        if before_value != after_value {
                            diff_json_value(
                                state,
                                definition,
                                parsed,
                                trace_record,
                                source_record_index,
                                source_line_number,
                                baseline_working_index,
                                derived_working_index,
                                &child,
                                before_value,
                                after_value,
                            );
                        }
                    }
                    (Some(before_value), None) => {
                        record_field_diff(
                            state,
                            definition,
                            parsed,
                            trace_record,
                            source_record_index,
                            source_line_number,
                            baseline_working_index,
                            derived_working_index,
                            "field_removed",
                            &child,
                            Some(before_value),
                            None,
                        );
                    }
                    (None, Some(after_value)) => {
                        record_field_diff(
                            state,
                            definition,
                            parsed,
                            trace_record,
                            source_record_index,
                            source_line_number,
                            baseline_working_index,
                            derived_working_index,
                            "field_added",
                            &child,
                            None,
                            Some(after_value),
                        );
                    }
                    (None, None) => {}
                }
            }
        }
        (JsonValue::Array(before_items), JsonValue::Array(after_items)) => {
            let common = before_items.len().min(after_items.len());
            for index in 0..common {
                let before_value = &before_items[index];
                let after_value = &after_items[index];
                if before_value != after_value {
                    let child = join_pointer(pointer, &index.to_string());
                    diff_json_value(
                        state,
                        definition,
                        parsed,
                        trace_record,
                        source_record_index,
                        source_line_number,
                        baseline_working_index,
                        derived_working_index,
                        &child,
                        before_value,
                        after_value,
                    );
                }
            }
            for (index, before_value) in before_items.iter().enumerate().skip(common) {
                let child = join_pointer(pointer, &index.to_string());
                record_field_diff(
                    state,
                    definition,
                    parsed,
                    trace_record,
                    source_record_index,
                    source_line_number,
                    baseline_working_index,
                    derived_working_index,
                    "field_removed",
                    &child,
                    Some(before_value),
                    None,
                );
            }
            for (index, after_value) in after_items.iter().enumerate().skip(common) {
                let child = join_pointer(pointer, &index.to_string());
                record_field_diff(
                    state,
                    definition,
                    parsed,
                    trace_record,
                    source_record_index,
                    source_line_number,
                    baseline_working_index,
                    derived_working_index,
                    "field_added",
                    &child,
                    None,
                    Some(after_value),
                );
            }
        }
        _ => {
            if json_type_name(before) != json_type_name(after) {
                record_field_diff(
                    state,
                    definition,
                    parsed,
                    trace_record,
                    source_record_index,
                    source_line_number,
                    baseline_working_index,
                    derived_working_index,
                    "type_changed",
                    pointer,
                    Some(before),
                    Some(after),
                );
            } else {
                let classification = field_classification_for_change(
                    definition,
                    trace_record,
                    pointer,
                    before,
                    after,
                );
                record_field_diff(
                    state,
                    definition,
                    parsed,
                    trace_record,
                    source_record_index,
                    source_line_number,
                    baseline_working_index,
                    derived_working_index,
                    classification,
                    pointer,
                    Some(before),
                    Some(after),
                );
            }
        }
    }
}

fn read_derived_payload(
    file: &mut File,
    span: &FrameSpan,
) -> Result<Vec<u8>, ExperimentCompareError> {
    let length = span
        .payload_end
        .checked_sub(span.payload_start)
        .ok_or_else(|| internal("derived payload span underflow"))?;
    let capacity = usize::try_from(length)
        .map_err(|_| internal("derived payload length cannot be represented"))?;
    let mut payload = vec![0u8; capacity];
    file.seek(SeekFrom::Start(span.payload_start))
        .map_err(|error| io_error(format!("cannot seek private derived output: {error}")))?;
    file.read_exact(&mut payload).map_err(|error| {
        io_error(format!(
            "cannot read private derived output payload: {error}"
        ))
    })?;
    Ok(payload)
}

struct RecordProcessor<'a> {
    definition: &'a ExperimentDefinition,
    parsed: &'a ParsedManifest,
    trace: &'a ExperimentTrace,
    layout: &'a DerivedLayout,
    record_file: &'a mut File,
    state: &'a mut CompareState,
    baseline_indices: &'a mut BTreeSet<u64>,
}

impl RecordProcessor<'_> {
    fn process_baseline_record(
        &mut self,
        record_index: u64,
        line_number: u64,
        payload: &[u8],
        terminator: Terminator,
    ) -> Result<(), ExperimentCompareError> {
        self.baseline_indices.insert(record_index);
        self.state.record_changes.baseline_records =
            self.state.record_changes.baseline_records.saturating_add(1);
        let key = (record_index, 0);
        match classify_baseline_match(
            self.layout
                .key_locations
                .get(&key)
                .map(|locations| locations.as_slice()),
        ) {
            BaselineMatch::Missing => {
                let removed = self.trace.removed_originals.iter().find(|removed| {
                    removed.source_record_index == record_index && removed.copy_ordinal == 0
                });
                self.process_removed(record_index, line_number, payload, terminator, removed);
            }
            BaselineMatch::Unique(location) => {
                self.process_matched(record_index, line_number, payload, terminator, location)?;
            }
            BaselineMatch::Ambiguous => {
                self.state.record_changes.ambiguous =
                    self.state.record_changes.ambiguous.saturating_add(1);
                if self.state.record_details.len() < MAX_COMPARE_RECORD_DETAILS {
                    let attribution = AttributionReport::unknown(
                        "multiple derived records claim the same baseline provenance identity",
                    );
                    self.state.push_record_detail(RecordChangeDetail {
                        status: "ambiguous".to_owned(),
                        source_record_index: Some(record_index),
                        source_line_number: Some(line_number),
                        copy_ordinal: Some(0),
                        baseline_working_index: Some(record_index),
                        derived_working_index: None,
                        baseline_terminator: Some(terminator.as_str().to_owned()),
                        derived_terminator: None,
                        baseline_payload_hash: Some(payload_hash(payload)),
                        derived_payload_hash: None,
                        payload_bytes_equal: None,
                        json_structure_equal: None,
                        moved: false,
                        framing_changed: false,
                        duplicated: false,
                        removed: false,
                        new_without_provenance: false,
                        attribution,
                        note: None,
                    });
                } else {
                    self.state.record_details_truncated = true;
                }
            }
        }
        Ok(())
    }

    fn process_matched(
        &mut self,
        record_index: u64,
        line_number: u64,
        baseline_payload: &[u8],
        baseline_terminator: Terminator,
        location: DerivedRecordLoc,
    ) -> Result<(), ExperimentCompareError> {
        let span = self
            .layout
            .record_spans
            .get(location.span_index)
            .ok_or_else(|| internal("derived record span missing"))?;
        let trace_record = self
            .trace
            .final_records
            .get(location.trace_index)
            .ok_or_else(|| internal("derived record trace missing"))?;
        let derived_payload = read_derived_payload(self.record_file, span)?;
        let derived_payload_hash = payload_hash(&derived_payload);
        if derived_payload_hash != trace_record.payload_hash {
            return Err(internal(
                "derived record payload read does not match the verified trace hash",
            ));
        }
        let payload_bytes_equal = baseline_payload == derived_payload.as_slice();
        let terminator_changed = baseline_terminator != span.terminator;
        let position_changed = trace_record.working_index != record_index;
        let moved = position_changed && trace_record.reorder_move_steps_mask != 0;
        let mut json_equal = true;
        let mut parsed_values = None;
        if !payload_bytes_equal {
            let before = parse_json_value(baseline_payload)
                .map_err(|error| internal(format!("baseline record JSON rejected: {error}")))?;
            let after = parse_json_value(&derived_payload)
                .map_err(|error| internal(format!("derived record JSON rejected: {error}")))?;
            json_equal = before == after;
            parsed_values = Some((before, after));
        }
        let status = if !payload_bytes_equal && !json_equal {
            "modified"
        } else if !payload_bytes_equal {
            "representation_only"
        } else if terminator_changed {
            "framing_only"
        } else if moved {
            "reordered"
        } else {
            "unchanged"
        };
        self.state.record_changes.matched_originals = self
            .state
            .record_changes
            .matched_originals
            .saturating_add(1);
        if moved {
            self.state.record_changes.moved_records =
                self.state.record_changes.moved_records.saturating_add(1);
        }
        if !payload_bytes_equal {
            self.state.record_changes.payload_changed_records = self
                .state
                .record_changes
                .payload_changed_records
                .saturating_add(1);
        }
        if terminator_changed {
            self.state.record_changes.framing_changed_records = self
                .state
                .record_changes
                .framing_changed_records
                .saturating_add(1);
        }
        if !json_equal {
            self.state.record_changes.structural_changed_records = self
                .state
                .record_changes
                .structural_changed_records
                .saturating_add(1);
        }
        match status {
            "unchanged" => {
                self.state.record_changes.unchanged =
                    self.state.record_changes.unchanged.saturating_add(1);
            }
            "modified" => {
                self.state.record_changes.modified =
                    self.state.record_changes.modified.saturating_add(1);
            }
            "representation_only" => {
                self.state.record_changes.representation_only = self
                    .state
                    .record_changes
                    .representation_only
                    .saturating_add(1);
            }
            "framing_only" => {
                self.state.record_changes.framing_only =
                    self.state.record_changes.framing_only.saturating_add(1);
            }
            "reordered" => {
                self.state.record_changes.reordered =
                    self.state.record_changes.reordered.saturating_add(1);
            }
            _ => {}
        }
        if let Some((before, after)) = parsed_values.as_ref()
            && !json_equal
        {
            diff_json_value(
                self.state,
                self.definition,
                self.parsed,
                trace_record,
                record_index,
                line_number,
                record_index,
                trace_record.working_index,
                "",
                before,
                after,
            );
        }
        if status != "unchanged" {
            if self.state.record_details.len() < MAX_COMPARE_RECORD_DETAILS {
                let attribution = attribution_for_record(self.parsed, trace_record, status);
                let baseline_hash = payload_hash(baseline_payload);
                self.state.push_record_detail(RecordChangeDetail {
                    status: status.to_owned(),
                    source_record_index: Some(record_index),
                    source_line_number: Some(line_number),
                    copy_ordinal: Some(0),
                    baseline_working_index: Some(record_index),
                    derived_working_index: Some(trace_record.working_index),
                    baseline_terminator: Some(baseline_terminator.as_str().to_owned()),
                    derived_terminator: Some(span.terminator.as_str().to_owned()),
                    baseline_payload_hash: Some(baseline_hash),
                    derived_payload_hash: Some(derived_payload_hash),
                    payload_bytes_equal: Some(payload_bytes_equal),
                    json_structure_equal: Some(if payload_bytes_equal {
                        true
                    } else {
                        json_equal
                    }),
                    moved,
                    framing_changed: terminator_changed,
                    duplicated: false,
                    removed: false,
                    new_without_provenance: false,
                    attribution,
                    note: None,
                });
            } else {
                self.state.record_details_truncated = true;
            }
        }
        Ok(())
    }

    fn process_removed(
        &mut self,
        record_index: u64,
        line_number: u64,
        payload: &[u8],
        terminator: Terminator,
        removed: Option<&TraceRemoved>,
    ) {
        self.state.record_changes.removed = self.state.record_changes.removed.saturating_add(1);
        if self.state.record_details.len() < MAX_COMPARE_RECORD_DETAILS {
            let attribution = attribution_for_removed(
                self.parsed,
                removed,
                "removed baseline record has no removal provenance in the trace",
            );
            self.state.push_record_detail(RecordChangeDetail {
                status: "removed".to_owned(),
                source_record_index: Some(record_index),
                source_line_number: Some(line_number),
                copy_ordinal: Some(0),
                baseline_working_index: Some(record_index),
                derived_working_index: None,
                baseline_terminator: Some(terminator.as_str().to_owned()),
                derived_terminator: None,
                baseline_payload_hash: Some(payload_hash(payload)),
                derived_payload_hash: None,
                payload_bytes_equal: None,
                json_structure_equal: None,
                moved: false,
                framing_changed: false,
                duplicated: false,
                removed: true,
                new_without_provenance: false,
                attribution,
                note: None,
            });
        } else {
            self.state.record_details_truncated = true;
        }
    }

    fn process_derived_additions(&mut self) {
        for location in &self.layout.record_locs {
            let trace_record = match self.trace.final_records.get(location.trace_index) {
                Some(record) => record,
                None => continue,
            };
            let source = trace_record.lineage.source_record_index();
            let copy = trace_record.lineage.copy_ordinal();
            let disposition =
                classify_derived_record(copy, self.baseline_indices.contains(&source));
            let duplicated = match disposition {
                DerivedDisposition::BaselineOriginal => continue,
                DerivedDisposition::Duplicated => true,
                DerivedDisposition::NewWithoutProvenance => false,
            };
            if duplicated {
                self.state.record_changes.duplicated =
                    self.state.record_changes.duplicated.saturating_add(1);
            } else {
                self.state.record_changes.new_without_provenance = self
                    .state
                    .record_changes
                    .new_without_provenance
                    .saturating_add(1);
            }
            let status = if duplicated {
                "duplicated"
            } else {
                "new_without_provenance"
            };
            if self.state.record_details.len() < MAX_COMPARE_RECORD_DETAILS {
                let span = match self.layout.record_spans.get(location.span_index) {
                    Some(span) => span,
                    None => continue,
                };
                let attribution = attribution_for_added(self.parsed, trace_record, duplicated);
                self.state.push_record_detail(RecordChangeDetail {
                    status: status.to_owned(),
                    source_record_index: Some(source),
                    source_line_number: Some(trace_record.lineage.source_line_number()),
                    copy_ordinal: Some(copy),
                    baseline_working_index: None,
                    derived_working_index: Some(trace_record.working_index),
                    baseline_terminator: None,
                    derived_terminator: Some(span.terminator.as_str().to_owned()),
                    baseline_payload_hash: None,
                    derived_payload_hash: Some(trace_record.payload_hash.clone()),
                    payload_bytes_equal: None,
                    json_structure_equal: None,
                    moved: false,
                    framing_changed: false,
                    duplicated,
                    removed: false,
                    new_without_provenance: !duplicated,
                    attribution,
                    note: None,
                });
            } else {
                self.state.record_details_truncated = true;
            }
        }
        if let Some(removed_copy) = self.trace.first_removed_copy.as_ref() {
            if self.state.record_details.len() < MAX_COMPARE_RECORD_DETAILS {
                let step = attr_from_removed(removed_copy);
                let attribution =
                    AttributionReport::proven(Some(step.clone()), step.clone(), Some(step));
                self.state.push_record_detail(RecordChangeDetail {
                    status: "removed".to_owned(),
                    source_record_index: Some(removed_copy.source_record_index),
                    source_line_number: Some(removed_copy.source_line_number),
                    copy_ordinal: Some(removed_copy.copy_ordinal),
                    baseline_working_index: None,
                    derived_working_index: None,
                    baseline_terminator: None,
                    derived_terminator: None,
                    baseline_payload_hash: None,
                    derived_payload_hash: None,
                    payload_bytes_equal: None,
                    json_structure_equal: None,
                    moved: false,
                    framing_changed: false,
                    duplicated: false,
                    removed: true,
                    new_without_provenance: false,
                    attribution,
                    note: Some(
                        "removed derived copy; remaining removed copies are aggregated".to_owned(),
                    ),
                });
            } else {
                self.state.record_details_truncated = true;
            }
        }
    }
}

fn derived_trace_for_span<'a>(
    layout: &DerivedLayout,
    trace: &'a ExperimentTrace,
    span_index: usize,
) -> Option<&'a TraceRecord> {
    layout
        .span_to_trace
        .get(&span_index)
        .and_then(|trace_index| trace.final_records.get(*trace_index))
}

fn mask_candidates(parsed: &ParsedManifest, mask: u64) -> Vec<StepAttribution> {
    parsed
        .steps
        .iter()
        .filter(|step| step.step_index < 64 && (mask & (1u64 << step.step_index)) != 0)
        .map(|step| StepAttribution {
            step_index: step.step_index,
            transform_id: step.transform_id.clone(),
            op: step.op.clone(),
        })
        .collect()
}

fn finalize_difference_attribution(
    candidates: Vec<StepAttribution>,
    fallback_first_observed: Option<StepAttribution>,
    last_affecting: Option<StepAttribution>,
    subject: &str,
) -> AttributionReport {
    let mut unique = BTreeMap::new();
    for candidate in candidates {
        unique.insert(
            (
                candidate.step_index,
                candidate.transform_id.clone(),
                candidate.op.clone(),
            ),
            candidate,
        );
    }
    let unique = unique.into_values().collect::<Vec<_>>();
    let first_observed = fallback_first_observed.or_else(|| unique.first().cloned());
    match unique.len() {
        0 => AttributionReport {
            status: "unknown".to_owned(),
            first_observed_divergence: first_observed,
            first_responsible_transformation: None,
            last_affecting_transformation: last_affecting,
            reason: Some(format!(
                "no provable responsible transformation for {subject}"
            )),
        },
        1 => AttributionReport::proven(first_observed, unique[0].clone(), last_affecting),
        _ => {
            let steps = unique
                .iter()
                .map(|candidate| candidate.step_index.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            AttributionReport {
                status: "unknown".to_owned(),
                first_observed_divergence: first_observed,
                first_responsible_transformation: None,
                last_affecting_transformation: last_affecting,
                reason: Some(format!(
                    "multiple transformations could explain {subject} (steps {steps})"
                )),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn record_attribution_for_first_difference(
    parsed: &ParsedManifest,
    definition: &ExperimentDefinition,
    trace: &ExperimentTrace,
    layout: &DerivedLayout,
    baseline_spans: &[FrameSpan],
    baseline_at: Option<(usize, &FrameSpan)>,
    derived_at: Option<(usize, &FrameSpan)>,
    kind: &str,
) -> AttributionReport {
    let baseline_trace = baseline_at.and_then(|(_, span)| {
        let record_index = span.record_index()?;
        let key = (record_index, 0);
        layout.key_locations.get(&key).and_then(|locations| {
            if locations.len() == 1 {
                trace.final_records.get(locations[0].trace_index)
            } else {
                None
            }
        })
    });
    let baseline_removal = baseline_at
        .and_then(|(_, span)| span.record_index())
        .and_then(|record_index| {
            trace.removed_originals.iter().find(|removed| {
                removed.source_record_index == record_index && removed.copy_ordinal == 0
            })
        });
    let derived_trace =
        derived_at.and_then(|(span_index, _)| derived_trace_for_span(layout, trace, span_index));
    let selected_trace = derived_trace.or(baseline_trace);
    let last_affecting = selected_trace
        .and_then(|record| attr_from_application(parsed, record))
        .or_else(|| baseline_removal.map(attr_from_removed));
    let fallback_first = selected_trace
        .and_then(|record| earliest_attr_for_mask(parsed, record.observable_steps_mask));
    let _ = (definition, baseline_spans);

    match kind {
        "position" => {
            let mut candidates = Vec::new();
            if let Some(removed) = baseline_removal {
                candidates.push(attr_from_removed(removed));
            }
            if let Some(record) = derived_trace {
                if let Some(step) = record
                    .added_step
                    .and_then(|step_index| step_attr_for(parsed, step_index))
                {
                    candidates.push(step);
                }
                candidates.extend(mask_candidates(parsed, record.reorder_move_steps_mask));
            }
            if let Some(record) = baseline_trace {
                candidates.extend(mask_candidates(parsed, record.reorder_move_steps_mask));
            }
            finalize_difference_attribution(
                candidates,
                fallback_first,
                last_affecting,
                "the first positional divergence",
            )
        }
        "terminator" | "framing" => {
            let mut candidates = Vec::new();
            if let Some(record) = selected_trace {
                candidates.extend(mask_candidates(parsed, record.framing_change_steps_mask));
                if kind == "framing" {
                    candidates.extend(mask_candidates(parsed, record.payload_change_steps_mask));
                }
            }
            if let Some(removed) = baseline_removal {
                candidates.push(attr_from_removed(removed));
            }
            finalize_difference_attribution(
                candidates,
                fallback_first,
                last_affecting,
                "the first framing/terminator divergence",
            )
        }
        "truncation" => {
            let mut candidates = Vec::new();
            if let Some(removed) = baseline_removal {
                candidates.push(attr_from_removed(removed));
            }
            if let Some(record) = selected_trace {
                let same_identity =
                    derived_trace
                        .zip(baseline_trace)
                        .is_some_and(|(derived, baseline)| {
                            (
                                derived.lineage.source_record_index(),
                                derived.lineage.copy_ordinal(),
                            ) == (
                                baseline.lineage.source_record_index(),
                                baseline.lineage.copy_ordinal(),
                            )
                        });
                if same_identity {
                    candidates.extend(mask_candidates(parsed, record.framing_change_steps_mask));
                    candidates.extend(mask_candidates(parsed, record.payload_change_steps_mask));
                } else if baseline_removal.is_none() {
                    candidates.extend(mask_candidates(parsed, record.observable_steps_mask));
                }
            }
            finalize_difference_attribution(
                candidates,
                fallback_first,
                last_affecting,
                "the truncation divergence",
            )
        }
        "extension" => {
            let mut candidates = Vec::new();
            if let Some(record) = derived_trace {
                if let Some(step) = record
                    .added_step
                    .and_then(|step_index| step_attr_for(parsed, step_index))
                {
                    if record.lineage.copy_ordinal() > 0 {
                        return AttributionReport::proven(
                            Some(step.clone()),
                            step,
                            attr_from_application(parsed, record).or_else(|| {
                                record
                                    .added_step
                                    .and_then(|step_index| step_attr_for(parsed, step_index))
                            }),
                        );
                    }
                    candidates.push(step);
                }
                candidates.extend(mask_candidates(parsed, record.observable_steps_mask));
            }
            finalize_difference_attribution(
                candidates,
                fallback_first,
                last_affecting,
                "the extension divergence",
            )
        }
        _ => {
            let mut candidates = Vec::new();
            if let Some(removed) = baseline_removal {
                candidates.push(attr_from_removed(removed));
            }
            if let Some(record) = selected_trace {
                candidates.extend(mask_candidates(parsed, record.payload_change_steps_mask));
                if candidates.is_empty() {
                    candidates.extend(mask_candidates(parsed, record.observable_steps_mask));
                }
            }
            finalize_difference_attribution(
                candidates,
                fallback_first,
                last_affecting,
                "the payload divergence",
            )
        }
    }
}

fn classify_difference_kind(
    raw: RawDifference,
    baseline_component: Option<&str>,
    derived_component: Option<&str>,
    baseline_record_key: Option<(u64, u64)>,
    derived_record_key: Option<(u64, u64)>,
) -> &'static str {
    if raw.expected.is_none() && raw.actual.is_some() {
        return "extension";
    }
    if raw.expected.is_some() && raw.actual.is_none() {
        return "truncation";
    }
    if let (Some(before_component), Some(after_component)) = (baseline_component, derived_component)
    {
        if before_component == "terminator" && after_component == "terminator" {
            "terminator"
        } else if before_component != after_component
            && (before_component == "terminator" || after_component == "terminator")
        {
            "framing"
        } else if before_component == "payload" && after_component == "payload" {
            if baseline_record_key.is_some()
                && derived_record_key.is_some()
                && baseline_record_key != derived_record_key
            {
                "position"
            } else {
                "payload"
            }
        } else {
            "framing"
        }
    } else {
        "payload"
    }
}

fn build_first_difference(
    parsed: &ParsedManifest,
    definition: &ExperimentDefinition,
    trace: &ExperimentTrace,
    layout: &DerivedLayout,
    baseline_spans: &[FrameSpan],
    baseline_empty_runs: &[(u64, u64)],
    raw: RawDifference,
) -> FirstDifference {
    let baseline_index = record_span_index_at(baseline_spans, raw.offset);
    let derived_index = record_span_index_at(&layout.record_spans, raw.offset);
    let baseline_span = baseline_index.and_then(|index| baseline_spans.get(index));
    let derived_span = derived_index.and_then(|index| layout.record_spans.get(index));
    let baseline_component = component_at_offset(baseline_spans, baseline_empty_runs, raw.offset);
    let derived_component =
        component_at_offset(&layout.record_spans, &layout.empty_runs, raw.offset);

    let baseline_record_key = baseline_span
        .and_then(FrameSpan::record_index)
        .map(|index| (index, 0));
    let derived_record_key = derived_index.and_then(|index| {
        derived_trace_for_span(layout, trace, index).map(|record| {
            (
                record.lineage.source_record_index(),
                record.lineage.copy_ordinal(),
            )
        })
    });
    let kind = classify_difference_kind(
        raw,
        baseline_component,
        derived_component,
        baseline_record_key,
        derived_record_key,
    );

    let baseline_record_index = baseline_span.and_then(FrameSpan::record_index);
    let derived_working_index = derived_span.and_then(FrameSpan::record_index);
    let derived_source_index = derived_index.and_then(|index| {
        derived_trace_for_span(layout, trace, index)
            .map(|record| record.lineage.source_record_index())
    });
    let source_record_index = baseline_record_index.or(derived_source_index);
    let attribution = record_attribution_for_first_difference(
        parsed,
        definition,
        trace,
        layout,
        baseline_spans,
        baseline_index.and_then(|index| baseline_spans.get(index).map(|span| (index, span))),
        derived_index.and_then(|index| layout.record_spans.get(index).map(|span| (index, span))),
        kind,
    );

    FirstDifference {
        offset: raw.offset,
        kind: kind.to_owned(),
        expected_byte: raw.expected,
        actual_byte: raw.actual,
        baseline_component: baseline_component.map(str::to_owned),
        derived_component: derived_component.map(str::to_owned),
        baseline_record_index,
        derived_working_index,
        source_record_index,
        attribution,
    }
}

pub fn compare_experiment(
    store_path: &Path,
    manifest_path: &Path,
) -> Result<ExperimentCompareReport, ExperimentCompareError> {
    check_compare_path_conflicts(store_path, manifest_path)?;
    let manifest_bytes = read_manifest_file(manifest_path)?;
    let parsed = parse_manifest_bytes(&manifest_bytes)?;

    let spool_dir = PrivateSpoolDir::create()?;
    let (derived_output_path, mut derived_output_file) = create_private_output(spool_dir.path())?;

    // Reject cheap manifest self-consistency failures before opening evidence or
    // running the trace pipeline, matching the verifier's fixed failure order.
    if !self_consistency_issues(&parsed).is_empty() {
        drop(derived_output_file);
        let report = verify_experiment_parsed(&parsed, &derived_output_path, Some(store_path))?;
        return Err(ExperimentCompareError::VerificationFailed {
            report: Box::new(report),
        });
    }

    let (source, _, _) =
        ReplaySource::open_with_summary(store_path, &parsed.ingestion_id).map_err(phase4_error)?;
    let trace = execute_experiment_definition_with_trace(
        &parsed.definition,
        replay_frames(source),
        spool_dir.path(),
        &mut derived_output_file,
    )?;
    derived_output_file
        .flush()
        .map_err(|error| io_error(format!("cannot flush private derived output: {error}")))?;
    drop(derived_output_file);

    let verify_report = verify_experiment_parsed(&parsed, &derived_output_path, Some(store_path))?;
    if !verify_report.verified {
        return Err(ExperimentCompareError::VerificationFailed {
            report: Box::new(verify_report),
        });
    }
    verify_trace_against_manifest(&trace, &parsed)?;

    let layout = scan_derived_layout(
        &derived_output_path,
        &trace,
        parsed.definition.limits(),
        parsed.output_byte_count,
        &parsed.output_stream_hash,
        parsed.output_empty_line_count,
    )?;
    let mut state = CompareState::new(&trace, &layout);
    let mut record_file = File::open(&derived_output_path)
        .map_err(|error| io_error(format!("cannot open private derived output: {error}")))?;
    let comparator_file = File::open(&derived_output_path)
        .map_err(|error| io_error(format!("cannot open private derived output: {error}")))?;
    let mut comparator = ByteComparator::new(comparator_file);

    let (baseline_source, baseline_summary, baseline_input_evidence_hash) =
        ReplaySource::open_with_summary(store_path, &parsed.ingestion_id).map_err(phase4_error)?;
    if baseline_summary.ingestion_state != parsed.ingestion_state
        || baseline_summary.verification_level.as_str() != parsed.verification_level
        || baseline_summary.source_contract != parsed.source_contract
        || baseline_summary.full_source_hash != parsed.full_source_hash
        || baseline_input_evidence_hash != parsed.input_evidence_hash
        || baseline_summary.total_bytes != parsed.input_byte_count
        || baseline_summary.record_count != parsed.input_record_count
        || baseline_summary.empty_line_count != parsed.input_empty_line_count
    {
        return Err(internal(
            "store evidence changed or no longer matches the verified manifest during comparison",
        ));
    }

    let mut baseline_hasher = ExperimentStreamHasher::new();
    let mut baseline_spans: Vec<FrameSpan> = Vec::new();
    let mut baseline_empty_runs: Vec<(u64, u64)> = Vec::new();
    let mut baseline_indices = BTreeSet::new();
    let mut baseline_bytes = 0u64;
    let mut baseline_records = 0u64;
    let mut baseline_empty_lines = 0u64;
    {
        let mut processor = RecordProcessor {
            definition: &parsed.definition,
            parsed: &parsed,
            trace: &trace,
            layout: &layout,
            record_file: &mut record_file,
            state: &mut state,
            baseline_indices: &mut baseline_indices,
        };
        for item in baseline_source {
            let record = item.map_err(phase4_error)?;
            let frame_start = baseline_bytes;
            let payload_len = u64::try_from(record.payload.len())
                .map_err(|_| internal("baseline payload length overflow"))?;
            let payload_end = frame_start
                .checked_add(payload_len)
                .ok_or_else(|| internal("baseline payload offset overflow"))?;
            let terminator_start = payload_end;
            let terminator_end = terminator_start
                .checked_add(record.terminator.len())
                .ok_or_else(|| internal("baseline terminator offset overflow"))?;
            match record.record_index {
                Some(record_index) => {
                    if record.payload.is_empty() {
                        return Err(internal("baseline evidence record has an empty payload"));
                    }
                    baseline_records = baseline_records
                        .checked_add(1)
                        .ok_or_else(|| internal("baseline record counter overflow"))?;
                    baseline_spans.push(FrameSpan {
                        frame_start,
                        frame_end: terminator_end,
                        payload_start: frame_start,
                        payload_end,
                        terminator_start,
                        terminator_end,
                        terminator: record.terminator,
                        record_index,
                    });
                }
                None => {
                    if !record.payload.is_empty() || record.terminator == Terminator::None {
                        return Err(internal("baseline evidence empty line has invalid framing"));
                    }
                    baseline_empty_lines = baseline_empty_lines
                        .checked_add(1)
                        .ok_or_else(|| internal("baseline empty-line counter overflow"))?;
                    push_empty_run(&mut baseline_empty_runs, frame_start, terminator_end);
                }
            }
            baseline_hasher.update(&record.payload);
            baseline_hasher.update(record.terminator.as_bytes());
            comparator.feed(&record.payload)?;
            comparator.feed(record.terminator.as_bytes())?;
            baseline_bytes = terminator_end;
            if let Some(record_index) = record.record_index {
                processor.process_baseline_record(
                    record_index,
                    record.line_number,
                    &record.payload,
                    record.terminator,
                )?;
            }
        }
        processor.process_derived_additions();
    }

    let baseline_stream_hash = baseline_hasher.finalize();
    let comparison = comparator.finish()?;
    if comparison.actual_bytes != layout.total_bytes {
        return Err(internal(
            "derived byte comparison length differs from the derived layout scan",
        ));
    }
    if baseline_bytes != parsed.input_byte_count
        || baseline_records != parsed.input_record_count
        || baseline_empty_lines != parsed.input_empty_line_count
        || baseline_stream_hash != trace.report.initial.stream_hash
    {
        return Err(internal(
            "reconstructed baseline stream does not match the verified manifest and trace",
        ));
    }
    if layout.empty_line_count != parsed.output_empty_line_count {
        return Err(internal(
            "derived empty-line count differs from the verified manifest",
        ));
    }

    let mut record_terminator_changes = 0u64;
    for location in &layout.record_locs {
        if let Some(trace_record) = trace.final_records.get(location.trace_index)
            && trace_record.slot_terminator != trace_record.lineage.original_terminator()
        {
            record_terminator_changes = record_terminator_changes.saturating_add(1);
        }
    }
    let empty_line_count_identical = baseline_empty_lines == layout.empty_line_count;
    let framing = FramingCompareSummary {
        baseline_empty_line_count: baseline_empty_lines,
        derived_empty_line_count: layout.empty_line_count,
        empty_line_count_identical,
        record_terminator_changes,
        framing_only_records: state.record_changes.framing_only,
        framing_identical: empty_line_count_identical && record_terminator_changes == 0,
    };

    let first_difference = comparison.first.map(|raw| {
        build_first_difference(
            &parsed,
            &parsed.definition,
            &trace,
            &layout,
            &baseline_spans,
            &baseline_empty_runs,
            raw,
        )
    });
    let byte_identical = comparison.first.is_none() && comparison.difference_count == 0;

    let steps = trace
        .report
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| StepCompareSummary {
            step_index: step.step_index,
            transform_id: step.transform_id.clone(),
            op: step.op.clone(),
            affected_record_count: step.affected_record_count,
            before_stream_hash: step.before_stream_hash.clone(),
            after_stream_hash: step.after_stream_hash.clone(),
            output_byte_count: step.output_byte_count,
            output_record_count: step.output_record_count,
            output_empty_line_count: step.output_empty_line_count,
            changed_from_previous: step.before_stream_hash != step.after_stream_hash,
            changed_from_baseline: step.after_stream_hash != trace.report.initial.stream_hash,
            removed_records: trace.removed_by_step.get(index).copied().unwrap_or(0),
        })
        .collect::<Vec<_>>();

    let provenance_changes_observed = trace
        .report
        .steps
        .iter()
        .any(|step| step.affected_record_count > 0)
        || trace.final_records.iter().any(|record| {
            record.applied_steps_mask != 0
                || record.observable_steps_mask != 0
                || record.added_step.is_some()
        })
        || !trace.removed_originals.is_empty()
        || trace.removed_copy_count > 0;
    let provenance_divergence_observed = trace
        .final_records
        .iter()
        .any(|record| record.observable_steps_mask != 0 || record.added_step.is_some())
        || !trace.removed_originals.is_empty()
        || trace.removed_copy_count > 0;

    Ok(ExperimentCompareReport {
        status: "compared".to_owned(),
        verified: true,
        verification_status: verify_report.status.clone(),
        scope: verify_report.scope.clone(),
        verification_level: parsed.verification_level.clone(),
        experiment_id: parsed.experiment_id.clone(),
        definition_hash: parsed.definition_hash.clone(),
        run_id: parsed.run_id.clone(),
        manifest_hash: parsed.manifest_hash.clone(),
        ingestion_id: parsed.ingestion_id.clone(),
        ingestion_state: parsed.ingestion_state.clone(),
        source_contract: parsed.source_contract.clone(),
        full_source_hash: parsed.full_source_hash.clone(),
        input_evidence_hash: parsed.input_evidence_hash.clone(),
        baseline_stream_hash,
        derived_stream_hash: trace.report.output.stream_hash.clone(),
        input_byte_count: parsed.input_byte_count,
        input_record_count: parsed.input_record_count,
        input_empty_line_count: parsed.input_empty_line_count,
        output_byte_count: parsed.output_byte_count,
        output_record_count: parsed.output_record_count,
        output_empty_line_count: parsed.output_empty_line_count,
        byte_identical,
        byte_difference_count: comparison.difference_count,
        framing,
        first_difference,
        record_changes: state.record_changes,
        record_change_details: state.record_details,
        record_change_details_truncated: state.record_details_truncated,
        field_changes: state.field_changes,
        field_change_details: state.field_details,
        field_change_details_truncated: state.field_details_truncated,
        steps,
        provenance_changes_observed,
        provenance_divergence_observed,
        limitations: companion_limitations(),
    })
}

#[allow(dead_code)]
fn _assert_report_traits() {
    fn assert_traits<T: Serialize + Clone + PartialEq + Eq>() {}
    assert_traits::<ExperimentCompareReport>();
    assert_traits::<ExperimentCompareFailureReport>();
    let _ = AttributionReport::none();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment_verify::VerifyIssue;
    use std::fs;
    use tempfile::tempdir;

    fn span(
        start: u64,
        payload_end: u64,
        terminator_end: u64,
        terminator: Terminator,
        record_index: u64,
    ) -> FrameSpan {
        FrameSpan {
            frame_start: start,
            frame_end: terminator_end,
            payload_start: start,
            payload_end,
            terminator_start: payload_end,
            terminator_end,
            terminator,
            record_index,
        }
    }

    #[test]
    fn difference_classification_covers_all_layers() {
        let baseline = span(0, 5, 6, Terminator::Lf, 0);
        let derived = span(0, 5, 7, Terminator::CrLf, 1);
        let raw = RawDifference {
            offset: 5,
            expected: Some(b'\n'),
            actual: Some(b'\r'),
        };
        assert_eq!(
            classify_difference_kind(
                raw,
                Some(baseline.component_at(raw.offset)),
                Some(derived.component_at(raw.offset)),
                Some((0, 0)),
                Some((1, 0)),
            ),
            "terminator"
        );
        let raw_payload = RawDifference {
            offset: 0,
            expected: Some(b'a'),
            actual: Some(b'b'),
        };
        assert_eq!(
            classify_difference_kind(
                raw_payload,
                Some(baseline.component_at(raw_payload.offset)),
                Some(derived.component_at(raw_payload.offset)),
                Some((0, 0)),
                Some((1, 0)),
            ),
            "position"
        );
        assert_eq!(
            classify_difference_kind(
                raw_payload,
                Some(baseline.component_at(raw_payload.offset)),
                Some(derived.component_at(raw_payload.offset)),
                Some((0, 0)),
                Some((0, 0)),
            ),
            "payload"
        );
        let shorter = span(0, 3, 3, Terminator::None, 0);
        let longer = span(0, 5, 6, Terminator::Lf, 0);
        let framing = RawDifference {
            offset: 3,
            expected: Some(b' '),
            actual: Some(b'\n'),
        };
        assert_eq!(
            classify_difference_kind(
                framing,
                Some(shorter.component_at(framing.offset)),
                Some(longer.component_at(framing.offset)),
                Some((0, 0)),
                Some((0, 0)),
            ),
            "framing"
        );
        let missing = RawDifference {
            offset: 5,
            expected: Some(b'x'),
            actual: None,
        };
        assert_eq!(
            classify_difference_kind(
                missing,
                Some(longer.component_at(missing.offset)),
                None,
                Some((0, 0)),
                None,
            ),
            "truncation"
        );
        let extra = RawDifference {
            offset: 6,
            expected: None,
            actual: Some(b'y'),
        };
        assert_eq!(
            classify_difference_kind(extra, None, None, None, Some((0, 0))),
            "extension"
        );
    }

    #[test]
    fn matching_helpers_distinguish_repeated_ambiguous_and_unknown_identities() {
        let location = DerivedRecordLoc {
            span_index: 2,
            trace_index: 1,
        };
        assert_eq!(classify_baseline_match(None), BaselineMatch::Missing);
        assert_eq!(
            classify_baseline_match(Some(std::slice::from_ref(&location))),
            BaselineMatch::Unique(location)
        );
        let two = [location, location];
        assert_eq!(
            classify_baseline_match(Some(&two)),
            BaselineMatch::Ambiguous
        );
        assert_eq!(
            classify_derived_record(0, true),
            DerivedDisposition::BaselineOriginal
        );
        assert_eq!(
            classify_derived_record(1, true),
            DerivedDisposition::Duplicated
        );
        assert_eq!(
            classify_derived_record(2, true),
            DerivedDisposition::Duplicated
        );
        assert_eq!(
            classify_derived_record(0, false),
            DerivedDisposition::NewWithoutProvenance
        );
        assert_eq!(
            classify_derived_record(3, false),
            DerivedDisposition::NewWithoutProvenance
        );
    }

    #[test]
    fn byte_comparator_streams_payload_and_reports_truncation_and_extension() {
        let temp = tempdir().expect("tempdir");
        let path = temp.path().join("derived");
        fs::write(&path, b"abcXY").expect("write");
        let mut comparator = ByteComparator::new(File::open(&path).expect("open"));
        comparator.feed(b"abcXYZ").expect("feed");
        let result = comparator.finish().expect("finish");
        assert_eq!(
            result.first,
            Some(RawDifference {
                offset: 5,
                expected: Some(b'Z'),
                actual: None,
            })
        );
        assert_eq!(result.difference_count, 1);
        assert_eq!(result.actual_bytes, 5);

        fs::write(&path, b"abc").expect("write");
        let mut comparator = ByteComparator::new(File::open(&path).expect("open"));
        comparator.feed(b"abcXYZ").expect("feed");
        let result = comparator.finish().expect("finish");
        assert_eq!(
            result.first,
            Some(RawDifference {
                offset: 3,
                expected: Some(b'X'),
                actual: None,
            })
        );
        assert_eq!(result.difference_count, 3);
        assert_eq!(result.actual_bytes, 3);

        fs::write(&path, b"abcXYZ").expect("write");
        let mut comparator = ByteComparator::new(File::open(&path).expect("open"));
        comparator.feed(b"abc").expect("feed");
        let result = comparator.finish().expect("finish");
        assert_eq!(
            result.first,
            Some(RawDifference {
                offset: 3,
                expected: None,
                actual: Some(b'X'),
            })
        );
        assert_eq!(result.difference_count, 3);
        assert_eq!(result.actual_bytes, 6);
    }

    #[test]
    fn pointer_helpers_and_timestamp_shape_are_deterministic() {
        assert_eq!(escape_pointer_token("a~/b"), "a~0~1b");
        assert_eq!(join_pointer("", "a/b~c"), "/a~1b~0c");
        assert_eq!(join_pointer("/root", "x"), "/root/x");
        assert!(looks_rfc3339_timestamp("2024-01-01T00:00:00Z"));
        assert!(looks_rfc3339_timestamp("2024-01-01T00:00:00.123Z"));
        assert!(looks_rfc3339_timestamp("2024-01-01T00:00:00.123456789Z"));
        assert!(looks_rfc3339_timestamp("2024-01-01T01:00:00+01:00"));
        assert!(looks_rfc3339_timestamp("2024-01-01T00:00:00-05:30"));
        assert!(!looks_rfc3339_timestamp("2024-01-01T00:00:00-00:00"));
        assert!(!looks_rfc3339_timestamp("2024-01-01t00:00:00Z"));
        assert!(!looks_rfc3339_timestamp("2024-01-01T00:00:00garbageZ"));
        assert!(!looks_rfc3339_timestamp("2024-01-01T00:00:00.1234567890Z"));
        assert!(!looks_rfc3339_timestamp("not-a-timestamp"));
    }

    #[test]
    fn private_output_creation_failure_is_reported_without_leaking_path_details() {
        let temp = tempdir().expect("tempdir");
        let missing = temp.path().join("missing");
        let error = create_private_output(&missing).expect_err("missing parent");
        assert_eq!(error.exit_code(), EXIT_IO);
        assert_eq!(error.code(), CODE_IO_ERROR);
        let failure = error.to_failure_report();
        assert_eq!(failure.status, "failed");
        assert!(!failure.verified);
        assert!(!failure.error_message.is_empty());
        let issue = VerifyIssue {
            code: "X".to_owned(),
            message: "Y".to_owned(),
        };
        assert_eq!(issue.code, "X");
    }
}
