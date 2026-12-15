#![allow(dead_code)]

use crate::hashing::{
    HASH_CONTRACT, PrefixHasher, SOURCE_CONTRACT, STORE_SCHEMA_VERSION, SourceHasher, payload_hash,
    record_hash,
};
use crate::jsonl::Terminator;
use crate::store::{
    StoreError, find_orphan_rows, ingestion_metadata_issues, open_read_only_connection,
};
use crate::validation::{
    EXIT_INGESTION_NOT_COMPLETE, EXIT_INGESTION_NOT_FOUND, EXIT_IO, EXIT_REPLAY_MANIFEST_INVALID,
    EXIT_REPLAY_PUBLICATION_INCOMPLETE, EXIT_REPLAY_VERIFICATION_FAILED,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationLevel {
    ModernSourceVerified,
    LegacyMigratedInternalOnly,
}

impl VerificationLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModernSourceVerified => "modern_source_verified",
            Self::LegacyMigratedInternalOnly => "legacy_migrated_internal_only",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "modern_source_verified" => Some(Self::ModernSourceVerified),
            "legacy_migrated_internal_only" => Some(Self::LegacyMigratedInternalOnly),
            _ => None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Phase4Error {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("{message}")]
    Io { message: String },
    #[error("output write error: {source}")]
    Write {
        #[source]
        source: std::io::Error,
    },
    #[error("{message}")]
    OutputConflict { message: String },
    #[error("ingestion not found: {ingestion_id}")]
    IngestionNotFound { ingestion_id: String },
    #[error("{message}")]
    IngestionNotComplete { message: String },
    #[error("{message}")]
    EvidenceCorrupt { message: String },
    #[error("{message}")]
    EvidenceMetadata { message: String },
    #[error("{message}")]
    CheckpointInvalid { message: String },
    #[error("{message}")]
    ManifestInvalid { message: String },
    #[error("{message}")]
    VerificationFailed { message: String },
    #[error("{message}")]
    PublicationIncomplete { message: String },
}

