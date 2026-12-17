use crate::hashing::{MANIFEST_CONTRACT, REPLAY_CONTRACT, SourceHasher, replay_config_fingerprint};
use crate::ingest::interpret_payload;
use crate::jsonl::Terminator;
use crate::reconstruct::{
    EvidenceFrame, EvidenceFrameKind, Phase4Error, db_query_error, emit_verified_connection,
    verify_evidence_connection,
};
use crate::replay_manifest::{
    IngestionState, Manifest, ManifestBody, derive_manifest, parse_manifest_for_verification,
};
use crate::store::open_read_only_connection;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;

/// One ordered evidence frame yielded by [`ReplaySource`]. Empty lines have no
/// record index and an empty payload; their terminator is still emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayRecord {
    pub record_index: Option<u64>,
    pub line_number: u64,
    pub payload: Vec<u8>,
    pub terminator: Terminator,
}

/// Result of an exact-byte replay: the canonical manifest plus the verified
/// input evidence hash and emitted output hash (equal by construction).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayReport {
    pub manifest: Manifest,
    pub input_evidence_hash: String,
    pub output_stream_hash: String,
}

fn terminator_from_code(value: &str) -> Option<Terminator> {
    match value {
        "LF" => Some(Terminator::Lf),
        "CRLF" => Some(Terminator::CrLf),
        "NONE" => Some(Terminator::None),
        _ => None,
    }
}

fn revalidate_payload(record_index: u64, payload: &[u8]) -> Result<(), Phase4Error> {
    match interpret_payload(payload) {
        Ok(_parsed) => Ok(()),
        Err(problem) => Err(Phase4Error::EvidenceCorrupt {
            message: format!(
                "record {record_index} failed semantic revalidation: {} ({:?})",
                problem.message, problem.code
            ),
        }),
    }
}

fn validate_frame_semantics(frame: &EvidenceFrame) -> Result<(), Phase4Error> {
    if frame.kind == EvidenceFrameKind::Record {
        revalidate_payload(frame.record_index.unwrap_or(0), &frame.payload)?;
    }
    Ok(())
}

fn build_manifest(
    summary: &crate::reconstruct::EvidenceSummary,
    input_evidence_hash: String,
    output_stream_hash: String,
) -> Result<Manifest, Phase4Error> {
    let ingestion_state = IngestionState::parse(summary.ingestion_state).ok_or_else(|| {
        Phase4Error::EvidenceMetadata {
            message: format!("unsupported ingestion state '{}'", summary.ingestion_state),
        }
    })?;
    let expected_config_fingerprint = replay_config_fingerprint();
    let body = ManifestBody {
        byte_count: summary.total_bytes,
        empty_line_count: summary.empty_line_count,
        full_source_hash: summary.full_source_hash.clone(),
        ingestion_id: summary.ingestion_id.clone(),
        ingestion_state,
        input_evidence_hash,
        manifest_contract: MANIFEST_CONTRACT.to_owned(),
        output_stream_hash,
        record_count: summary.record_count,
        replay_config_fingerprint: expected_config_fingerprint,
        replay_contract: REPLAY_CONTRACT.to_owned(),
        source_contract: summary.source_contract.clone(),
        status: "complete".to_owned(),
        verification_level: summary.verification_level,
    };
    derive_manifest(body)
}

pub(crate) fn replay_connection<W: Write>(
    conn: &Connection,
    ingestion_id: &str,
    writer: &mut W,
) -> Result<ReplayReport, Phase4Error> {
    let (summary, input_evidence_hash) =
        verify_evidence_connection(conn, ingestion_id, validate_frame_semantics)?;
    let output_stream_hash =
        emit_verified_connection(conn, ingestion_id, writer, &summary, &input_evidence_hash)?;
    if output_stream_hash != input_evidence_hash {
        return Err(Phase4Error::EvidenceCorrupt {
            message: "replay input/output evidence hash mismatch".to_owned(),
        });
    }
    let manifest = build_manifest(
        &summary,
        input_evidence_hash.clone(),
        output_stream_hash.clone(),
    )?;
    Ok(ReplayReport {
        manifest,
        input_evidence_hash,
        output_stream_hash,
    })
}