impl Phase4Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Store(error) => error.code(),
            Self::Io { .. } | Self::Write { .. } => "OUTPUT_IO_ERROR",
            Self::OutputConflict { .. } => "OUTPUT_CONFLICT",
            Self::IngestionNotFound { .. } => "INGESTION_NOT_FOUND",
            Self::IngestionNotComplete { .. } => "INGESTION_NOT_COMPLETE",
            Self::EvidenceCorrupt { .. } => "EVIDENCE_CORRUPT",
            Self::EvidenceMetadata { .. } => "EVIDENCE_METADATA_INCONSISTENT",
            Self::CheckpointInvalid { .. } => "CHECKPOINT_INVALID",
            Self::ManifestInvalid { .. } => "REPLAY_MANIFEST_INVALID",
            Self::VerificationFailed { .. } => "REPLAY_VERIFICATION_FAILED",
            Self::PublicationIncomplete { .. } => "REPLAY_PUBLICATION_INCOMPLETE",
        }
    }

    pub fn write_error_kind(&self) -> Option<std::io::ErrorKind> {
        match self {
            Self::Write { source } => Some(source.kind()),
            _ => None,
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Store(error) => error.exit_code(),
            Self::Io { .. } | Self::Write { .. } | Self::OutputConflict { .. } => EXIT_IO,
            Self::IngestionNotFound { .. } => EXIT_INGESTION_NOT_FOUND,
            Self::IngestionNotComplete { .. } => EXIT_INGESTION_NOT_COMPLETE,
            Self::EvidenceCorrupt { .. } => crate::validation::EXIT_STORE_CORRUPT,
            Self::EvidenceMetadata { .. } => {
                crate::validation::EXIT_INTEGRITY_METADATA_INCONSISTENT
            }
            Self::CheckpointInvalid { .. } => crate::validation::EXIT_INTEGRITY_CHECKPOINT_INVALID,
            Self::ManifestInvalid { .. } => EXIT_REPLAY_MANIFEST_INVALID,
            Self::VerificationFailed { .. } => EXIT_REPLAY_VERIFICATION_FAILED,
            Self::PublicationIncomplete { .. } => EXIT_REPLAY_PUBLICATION_INCOMPLETE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EvidenceFrameKind {
    Record,
    EmptyLine,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct EvidenceFrame {
    pub kind: EvidenceFrameKind,
    pub record_index: Option<u64>,
    pub line_number: u64,
    pub payload_start: u64,
    pub payload_len: u64,
    pub payload: Vec<u8>,
    pub terminator: Terminator,
    pub terminator_len: u64,
    pub next_offset: u64,
    pub stored_payload_hash: Option<String>,
    pub stored_record_hash: Option<String>,
    pub validation_status: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct EvidenceSummary {
    pub ingestion_id: String,
    pub dataset_path: String,
    pub config_fingerprint: String,
    pub ingestion_state: &'static str,
    pub verification_level: VerificationLevel,
    pub source_contract: Option<String>,
    pub full_source_hash: Option<String>,
    pub initial_source_size: u64,
    pub total_bytes: u64,
    pub record_count: u64,
    pub empty_line_count: u64,
    pub checkpoint_prefix_hash: String,
    pub checkpoint_last_record_hash: Option<String>,
}

#[derive(Debug, Clone)]
struct IngestionMeta {
    ingestion_id: String,
    dataset_path: String,
    config_fingerprint: String,
    max_file_bytes: i64,
    max_record_bytes: i64,
    max_records: i64,
    initial_source_size: i64,
    status: String,
    complete: i64,
    failure_code: Option<String>,
    failure_message: Option<String>,
}

#[derive(Debug, Clone)]
struct SourceIdentityMeta {
    source_contract: String,
    full_source_hash: String,
    source_size: i64,
}

#[derive(Debug, Clone)]
struct CheckpointMeta {
    next_offset: i64,
    next_line_number: i64,
    record_count: i64,
    empty_line_count: i64,
    prefix_hash: String,
    last_record_hash: Option<String>,
    config_fingerprint: String,
    schema_contract: String,
    hash_contract: String,
}

struct StoredRecordRow {
    record_index: i64,
    line_number: i64,
    payload_start: i64,
    payload_len: i64,
    payload_end: i64,
    terminator: String,
    terminator_len: i64,
    next_offset: i64,
    payload: Vec<u8>,
    payload_hash: String,
    record_hash: String,
    validation_status: String,
}

struct StoredEmptyRow {
    line_number: i64,
    payload_start: i64,
    terminator: String,
    terminator_len: i64,
    next_offset: i64,
}

pub(crate) fn db_query_error(context: &str, error: rusqlite::Error) -> Phase4Error {
    Phase4Error::EvidenceCorrupt {
        message: format!("{context}: {error}"),
    }
}

fn parse_terminator(value: &str) -> Option<Terminator> {
    match value {
        "LF" => Some(Terminator::Lf),
        "CRLF" => Some(Terminator::CrLf),
        "NONE" => Some(Terminator::None),
        _ => None,
    }
}

fn is_blake3_hash(value: &str) -> bool {
    value.len() == "blake3:".len() + 64
        && value.starts_with("blake3:")
        && value["blake3:".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn load_ingestion(conn: &Connection, ingestion_id: &str) -> Result<IngestionMeta, Phase4Error> {
    conn.query_row(
        "SELECT ingestion_id, dataset_path, config_fingerprint,
                max_file_bytes, max_record_bytes, max_records, initial_source_size,
                status, complete, failure_code, failure_message
         FROM ingestions WHERE ingestion_id = ?1",
        params![ingestion_id],
        |row| {
            Ok(IngestionMeta {
                ingestion_id: row.get(0)?,
                dataset_path: row.get(1)?,
                config_fingerprint: row.get(2)?,
                max_file_bytes: row.get(3)?,
                max_record_bytes: row.get(4)?,
                max_records: row.get(5)?,
                initial_source_size: row.get(6)?,
                status: row.get(7)?,
                complete: row.get(8)?,
                failure_code: row.get(9)?,
                failure_message: row.get(10)?,
            })
        },
    )
    .optional()
    .map_err(|error| db_query_error("cannot read ingestion", error))?
    .ok_or_else(|| Phase4Error::IngestionNotFound {
        ingestion_id: ingestion_id.to_owned(),
    })
}

fn load_source_identity(
    conn: &Connection,
    ingestion_id: &str,
) -> Result<Option<SourceIdentityMeta>, Phase4Error> {
    conn.query_row(
        "SELECT source_contract, full_source_hash, source_size
         FROM source_identities WHERE ingestion_id = ?1",
        params![ingestion_id],
        |row| {
            Ok(SourceIdentityMeta {
                source_contract: row.get(0)?,
                full_source_hash: row.get(1)?,
                source_size: row.get(2)?,
            })
        },
    )
    .optional()
    .map_err(|error| db_query_error("cannot read source identity", error))
}

fn is_legacy_ingestion(conn: &Connection, ingestion_id: &str) -> Result<bool, Phase4Error> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM legacy_source_ingestions WHERE ingestion_id = ?1",
            params![ingestion_id],
            |row| row.get(0),
        )
        .map_err(|error| db_query_error("cannot read legacy classification", error))?;
    Ok(count == 1)
}

fn load_checkpoint(conn: &Connection, ingestion_id: &str) -> Result<CheckpointMeta, Phase4Error> {
    conn.query_row(
        "SELECT next_offset, next_line_number, record_count, empty_line_count,
                prefix_hash, last_record_hash, config_fingerprint, schema_contract, hash_contract
         FROM checkpoints WHERE ingestion_id = ?1",
        params![ingestion_id],
        |row| {
            Ok(CheckpointMeta {
                next_offset: row.get(0)?,
                next_line_number: row.get(1)?,
                record_count: row.get(2)?,
                empty_line_count: row.get(3)?,
                prefix_hash: row.get(4)?,
                last_record_hash: row.get(5)?,
                config_fingerprint: row.get(6)?,
                schema_contract: row.get(7)?,
                hash_contract: row.get(8)?,
            })
        },
    )
    .optional()
    .map_err(|error| db_query_error("cannot read checkpoint", error))?
    .ok_or_else(|| Phase4Error::CheckpointInvalid {
        message: format!("checkpoint is missing for ingestion '{ingestion_id}'"),
    })
}

fn next_record_row(rows: &mut rusqlite::Rows<'_>) -> Result<Option<StoredRecordRow>, Phase4Error> {
    let Some(row) = rows
        .next()
        .map_err(|error| db_query_error("cannot read records frame", error))?
    else {
        return Ok(None);
    };
    Ok(Some(StoredRecordRow {
        record_index: row
            .get(0)
            .map_err(|error| db_query_error("cannot decode record_index", error))?,
        line_number: row
            .get(1)
            .map_err(|error| db_query_error("cannot decode line_number", error))?,
        payload_start: row
            .get(2)
            .map_err(|error| db_query_error("cannot decode payload_start", error))?,
        payload_len: row
            .get(3)
            .map_err(|error| db_query_error("cannot decode payload_len", error))?,
        payload_end: row
            .get(4)
            .map_err(|error| db_query_error("cannot decode payload_end", error))?,
        terminator: row
            .get(5)
            .map_err(|error| db_query_error("cannot decode terminator", error))?,
        terminator_len: row
            .get(6)
            .map_err(|error| db_query_error("cannot decode terminator_len", error))?,
        next_offset: row
            .get(7)
            .map_err(|error| db_query_error("cannot decode next_offset", error))?,
        payload: row
            .get(8)
            .map_err(|error| db_query_error("cannot decode payload", error))?,
        payload_hash: row
            .get(9)
            .map_err(|error| db_query_error("cannot decode payload_hash", error))?,
        record_hash: row
            .get(10)
            .map_err(|error| db_query_error("cannot decode record_hash", error))?,
        validation_status: row
            .get(11)
            .map_err(|error| db_query_error("cannot decode validation_status", error))?,
    }))
}

fn next_empty_row(rows: &mut rusqlite::Rows<'_>) -> Result<Option<StoredEmptyRow>, Phase4Error> {
    let Some(row) = rows
        .next()
        .map_err(|error| db_query_error("cannot read empty_lines frame", error))?
    else {
        return Ok(None);
    };
    Ok(Some(StoredEmptyRow {
        line_number: row
            .get(0)
            .map_err(|error| db_query_error("cannot decode empty line_number", error))?,
        payload_start: row
            .get(1)
            .map_err(|error| db_query_error("cannot decode empty payload_start", error))?,
        terminator: row
            .get(2)
            .map_err(|error| db_query_error("cannot decode empty terminator", error))?,
        terminator_len: row
            .get(3)
            .map_err(|error| db_query_error("cannot decode empty terminator_len", error))?,
        next_offset: row
            .get(4)
            .map_err(|error| db_query_error("cannot decode empty next_offset", error))?,
    }))
}

fn nonnegative(value: i64, name: &str) -> Result<u64, Phase4Error> {
    u64::try_from(value).map_err(|_| Phase4Error::EvidenceMetadata {
        message: format!("negative {name} in stored evidence"),
    })
}

#[allow(clippy::too_many_lines)]
fn scan_evidence_connection<F>(
    conn: &Connection,
    ingestion_id: &str,
    mut on_frame: F,
) -> Result<EvidenceSummary, Phase4Error>
where
    F: FnMut(&EvidenceFrame) -> Result<(), Phase4Error>,
{
    let ingestion = load_ingestion(conn, ingestion_id)?;
    if let Some((code, message)) = ingestion_metadata_issues(
        &ingestion.ingestion_id,
        &ingestion.dataset_path,
        &ingestion.config_fingerprint,
        ingestion.max_file_bytes,
        ingestion.max_record_bytes,
        ingestion.max_records,
    )
    .into_iter()
    .next()
    {
        return Err(Phase4Error::EvidenceMetadata {
            message: format!("{code}: {message}"),
        });
    }
    if let Some(issue) = find_orphan_rows(conn)
        .map_err(Phase4Error::Store)?
        .into_iter()
        .next()
    {
        let label = issue.ingestion_id.as_deref().unwrap_or("<NULL>");
        return Err(Phase4Error::EvidenceMetadata {
            message: format!(
                "{}: {} {} row(s) reference missing ingestion '{label}'",
                issue.code, issue.count, issue.table
            ),
        });
    }
    match ingestion.status.as_str() {
        "failed" => {
            return Err(Phase4Error::IngestionNotComplete {
                message: format!("ingestion '{ingestion_id}' is failed and cannot be replayed"),
            });
        }
        "complete" | "in_progress" => {}
        other => {
            return Err(Phase4Error::EvidenceMetadata {
                message: format!("unknown ingestion status '{other}'"),
            });
        }
    }
    let expect_complete = i64::from(ingestion.status == "complete");
    if ingestion.complete != expect_complete
        || ingestion.failure_code.is_some()
        || ingestion.failure_message.is_some()
    {
        return Err(Phase4Error::EvidenceMetadata {
            message: format!("ingestion '{ingestion_id}' has inconsistent status metadata"),
        });
    }
    let initial_source_size = nonnegative(ingestion.initial_source_size, "initial_source_size")?;

    let source_identity = load_source_identity(conn, ingestion_id)?;
    let legacy = is_legacy_ingestion(conn, ingestion_id)?;
    let (verification_level, source_contract, full_source_hash) = match source_identity {
        Some(identity) => {
            if legacy {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "ingestion '{ingestion_id}' is marked as both modern and legacy"
                    ),
                });
            }
            if identity.source_contract != SOURCE_CONTRACT {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "unsupported source identity contract '{}'",
                        identity.source_contract
                    ),
                });
            }
            if identity.source_size != ingestion.initial_source_size {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "source identity size {} does not match initial_source_size {}",
                        identity.source_size, ingestion.initial_source_size
                    ),
                });
            }
            if !is_blake3_hash(&identity.full_source_hash) {
                return Err(Phase4Error::EvidenceMetadata {
                    message: "source identity full_source_hash is not a blake3 digest".to_owned(),
                });
            }
            (
                VerificationLevel::ModernSourceVerified,
                Some(identity.source_contract),
                Some(identity.full_source_hash),
            )
        }
        None => {
            if !legacy {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "modern ingestion '{ingestion_id}' has no source identity row"
                    ),
                });
            }
            if ingestion.status != "complete" {
                return Err(Phase4Error::IngestionNotComplete {
                    message: format!(
                        "legacy ingestion '{ingestion_id}' is not complete and cannot be replayed"
                    ),
                });
            }
            (VerificationLevel::LegacyMigratedInternalOnly, None, None)
        }
    };

    let mut record_stmt = conn
        .prepare(
            "SELECT record_index, line_number, payload_start, payload_len, payload_end,
                    terminator, terminator_len, next_offset, payload, payload_hash,
                    record_hash, validation_status
             FROM records WHERE ingestion_id = ?1
             ORDER BY payload_start, record_index",
        )
        .map_err(|error| db_query_error("cannot prepare records query", error))?;
    let mut empty_stmt = conn
        .prepare(
            "SELECT line_number, payload_start, terminator, terminator_len, next_offset
             FROM empty_lines WHERE ingestion_id = ?1
             ORDER BY payload_start, line_number",
        )
        .map_err(|error| db_query_error("cannot prepare empty_lines query", error))?;
    let mut record_rows = record_stmt
        .query(params![ingestion_id])
        .map_err(|error| db_query_error("cannot query records", error))?;
    let mut empty_rows = empty_stmt
        .query(params![ingestion_id])
        .map_err(|error| db_query_error("cannot query empty_lines", error))?;
    let mut next_record = next_record_row(&mut record_rows)?;
    let mut next_empty = next_empty_row(&mut empty_rows)?;

    let mut expected_offset = 0u64;
    let mut expected_line = 1u64;
    let mut expected_record_index = 0u64;
    let mut record_count = 0u64;
    let mut empty_line_count = 0u64;
    let mut previous_was_none_terminator = false;

    loop {
        let take_record = match (&next_record, &next_empty) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(record), Some(empty)) => {
                let rs = nonnegative(record.payload_start, "record payload_start")?;
                let es = nonnegative(empty.payload_start, "empty payload_start")?;
                if rs == es {
                    return Err(Phase4Error::EvidenceMetadata {
                        message: format!("duplicate frame offset {rs} in records and empty_lines"),
                    });
                }
                rs < es
            }
        };

        if take_record {
            let row = next_record.take().expect("record row exists");
            next_record = next_record_row(&mut record_rows)?;
            let record_index = nonnegative(row.record_index, "record_index")?;
            let line_number = nonnegative(row.line_number, "line_number")?;
            let payload_start = nonnegative(row.payload_start, "payload_start")?;
            let payload_len = nonnegative(row.payload_len, "payload_len")?;
            let payload_end = nonnegative(row.payload_end, "payload_end")?;
            let terminator_len = nonnegative(row.terminator_len, "terminator_len")?;
            let next_offset = nonnegative(row.next_offset, "next_offset")?;
            if previous_was_none_terminator {
                return Err(Phase4Error::EvidenceMetadata {
                    message: "a frame follows a record with NONE terminator".to_owned(),
                });
            }
            if row.validation_status != "valid" {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!("record {record_index} has non-valid validation status"),
                });
            }
            if payload_len == 0
                || row.payload.len() as u64 != payload_len
                || payload_end != payload_start.saturating_add(payload_len)
            {
                return Err(Phase4Error::EvidenceCorrupt {
                    message: format!("record {record_index} has inconsistent payload length"),
                });
            }
            let Some(terminator) = parse_terminator(&row.terminator) else {
                return Err(Phase4Error::EvidenceCorrupt {
                    message: format!("record {record_index} has unknown terminator"),
                });
            };
            if terminator_len != terminator.len() {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!("record {record_index} terminator length mismatch"),
                });
            }
            if next_offset
                != payload_end.checked_add(terminator_len).ok_or_else(|| {
                    Phase4Error::EvidenceMetadata {
                        message: format!("record {record_index} next_offset overflow"),
                    }
                })?
            {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!("record {record_index} next_offset is inconsistent"),
                });
            }
            if payload_start != expected_offset {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "record {record_index} starts at {payload_start}, expected {expected_offset}"
                    ),
                });
            }
            if line_number != expected_line {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "record {record_index} line {line_number}, expected {expected_line}"
                    ),
                });
            }
            if record_index != expected_record_index {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "record index {record_index}, expected {expected_record_index}"
                    ),
                });
            }
            let frame = EvidenceFrame {
                kind: EvidenceFrameKind::Record,
                record_index: Some(record_index),
                line_number,
                payload_start,
                payload_len,
                payload: row.payload,
                terminator,
                terminator_len,
                next_offset,
                stored_payload_hash: Some(row.payload_hash),
                stored_record_hash: Some(row.record_hash),
                validation_status: Some(row.validation_status),
            };
            on_frame(&frame)?;
            expected_offset = next_offset;
            expected_line = if terminator == Terminator::None {
                line_number
            } else {
                line_number.saturating_add(1)
            };
            expected_record_index = expected_record_index.saturating_add(1);
            record_count = record_count.saturating_add(1);
            previous_was_none_terminator = terminator == Terminator::None;
        } else {
            let row = next_empty.take().expect("empty row exists");
            next_empty = next_empty_row(&mut empty_rows)?;
            let line_number = nonnegative(row.line_number, "line_number")?;
            let payload_start = nonnegative(row.payload_start, "payload_start")?;
            let terminator_len = nonnegative(row.terminator_len, "terminator_len")?;
            let next_offset = nonnegative(row.next_offset, "next_offset")?;
            if previous_was_none_terminator {
                return Err(Phase4Error::EvidenceMetadata {
                    message: "a frame follows a record with NONE terminator".to_owned(),
                });
            }
            let Some(terminator) = parse_terminator(&row.terminator) else {
                return Err(Phase4Error::EvidenceCorrupt {
                    message: "empty line has unknown terminator".to_owned(),
                });
            };
            if terminator == Terminator::None || terminator_len != terminator.len() {
                return Err(Phase4Error::EvidenceMetadata {
                    message: "empty line terminators must be LF or CRLF".to_owned(),
                });
            }
            if next_offset
                != payload_start.checked_add(terminator_len).ok_or_else(|| {
                    Phase4Error::EvidenceMetadata {
                        message: "empty line next_offset overflow".to_owned(),
                    }
                })?
            {
                return Err(Phase4Error::EvidenceMetadata {
                    message: "empty line next_offset is inconsistent".to_owned(),
                });
            }
            if payload_start != expected_offset {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!(
                        "empty line starts at {payload_start}, expected {expected_offset}"
                    ),
                });
            }
            if line_number != expected_line {
                return Err(Phase4Error::EvidenceMetadata {
                    message: format!("empty line line {line_number}, expected {expected_line}"),
                });
            }
            let frame = EvidenceFrame {
                kind: EvidenceFrameKind::EmptyLine,
                record_index: None,
                line_number,
                payload_start,
                payload_len: 0,
                payload: Vec::new(),
                terminator,
                terminator_len,
                next_offset,
                stored_payload_hash: None,
                stored_record_hash: None,
                validation_status: None,
            };
            on_frame(&frame)?;
            expected_offset = next_offset;
            expected_line = line_number.saturating_add(1);
            empty_line_count = empty_line_count.saturating_add(1);
            previous_was_none_terminator = false;
        }
    }

    let checkpoint = load_checkpoint(conn, ingestion_id)?;
    let cp_offset = nonnegative(checkpoint.next_offset, "checkpoint next_offset")?;
    let cp_line = nonnegative(checkpoint.next_line_number, "checkpoint next_line_number")?;
    let cp_records = nonnegative(checkpoint.record_count, "checkpoint record_count")?;
    let cp_empty = nonnegative(checkpoint.empty_line_count, "checkpoint empty_line_count")?;
    if cp_records != record_count || cp_empty != empty_line_count {
        return Err(Phase4Error::EvidenceMetadata {
            message: "checkpoint counts do not match persisted frames".to_owned(),
        });
    }
    if cp_offset != expected_offset {
        return Err(Phase4Error::EvidenceMetadata {
            message: format!(
                "checkpoint offset {cp_offset} does not match evidence length {expected_offset}"
            ),
        });
    }
    if cp_line != expected_line {
        return Err(Phase4Error::EvidenceMetadata {
            message: format!("checkpoint line {cp_line} does not match expected {expected_line}"),
        });
    }
    if checkpoint.config_fingerprint != ingestion.config_fingerprint
        || checkpoint.schema_contract != STORE_SCHEMA_VERSION
        || checkpoint.hash_contract != HASH_CONTRACT
    {
        return Err(Phase4Error::CheckpointInvalid {
            message: "checkpoint contracts/configuration do not match ingestion".to_owned(),
        });
    }

    let ingestion_state = if ingestion.status == "complete" {
        if expected_offset != initial_source_size {
            return Err(Phase4Error::EvidenceMetadata {
                message: format!(
                    "complete ingestion has evidence length {expected_offset}, expected {initial_source_size}"
                ),
            });
        }
        "complete"
    } else {
        if verification_level == VerificationLevel::LegacyMigratedInternalOnly {
            return Err(Phase4Error::IngestionNotComplete {
                message: "legacy in-progress ingestion is not eligible".to_owned(),
            });
        }
        if expected_offset < initial_source_size {
            return Err(Phase4Error::IngestionNotComplete {
                message: format!(
                    "ingestion covers {expected_offset} of {initial_source_size} bytes"
                ),
            });
        }
        if expected_offset > initial_source_size {
            return Err(Phase4Error::EvidenceMetadata {
                message: "evidence length exceeds initial_source_size".to_owned(),
            });
        }
        "in_progress_at_eof"
    };

    Ok(EvidenceSummary {
        ingestion_id: ingestion.ingestion_id,
        dataset_path: ingestion.dataset_path,
        config_fingerprint: ingestion.config_fingerprint,
        ingestion_state,
        verification_level,
        source_contract,
        full_source_hash,
        initial_source_size,
        total_bytes: expected_offset,
        record_count,
        empty_line_count,
        checkpoint_prefix_hash: checkpoint.prefix_hash,
        checkpoint_last_record_hash: checkpoint.last_record_hash,
    })
}

pub(crate) fn scan_evidence_snapshot<F>(
    store_path: &Path,
    ingestion_id: &str,
    on_frame: F,
) -> Result<EvidenceSummary, Phase4Error>
where
    F: FnMut(&EvidenceFrame) -> Result<(), Phase4Error>,
{
    let conn = open_read_only_connection(store_path)?;
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| db_query_error("cannot start read snapshot", error))?;
    scan_evidence_connection(&tx, ingestion_id, on_frame)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReconstructReport {
    pub ingestion_id: String,
    pub ingestion_state: String,
    pub verification_level: VerificationLevel,
    pub source_contract: Option<String>,
    pub full_source_hash: Option<String>,
    pub output_stream_hash: String,
    pub byte_count: u64,
    pub record_count: u64,
    pub empty_line_count: u64,
}

fn write_failure(source: std::io::Error) -> Phase4Error {
    Phase4Error::Write { source }
}

pub(crate) fn verify_evidence_connection<F>(
    conn: &Connection,
    ingestion_id: &str,
    mut on_frame: F,
) -> Result<(EvidenceSummary, String), Phase4Error>
where
    F: FnMut(&EvidenceFrame) -> Result<(), Phase4Error>,
{
    let mut prefix_hasher = PrefixHasher::new();
    let mut source_hasher = SourceHasher::new();
    let mut last_record_hash: Option<String> = None;

    let summary = scan_evidence_connection(conn, ingestion_id, |frame| {
        match frame.kind {
            EvidenceFrameKind::Record => {
                let computed_payload_hash = payload_hash(&frame.payload);
                if frame.stored_payload_hash.as_deref() != Some(computed_payload_hash.as_str()) {
                    return Err(Phase4Error::EvidenceCorrupt {
                        message: format!(
                            "record {} payload hash mismatch",
                            frame.record_index.unwrap_or(0)
                        ),
                    });
                }
                let computed_record_hash = record_hash(&frame.payload, frame.terminator);
                if frame.stored_record_hash.as_deref() != Some(computed_record_hash.as_str()) {
                    return Err(Phase4Error::EvidenceCorrupt {
                        message: format!(
                            "record {} evidence hash mismatch",
                            frame.record_index.unwrap_or(0)
                        ),
                    });
                }
                let terminator_bytes = frame.terminator.as_bytes();
                prefix_hasher.update(&frame.payload);
                prefix_hasher.update(terminator_bytes);
                source_hasher.update(&frame.payload);
                source_hasher.update(terminator_bytes);
                last_record_hash = Some(computed_record_hash);
            }
            EvidenceFrameKind::EmptyLine => {
                let terminator_bytes = frame.terminator.as_bytes();
                prefix_hasher.update(terminator_bytes);
                source_hasher.update(terminator_bytes);
            }
        }
        on_frame(frame)
    })?;

    if prefix_hasher.finalize() != summary.checkpoint_prefix_hash {
        return Err(Phase4Error::CheckpointInvalid {
            message: "reconstructed evidence prefix hash does not match checkpoint".to_owned(),
        });
    }
    if last_record_hash != summary.checkpoint_last_record_hash {
        return Err(Phase4Error::CheckpointInvalid {
            message: "reconstructed last record hash does not match checkpoint".to_owned(),
        });
    }
    let reconstructed_hash = source_hasher.finalize();
    if summary.verification_level == VerificationLevel::ModernSourceVerified {
        let Some(expected) = summary.full_source_hash.as_deref() else {
            return Err(Phase4Error::EvidenceMetadata {
                message: "modern verified evidence is missing full_source_hash".to_owned(),
            });
        };
        if reconstructed_hash != expected {
            return Err(Phase4Error::EvidenceCorrupt {
                message: format!(
                    "reconstructed source hash {reconstructed_hash} does not match stored source identity {expected}"
                ),
            });
        }
    }
    Ok((summary, reconstructed_hash))
}