/// Replay one eligible ingestion as exact original bytes into `writer`,
/// returning the canonical manifest and verified hashes.
pub fn replay_to_writer<W: Write>(
    store_path: &Path,
    ingestion_id: &str,
    writer: &mut W,
) -> Result<ReplayReport, Phase4Error> {
    let conn = open_read_only_connection(store_path)?;
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| db_query_error("cannot start read snapshot", error))?;
    replay_connection(&tx, ingestion_id, writer)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutputComparison {
    pub matches: bool,
    pub expected_bytes: u64,
    pub actual_bytes: u64,
    pub expected_hash: String,
    pub actual_hash: String,
    pub first_difference_offset: Option<u64>,
    pub expected_byte: Option<u8>,
    pub actual_byte: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedReplay {
    pub manifest: Manifest,
    pub canonical_format: bool,
    pub input_evidence_hash: String,
    pub output_stream_hash: String,
    pub output: Option<OutputComparison>,
}

pub(crate) struct VerifyReplayFailure {
    pub error: Phase4Error,
    pub output: Option<OutputComparison>,
}

struct OutputComparator {
    reader: BufReader<File>,
    actual_hasher: SourceHasher,
    expected_len: u64,
    actual_len: u64,
    exhausted: bool,
    first_difference_offset: Option<u64>,
    expected_byte: Option<u8>,
    actual_byte: Option<u8>,
}

impl OutputComparator {
    fn new(file: File) -> Self {
        Self {
            reader: BufReader::new(file),
            actual_hasher: SourceHasher::new(),
            expected_len: 0,
            actual_len: 0,
            exhausted: false,
            first_difference_offset: None,
            expected_byte: None,
            actual_byte: None,
        }
    }

    fn finish(mut self, expected_hash: &str) -> io::Result<OutputComparison> {
        let mut buffer = [0u8; 8192];
        while !self.exhausted {
            let read = match self.reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if self.first_difference_offset.is_none() {
                self.first_difference_offset = Some(self.expected_len);
                self.expected_byte = None;
                self.actual_byte = Some(buffer[0]);
            }
            self.actual_hasher.update(&buffer[..read]);
            self.actual_len = self
                .actual_len
                .checked_add(read as u64)
                .ok_or_else(|| io::Error::other("actual output byte count overflow"))?;
        }
        let actual_hash = self.actual_hasher.finalize();
        let matches = self.first_difference_offset.is_none()
            && self.expected_len == self.actual_len
            && expected_hash == actual_hash;
        Ok(OutputComparison {
            matches,
            expected_bytes: self.expected_len,
            actual_bytes: self.actual_len,
            expected_hash: expected_hash.to_owned(),
            actual_hash,
            first_difference_offset: self.first_difference_offset,
            expected_byte: self.expected_byte,
            actual_byte: self.actual_byte,
        })
    }
}

impl Write for OutputComparator {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let mut consumed = 0usize;
        let mut read_buffer = [0u8; 8192];
        while consumed < buffer.len() && !self.exhausted {
            let wanted = (buffer.len() - consumed).min(read_buffer.len());
            let read = match self.reader.read(&mut read_buffer[..wanted]) {
                Ok(0) => {
                    self.exhausted = true;
                    break;
                }
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            let expected = &buffer[consumed..consumed + read];
            let actual = &read_buffer[..read];
            if self.first_difference_offset.is_none() {
                for index in 0..read {
                    if expected[index] != actual[index] {
                        self.first_difference_offset =
                            Some(self.expected_len + (consumed + index) as u64);
                        self.expected_byte = Some(expected[index]);
                        self.actual_byte = Some(actual[index]);
                        break;
                    }
                }
            }
            self.actual_hasher.update(actual);
            self.actual_len = self
                .actual_len
                .checked_add(read as u64)
                .ok_or_else(|| io::Error::other("actual output byte count overflow"))?;
            consumed += read;
        }
        if consumed < buffer.len() && self.exhausted && self.first_difference_offset.is_none() {
            self.first_difference_offset = Some(self.expected_len + consumed as u64);
            self.expected_byte = Some(buffer[consumed]);
            self.actual_byte = None;
        }
        self.expected_len = self
            .expected_len
            .checked_add(buffer.len() as u64)
            .ok_or_else(|| io::Error::other("expected output byte count overflow"))?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn compare_manifest(provided: &Manifest, computed: &Manifest) -> Result<(), Phase4Error> {
    let left = provided.body();
    let right = computed.body();
    if left.verification_level != right.verification_level {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "VERIFICATION_LEVEL_MISMATCH: manifest declares {} but store evidence requires {}",
                left.verification_level.as_str(),
                right.verification_level.as_str()
            ),
        });
    }
    if left.source_contract != right.source_contract {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "SOURCE_CONTRACT_MISMATCH: manifest has {:?} but store evidence requires {:?}",
                left.source_contract, right.source_contract
            ),
        });
    }
    if left.full_source_hash != right.full_source_hash {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "FULL_SOURCE_HASH_MISMATCH: manifest has {:?} but store evidence requires {:?}",
                left.full_source_hash, right.full_source_hash
            ),
        });
    }
    if left.ingestion_state != right.ingestion_state {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "INGESTION_STATE_MISMATCH: manifest has {} but store evidence requires {}",
                left.ingestion_state.as_str(),
                right.ingestion_state.as_str()
            ),
        });
    }
    if left.byte_count != right.byte_count {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "BYTE_COUNT_MISMATCH: manifest has {} but store evidence requires {}",
                left.byte_count, right.byte_count
            ),
        });
    }
    if left.record_count != right.record_count {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "RECORD_COUNT_MISMATCH: manifest has {} but store evidence requires {}",
                left.record_count, right.record_count
            ),
        });
    }
    if left.empty_line_count != right.empty_line_count {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "EMPTY_LINE_COUNT_MISMATCH: manifest has {} but store evidence requires {}",
                left.empty_line_count, right.empty_line_count
            ),
        });
    }
    if left.input_evidence_hash != right.input_evidence_hash {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "INPUT_EVIDENCE_HASH_MISMATCH: manifest has {} but store evidence requires {}",
                left.input_evidence_hash, right.input_evidence_hash
            ),
        });
    }
    if left.output_stream_hash != right.output_stream_hash {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "OUTPUT_STREAM_HASH_MISMATCH: manifest has {} but store evidence requires {}",
                left.output_stream_hash, right.output_stream_hash
            ),
        });
    }
    if left.replay_config_fingerprint != right.replay_config_fingerprint {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "REPLAY_CONFIG_FINGERPRINT_MISMATCH: manifest has {} but computed {}",
                left.replay_config_fingerprint, right.replay_config_fingerprint
            ),
        });
    }
    if left.manifest_contract != right.manifest_contract {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "MANIFEST_CONTRACT_MISMATCH: manifest has {} but requires {}",
                left.manifest_contract, right.manifest_contract
            ),
        });
    }
    if left.replay_contract != right.replay_contract {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "REPLAY_CONTRACT_MISMATCH: manifest has {} but requires {}",
                left.replay_contract, right.replay_contract
            ),
        });
    }
    if left.ingestion_id != right.ingestion_id {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "INGESTION_ID_MISMATCH: manifest has {} but requires {}",
                left.ingestion_id, right.ingestion_id
            ),
        });
    }
    if left.status != right.status {
        return Err(Phase4Error::VerificationFailed {
            message: format!(
                "STATUS_MISMATCH: manifest has {} but requires {}",
                left.status, right.status
            ),
        });
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn verify_replay_connection(
    conn: &Connection,
    parsed: &crate::replay_manifest::ParsedManifest,
    output: Option<&Path>,
) -> Result<VerifiedReplay, VerifyReplayFailure> {
    let manifest = &parsed.manifest;
    let expected =
        match replay_connection(conn, manifest.body().ingestion_id.as_str(), &mut io::sink()) {
            Ok(report) => report,
            Err(error) => {
                return Err(VerifyReplayFailure {
                    error,
                    output: None,
                });
            }
        };
    if let Err(error) = compare_manifest(manifest, &expected.manifest) {
        return Err(VerifyReplayFailure {
            error,
            output: None,
        });
    }
    let comparison = if let Some(output_path) = output {
        match std::fs::metadata(output_path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => {
                return Err(VerifyReplayFailure {
                    error: Phase4Error::Io {
                        message: format!(
                            "output file for verification is not a regular file: {}",
                            output_path.display()
                        ),
                    },
                    output: None,
                });
            }
            Err(error) => {
                return Err(VerifyReplayFailure {
                    error: Phase4Error::Io {
                        message: format!(
                            "cannot open output file for verification '{}': {error}",
                            output_path.display()
                        ),
                    },
                    output: None,
                });
            }
        }
        let file = match File::open(output_path) {
            Ok(file) => file,
            Err(error) => {
                return Err(VerifyReplayFailure {
                    error: Phase4Error::Io {
                        message: format!(
                            "cannot open output file for verification '{}': {error}",
                            output_path.display()
                        ),
                    },
                    output: None,
                });
            }
        };
        match file.metadata() {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => {
                return Err(VerifyReplayFailure {
                    error: Phase4Error::Io {
                        message: format!(
                            "output file for verification is not a regular file: {}",
                            output_path.display()
                        ),
                    },
                    output: None,
                });
            }
            Err(error) => {
                return Err(VerifyReplayFailure {
                    error: Phase4Error::Io {
                        message: format!(
                            "cannot inspect opened output file for verification '{}': {error}",
                            output_path.display()
                        ),
                    },
                    output: None,
                });
            }
        }
        let mut comparator = OutputComparator::new(file);
        let replay =
            match replay_connection(conn, manifest.body().ingestion_id.as_str(), &mut comparator) {
                Ok(replay) => replay,
                Err(error) => {
                    return Err(VerifyReplayFailure {
                        error,
                        output: None,
                    });
                }
            };
        let comparison = match comparator.finish(&replay.output_stream_hash) {
            Ok(comparison) => comparison,
            Err(error) => {
                return Err(VerifyReplayFailure {
                    error: Phase4Error::Io {
                        message: format!(
                            "cannot read output file for verification '{}': {error}",
                            output_path.display()
                        ),
                    },
                    output: None,
                });
            }
        };
        if !comparison.matches {
            let message = format!(
                "OUTPUT_MISMATCH: first_difference_offset={:?} expected_length={} actual_length={} expected_hash={} actual_hash={} expected_byte={:?} actual_byte={:?}",
                comparison.first_difference_offset,
                comparison.expected_bytes,
                comparison.actual_bytes,
                comparison.expected_hash,
                comparison.actual_hash,
                comparison.expected_byte,
                comparison.actual_byte
            );
            return Err(VerifyReplayFailure {
                error: Phase4Error::VerificationFailed { message },
                output: Some(comparison),
            });
        }
        Some(comparison)
    } else {
        None
    };
    Ok(VerifiedReplay {
        manifest: manifest.clone(),
        canonical_format: parsed.canonical_format,
        input_evidence_hash: expected.input_evidence_hash,
        output_stream_hash: expected.output_stream_hash,
        output: comparison,
    })
}

#[allow(clippy::result_large_err)]
pub(crate) fn verify_replay_manifest_detailed(
    store_path: &Path,
    manifest_bytes: &[u8],
    output: Option<&Path>,
) -> Result<VerifiedReplay, VerifyReplayFailure> {
    let parsed = match parse_manifest_for_verification(manifest_bytes) {
        Ok(parsed) => parsed,
        Err(error) => {
            return Err(VerifyReplayFailure {
                error,
                output: None,
            });
        }
    };
    let conn = match open_read_only_connection(store_path) {
        Ok(conn) => conn,
        Err(error) => {
            return Err(VerifyReplayFailure {
                error: Phase4Error::Store(error),
                output: None,
            });
        }
    };
    let tx = match conn.unchecked_transaction() {
        Ok(tx) => tx,
        Err(error) => {
            return Err(VerifyReplayFailure {
                error: db_query_error("cannot start verify-replay read snapshot", error),
                output: None,
            });
        }
    };
    verify_replay_connection(&tx, &parsed, output)
}

pub fn verify_replay_manifest(
    store_path: &Path,
    manifest_bytes: &[u8],
    output: Option<&Path>,
) -> Result<VerifiedReplay, Phase4Error> {
    verify_replay_manifest_detailed(store_path, manifest_bytes, output)
        .map_err(|failure| failure.error)
}

struct SourceFrame {
    record_index: Option<u64>,
    line_number: u64,
    payload_start: u64,
    next_offset: u64,
    payload: Vec<u8>,
    terminator: Terminator,
}

fn fetch_record_frame(
    conn: &Connection,
    ingestion_id: &str,
    cursor: i64,
) -> Result<Option<SourceFrame>, Phase4Error> {
    let row = conn
        .query_row(
            "SELECT record_index, line_number, payload_start, terminator, next_offset, payload
             FROM records
             WHERE ingestion_id = ?1 AND payload_start >= ?2
             ORDER BY payload_start, record_index
             LIMIT 1",
            params![ingestion_id, cursor],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, Vec<u8>>(5)?,
                ))
            },
        )
        .optional()
        .map_err(|error| db_query_error("cannot read replay record frame", error))?;
    let Some((record_index, line_number, payload_start, terminator, next_offset, payload)) = row
    else {
        return Ok(None);
    };
    let record_index = u64::try_from(record_index).map_err(|_| Phase4Error::EvidenceMetadata {
        message: "negative record_index in stored evidence".to_owned(),
    })?;
    let line_number = u64::try_from(line_number).map_err(|_| Phase4Error::EvidenceMetadata {
        message: "negative line_number in stored evidence".to_owned(),
    })?;
    let payload_start =
        u64::try_from(payload_start).map_err(|_| Phase4Error::EvidenceMetadata {
            message: "negative payload_start in stored evidence".to_owned(),
        })?;
    let next_offset = u64::try_from(next_offset).map_err(|_| Phase4Error::EvidenceMetadata {
        message: "negative next_offset in stored evidence".to_owned(),
    })?;
    let terminator =
        terminator_from_code(&terminator).ok_or_else(|| Phase4Error::EvidenceCorrupt {
            message: "record has unknown terminator".to_owned(),
        })?;
    Ok(Some(SourceFrame {
        record_index: Some(record_index),
        line_number,
        payload_start,
        next_offset,
        payload,
        terminator,
    }))
}