pub(crate) fn emit_verified_connection<W: Write>(
    conn: &Connection,
    ingestion_id: &str,
    writer: &mut W,
    summary: &EvidenceSummary,
    expected_input_hash: &str,
) -> Result<String, Phase4Error> {
    let mut emitted_hasher = SourceHasher::new();
    let mut emitted_bytes = 0u64;
    scan_evidence_connection(conn, ingestion_id, |frame| {
        if frame.kind == EvidenceFrameKind::Record {
            writer.write_all(&frame.payload).map_err(write_failure)?;
        }
        let terminator_bytes = frame.terminator.as_bytes();
        writer.write_all(terminator_bytes).map_err(write_failure)?;
        emitted_hasher.update(&frame.payload);
        emitted_hasher.update(terminator_bytes);
        emitted_bytes = emitted_bytes
            .checked_add(frame.payload.len() as u64)
            .and_then(|value| value.checked_add(terminator_bytes.len() as u64))
            .ok_or_else(|| Phase4Error::EvidenceCorrupt {
                message: "emitted byte count overflow".to_owned(),
            })?;
        Ok(())
    })?;
    writer.flush().map_err(write_failure)?;

    let emitted_hash = emitted_hasher.finalize();
    if emitted_bytes != summary.total_bytes || emitted_hash != expected_input_hash {
        return Err(Phase4Error::EvidenceCorrupt {
            message: "emitted stream does not match verified evidence".to_owned(),
        });
    }
    Ok(emitted_hash)
}

pub(crate) fn reconstruct_connection<W: Write>(
    conn: &Connection,
    ingestion_id: &str,
    writer: &mut W,
) -> Result<ReconstructReport, Phase4Error> {
    let (summary, reconstructed_hash) = verify_evidence_connection(conn, ingestion_id, |_| Ok(()))?;
    let output_stream_hash =
        emit_verified_connection(conn, ingestion_id, writer, &summary, &reconstructed_hash)?;

    Ok(ReconstructReport {
        ingestion_id: summary.ingestion_id,
        ingestion_state: summary.ingestion_state.to_owned(),
        verification_level: summary.verification_level,
        source_contract: summary.source_contract,
        full_source_hash: summary.full_source_hash,
        output_stream_hash,
        byte_count: summary.total_bytes,
        record_count: summary.record_count,
        empty_line_count: summary.empty_line_count,
    })
}

pub fn reconstruct_to_writer<W: Write>(
    store_path: &Path,
    ingestion_id: &str,
    writer: &mut W,
) -> Result<ReconstructReport, Phase4Error> {
    let conn = open_read_only_connection(store_path)?;
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| db_query_error("cannot start read snapshot", error))?;
    reconstruct_connection(&tx, ingestion_id, writer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonl::JsonlLimits;
    use crate::safe_path::DatasetRoot;
    use crate::store::Store;
    use std::fs;
    use std::path::{Path, PathBuf};
    use tempfile::tempdir;

    fn setup_store(dir: &Path, data: &[u8]) -> (Store, String, PathBuf, String) {
        let root = dir.join("root");
        fs::create_dir_all(&root).expect("root");
        fs::write(root.join("data.jsonl"), data).expect("dataset");
        let store_path = dir.join("store.db");
        let store = Store::init(&store_path).expect("init store");
        let dataset_root = DatasetRoot::open(&root).expect("dataset root");
        let mut file = dataset_root.open_file("data.jsonl").expect("dataset file");
        let size = file.metadata().expect("metadata").len();
        let outcome = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect("ingest");
        (
            store,
            outcome.ingestion_id,
            store_path,
            root.display().to_string(),
        )
    }

    #[test]
    fn ordered_frame_scan_preserves_framing_and_counts() {
        let dir = tempdir().expect("tempdir");
        let input = b"{\"a\":1}\r\n\n{ \"b\" : 2 }\n{\"c\":3}";
        let (_store, id, store_path, _) = setup_store(dir.path(), input);
        let mut frames = Vec::new();
        let summary = scan_evidence_snapshot(&store_path, &id, |frame| {
            frames.push(frame.clone());
            Ok(())
        })
        .expect("scan");
        assert_eq!(summary.ingestion_state, "complete");
        assert_eq!(
            summary.verification_level,
            VerificationLevel::ModernSourceVerified
        );
        assert_eq!(summary.total_bytes, input.len() as u64);
        assert_eq!(summary.record_count, 3);
        assert_eq!(summary.empty_line_count, 1);
        assert_eq!(frames.len(), 4);
        assert_eq!(frames[0].payload, b"{\"a\":1}");
        assert_eq!(frames[0].terminator, Terminator::CrLf);
        assert_eq!(frames[0].next_offset, 9);
        assert_eq!(frames[1].kind, EvidenceFrameKind::EmptyLine);
        assert_eq!(frames[1].line_number, 2);
        assert_eq!(frames[1].payload_start, 9);
        assert_eq!(frames[2].line_number, 3);
        assert_eq!(frames[2].payload_start, 10);
        assert_eq!(frames[3].terminator, Terminator::None);
        assert_eq!(frames[3].next_offset, input.len() as u64);
    }

    #[test]
    fn classifies_modern_legacy_partial_and_corrupt_cases() {
        let dir = tempdir().expect("tempdir");
        let (_store, id, store_path, _) = setup_store(dir.path(), b"{\"a\":1}\n");
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE ingestions SET status='in_progress', complete=0 WHERE ingestion_id=?1",
            params![id],
        )
        .expect("set in progress");
        drop(conn);
        let summary = scan_evidence_snapshot(&store_path, &id, |_| Ok(())).expect("EOF scan");
        assert_eq!(summary.ingestion_state, "in_progress_at_eof");

        let dir = tempdir().expect("tempdir");
        let root = dir.path().join("root");
        fs::create_dir_all(&root).expect("root");
        fs::write(root.join("data.jsonl"), b"{}\n123456\n").expect("partial dataset");
        let store_path = dir.path().join("store.db");
        let store = Store::init(&store_path).expect("init");
        let dataset_root = DatasetRoot::open(&root).expect("root");
        let mut file = dataset_root.open_file("data.jsonl").expect("file");
        let size = file.metadata().expect("metadata").len();
        let limits = JsonlLimits {
            max_record_bytes: 4,
            ..JsonlLimits::default()
        };
        let outcome = store
            .ingest_file(&mut file, size, "data.jsonl", limits)
            .expect("partial ingest");
        let error = scan_evidence_snapshot(&store_path, &outcome.ingestion_id, |_| Ok(()))
            .expect_err("partial rejected");
        assert_eq!(error.code(), "INGESTION_NOT_COMPLETE");

        let dir = tempdir().expect("tempdir");
        let (_store, id, store_path, _) = setup_store(dir.path(), b"{\"a\":1}\n");
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute_batch("DROP TABLE source_identities; DROP TABLE legacy_source_ingestions;")
            .expect("simulate legacy");
        drop(conn);
        Store::migrate(&store_path).expect("migrate");
        let summary = scan_evidence_snapshot(&store_path, &id, |_| Ok(())).expect("legacy");
        assert_eq!(
            summary.verification_level,
            VerificationLevel::LegacyMigratedInternalOnly
        );
        assert!(summary.full_source_hash.is_none());

        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE records SET line_number = 99 WHERE ingestion_id = ?1",
            params![id],
        )
        .expect("corrupt line");
        drop(conn);
        let error = scan_evidence_snapshot(&store_path, &id, |_| Ok(())).expect_err("corrupt");
        assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT");
    }

    #[test]
    fn read_snapshot_sees_consistent_evidence_and_read_does_not_modify_store() {
        let dir = tempdir().expect("tempdir");
        let (_store, id, store_path, _) = setup_store(dir.path(), b"{\"a\":1}\n{\"b\":2}\n");
        let before = fs::read(&store_path).expect("store bytes before");
        let scan_result = scan_evidence_snapshot(&store_path, &id, |_| Ok(()));
        assert!(scan_result.is_ok());
        let after = fs::read(&store_path).expect("store bytes after");
        assert_eq!(
            before, after,
            "read-only reconstruction scan must not modify DB"
        );

        let conn = open_read_only_connection(&store_path).expect("read-only connection");
        let tx = conn.unchecked_transaction().expect("snapshot tx");
        let _: i64 = tx
            .query_row("SELECT COUNT(*) FROM ingestions", [], |row| row.get(0))
            .expect("start read snapshot");
        let writer = Connection::open(&store_path).expect("writer sqlite");
        writer
            .execute(
                "UPDATE records SET line_number = 99 WHERE ingestion_id = ?1 AND record_index = 0",
                params![id],
            )
            .expect("concurrent tamper");
        // The snapshot transaction was started before the tamper; it must still
        // see the original consistent evidence.
        assert!(scan_evidence_connection(&tx, &id, |_| Ok(())).is_ok());
        drop(tx);
        drop(writer);
        let error = scan_evidence_snapshot(&store_path, &id, |_| Ok(()))
            .expect_err("new snapshot sees tampered evidence");
        assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT");
    }

    #[test]
    fn rejects_none_terminator_before_another_frame() {
        let dir = tempdir().expect("tempdir");
        let (_store, id, store_path, _) = setup_store(dir.path(), b"{\"a\":1}\n{\"b\":2}\n");
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE records SET terminator='NONE', terminator_len=0, next_offset=payload_end WHERE ingestion_id=?1 AND record_index=0",
            params![id],
        )
        .expect("set NONE");
        drop(conn);
        let error = scan_evidence_snapshot(&store_path, &id, |_| Ok(()))
            .expect_err("NONE before next frame must be rejected");
        assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT");
    }

    #[test]
    fn rejects_missing_ingestion_and_gaps() {
        let dir = tempdir().expect("tempdir");
        let (_store, id, store_path, _) = setup_store(dir.path(), b"{\"a\":1}\n");
        let error =
            scan_evidence_snapshot(&store_path, "ing_missing", |_| Ok(())).expect_err("missing");
        assert_eq!(error.code(), "INGESTION_NOT_FOUND");
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE records SET payload_start = 5, payload_end = payload_end + 5, next_offset = next_offset + 5 WHERE ingestion_id = ?1",
            params![id],
        )
        .expect("corrupt offset");
        drop(conn);
        let error = scan_evidence_snapshot(&store_path, &id, |_| Ok(())).expect_err("gap");
        assert_eq!(error.code(), "EVIDENCE_METADATA_INCONSISTENT");
    }
}