fn fetch_empty_frame(
    conn: &Connection,
    ingestion_id: &str,
    cursor: i64,
) -> Result<Option<SourceFrame>, Phase4Error> {
    let row = conn
        .query_row(
            "SELECT line_number, payload_start, terminator, next_offset
             FROM empty_lines
             WHERE ingestion_id = ?1 AND payload_start >= ?2
             ORDER BY payload_start, line_number
             LIMIT 1",
            params![ingestion_id, cursor],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()
        .map_err(|error| db_query_error("cannot read replay empty-line frame", error))?;
    let Some((line_number, payload_start, terminator, next_offset)) = row else {
        return Ok(None);
    };
    let line_number = u64::try_from(line_number).map_err(|_| Phase4Error::EvidenceMetadata {
        message: "negative line_number in stored evidence".to_owned(),
    })?;
    let payload_start =
        u64::try_from(payload_start).map_err(|_| Phase4Error::EvidenceMetadata {
            message: "negative payload_start in stored evidence".to_owned(),
        })?;
    let next_offset = u64::try_from(next_offset).map_err(|_| Phase4Error::EvidenceMetadata {
        message: "negative next_offset in stored evidence".to_owned(),
    })?;
    let terminator =
        terminator_from_code(&terminator).ok_or_else(|| Phase4Error::EvidenceCorrupt {
            message: "empty line has unknown terminator".to_owned(),
        })?;
    Ok(Some(SourceFrame {
        record_index: None,
        line_number,
        payload_start,
        next_offset,
        payload: Vec::new(),
        terminator,
    }))
}

/// Small synchronous streaming iterator over the ordered evidence frames of
/// one verified read-only snapshot. It retains at most one record payload.
pub struct ReplaySource {
    conn: Connection,
    ingestion_id: String,
    cursor: u64,
    done: bool,
}

impl ReplaySource {
    pub fn open(store_path: &Path, ingestion_id: &str) -> Result<Self, Phase4Error> {
        Self::open_with_summary(store_path, ingestion_id).map(|(source, _, _)| source)
    }

    pub(crate) fn open_with_summary(
        store_path: &Path,
        ingestion_id: &str,
    ) -> Result<(Self, crate::reconstruct::EvidenceSummary, String), Phase4Error> {
        let conn = open_read_only_connection(store_path)?;
        Self::open_with_verified_connection(conn, ingestion_id)
    }

    pub(crate) fn open_with_summary_no_sidecars(
        store_path: &Path,
        ingestion_id: &str,
    ) -> Result<(Self, crate::reconstruct::EvidenceSummary, String), Phase4Error> {
        let conn = crate::store::open_read_only_capture_connection(store_path)?;
        Self::open_with_verified_connection(conn, ingestion_id)
    }

    fn open_with_verified_connection(
        conn: Connection,
        ingestion_id: &str,
    ) -> Result<(Self, crate::reconstruct::EvidenceSummary, String), Phase4Error> {
        conn.execute_batch("BEGIN DEFERRED")
            .map_err(|error| db_query_error("cannot start replay source snapshot", error))?;
        match verify_evidence_connection(&conn, ingestion_id, validate_frame_semantics) {
            Ok((summary, input_evidence_hash)) => Ok((
                Self {
                    conn,
                    ingestion_id: ingestion_id.to_owned(),
                    cursor: 0,
                    done: false,
                },
                summary,
                input_evidence_hash,
            )),
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    /// Read one already-verified record by index from this read-only snapshot.
    /// Verification of the whole snapshot happens on `open`/`open_with_summary`.
    pub(crate) fn record_at(&self, record_index: u64) -> Result<Option<ReplayRecord>, Phase4Error> {
        let index = i64::try_from(record_index).map_err(|_| Phase4Error::EvidenceMetadata {
            message: "record index exceeds SQLite integer range".to_owned(),
        })?;
        let row = self
            .conn
            .query_row(
                "SELECT line_number, payload, terminator FROM records
                 WHERE ingestion_id = ?1 AND record_index = ?2",
                params![self.ingestion_id, index],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Vec<u8>>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| db_query_error("cannot read verified record", error))?;
        let Some((line_number, payload, terminator_code)) = row else {
            return Ok(None);
        };
        let line_number =
            u64::try_from(line_number).map_err(|_| Phase4Error::EvidenceMetadata {
                message: "negative line_number in stored evidence".to_owned(),
            })?;
        let terminator =
            terminator_from_code(&terminator_code).ok_or_else(|| Phase4Error::EvidenceCorrupt {
                message: "record has unknown terminator".to_owned(),
            })?;
        revalidate_payload(record_index, &payload)?;
        Ok(Some(ReplayRecord {
            record_index: Some(record_index),
            line_number,
            payload,
            terminator,
        }))
    }

    fn next_inner(&mut self) -> Result<Option<ReplayRecord>, Phase4Error> {
        let cursor = i64::try_from(self.cursor).map_err(|_| Phase4Error::EvidenceMetadata {
            message: "replay source cursor exceeds SQLite integer range".to_owned(),
        })?;
        let next_record = fetch_record_frame(&self.conn, &self.ingestion_id, cursor)?;
        let next_empty = fetch_empty_frame(&self.conn, &self.ingestion_id, cursor)?;
        let frame = match (next_record, next_empty) {
            (None, None) => return Ok(None),
            (Some(frame), None) | (None, Some(frame)) => frame,
            (Some(record), Some(empty)) => {
                if record.payload_start == empty.payload_start {
                    return Err(Phase4Error::EvidenceMetadata {
                        message: format!("duplicate replay frame offset {}", record.payload_start),
                    });
                }
                if record.payload_start < empty.payload_start {
                    record
                } else {
                    empty
                }
            }
        };
        if let Some(record_index) = frame.record_index {
            revalidate_payload(record_index, &frame.payload)?;
        }
        self.cursor = frame.next_offset;
        Ok(Some(ReplayRecord {
            record_index: frame.record_index,
            line_number: frame.line_number,
            payload: frame.payload,
            terminator: frame.terminator,
        }))
    }
}

impl Iterator for ReplaySource {
    type Item = Result<ReplayRecord, Phase4Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.next_inner() {
            Ok(Some(record)) => Some(Ok(record)),
            Ok(None) => {
                self.done = true;
                let _ = self.conn.execute_batch("ROLLBACK");
                None
            }
            Err(error) => {
                self.done = true;
                let _ = self.conn.execute_batch("ROLLBACK");
                Some(Err(error))
            }
        }
    }
}

impl Drop for ReplaySource {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonl::JsonlLimits;
    use crate::reconstruct::{VerificationLevel, reconstruct_to_writer};
    use crate::safe_path::DatasetRoot;
    use crate::store::Store;
    use rusqlite::Connection;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::{TempDir, tempdir};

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
    fn replay_source_streams_ordered_frames_from_consistent_snapshot() {
        let (_dir, store_path, id) = setup_store(b"{\"a\":1}\r\n\n{ \"b\" : 2 }\n{\"c\":3}");
        let mut source = ReplaySource::open(&store_path, &id).expect("open source");
        let mut bytes = Vec::new();
        let mut records = Vec::new();
        for frame in &mut source {
            let frame = frame.expect("frame");
            if let Some(index) = frame.record_index {
                records.push((index, frame.line_number));
                bytes.extend_from_slice(&frame.payload);
            }
            bytes.extend_from_slice(frame.terminator.as_bytes());
        }
        assert_eq!(records, vec![(0, 1), (1, 3), (2, 4)]);
        assert_eq!(bytes, b"{\"a\":1}\r\n\n{ \"b\" : 2 }\n{\"c\":3}");
    }

    #[test]
    fn replay_snapshot_survives_concurrent_tamper_and_read_does_not_modify_store() {
        let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
        let before = fs::read(&store_path).expect("store bytes before");
        let mut read_only_probe = Vec::new();
        replay_to_writer(&store_path, &id, &mut read_only_probe).expect("probe replay");
        assert_eq!(
            fs::read(&store_path).expect("store bytes after probe"),
            before
        );
        assert_eq!(read_only_probe, b"{\"a\":1}\n");
        let mut source = ReplaySource::open(&store_path, &id).expect("open snapshot source");
        let writer = Connection::open(&store_path).expect("writer sqlite");
        writer
            .execute(
                "UPDATE records SET payload = X'6e6f746a736f6e' WHERE ingestion_id = ?1",
                params![id],
            )
            .expect("concurrent tamper");
        let mut bytes = Vec::new();
        for frame in &mut source {
            let frame = frame.expect("snapshot frame");
            bytes.extend_from_slice(&frame.payload);
            bytes.extend_from_slice(frame.terminator.as_bytes());
        }
        assert_eq!(bytes, b"{\"a\":1}\n");
        drop(source);
        drop(writer);
        let error = ReplaySource::open(&store_path, &id)
            .err()
            .expect("new snapshot rejects tampered evidence");
        assert_eq!(error.code(), "EVIDENCE_CORRUPT");
        let mut output = Vec::new();
        let report = replay_connection(
            &open_read_only_connection(&store_path).expect("readonly"),
            &id,
            &mut output,
        );
        assert!(report.is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn legacy_complete_replay_is_internal_only_and_exact() {
        let (_dir, store_path, id) = setup_store(b"{\"a\":1}\n");
        {
            let conn = Connection::open(&store_path).expect("sqlite");
            conn.execute_batch(
                "DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;",
            )
            .expect("legacy schema");
        }
        Store::migrate(&store_path).expect("migrate");
        let mut output = Vec::new();
        let report = replay_to_writer(&store_path, &id, &mut output).expect("legacy replay");
        assert_eq!(output, b"{\"a\":1}\n");
        let body = report.manifest.body();
        assert_eq!(
            body.verification_level,
            VerificationLevel::LegacyMigratedInternalOnly
        );
        assert!(body.source_contract.is_none());
        assert!(body.full_source_hash.is_none());
        let mut reconstructed = Vec::new();
        reconstruct_to_writer(&store_path, &id, &mut reconstructed).expect("reconstruct legacy");
        assert_eq!(output, reconstructed);
    }
}
