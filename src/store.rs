use crate::hashing::{
    HASH_ALGORITHM, HASH_CONTRACT, PrefixHasher, SOURCE_CONTRACT, STORE_SCHEMA_VERSION,
    SourceHasher, config_fingerprint, ingestion_id, payload_hash, record_hash,
};
use crate::ingest::{
    IngestError, IngestIssue, IngestReport, IngestStatus, RecordIssueCode, interpret_payload,
};
use crate::jsonl::{Frame, FrameError, JsonlLimits, JsonlReader, RawRecord, Terminator};
use crate::validation::{
    EXIT_INGESTION_ALREADY_COMPLETE, EXIT_INGESTION_PREVIOUSLY_FAILED,
    EXIT_INTEGRITY_CHECKPOINT_INVALID, EXIT_INTEGRITY_METADATA_INCONSISTENT, EXIT_IO,
    EXIT_RESUME_CONFIG_MISMATCH, EXIT_RESUME_SOURCE_CHANGED, EXIT_STORE_CORRUPT,
    EXIT_STORE_INCOMPATIBLE_VERSION, EXIT_STORE_MIGRATION_REQUIRED, EXIT_STORE_WRITE_ERROR,
    EXIT_TOO_LARGE,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DEFAULT_BATCH_FRAMES: usize = 256;

const SCHEMA_DDL: &str = r#"
CREATE TABLE schema_meta (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    schema_version TEXT NOT NULL,
    hash_contract TEXT NOT NULL,
    hash_algorithm TEXT NOT NULL
);
INSERT INTO schema_meta(singleton, schema_version, hash_contract, hash_algorithm)
VALUES (1, 'aegis.store/v1', 'aegis.raw.v1', 'blake3-256');

CREATE TABLE ingestions (
    ingestion_id TEXT PRIMARY KEY,
    dataset_path TEXT NOT NULL UNIQUE,
    config_fingerprint TEXT NOT NULL,
    max_file_bytes INTEGER NOT NULL CHECK(max_file_bytes >= 0),
    max_record_bytes INTEGER NOT NULL CHECK(max_record_bytes >= 0),
    max_records INTEGER NOT NULL CHECK(max_records >= 0),
    initial_source_size INTEGER NOT NULL CHECK(initial_source_size >= 0),
    status TEXT NOT NULL CHECK(status IN ('in_progress', 'complete', 'failed')),
    complete INTEGER NOT NULL CHECK(complete IN (0, 1)),
    failure_code TEXT,
    failure_message TEXT,
    CHECK((status = 'complete' AND complete = 1) OR (status <> 'complete' AND complete = 0)),
    CHECK((status = 'failed' AND failure_code IS NOT NULL AND failure_message IS NOT NULL)
          OR (status <> 'failed' AND failure_code IS NULL AND failure_message IS NULL))
);

CREATE TABLE checkpoints (
    ingestion_id TEXT PRIMARY KEY REFERENCES ingestions(ingestion_id) ON DELETE CASCADE,
    next_offset INTEGER NOT NULL CHECK(next_offset >= 0),
    next_line_number INTEGER NOT NULL CHECK(next_line_number >= 1),
    record_count INTEGER NOT NULL CHECK(record_count >= 0),
    empty_line_count INTEGER NOT NULL CHECK(empty_line_count >= 0),
    prefix_hash TEXT NOT NULL,
    last_record_hash TEXT,
    config_fingerprint TEXT NOT NULL,
    schema_contract TEXT NOT NULL,
    hash_contract TEXT NOT NULL
);

CREATE TABLE records (
    ingestion_id TEXT NOT NULL REFERENCES ingestions(ingestion_id) ON DELETE CASCADE,
    record_index INTEGER NOT NULL CHECK(record_index >= 0),
    line_number INTEGER NOT NULL CHECK(line_number >= 1),
    payload_start INTEGER NOT NULL CHECK(payload_start >= 0),
    payload_len INTEGER NOT NULL CHECK(payload_len > 0),
    payload_end INTEGER NOT NULL CHECK(payload_end = payload_start + payload_len),
    terminator TEXT NOT NULL CHECK(terminator IN ('LF', 'CRLF', 'NONE')),
    terminator_len INTEGER NOT NULL CHECK(terminator_len IN (0, 1, 2)),
    next_offset INTEGER NOT NULL CHECK(next_offset = payload_end + terminator_len),
    payload BLOB NOT NULL CHECK(length(payload) = payload_len),
    payload_hash TEXT NOT NULL,
    record_hash TEXT NOT NULL,
    validation_status TEXT NOT NULL CHECK(validation_status IN ('valid', 'invalid')),
    issue_code TEXT,
    issue_message TEXT,
    PRIMARY KEY (ingestion_id, record_index),
    CHECK((terminator = 'LF' AND terminator_len = 1)
          OR (terminator = 'CRLF' AND terminator_len = 2)
          OR (terminator = 'NONE' AND terminator_len = 0)),
    CHECK((validation_status = 'valid' AND issue_code IS NULL AND issue_message IS NULL)
          OR (validation_status = 'invalid' AND issue_code IS NOT NULL AND issue_message IS NOT NULL))
);

CREATE TABLE empty_lines (
    ingestion_id TEXT NOT NULL REFERENCES ingestions(ingestion_id) ON DELETE CASCADE,
    line_number INTEGER NOT NULL CHECK(line_number >= 1),
    payload_start INTEGER NOT NULL CHECK(payload_start >= 0),
    terminator TEXT NOT NULL CHECK(terminator IN ('LF', 'CRLF')),
    terminator_len INTEGER NOT NULL CHECK(terminator_len IN (1, 2)),
    next_offset INTEGER NOT NULL CHECK(next_offset = payload_start + terminator_len),
    PRIMARY KEY (ingestion_id, line_number),
    CHECK((terminator = 'LF' AND terminator_len = 1)
          OR (terminator = 'CRLF' AND terminator_len = 2))
);

CREATE INDEX idx_records_ingestion_start ON records(ingestion_id, payload_start);
CREATE INDEX idx_empty_lines_ingestion_start ON empty_lines(ingestion_id, payload_start);

CREATE TABLE source_identities (
    ingestion_id TEXT PRIMARY KEY REFERENCES ingestions(ingestion_id) ON DELETE CASCADE,
    source_contract TEXT NOT NULL,
    full_source_hash TEXT NOT NULL,
    source_size INTEGER NOT NULL CHECK(source_size >= 0)
);

CREATE TABLE legacy_source_ingestions (
    ingestion_id TEXT PRIMARY KEY REFERENCES ingestions(ingestion_id) ON DELETE CASCADE
);
"#;

const SOURCE_IDENTITY_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS source_identities (
    ingestion_id TEXT PRIMARY KEY REFERENCES ingestions(ingestion_id) ON DELETE CASCADE,
    source_contract TEXT NOT NULL,
    full_source_hash TEXT NOT NULL,
    source_size INTEGER NOT NULL CHECK(source_size >= 0)
);

CREATE TABLE IF NOT EXISTS legacy_source_ingestions (
    ingestion_id TEXT PRIMARY KEY REFERENCES ingestions(ingestion_id) ON DELETE CASCADE
);
"#;

#[derive(Debug, Clone, Serialize)]
pub struct CheckpointView {
    pub next_offset: u64,
    pub next_line_number: u64,
    pub record_count: u64,
    pub empty_line_count: u64,
    pub prefix_hash: String,
    pub last_record_hash: Option<String>,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoreIngestOutcome {
    pub ingestion_id: String,
    pub resumed: bool,
    pub report: IngestReport,
    pub checkpoint: CheckpointView,
}

impl StoreIngestOutcome {
    pub fn exit_code(&self) -> u8 {
        self.report.exit_code()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IngestionState {
    InProgress,
    Complete,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct IngestionInspection {
    pub ingestion_id: String,
    pub dataset_path: String,
    pub config_fingerprint: String,
    pub state: IngestionState,
    pub complete: bool,
    pub initial_source_size: u64,
    pub max_file_bytes: u64,
    pub max_record_bytes: u64,
    pub max_records: u64,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub checkpoint: Option<CheckpointView>,
    pub records_valid: u64,
    pub records_invalid: u64,
    pub empty_lines: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoreInspection {
    pub schema_version: String,
    pub hash_contract: String,
    pub hash_algorithm: String,
    pub ingestions: Vec<IngestionInspection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyStatus {
    Intact,
    Corrupt,
    MetadataInconsistent,
    CheckpointInvalid,
    IncompatibleVersion,
    MigrationRequired,
    StorageAccessError,
}

impl VerifyStatus {
    fn severity(self) -> u8 {
        match self {
            Self::Intact => 0,
            Self::MetadataInconsistent => 1,
            Self::CheckpointInvalid => 2,
            Self::Corrupt => 3,
            Self::IncompatibleVersion => 4,
            Self::MigrationRequired => 5,
            Self::StorageAccessError => 6,
        }
    }

    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Intact => 0,
            Self::IncompatibleVersion => EXIT_STORE_INCOMPATIBLE_VERSION,
            Self::Corrupt => EXIT_STORE_CORRUPT,
            Self::MetadataInconsistent => EXIT_INTEGRITY_METADATA_INCONSISTENT,
            Self::CheckpointInvalid => EXIT_INTEGRITY_CHECKPOINT_INVALID,
            Self::MigrationRequired => EXIT_STORE_MIGRATION_REQUIRED,
            Self::StorageAccessError => EXIT_IO,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyIssue {
    pub code: String,
    pub message: String,
    pub ingestion_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub status: VerifyStatus,
    pub schema_version: Option<String>,
    pub hash_contract: Option<String>,
    pub ingestions_checked: u64,
    pub records_checked: u64,
    pub issues: Vec<VerifyIssue>,
}

impl VerifyReport {
    pub fn exit_code(&self) -> u8 {
        self.status.exit_code()
    }

    pub fn from_store_error(error: &StoreError) -> Self {
        let (status, schema_version, hash_contract) = match error {
            StoreError::IncompatibleVersion { .. } => (
                VerifyStatus::IncompatibleVersion,
                error.found_schema_version(),
                error.found_hash_contract(),
            ),
            StoreError::Corrupt { .. } => (VerifyStatus::Corrupt, None, None),
            StoreError::InvalidCheckpoint { .. } => (VerifyStatus::CheckpointInvalid, None, None),
            StoreError::MigrationRequired { .. } => (VerifyStatus::MigrationRequired, None, None),
            StoreError::NotInitialized { .. }
            | StoreError::Io { .. }
            | StoreError::WriteFailed { .. }
            | StoreError::ConfigMismatch { .. }
            | StoreError::SourceChanged { .. }
            | StoreError::AlreadyComplete { .. }
            | StoreError::PreviouslyFailed { .. }
            | StoreError::InvalidConfig { .. }
            | StoreError::DatasetConflict { .. }
            | StoreError::SourceIdentityUnavailable { .. }
            | StoreError::Ingest(_) => (VerifyStatus::StorageAccessError, None, None),
        };
        Self {
            status,
            schema_version,
            hash_contract,
            ingestions_checked: 0,
            records_checked: 0,
            issues: vec![VerifyIssue {
                code: error.code().to_owned(),
                message: error.to_string(),
                ingestion_id: None,
            }],
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{message}")]
    NotInitialized { message: String },
    #[error("{message}")]
    Io { message: String },
    #[error("{message}")]
    IncompatibleVersion {
        message: String,
        found_schema_version: Option<String>,
        found_hash_contract: Option<String>,
    },
    #[error("{message}")]
    Corrupt { message: String },
    #[error("{message}")]
    MigrationRequired { message: String },
    #[error("{message}")]
    InvalidCheckpoint { message: String },
    #[error("{message}")]
    SourceChanged { message: String },
    #[error("{message}")]
    ConfigMismatch { message: String },
    #[error("{message}")]
    AlreadyComplete { message: String },
    #[error("{message}")]
    PreviouslyFailed { message: String },
    #[error("{message}")]
    InvalidConfig { message: String },
    #[error("{message}")]
    WriteFailed { message: String },
    #[error("{message}")]
    DatasetConflict { message: String },
    #[error("{message}")]
    SourceIdentityUnavailable { message: String },
    #[error(transparent)]
    Ingest(#[from] IngestError),
}

impl StoreError {
    fn io(message: impl Into<String>) -> Self {
        Self::Io {
            message: message.into(),
        }
    }

    fn corrupt(message: impl Into<String>) -> Self {
        Self::Corrupt {
            message: message.into(),
        }
    }

    fn write_failed(message: impl Into<String>) -> Self {
        Self::WriteFailed {
            message: message.into(),
        }
    }

    fn invalid_checkpoint(message: impl Into<String>) -> Self {
        Self::InvalidCheckpoint {
            message: message.into(),
        }
    }

    fn source_changed(message: impl Into<String>) -> Self {
        Self::SourceChanged {
            message: message.into(),
        }
    }

    fn found_schema_version(&self) -> Option<String> {
        match self {
            Self::IncompatibleVersion {
                found_schema_version,
                ..
            } => found_schema_version.clone(),
            _ => None,
        }
    }

    fn found_hash_contract(&self) -> Option<String> {
        match self {
            Self::IncompatibleVersion {
                found_hash_contract,
                ..
            } => found_hash_contract.clone(),
            _ => None,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::NotInitialized { .. } => "STORE_NOT_INITIALIZED",
            Self::Io { .. } => "STORE_IO_ERROR",
            Self::IncompatibleVersion { .. } => "STORE_INCOMPATIBLE_VERSION",
            Self::Corrupt { .. } => "STORE_CORRUPT",
            Self::MigrationRequired { .. } => "STORE_MIGRATION_REQUIRED",
            Self::InvalidCheckpoint { .. } => "INTEGRITY_CHECKPOINT_INVALID",
            Self::SourceChanged { .. } => "RESUME_SOURCE_CHANGED",
            Self::ConfigMismatch { .. } => "INGESTION_CONFIG_MISMATCH",
            Self::AlreadyComplete { .. } => "INGESTION_ALREADY_COMPLETE",
            Self::PreviouslyFailed { .. } => "INGESTION_PREVIOUSLY_FAILED",
            Self::InvalidConfig { .. } => "STORE_CONFIG_INVALID",
            Self::WriteFailed { .. } => "STORE_WRITE_ERROR",
            Self::DatasetConflict { .. } => "STORE_DATASET_CONFLICT",
            Self::SourceIdentityUnavailable { .. } => "SOURCE_IDENTITY_UNAVAILABLE",
            Self::Ingest(error) => error.code(),
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::NotInitialized { .. } | Self::Io { .. } => EXIT_IO,
            Self::IncompatibleVersion { .. } => EXIT_STORE_INCOMPATIBLE_VERSION,
            Self::Corrupt { .. } => EXIT_STORE_CORRUPT,
            Self::MigrationRequired { .. } => EXIT_STORE_MIGRATION_REQUIRED,
            Self::InvalidCheckpoint { .. } => EXIT_INTEGRITY_CHECKPOINT_INVALID,
            Self::SourceChanged { .. } => EXIT_RESUME_SOURCE_CHANGED,
            Self::ConfigMismatch { .. } => EXIT_RESUME_CONFIG_MISMATCH,
            Self::AlreadyComplete { .. } => EXIT_INGESTION_ALREADY_COMPLETE,
            Self::PreviouslyFailed { .. } => EXIT_INGESTION_PREVIOUSLY_FAILED,
            Self::InvalidConfig { .. } => EXIT_TOO_LARGE,
            Self::WriteFailed { .. } => EXIT_STORE_WRITE_ERROR,
            Self::DatasetConflict { .. } => EXIT_IO,
            Self::SourceIdentityUnavailable { .. } => EXIT_RESUME_SOURCE_CHANGED,
            Self::Ingest(error) => error.exit_code(),
        }
    }
}

#[derive(Debug, Clone)]
struct SchemaMeta {
    schema_version: String,
    hash_contract: String,
    hash_algorithm: String,
}

#[derive(Debug, Clone)]
struct IngestionRow {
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
struct SourceIdentityRow {
    source_contract: String,
    full_source_hash: String,
    source_size: i64,
}

#[derive(Debug, Clone)]
struct CheckpointRow {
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

#[derive(Debug)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn init(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        let existed = path.exists();
        let mut conn = if existed {
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .map_err(|error| StoreError::io(format!("cannot open store: {error}")))?
        } else {
            Connection::open(path)
                .map_err(|error| StoreError::io(format!("cannot create store: {error}")))?
        };
        apply_pragmas(&conn)?;
        if existed {
            load_meta(&conn)?;
            return Ok(Self {
                path: path.to_path_buf(),
            });
        }
        let tx = conn.transaction().map_err(|error| {
            StoreError::write_failed(format!("cannot start schema transaction: {error}"))
        })?;
        tx.execute_batch(SCHEMA_DDL).map_err(|error| {
            StoreError::write_failed(format!("cannot create store schema: {error}"))
        })?;
        tx.commit().map_err(|error| {
            StoreError::write_failed(format!("cannot commit store schema: {error}"))
        })?;
        load_meta(&conn)?;
        Ok(Self {
            path: path.to_path_buf(),
        })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(StoreError::NotInitialized {
                message: format!("store does not exist: {}", path.display()),
            });
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|error| StoreError::io(format!("cannot open store: {error}")))?;
        apply_pragmas(&conn)?;
        load_meta(&conn)?;
        Ok(Self {
            path: path.to_path_buf(),
        })
    }

    /// Explicitly migrates an existing legacy store to the current source
    /// identity schema. This is the only operation that adds migration tables;
    /// `open`, `verify` and `inspect` never migrate implicitly.
    pub fn migrate(path: impl AsRef<Path>) -> Result<(), StoreError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(StoreError::NotInitialized {
                message: format!("store does not exist: {}", path.display()),
            });
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|error| StoreError::io(format!("cannot open store: {error}")))?;
        apply_pragmas(&conn)?;
        migrate_source_identity_schema(&conn)?;
        load_meta(&conn)?;
        Ok(())
    }

    fn open_connection(&self) -> Result<Connection, StoreError> {
        if !self.path.exists() {
            return Err(StoreError::NotInitialized {
                message: "store file no longer exists".to_owned(),
            });
        }
        let conn = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|error| StoreError::io(format!("cannot open store: {error}")))?;
        apply_pragmas(&conn)?;
        load_meta(&conn)?;
        Ok(conn)
    }

    pub fn ingest_file(
        &self,
        file: &mut File,
        initial_source_size: u64,
        dataset_path: &str,
        limits: JsonlLimits,
    ) -> Result<StoreIngestOutcome, StoreError> {
        self.ingest_file_inner(
            file,
            initial_source_size,
            dataset_path,
            limits,
            DEFAULT_BATCH_FRAMES,
            |_| Ok(()),
        )
    }

    fn ingest_file_inner<F>(
        &self,
        file: &mut File,
        initial_source_size: u64,
        dataset_path: &str,
        limits: JsonlLimits,
        batch_frames: usize,
        mut after_commit: F,
    ) -> Result<StoreIngestOutcome, StoreError>
    where
        F: FnMut(u64) -> Result<(), StoreError>,
    {
        let dataset_path = canonical_dataset_path(dataset_path)?;
        let mut conn = self.open_connection()?;
        let meta = load_meta(&conn)?;
        let config = config_fingerprint(&limits);
        let ingestion_id = ingestion_id(&dataset_path, &config);
        let max_file_bytes = to_i64(limits.max_file_bytes, "max_file_bytes")?;
        let max_record_bytes = to_i64(limits.max_record_bytes, "max_record_bytes")?;
        let max_records = to_i64(limits.max_records, "max_records")?;
        let initial_size = to_i64(initial_source_size, "initial_source_size")?;

        let existing = get_ingestion_by_path(&conn, &dataset_path)?;
        let (resumed, state) = match existing {
            Some(row) => {
                if row.config_fingerprint != config {
                    return Err(StoreError::ConfigMismatch {
                        message: format!(
                            "dataset '{dataset_path}' was ingested with a different configuration"
                        ),
                    });
                }
                match row.status.as_str() {
                    "complete" => {
                        return Err(StoreError::AlreadyComplete {
                            message: format!(
                                "dataset '{dataset_path}' already has a complete ingestion {}",
                                row.ingestion_id
                            ),
                        });
                    }
                    "failed" => {
                        return Err(StoreError::PreviouslyFailed {
                            message: format!(
                                "dataset '{dataset_path}' has a failed ingestion {} and is not resumable",
                                row.ingestion_id
                            ),
                        });
                    }
                    "in_progress" => {
                        let mut accumulator = VerifyAccumulator::new();
                        verify_ingestion(&conn, &meta, &row, &mut accumulator)?;
                        if accumulator.status != VerifyStatus::Intact {
                            let detail = accumulator
                                .issues
                                .iter()
                                .take(4)
                                .map(|issue| format!("{}: {}", issue.code, issue.message))
                                .collect::<Vec<_>>()
                                .join("; ");
                            return Err(if accumulator.status == VerifyStatus::Corrupt {
                                StoreError::corrupt(format!(
                                    "stored evidence is corrupt before resume: {detail}"
                                ))
                            } else {
                                StoreError::invalid_checkpoint(format!(
                                    "stored checkpoint is inconsistent before resume: {detail}"
                                ))
                            });
                        }
                    }
                    other => {
                        return Err(StoreError::corrupt(format!(
                            "unknown ingestion status '{other}'"
                        )));
                    }
                }
                if row.initial_source_size != initial_size {
                    return Err(StoreError::source_changed(format!(
                        "source size changed for dataset '{dataset_path}': expected {}, found {initial_size}",
                        row.initial_source_size
                    )));
                }
                let checkpoint = read_checkpoint(&conn, &row.ingestion_id)?
                    .ok_or_else(|| StoreError::invalid_checkpoint("checkpoint is missing"))?;
                validate_checkpoint_on_resume(&conn, &row, &checkpoint, limits)?;
                let next_offset = u64::try_from(checkpoint.next_offset)
                    .map_err(|_| StoreError::invalid_checkpoint("negative checkpoint offset"))?;
                let next_line_number = u64::try_from(checkpoint.next_line_number)
                    .map_err(|_| StoreError::invalid_checkpoint("negative checkpoint line"))?;
                let record_count = u64::try_from(checkpoint.record_count).map_err(|_| {
                    StoreError::invalid_checkpoint("negative checkpoint record count")
                })?;
                let empty_line_count =
                    u64::try_from(checkpoint.empty_line_count).map_err(|_| {
                        StoreError::invalid_checkpoint("negative checkpoint empty count")
                    })?;

                let source_identity = match read_source_identity(&conn, &row.ingestion_id)? {
                    Some(identity) => identity,
                    None if is_legacy_ingestion(&conn, &row.ingestion_id)? => {
                        return Err(StoreError::SourceIdentityUnavailable {
                            message: format!(
                                "legacy ingestion {} has no stored full source identity and cannot be resumed safely",
                                row.ingestion_id
                            ),
                        });
                    }
                    None => {
                        return Err(StoreError::corrupt(
                            "source identity is missing for in-progress ingestion",
                        ));
                    }
                };
                if source_identity.source_contract != SOURCE_CONTRACT {
                    return Err(StoreError::InvalidConfig {
                        message: format!(
                            "unsupported source identity contract '{}'",
                            source_identity.source_contract
                        ),
                    });
                }
                if source_identity.source_size != row.initial_source_size {
                    return Err(StoreError::corrupt(
                        "source identity size does not match ingestion source size",
                    ));
                }
                let scan = verify_source_identity(
                    file,
                    u64::try_from(row.initial_source_size).map_err(|_| {
                        StoreError::source_changed("ingestion has a negative initial source size")
                    })?,
                    next_offset,
                    &checkpoint.prefix_hash,
                    &source_identity.full_source_hash,
                )?;
                let (valid, invalid) = count_records_by_status(&conn, &row.ingestion_id)?;
                let mut report = IngestReport::new();
                report.records_found = record_count;
                report.records_valid = valid;
                report.records_invalid = invalid;
                report.empty_lines = empty_line_count;
                report.bytes_processed = next_offset;
                let state = IngestState {
                    ingestion_id: row.ingestion_id.clone(),
                    config_fingerprint: config.clone(),
                    limits,
                    next_offset,
                    next_line_number,
                    record_count,
                    empty_line_count,
                    prefix_hasher: scan.prefix_hasher,
                    source_hasher: scan.processed_source_hasher,
                    full_source_hash: source_identity.full_source_hash.clone(),
                    last_record_hash: checkpoint.last_record_hash.clone(),
                    report,
                };
                (true, state)
            }
            None => {
                let full_source_hash = hash_new_source(
                    file,
                    u64::try_from(initial_size).map_err(|_| {
                        StoreError::source_changed("initial source size is negative")
                    })?,
                )?;
                let state = IngestState {
                    ingestion_id: ingestion_id.clone(),
                    config_fingerprint: config.clone(),
                    limits,
                    next_offset: 0,
                    next_line_number: 1,
                    record_count: 0,
                    empty_line_count: 0,
                    prefix_hasher: PrefixHasher::new(),
                    source_hasher: SourceHasher::new(),
                    full_source_hash: full_source_hash.clone(),
                    last_record_hash: None,
                    report: IngestReport::new(),
                };
                let tx = conn.transaction().map_err(|error| {
                    StoreError::write_failed(format!("cannot start ingestion transaction: {error}"))
                })?;
                tx.execute(
                    "INSERT INTO ingestions(
                        ingestion_id, dataset_path, config_fingerprint,
                        max_file_bytes, max_record_bytes, max_records,
                        initial_source_size, status, complete, failure_code, failure_message
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'in_progress', 0, NULL, NULL)",
                    params![
                        ingestion_id,
                        &dataset_path,
                        config,
                        max_file_bytes,
                        max_record_bytes,
                        max_records,
                        initial_size
                    ],
                )
                .map_err(|error| {
                    StoreError::write_failed(format!("cannot insert ingestion: {error}"))
                })?;
                tx.execute(
                    "INSERT INTO checkpoints(
                        ingestion_id, next_offset, next_line_number, record_count,
                        empty_line_count, prefix_hash, last_record_hash,
                        config_fingerprint, schema_contract, hash_contract
                     ) VALUES (?1, 0, 1, 0, 0, ?2, NULL, ?3, ?4, ?5)",
                    params![
                        ingestion_id,
                        PrefixHasher::new().finalize(),
                        config,
                        STORE_SCHEMA_VERSION,
                        HASH_CONTRACT
                    ],
                )
                .map_err(|error| {
                    StoreError::write_failed(format!("cannot insert initial checkpoint: {error}"))
                })?;
                tx.execute(
                    "INSERT INTO source_identities(
                        ingestion_id, source_contract, full_source_hash, source_size
                     ) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        ingestion_id,
                        SOURCE_CONTRACT,
                        full_source_hash,
                        initial_size
                    ],
                )
                .map_err(|error| {
                    StoreError::write_failed(format!("cannot insert source identity: {error}"))
                })?;
                tx.commit().map_err(|error| {
                    StoreError::write_failed(format!("cannot commit initial ingestion: {error}"))
                })?;
                file.seek(SeekFrom::Start(0))
                    .map_err(|error| StoreError::io(format!("cannot seek source file: {error}")))?;
                (false, state)
            }
        };

        let mut state = state;
        let effective_batch = batch_frames.max(1);
        let source_probe = file
            .try_clone()
            .map_err(|error| StoreError::io(format!("cannot clone source descriptor: {error}")))?;
        let expected_source_metadata = SourceMetadata::from_file(&source_probe)?;
        let mut reader = JsonlReader::with_start(
            file,
            state.limits,
            state.next_offset,
            state.next_line_number,
            state.record_count,
        );
        let mut completed = false;
        loop {
            let outcome = process_batch(
                &mut conn,
                &mut state,
                &mut reader,
                effective_batch,
                &source_probe,
                &expected_source_metadata,
            )?;
            let committed_offset = state.next_offset;
            match outcome {
                BatchOutcome::Continue => {
                    after_commit(committed_offset)?;
                }
                BatchOutcome::Completed => {
                    after_commit(committed_offset)?;
                    completed = true;
                    break;
                }
                BatchOutcome::StoppedRecordProblem | BatchOutcome::StoppedTooLarge => {
                    after_commit(committed_offset)?;
                    break;
                }
                BatchOutcome::Fatal(error) => {
                    after_commit(committed_offset)?;
                    return Err(StoreError::Ingest(error));
                }
            }
        }

        let checkpoint = CheckpointView {
            next_offset: state.next_offset,
            next_line_number: state.next_line_number,
            record_count: state.record_count,
            empty_line_count: state.empty_line_count,
            prefix_hash: state.prefix_hasher.finalize(),
            last_record_hash: state.last_record_hash,
            complete: completed,
        };
        Ok(StoreIngestOutcome {
            ingestion_id: state.ingestion_id,
            resumed,
            report: state.report,
            checkpoint,
        })
    }

    pub fn inspect(&self) -> Result<StoreInspection, StoreError> {
        let conn = self.open_connection()?;
        let meta = load_meta(&conn)?;
        let mut stmt = conn
            .prepare(
                "SELECT ingestion_id, dataset_path, config_fingerprint,
                        max_file_bytes, max_record_bytes, max_records,
                        initial_source_size, status, complete, failure_code, failure_message
                 FROM ingestions ORDER BY dataset_path, ingestion_id",
            )
            .map_err(|error| StoreError::corrupt(format!("cannot query ingestions: {error}")))?;
        let rows = stmt
            .query_map([], map_ingestion_row)
            .map_err(|error| StoreError::corrupt(format!("cannot query ingestions: {error}")))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| StoreError::corrupt(format!("cannot read ingestion row: {error}")))?;
        let mut ingestions = Vec::with_capacity(rows.len());
        for row in rows {
            let checkpoint = read_checkpoint(&conn, &row.ingestion_id)?
                .map(|cp| checkpoint_view(&cp, row.complete == 1));
            let (valid, invalid) = count_records_by_status(&conn, &row.ingestion_id)?;
            let empty_lines = count_empty_lines(&conn, &row.ingestion_id)?;
            ingestions.push(IngestionInspection {
                ingestion_id: row.ingestion_id,
                dataset_path: row.dataset_path,
                config_fingerprint: row.config_fingerprint,
                state: parse_ingestion_state(&row.status)?,
                complete: row.complete == 1,
                initial_source_size: row.initial_source_size as u64,
                max_file_bytes: row.max_file_bytes as u64,
                max_record_bytes: row.max_record_bytes as u64,
                max_records: row.max_records as u64,
                failure_code: row.failure_code,
                failure_message: row.failure_message,
                checkpoint,
                records_valid: valid,
                records_invalid: invalid,
                empty_lines,
            });
        }
        Ok(StoreInspection {
            schema_version: meta.schema_version,
            hash_contract: meta.hash_contract,
            hash_algorithm: meta.hash_algorithm,
            ingestions,
        })
    }

    pub fn verify(&self) -> Result<VerifyReport, StoreError> {
        let conn = self.open_connection()?;
        let meta = load_meta(&conn)?;
        let mut stmt = conn
            .prepare(
                "SELECT ingestion_id, dataset_path, config_fingerprint,
                        max_file_bytes, max_record_bytes, max_records,
                        initial_source_size, status, complete, failure_code, failure_message
                 FROM ingestions ORDER BY ingestion_id",
            )
            .map_err(|error| StoreError::corrupt(format!("cannot query ingestions: {error}")))?;
        let ingestions = stmt
            .query_map([], map_ingestion_row)
            .map_err(|error| StoreError::corrupt(format!("cannot query ingestions: {error}")))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| StoreError::corrupt(format!("cannot read ingestion row: {error}")))?;

        let mut accumulator = VerifyAccumulator::new();
        verify_orphans(&conn, &mut accumulator)?;
        let mut records_checked = 0u64;
        for ingestion in &ingestions {
            let count = verify_ingestion(&conn, &meta, ingestion, &mut accumulator)?;
            records_checked = records_checked.saturating_add(count);
        }
        Ok(VerifyReport {
            status: accumulator.status,
            schema_version: Some(meta.schema_version),
            hash_contract: Some(meta.hash_contract),
            ingestions_checked: ingestions.len() as u64,
            records_checked,
            issues: accumulator.issues,
        })
    }
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, StoreError> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![name],
            |row| row.get(0),
        )
        .map_err(|error| StoreError::corrupt(format!("cannot inspect store tables: {error}")))?;
    Ok(count == 1)
}

fn migrate_source_identity_schema(conn: &Connection) -> Result<(), StoreError> {
    let _ = read_schema_header(conn)?;
    validate_schema_structure(conn, false)?;
    let has_source = table_exists(conn, "source_identities")?;
    let has_legacy = table_exists(conn, "legacy_source_ingestions")?;
    match (has_source, has_legacy) {
        (true, true) => Ok(()),
        (false, false) => {
            let tx = conn.unchecked_transaction().map_err(|error| {
                StoreError::write_failed(format!("cannot start source identity migration: {error}"))
            })?;
            tx.execute_batch(SOURCE_IDENTITY_DDL).map_err(|error| {
                StoreError::write_failed(format!(
                    "cannot create source identity schema during migration: {error}"
                ))
            })?;
            tx.execute(
                "INSERT OR IGNORE INTO legacy_source_ingestions(ingestion_id)
                 SELECT ingestion_id FROM ingestions",
                [],
            )
            .map_err(|error| {
                StoreError::write_failed(format!("cannot record legacy ingestions: {error}"))
            })?;
            tx.commit().map_err(|error| {
                StoreError::write_failed(format!(
                    "cannot commit source identity migration: {error}"
                ))
            })?;
            Ok(())
        }
        _ => Err(StoreError::corrupt(
            "incomplete source identity migration state",
        )),
    }
}

fn apply_pragmas(conn: &Connection) -> Result<(), StoreError> {
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| StoreError::io(format!("cannot set busy timeout: {error}")))?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;",
    )
    .map_err(|error| {
        if matches!(
            &error,
            rusqlite::Error::SqliteFailure(code, _)
                if code.code == rusqlite::ErrorCode::NotADatabase
        ) {
            StoreError::corrupt(format!("SQLite file is not a valid store: {error}"))
        } else {
            StoreError::io(format!("cannot configure SQLite store: {error}"))
        }
    })
}

fn read_schema_header(conn: &Connection) -> Result<SchemaMeta, StoreError> {
    let has_schema_meta: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'schema_meta'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| StoreError::corrupt(format!("cannot inspect store schema: {error}")))?;
    if has_schema_meta.is_none() {
        return Err(StoreError::corrupt(
            "not an AEGISRANGE store: schema_meta is missing",
        ));
    }
    let meta: Option<SchemaMeta> = conn
        .query_row(
            "SELECT schema_version, hash_contract, hash_algorithm
             FROM schema_meta WHERE singleton = 1",
            [],
            |row| {
                Ok(SchemaMeta {
                    schema_version: row.get(0)?,
                    hash_contract: row.get(1)?,
                    hash_algorithm: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|error| StoreError::corrupt(format!("cannot read store metadata: {error}")))?;
    let Some(meta) = meta else {
        return Err(StoreError::corrupt("store metadata row is missing"));
    };
    if meta.schema_version != STORE_SCHEMA_VERSION
        || meta.hash_contract != HASH_CONTRACT
        || meta.hash_algorithm != HASH_ALGORITHM
    {
        return Err(StoreError::IncompatibleVersion {
            message: format!(
                "unsupported store contract: schema={}, hash_contract={}, hash_algorithm={}",
                meta.schema_version, meta.hash_contract, meta.hash_algorithm
            ),
            found_schema_version: Some(meta.schema_version),
            found_hash_contract: Some(meta.hash_contract),
        });
    }
    Ok(meta)
}

#[allow(dead_code)]
pub(crate) fn open_read_only_connection(path: &Path) -> Result<Connection, StoreError> {
    if !path.exists() {
        return Err(StoreError::NotInitialized {
            message: format!("store does not exist: {}", path.display()),
        });
    }
    // Reject directories, FIFOs and device nodes before SQLite opens the path;
    // opening a FIFO can block indefinitely. Symlinks to regular files remain
    // allowed for read-only compatibility.
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(StoreError::Io {
                message: format!("store path is not a regular file: {}", path.display()),
            });
        }
        Err(error) => {
            return Err(StoreError::Io {
                message: format!("cannot inspect store path '{}': {error}", path.display()),
            });
        }
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| StoreError::io(format!("cannot open store read-only: {error}")))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| StoreError::io(format!("cannot set busy timeout: {error}")))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|error| StoreError::io(format!("cannot configure read-only store: {error}")))?;
    load_meta(&conn)?;
    Ok(conn)
}

fn encode_sqlite_uri_path(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let mut encoded = String::from("file:");
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut encoded, "%{byte:02X}");
        }
    }
    encoded.push_str("?mode=ro&immutable=1");
    Some(encoded)
}

/// Read-only connection for clean, quiescent capture stores. Refuses stores
/// with any existing SQLite WAL/SHM/journal sidecar before opening so the
/// immutable read cannot ignore committed WAL state or mutate sidecars.
pub(crate) fn open_read_only_capture_connection(path: &Path) -> Result<Connection, StoreError> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(StoreError::Io {
                message: format!("store path is not a regular file: {}", path.display()),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(StoreError::NotInitialized {
                message: format!("store does not exist: {}", path.display()),
            });
        }
        Err(error) => {
            return Err(StoreError::Io {
                message: format!("cannot inspect store path '{}': {error}", path.display()),
            });
        }
    }
    let resolved = std::fs::canonicalize(path).map_err(|error| StoreError::Io {
        message: format!(
            "cannot resolve capture store path '{}': {error}",
            path.display()
        ),
    })?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = resolved.as_os_str().to_os_string();
        sidecar.push(suffix);
        let sidecar = PathBuf::from(sidecar);
        match std::fs::metadata(&sidecar) {
            Ok(_) => {
                return Err(StoreError::Io {
                    message: format!(
                        "capture store has an active SQLite sidecar; close/checkpoint the store before capture comparison: {}",
                        sidecar.display()
                    ),
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(StoreError::Io {
                    message: format!(
                        "cannot inspect SQLite sidecar '{}': {error}",
                        sidecar.display()
                    ),
                });
            }
        }
    }
    let Some(uri) = encode_sqlite_uri_path(&resolved) else {
        return Err(StoreError::Io {
            message: "capture store path is not valid UTF-8 for immutable SQLite URI".to_owned(),
        });
    };
    let conn = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| StoreError::io(format!("cannot open immutable store snapshot: {error}")))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| StoreError::io(format!("cannot set busy timeout: {error}")))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|error| StoreError::io(format!("cannot configure read-only store: {error}")))?;
    load_meta(&conn)?;
    Ok(conn)
}

fn load_meta(conn: &Connection) -> Result<SchemaMeta, StoreError> {
    let meta = read_schema_header(conn)?;
    validate_schema_structure(conn, false)?;
    let has_source = table_exists(conn, "source_identities")?;
    let has_legacy = table_exists(conn, "legacy_source_ingestions")?;
    match (has_source, has_legacy) {
        (true, true) => {
            validate_schema_structure(conn, true)?;
            Ok(meta)
        }
        (false, false) => Err(StoreError::MigrationRequired {
            message:
                "legacy store schema requires explicit migration; run `aegis store migrate <STORE>`"
                    .to_owned(),
        }),
        _ => Err(StoreError::corrupt(
            "incomplete source identity migration state",
        )),
    }
}

fn expected_schema_statement(kind: &str, name: &str) -> Option<String> {
    SCHEMA_DDL.split(';').find_map(|statement| {
        let normalized = normalize_sql(statement);
        let prefix = format!("CREATE {kind} {name} ");
        normalized
            .starts_with(&prefix)
            .then_some(normalized)
            .filter(|value| kind.eq_ignore_ascii_case("index") || value.contains(" ("))
    })
}

fn validate_schema_structure(
    conn: &Connection,
    include_source_tables: bool,
) -> Result<(), StoreError> {
    const BASE_TABLES: [&str; 5] = [
        "schema_meta",
        "ingestions",
        "checkpoints",
        "records",
        "empty_lines",
    ];
    const SOURCE_TABLES: [&str; 2] = ["source_identities", "legacy_source_ingestions"];
    const EXPLICIT_INDEXES: [(&str, &str); 2] = [
        ("idx_records_ingestion_start", "records"),
        ("idx_empty_lines_ingestion_start", "empty_lines"),
    ];
    const AUTO_INDEXES: [(&str, &str); 7] = [
        ("sqlite_autoindex_ingestions_1", "ingestions"),
        ("sqlite_autoindex_ingestions_2", "ingestions"),
        ("sqlite_autoindex_checkpoints_1", "checkpoints"),
        ("sqlite_autoindex_records_1", "records"),
        ("sqlite_autoindex_empty_lines_1", "empty_lines"),
        ("sqlite_autoindex_source_identities_1", "source_identities"),
        (
            "sqlite_autoindex_legacy_source_ingestions_1",
            "legacy_source_ingestions",
        ),
    ];

    let mut required_tables: Vec<&str> = BASE_TABLES.to_vec();
    let mut allowed_tables: Vec<&str> = BASE_TABLES.to_vec();
    allowed_tables.extend_from_slice(&SOURCE_TABLES);
    if include_source_tables {
        required_tables.extend_from_slice(&SOURCE_TABLES);
    }
    let mut allowed_indexes: Vec<(&str, &str)> = EXPLICIT_INDEXES.to_vec();
    allowed_indexes.extend_from_slice(&AUTO_INDEXES);
    let mut required_indexes: Vec<(&str, &str)> = EXPLICIT_INDEXES.to_vec();
    required_indexes.extend(
        AUTO_INDEXES
            .iter()
            .copied()
            .filter(|(_, table)| include_source_tables || !SOURCE_TABLES.contains(table)),
    );

    let mut stmt = conn
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
        .map_err(|error| {
            StoreError::corrupt(format!("cannot inspect store schema objects: {error}"))
        })?;
    let objects = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|error| {
            StoreError::corrupt(format!("cannot inspect store schema objects: {error}"))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| {
            StoreError::corrupt(format!("cannot read store schema objects: {error}"))
        })?;

    let mut seen_tables = Vec::new();
    let mut seen_indexes = Vec::new();
    for (object_type, name, table_name, sql) in &objects {
        match object_type.as_str() {
            "table" => {
                if !allowed_tables.contains(&name.as_str()) {
                    return Err(StoreError::corrupt(format!(
                        "store schema contains unexpected table '{name}'"
                    )));
                }
                if table_name != name {
                    return Err(StoreError::corrupt(format!(
                        "store schema table '{name}' has unexpected tbl_name '{table_name}'"
                    )));
                }
                let expected = expected_schema_statement("TABLE", name).ok_or_else(|| {
                    StoreError::corrupt(format!("expected schema table '{name}' is unavailable"))
                })?;
                let Some(sql) = sql else {
                    return Err(StoreError::corrupt(format!(
                        "store schema table '{name}' has no DDL"
                    )));
                };
                if normalize_sql(sql) != expected {
                    return Err(StoreError::corrupt(format!(
                        "store schema table '{name}' does not match aegis.store/v1 DDL"
                    )));
                }
                seen_tables.push(name.as_str());
            }
            "index" => {
                let expected = allowed_indexes
                    .iter()
                    .find(|(index, _)| *index == name)
                    .copied()
                    .ok_or_else(|| {
                        StoreError::corrupt(format!(
                            "store schema contains unexpected index '{name}'"
                        ))
                    })?;
                if table_name != expected.1 {
                    return Err(StoreError::corrupt(format!(
                        "store schema index '{name}' targets unexpected table '{table_name}'"
                    )));
                }
                if name.starts_with("sqlite_autoindex_") {
                    if sql.is_some() {
                        return Err(StoreError::corrupt(format!(
                            "store schema autoindex '{name}' has unexpected DDL"
                        )));
                    }
                } else {
                    let expected_ddl =
                        expected_schema_statement("INDEX", name).ok_or_else(|| {
                            StoreError::corrupt(format!(
                                "expected schema index '{name}' is unavailable"
                            ))
                        })?;
                    let Some(sql) = sql else {
                        return Err(StoreError::corrupt(format!(
                            "store schema index '{name}' has no DDL"
                        )));
                    };
                    if normalize_sql(sql) != expected_ddl {
                        return Err(StoreError::corrupt(format!(
                            "store schema index '{name}' does not match aegis.store/v1 DDL"
                        )));
                    }
                }
                seen_indexes.push(name.as_str());
            }
            other => {
                return Err(StoreError::corrupt(format!(
                    "store schema contains unsupported object type '{other}' ('{name}')"
                )));
            }
        }
    }
    seen_tables.sort_unstable();
    required_tables.sort_unstable();
    if required_tables
        .iter()
        .any(|table| !seen_tables.contains(table))
    {
        return Err(StoreError::corrupt(
            "store schema tables do not contain all required aegis.store/v1 tables",
        ));
    }
    seen_indexes.sort_unstable();
    let mut required_index_names: Vec<&str> =
        required_indexes.iter().map(|(index, _)| *index).collect();
    required_index_names.sort_unstable();
    if required_index_names
        .iter()
        .any(|index| !seen_indexes.contains(index))
    {
        return Err(StoreError::corrupt(
            "store schema indexes do not contain all required aegis.store/v1 indexes",
        ));
    }
    Ok(())
}

fn normalize_sql(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn map_ingestion_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<IngestionRow> {
    Ok(IngestionRow {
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
}

fn get_ingestion_by_path(
    conn: &Connection,
    dataset_path: &str,
) -> Result<Option<IngestionRow>, StoreError> {
    conn.query_row(
        "SELECT ingestion_id, dataset_path, config_fingerprint,
                max_file_bytes, max_record_bytes, max_records,
                initial_source_size, status, complete, failure_code, failure_message
         FROM ingestions WHERE dataset_path = ?1",
        params![dataset_path],
        map_ingestion_row,
    )
    .optional()
    .map_err(|error| StoreError::corrupt(format!("cannot query ingestion: {error}")))
}

fn read_checkpoint(
    conn: &Connection,
    ingestion_id: &str,
) -> Result<Option<CheckpointRow>, StoreError> {
    conn.query_row(
        "SELECT next_offset, next_line_number, record_count, empty_line_count,
                prefix_hash, last_record_hash, config_fingerprint, schema_contract, hash_contract
         FROM checkpoints WHERE ingestion_id = ?1",
        params![ingestion_id],
        |row| {
            Ok(CheckpointRow {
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
    .map_err(|error| StoreError::corrupt(format!("cannot read checkpoint: {error}")))
}

fn read_source_identity(
    conn: &Connection,
    ingestion_id: &str,
) -> Result<Option<SourceIdentityRow>, StoreError> {
    conn.query_row(
        "SELECT source_contract, full_source_hash, source_size
         FROM source_identities WHERE ingestion_id = ?1",
        params![ingestion_id],
        |row| {
            Ok(SourceIdentityRow {
                source_contract: row.get(0)?,
                full_source_hash: row.get(1)?,
                source_size: row.get(2)?,
            })
        },
    )
    .optional()
    .map_err(|error| StoreError::corrupt(format!("cannot read source identity: {error}")))
}

fn is_legacy_ingestion(conn: &Connection, ingestion_id: &str) -> Result<bool, StoreError> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM legacy_source_ingestions WHERE ingestion_id = ?1",
            params![ingestion_id],
            |row| row.get(0),
        )
        .map_err(|error| StoreError::corrupt(format!("cannot read legacy ingestions: {error}")))?;
    Ok(count == 1)
}

fn is_prefixed_blake3_hash(value: &str) -> bool {
    value.len() == "blake3:".len() + 64
        && value.starts_with("blake3:")
        && value["blake3:".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn checkpoint_view(cp: &CheckpointRow, complete: bool) -> CheckpointView {
    CheckpointView {
        next_offset: cp.next_offset as u64,
        next_line_number: cp.next_line_number as u64,
        record_count: cp.record_count as u64,
        empty_line_count: cp.empty_line_count as u64,
        prefix_hash: cp.prefix_hash.clone(),
        last_record_hash: cp.last_record_hash.clone(),
        complete,
    }
}

fn parse_ingestion_state(status: &str) -> Result<IngestionState, StoreError> {
    match status {
        "in_progress" => Ok(IngestionState::InProgress),
        "complete" => Ok(IngestionState::Complete),
        "failed" => Ok(IngestionState::Failed),
        other => Err(StoreError::corrupt(format!(
            "unknown ingestion status '{other}'"
        ))),
    }
}

fn count_records_by_status(
    conn: &Connection,
    ingestion_id: &str,
) -> Result<(u64, u64), StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT
                COALESCE(SUM(CASE WHEN validation_status = 'valid' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN validation_status = 'invalid' THEN 1 ELSE 0 END), 0)
             FROM records WHERE ingestion_id = ?1",
        )
        .map_err(|error| StoreError::corrupt(format!("cannot count records: {error}")))?;
    let (valid, invalid): (i64, i64) = stmt
        .query_row(params![ingestion_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|error| StoreError::corrupt(format!("cannot count records: {error}")))?;
    Ok((valid as u64, invalid as u64))
}

fn count_empty_lines(conn: &Connection, ingestion_id: &str) -> Result<u64, StoreError> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM empty_lines WHERE ingestion_id = ?1",
            params![ingestion_id],
            |row| row.get(0),
        )
        .map_err(|error| StoreError::corrupt(format!("cannot count empty lines: {error}")))?;
    Ok(count as u64)
}

fn validate_checkpoint_on_resume(
    conn: &Connection,
    ingestion: &IngestionRow,
    checkpoint: &CheckpointRow,
    limits: JsonlLimits,
) -> Result<(), StoreError> {
    if checkpoint.config_fingerprint != ingestion.config_fingerprint {
        return Err(StoreError::invalid_checkpoint(
            "checkpoint configuration fingerprint does not match ingestion",
        ));
    }
    if checkpoint.hash_contract != HASH_CONTRACT
        || checkpoint.schema_contract != STORE_SCHEMA_VERSION
    {
        return Err(StoreError::invalid_checkpoint(
            "checkpoint contracts do not match the current store contract",
        ));
    }
    if checkpoint.next_offset < 0
        || checkpoint.next_line_number < 1
        || checkpoint.record_count < 0
        || checkpoint.empty_line_count < 0
    {
        return Err(StoreError::invalid_checkpoint(
            "checkpoint contains out-of-range counters",
        ));
    }
    if u64::try_from(checkpoint.next_offset).ok() != Some(checkpoint.next_offset as u64)
        || checkpoint.next_offset as u64 > ingestion.initial_source_size as u64
    {
        return Err(StoreError::source_changed(
            "checkpoint offset is beyond the current source size",
        ));
    }
    let (_, records_total): (i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN validation_status = 'valid' THEN 1 ELSE 0 END), 0),
                    COUNT(*)
             FROM records WHERE ingestion_id = ?1",
            params![ingestion.ingestion_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| StoreError::corrupt(format!("cannot count records: {error}")))?;
    let empty_total = count_empty_lines(conn, &ingestion.ingestion_id)? as i64;
    if records_total != checkpoint.record_count || empty_total != checkpoint.empty_line_count {
        return Err(StoreError::invalid_checkpoint(
            "checkpoint counters do not match persisted evidence rows",
        ));
    }
    if limits.max_file_bytes < ingestion.max_file_bytes as u64
        || limits.max_record_bytes < ingestion.max_record_bytes as u64
        || limits.max_records < ingestion.max_records as u64
    {
        return Err(StoreError::invalid_checkpoint(
            "checkpoint limits are smaller than persisted ingestion limits",
        ));
    }
    Ok(())
}

struct SourceScan {
    full_source_hash: String,
    prefix_hasher: PrefixHasher,
    processed_source_hasher: SourceHasher,
    prefix_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourceMetadata {
    size: u64,
    dev: u64,
    ino: u64,
    mtime: i64,
    mtime_nsec: i64,
    ctime: i64,
    ctime_nsec: i64,
}

impl SourceMetadata {
    fn from_file(file: &File) -> Result<Self, StoreError> {
        let metadata = file
            .metadata()
            .map_err(|error| StoreError::io(format!("cannot inspect source metadata: {error}")))?;
        Ok(Self {
            size: metadata.len(),
            dev: metadata.dev(),
            ino: metadata.ino(),
            mtime: metadata.mtime(),
            mtime_nsec: metadata.mtime_nsec(),
            ctime: metadata.ctime(),
            ctime_nsec: metadata.ctime_nsec(),
        })
    }
}

fn scan_source_identity<R: Read>(
    reader: &mut R,
    expected_size: u64,
    processed_prefix_len: u64,
) -> Result<SourceScan, StoreError> {
    if processed_prefix_len > expected_size {
        return Err(StoreError::source_changed(
            "checkpoint prefix is larger than the source size",
        ));
    }
    let mut full_hasher = SourceHasher::new();
    let mut prefix_hasher = PrefixHasher::new();
    let mut processed_source_hasher = SourceHasher::new();
    let mut bytes_read = 0u64;
    let mut buffer = [0u8; 8192];
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(StoreError::io(format!(
                    "cannot read source for identity verification: {error}"
                )));
            }
        };
        let chunk = &buffer[..read];
        full_hasher.update(chunk);
        if bytes_read < processed_prefix_len {
            let take = usize::try_from((processed_prefix_len - bytes_read).min(read as u64))
                .unwrap_or(read);
            prefix_hasher.update(&chunk[..take]);
            processed_source_hasher.update(&chunk[..take]);
        }
        bytes_read = bytes_read.saturating_add(read as u64);
        if bytes_read > expected_size {
            return Err(StoreError::source_changed(
                "source grew beyond its initial size during identity verification",
            ));
        }
    }
    if bytes_read != expected_size {
        return Err(StoreError::source_changed(format!(
            "source size changed during identity verification: expected {expected_size}, read {bytes_read}"
        )));
    }
    let _ = bytes_read;
    Ok(SourceScan {
        full_source_hash: full_hasher.finalize(),
        prefix_hash: prefix_hasher.finalize(),
        prefix_hasher,
        processed_source_hasher,
    })
}

fn hash_new_source(file: &mut File, expected_size: u64) -> Result<String, StoreError> {
    file.seek(SeekFrom::Start(0))
        .map_err(|error| StoreError::io(format!("cannot seek source file: {error}")))?;
    let before = SourceMetadata::from_file(file)?;
    let scan = scan_source_identity(file, expected_size, 0)?;
    let after = SourceMetadata::from_file(file)?;
    if before != after {
        return Err(StoreError::source_changed(
            "source metadata changed while establishing its content identity",
        ));
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|error| StoreError::io(format!("cannot seek source file: {error}")))?;
    Ok(scan.full_source_hash)
}

fn verify_source_identity(
    file: &mut File,
    expected_size: u64,
    processed_prefix_len: u64,
    expected_prefix_hash: &str,
    expected_full_source_hash: &str,
) -> Result<SourceScan, StoreError> {
    file.seek(SeekFrom::Start(0))
        .map_err(|error| StoreError::io(format!("cannot seek source file: {error}")))?;
    let before = SourceMetadata::from_file(file)?;
    let scan = scan_source_identity(file, expected_size, processed_prefix_len)?;
    let after = SourceMetadata::from_file(file)?;
    if before != after {
        return Err(StoreError::source_changed(
            "source metadata changed while verifying its content identity",
        ));
    }
    check_source_scan(&scan, expected_prefix_hash, expected_full_source_hash)?;
    file.seek(SeekFrom::Start(processed_prefix_len))
        .map_err(|error| StoreError::io(format!("cannot seek to checkpoint offset: {error}")))?;
    Ok(scan)
}

fn check_source_scan(
    scan: &SourceScan,
    expected_prefix_hash: &str,
    expected_full_source_hash: &str,
) -> Result<(), StoreError> {
    if scan.prefix_hash != expected_prefix_hash {
        return Err(StoreError::source_changed(
            "source prefix no longer matches the stored checkpoint prefix hash",
        ));
    }
    if scan.full_source_hash != expected_full_source_hash {
        return Err(StoreError::source_changed(
            "source content no longer matches the stored full source hash",
        ));
    }
    Ok(())
}

struct IngestState {
    ingestion_id: String,
    config_fingerprint: String,
    limits: JsonlLimits,
    next_offset: u64,
    next_line_number: u64,
    record_count: u64,
    empty_line_count: u64,
    prefix_hasher: PrefixHasher,
    source_hasher: SourceHasher,
    full_source_hash: String,
    last_record_hash: Option<String>,
    report: IngestReport,
}

enum BatchOutcome {
    Continue,
    Completed,
    StoppedRecordProblem,
    StoppedTooLarge,
    Fatal(IngestError),
}

fn process_batch(
    conn: &mut Connection,
    state: &mut IngestState,
    reader: &mut JsonlReader<&mut File>,
    batch_frames: usize,
    source_probe: &File,
    expected_source_metadata: &SourceMetadata,
) -> Result<BatchOutcome, StoreError> {
    let tx = conn.transaction().map_err(|error| {
        StoreError::write_failed(format!("cannot start batch transaction: {error}"))
    })?;
    let mut outcome = BatchOutcome::Continue;

    for _ in 0..batch_frames {
        match reader.next_frame() {
            Ok(None) => {
                outcome = BatchOutcome::Completed;
                break;
            }
            Ok(Some(Frame::EmptyLine(empty))) => {
                tx.execute(
                    "INSERT INTO empty_lines(
                        ingestion_id, line_number, payload_start, terminator, terminator_len, next_offset
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        state.ingestion_id,
                        to_i64(empty.line_number(), "line_number")?,
                        to_i64(empty.payload_start(), "payload_start")?,
                        empty.terminator().as_str(),
                        to_i64(empty.terminator().len(), "terminator_len")?,
                        to_i64(empty.next_offset(), "next_offset")?
                    ],
                )
                .map_err(|error| StoreError::write_failed(format!("cannot insert empty line: {error}")))?;
                state.empty_line_count = state.empty_line_count.saturating_add(1);
                state.prefix_hasher.update(empty.terminator().as_bytes());
                state.source_hasher.update(empty.terminator().as_bytes());
                state.next_offset = empty.next_offset();
                state.next_line_number = empty.line_number().saturating_add(1);
                state.report.empty_lines = state.report.empty_lines.saturating_add(1);
                state.report.bytes_processed = state.next_offset;
            }
            Ok(Some(Frame::Record(record))) => match interpret_payload(record.payload()) {
                Ok(_) => {
                    let p_hash = payload_hash(record.payload());
                    let r_hash = record_hash(record.payload(), record.terminator());
                    insert_record(
                        &tx,
                        &state.ingestion_id,
                        &record,
                        &p_hash,
                        &r_hash,
                        "valid",
                        None,
                        None,
                    )?;
                    state.record_count = state.record_count.saturating_add(1);
                    state.prefix_hasher.update(record.payload());
                    state.prefix_hasher.update(record.terminator().as_bytes());
                    state.source_hasher.update(record.payload());
                    state.source_hasher.update(record.terminator().as_bytes());
                    state.next_offset = record.next_offset();
                    state.next_line_number = next_line_after(&record);
                    state.last_record_hash = Some(r_hash);
                    state.report.records_found = state.report.records_found.saturating_add(1);
                    state.report.records_valid = state.report.records_valid.saturating_add(1);
                    state.report.bytes_processed = state.next_offset;
                }
                Err(problem) => {
                    let p_hash = payload_hash(record.payload());
                    let r_hash = record_hash(record.payload(), record.terminator());
                    let issue_code = problem.code.as_str();
                    insert_record(
                        &tx,
                        &state.ingestion_id,
                        &record,
                        &p_hash,
                        &r_hash,
                        "invalid",
                        Some(issue_code),
                        Some(&problem.message),
                    )?;
                    state.record_count = state.record_count.saturating_add(1);
                    state.prefix_hasher.update(record.payload());
                    state.prefix_hasher.update(record.terminator().as_bytes());
                    state.source_hasher.update(record.payload());
                    state.source_hasher.update(record.terminator().as_bytes());
                    state.next_offset = record.next_offset();
                    state.next_line_number = next_line_after(&record);
                    state.last_record_hash = Some(r_hash);
                    state.report.records_found = state.report.records_found.saturating_add(1);
                    state.report.records_invalid = state.report.records_invalid.saturating_add(1);
                    state.report.bytes_processed = state.next_offset;
                    let issue = IngestIssue::from_problem(&record, problem);
                    state.report.issues.push(issue.clone());
                    state.report.status = IngestStatus::Failed;
                    tx.execute(
                        "UPDATE ingestions SET status = 'failed', complete = 0,
                                failure_code = ?1, failure_message = ?2
                             WHERE ingestion_id = ?3",
                        params![issue.code.as_str(), issue.message, state.ingestion_id],
                    )
                    .map_err(|error| {
                        StoreError::write_failed(format!("cannot mark ingestion failed: {error}"))
                    })?;
                    outcome = BatchOutcome::StoppedRecordProblem;
                    break;
                }
            },
            Err(FrameError::RecordTooLarge {
                offset,
                limit,
                line_number,
                record_index,
                bytes_seen,
            }) => {
                state.report.records_found = state.report.records_found.saturating_add(1);
                state.report.records_invalid = state.report.records_invalid.saturating_add(1);
                state.report.status = IngestStatus::Failed;
                state.report.issues.push(IngestIssue {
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
                outcome = BatchOutcome::StoppedTooLarge;
                break;
            }
            Err(error) => {
                outcome = BatchOutcome::Fatal(IngestError::from(error));
                break;
            }
        }
    }

    if SourceMetadata::from_file(source_probe)? != *expected_source_metadata {
        return Err(StoreError::source_changed(
            "source metadata changed during ingestion; refusing to commit batch",
        ));
    }
    if matches!(outcome, BatchOutcome::Completed)
        && state.source_hasher.finalize() != state.full_source_hash
    {
        return Err(StoreError::source_changed(
            "source content changed during ingestion; refusing to mark complete",
        ));
    }
    update_checkpoint(&tx, state)?;
    if matches!(outcome, BatchOutcome::Completed) {
        tx.execute(
            "UPDATE ingestions SET status = 'complete', complete = 1,
                failure_code = NULL, failure_message = NULL
             WHERE ingestion_id = ?1",
            params![state.ingestion_id],
        )
        .map_err(|error| {
            StoreError::write_failed(format!("cannot mark ingestion complete: {error}"))
        })?;
        state.report.status = IngestStatus::Complete;
    }
    tx.commit()
        .map_err(|error| StoreError::write_failed(format!("cannot commit batch: {error}")))?;
    Ok(outcome)
}

fn next_line_after(record: &RawRecord) -> u64 {
    if record.terminator() == Terminator::None {
        record.line_number()
    } else {
        record.line_number().saturating_add(1)
    }
}

#[allow(clippy::too_many_arguments)]
fn insert_record(
    tx: &Transaction<'_>,
    ingestion_id: &str,
    record: &RawRecord,
    p_hash: &str,
    r_hash: &str,
    validation_status: &str,
    issue_code: Option<&str>,
    issue_message: Option<&str>,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO records(
            ingestion_id, record_index, line_number, payload_start, payload_len, payload_end,
            terminator, terminator_len, next_offset, payload, payload_hash, record_hash,
            validation_status, issue_code, issue_message
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            ingestion_id,
            to_i64(record.record_index(), "record_index")?,
            to_i64(record.line_number(), "line_number")?,
            to_i64(record.payload_start(), "payload_start")?,
            to_i64(record.payload_len(), "payload_len")?,
            to_i64(record.payload_end(), "payload_end")?,
            record.terminator().as_str(),
            to_i64(record.terminator_len(), "terminator_len")?,
            to_i64(record.next_offset(), "next_offset")?,
            record.payload(),
            p_hash,
            r_hash,
            validation_status,
            issue_code,
            issue_message
        ],
    )
    .map_err(|error| StoreError::write_failed(format!("cannot insert record: {error}")))?;
    Ok(())
}

fn update_checkpoint(tx: &Transaction<'_>, state: &IngestState) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE checkpoints SET
            next_offset = ?1, next_line_number = ?2, record_count = ?3,
            empty_line_count = ?4, prefix_hash = ?5, last_record_hash = ?6,
            config_fingerprint = ?7, schema_contract = ?8, hash_contract = ?9
         WHERE ingestion_id = ?10",
        params![
            to_i64(state.next_offset, "next_offset")?,
            to_i64(state.next_line_number, "next_line_number")?,
            to_i64(state.record_count, "record_count")?,
            to_i64(state.empty_line_count, "empty_line_count")?,
            state.prefix_hasher.finalize(),
            state.last_record_hash,
            state.config_fingerprint,
            STORE_SCHEMA_VERSION,
            HASH_CONTRACT,
            state.ingestion_id
        ],
    )
    .map_err(|error| StoreError::write_failed(format!("cannot update checkpoint: {error}")))?;
    Ok(())
}

fn to_i64(value: u64, name: &str) -> Result<i64, StoreError> {
    i64::try_from(value).map_err(|_| StoreError::InvalidConfig {
        message: format!("{name} exceeds SQLite INTEGER range"),
    })
}

fn canonical_dataset_path(dataset_path: &str) -> Result<String, StoreError> {
    if dataset_path.is_empty()
        || dataset_path.len() > 512
        || dataset_path.contains('\0')
        || dataset_path.contains('\\')
        || dataset_path.contains(':')
        || dataset_path.chars().any(char::is_control)
        || dataset_path.starts_with('/')
    {
        return Err(StoreError::InvalidConfig {
            message: "dataset path is not a safe logical identifier".to_owned(),
        });
    }
    let mut components = dataset_path.split('/');
    let mut rest = Vec::new();
    let mut seen_normal = false;
    for component in components.by_ref() {
        match component {
            "." if !seen_normal => {}
            "." => {
                return Err(StoreError::InvalidConfig {
                    message: "non-canonical '.' component in dataset path".to_owned(),
                });
            }
            ".." => {
                return Err(StoreError::InvalidConfig {
                    message: "'..' is not allowed in a dataset path".to_owned(),
                });
            }
            "" => {
                return Err(StoreError::InvalidConfig {
                    message: "empty component in dataset path".to_owned(),
                });
            }
            normal => {
                seen_normal = true;
                rest.push(normal);
            }
        }
    }
    if rest.is_empty() {
        return Err(StoreError::InvalidConfig {
            message: "dataset path has no file component".to_owned(),
        });
    }
    Ok(rest.join("/"))
}

struct VerifyAccumulator {
    status: VerifyStatus,
    issues: Vec<VerifyIssue>,
}

impl VerifyAccumulator {
    fn new() -> Self {
        Self {
            status: VerifyStatus::Intact,
            issues: Vec::new(),
        }
    }

    fn add(
        &mut self,
        status: VerifyStatus,
        code: impl Into<String>,
        message: impl Into<String>,
        ingestion_id: &str,
    ) {
        if status.severity() > self.status.severity() {
            self.status = status;
        }
        self.issues.push(VerifyIssue {
            code: code.into(),
            message: message.into(),
            ingestion_id: Some(ingestion_id.to_owned()),
        });
    }
}

#[derive(Debug)]
struct StoredRecord {
    record_index: u64,
    line_number: u64,
    payload_start: u64,
    payload_len: u64,
    payload_end: u64,
    terminator: Terminator,
    terminator_len: u64,
    next_offset: u64,
    payload: Vec<u8>,
    stored_payload_hash: String,
    stored_record_hash: String,
    validation_status: String,
    issue_code: Option<String>,
    issue_message: Option<String>,
}

#[derive(Debug)]
struct StoredEmptyLine {
    line_number: u64,
    payload_start: u64,
    terminator: Terminator,
    terminator_len: u64,
    next_offset: u64,
}

enum StoredFrame {
    Record(StoredRecord),
    Empty(StoredEmptyLine),
}

impl StoredFrame {
    fn start(&self) -> u64 {
        match self {
            Self::Record(record) => record.payload_start,
            Self::Empty(empty) => empty.payload_start,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OrphanIssue {
    pub table: &'static str,
    pub code: &'static str,
    pub ingestion_id: Option<String>,
    pub count: i64,
}

pub(crate) fn find_orphan_rows(conn: &Connection) -> Result<Vec<OrphanIssue>, StoreError> {
    let mut issues = Vec::new();
    for (table, code) in [
        ("records", "ORPHAN_RECORDS"),
        ("empty_lines", "ORPHAN_EMPTY_LINES"),
        ("checkpoints", "ORPHAN_CHECKPOINTS"),
        ("source_identities", "ORPHAN_SOURCE_IDENTITIES"),
        ("legacy_source_ingestions", "ORPHAN_LEGACY_INGESTIONS"),
    ] {
        let sql = format!(
            "SELECT child.ingestion_id, COUNT(*)
             FROM {table} AS child
             WHERE NOT EXISTS (
                 SELECT 1 FROM ingestions AS parent
                 WHERE parent.ingestion_id = child.ingestion_id
             )
             GROUP BY child.ingestion_id
             ORDER BY child.ingestion_id"
        );
        let mut stmt = conn.prepare(&sql).map_err(|error| {
            StoreError::corrupt(format!("cannot query orphan {table}: {error}"))
        })?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|error| StoreError::corrupt(format!("cannot query orphan {table}: {error}")))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| StoreError::corrupt(format!("cannot read orphan {table}: {error}")))?;
        for (ingestion_id, count) in rows {
            issues.push(OrphanIssue {
                table,
                code,
                ingestion_id,
                count,
            });
        }
    }
    Ok(issues)
}

fn verify_orphans(
    conn: &Connection,
    accumulator: &mut VerifyAccumulator,
) -> Result<(), StoreError> {
    for issue in find_orphan_rows(conn)? {
        let label = issue.ingestion_id.as_deref().unwrap_or("<NULL>");
        accumulator.add(
            VerifyStatus::MetadataInconsistent,
            issue.code,
            format!(
                "{} {} row(s) reference missing ingestion '{label}'",
                issue.count, issue.table
            ),
            label,
        );
    }
    Ok(())
}

pub(crate) fn ingestion_metadata_issues(
    ingestion_id: &str,
    dataset_path: &str,
    config_fingerprint_value: &str,
    max_file_bytes: i64,
    max_record_bytes: i64,
    max_records: i64,
) -> Vec<(&'static str, String)> {
    let mut issues = Vec::new();
    let canonical_path_ok = canonical_dataset_path(dataset_path)
        .map(|path| path == dataset_path)
        .unwrap_or(false);
    if !canonical_path_ok {
        issues.push((
            "INGESTION_DATASET_PATH_INVALID",
            format!("dataset_path '{dataset_path}' is not a canonical safe logical path"),
        ));
    }
    match (
        u64::try_from(max_file_bytes),
        u64::try_from(max_record_bytes),
        u64::try_from(max_records),
    ) {
        (Ok(max_file_bytes), Ok(max_record_bytes), Ok(max_records)) => {
            let stored_limits = JsonlLimits {
                max_file_bytes,
                max_record_bytes,
                max_records,
                read_buffer_bytes: 0,
            };
            if config_fingerprint(&stored_limits) != config_fingerprint_value {
                issues.push((
                    "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
                    "ingestion limits do not match config_fingerprint".to_owned(),
                ));
            }
        }
        _ => issues.push((
            "INGESTION_CONFIG_FINGERPRINT_MISMATCH",
            "ingestion contains negative limit values".to_owned(),
        )),
    }
    if crate::hashing::ingestion_id(dataset_path, config_fingerprint_value) != ingestion_id {
        issues.push((
            "INGESTION_ID_MISMATCH",
            "ingestion_id does not match dataset_path and config_fingerprint".to_owned(),
        ));
    }
    issues
}

fn verify_ingestion(
    conn: &Connection,
    meta: &SchemaMeta,
    ingestion: &IngestionRow,
    accumulator: &mut VerifyAccumulator,
) -> Result<u64, StoreError> {
    let _ = meta;
    let ingestion_id = &ingestion.ingestion_id;
    let state = parse_ingestion_state(&ingestion.status)?;
    for (code, message) in ingestion_metadata_issues(
        &ingestion.ingestion_id,
        &ingestion.dataset_path,
        &ingestion.config_fingerprint,
        ingestion.max_file_bytes,
        ingestion.max_record_bytes,
        ingestion.max_records,
    ) {
        accumulator.add(
            VerifyStatus::MetadataInconsistent,
            code,
            message,
            ingestion_id,
        );
    }
    let records = load_records(conn, ingestion_id, accumulator)?;
    let empties = load_empty_lines(conn, ingestion_id, accumulator)?;
    let records_count = records.len() as u64;
    let empty_count = empties.len() as u64;
    let checkpoint = read_checkpoint(conn, ingestion_id)?;
    let source_identity = read_source_identity(conn, ingestion_id)?;
    let legacy = is_legacy_ingestion(conn, ingestion_id)?;

    let mut frames: Vec<StoredFrame> = Vec::with_capacity(records.len() + empties.len());
    for record in records {
        frames.push(StoredFrame::Record(record));
    }
    for empty in empties {
        frames.push(StoredFrame::Empty(empty));
    }
    frames.sort_by_key(StoredFrame::start);

    let mut expected_offset = 0u64;
    let mut expected_line = 1u64;
    let mut expected_record_index = 0u64;
    let mut prefix_hasher = PrefixHasher::new();
    let mut source_hasher = SourceHasher::new();
    let mut reconstructed_source_len = 0u64;
    let mut last_record_hash: Option<String> = None;
    let mut invalid_records = 0u64;
    let mut invalid_issue: Option<(Option<String>, Option<String>)> = None;
    let mut last_frame_terminator_none = false;

    for frame in &frames {
        match frame {
            StoredFrame::Record(record) => {
                invalid_records += u64::from(record.validation_status == "invalid");
                if record.payload_start != expected_offset {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "FRAME_OFFSET_MISMATCH",
                        format!(
                            "record {} starts at {} but expected {}",
                            record.record_index, record.payload_start, expected_offset
                        ),
                        ingestion_id,
                    );
                }
                if record.line_number != expected_line {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "FRAME_LINE_MISMATCH",
                        format!(
                            "record {} is on line {} but expected {}",
                            record.record_index, record.line_number, expected_line
                        ),
                        ingestion_id,
                    );
                }
                if record.record_index != expected_record_index {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "RECORD_INDEX_MISMATCH",
                        format!(
                            "record index {} found where {} was expected",
                            record.record_index, expected_record_index
                        ),
                        ingestion_id,
                    );
                }
                if record.payload_len as usize != record.payload.len() {
                    accumulator.add(
                        VerifyStatus::Corrupt,
                        "RECORD_PAYLOAD_LENGTH_MISMATCH",
                        format!(
                            "record {} payload_len {} differs from blob length {}",
                            record.record_index,
                            record.payload_len,
                            record.payload.len()
                        ),
                        ingestion_id,
                    );
                }
                if record.payload_end != record.payload_start.saturating_add(record.payload_len) {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "PAYLOAD_END_MISMATCH",
                        format!("record {} payload_end is inconsistent", record.record_index),
                        ingestion_id,
                    );
                }
                if record.terminator_len != record.terminator.len()
                    || record.next_offset
                        != record.payload_end.saturating_add(record.terminator_len)
                {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "RECORD_FRAMING_INCONSISTENT",
                        format!(
                            "record {} framing fields are inconsistent",
                            record.record_index
                        ),
                        ingestion_id,
                    );
                }
                let computed_payload_hash = payload_hash(&record.payload);
                if computed_payload_hash != record.stored_payload_hash {
                    accumulator.add(
                        VerifyStatus::Corrupt,
                        "RECORD_PAYLOAD_HASH_MISMATCH",
                        format!(
                            "record {} payload hash does not match stored bytes",
                            record.record_index
                        ),
                        ingestion_id,
                    );
                }
                let computed_record_hash = record_hash(&record.payload, record.terminator);
                if computed_record_hash != record.stored_record_hash {
                    accumulator.add(
                        VerifyStatus::Corrupt,
                        "RECORD_EVIDENCE_HASH_MISMATCH",
                        format!(
                            "record {} evidence hash does not match payload and terminator",
                            record.record_index
                        ),
                        ingestion_id,
                    );
                }
                match record.validation_status.as_str() {
                    "valid" => {
                        if record.issue_code.is_some() {
                            accumulator.add(
                                VerifyStatus::MetadataInconsistent,
                                "VALID_RECORD_HAS_ISSUE",
                                format!(
                                    "valid record {} carries an issue code",
                                    record.record_index
                                ),
                                ingestion_id,
                            );
                        }
                    }
                    "invalid" => {
                        if invalid_issue.is_none() {
                            invalid_issue =
                                Some((record.issue_code.clone(), record.issue_message.clone()));
                        }
                        if record.issue_code.is_none() {
                            accumulator.add(
                                VerifyStatus::MetadataInconsistent,
                                "INVALID_RECORD_WITHOUT_ISSUE",
                                format!("invalid record {} has no issue code", record.record_index),
                                ingestion_id,
                            );
                        }
                    }
                    _ => accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "UNKNOWN_VALIDATION_STATUS",
                        format!(
                            "record {} has an unknown validation status",
                            record.record_index
                        ),
                        ingestion_id,
                    ),
                }
                prefix_hasher.update(&record.payload);
                prefix_hasher.update(record.terminator.as_bytes());
                source_hasher.update(&record.payload);
                source_hasher.update(record.terminator.as_bytes());
                reconstructed_source_len = reconstructed_source_len
                    .saturating_add(record.payload.len() as u64)
                    .saturating_add(record.terminator.len());
                last_record_hash = Some(record.stored_record_hash.clone());
                expected_offset = record.next_offset;
                expected_line = if record.terminator == Terminator::None {
                    record.line_number
                } else {
                    record.line_number.saturating_add(1)
                };
                last_frame_terminator_none = record.terminator == Terminator::None;
                expected_record_index = expected_record_index.saturating_add(1);
            }
            StoredFrame::Empty(empty) => {
                if empty.payload_start != expected_offset {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "FRAME_OFFSET_MISMATCH",
                        format!(
                            "empty line {} starts at {} but expected {}",
                            empty.line_number, empty.payload_start, expected_offset
                        ),
                        ingestion_id,
                    );
                }
                if empty.line_number != expected_line {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "FRAME_LINE_MISMATCH",
                        format!(
                            "empty line {} encountered where line {} was expected",
                            empty.line_number, expected_line
                        ),
                        ingestion_id,
                    );
                }
                if empty.terminator == Terminator::None || empty.terminator_len == 0 {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "EMPTY_LINE_TERMINATOR_INVALID",
                        format!("empty line {} has no line terminator", empty.line_number),
                        ingestion_id,
                    );
                }
                if empty.terminator_len != empty.terminator.len()
                    || empty.next_offset != empty.payload_start.saturating_add(empty.term_len())
                {
                    accumulator.add(
                        VerifyStatus::MetadataInconsistent,
                        "EMPTY_LINE_FRAMING_INCONSISTENT",
                        format!(
                            "empty line {} framing fields are inconsistent",
                            empty.line_number
                        ),
                        ingestion_id,
                    );
                }
                prefix_hasher.update(empty.terminator.as_bytes());
                source_hasher.update(empty.terminator.as_bytes());
                reconstructed_source_len =
                    reconstructed_source_len.saturating_add(empty.terminator.len());
                expected_offset = empty.next_offset;
                expected_line = empty.line_number.saturating_add(1);
                last_frame_terminator_none = false;
            }
        }
    }

    if let Some(cp) = checkpoint.as_ref() {
        let cp_offset = cp.next_offset as u64;
        let cp_line = cp.next_line_number as u64;
        let cp_records = cp.record_count as u64;
        let cp_empty = cp.empty_line_count as u64;
        let expected_next_line = match frames.last() {
            Some(StoredFrame::Record(record)) if record.terminator == Terminator::None => {
                record.line_number
            }
            Some(_) => expected_line,
            None => 1,
        };
        let _ = last_frame_terminator_none;
        if cp_records != records_count {
            accumulator.add(
                VerifyStatus::MetadataInconsistent,
                "RECORD_COUNT_MISMATCH",
                format!("checkpoint has {cp_records} records but {records_count} are stored"),
                ingestion_id,
            );
        }
        if cp_empty != empty_count {
            accumulator.add(
                VerifyStatus::MetadataInconsistent,
                "EMPTY_LINE_COUNT_MISMATCH",
                format!("checkpoint has {cp_empty} empty lines but {empty_count} are stored"),
                ingestion_id,
            );
        }
        if cp_offset != expected_offset {
            accumulator.add(
                VerifyStatus::MetadataInconsistent,
                "CHECKPOINT_OFFSET_MISMATCH",
                format!(
                    "checkpoint offset {cp_offset} differs from evidence end {expected_offset}"
                ),
                ingestion_id,
            );
        }
        if cp_line != expected_next_line {
            accumulator.add(
                VerifyStatus::MetadataInconsistent,
                "CHECKPOINT_LINE_MISMATCH",
                format!("checkpoint line {cp_line} differs from expected {expected_next_line}"),
                ingestion_id,
            );
        }
        if cp.config_fingerprint != ingestion.config_fingerprint {
            accumulator.add(
                VerifyStatus::CheckpointInvalid,
                "CHECKPOINT_CONFIG_MISMATCH",
                "checkpoint configuration fingerprint differs from ingestion",
                ingestion_id,
            );
        }
        if cp.hash_contract != HASH_CONTRACT || cp.schema_contract != STORE_SCHEMA_VERSION {
            accumulator.add(
                VerifyStatus::CheckpointInvalid,
                "CHECKPOINT_CONTRACT_MISMATCH",
                "checkpoint contract fields do not match the store metadata",
                ingestion_id,
            );
        }
        let computed_prefix = prefix_hasher.finalize();
        if cp.prefix_hash != computed_prefix {
            accumulator.add(
                VerifyStatus::CheckpointInvalid,
                "CHECKPOINT_PREFIX_HASH_MISMATCH",
                "checkpoint prefix hash differs from reconstructed evidence",
                ingestion_id,
            );
        }
        if cp.last_record_hash != last_record_hash {
            accumulator.add(
                VerifyStatus::CheckpointInvalid,
                "CHECKPOINT_LAST_RECORD_MISMATCH",
                "checkpoint last_record_hash differs from the last stored record",
                ingestion_id,
            );
        }
        if cp.next_offset < 0 {
            accumulator.add(
                VerifyStatus::MetadataInconsistent,
                "INGESTION_SOURCE_SIZE_INCONSISTENT",
                "checkpoint next_offset is negative",
                ingestion_id,
            );
        } else if let Ok(initial_source_size) = u64::try_from(ingestion.initial_source_size) {
            let cp_offset = cp.next_offset as u64;
            if cp_offset > initial_source_size {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "INGESTION_SOURCE_SIZE_INCONSISTENT",
                    format!(
                        "checkpoint offset {cp_offset} exceeds initial_source_size {initial_source_size}"
                    ),
                    ingestion_id,
                );
            }
            if state == IngestionState::Complete && cp_offset != initial_source_size {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "COMPLETE_CHECKPOINT_NOT_AT_EOF",
                    format!(
                        "complete ingestion checkpoint offset {cp_offset} differs from initial_source_size {initial_source_size}"
                    ),
                    ingestion_id,
                );
            }
        } else {
            accumulator.add(
                VerifyStatus::MetadataInconsistent,
                "INGESTION_SOURCE_SIZE_INCONSISTENT",
                "ingestion has an invalid initial_source_size",
                ingestion_id,
            );
        }
    } else {
        accumulator.add(
            VerifyStatus::CheckpointInvalid,
            "MISSING_CHECKPOINT",
            "ingestion has no checkpoint",
            ingestion_id,
        );
    }

    match &source_identity {
        Some(identity) => {
            if legacy {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "SOURCE_IDENTITY_LEGACY_CONFLICT",
                    "legacy ingestion unexpectedly has a source identity row",
                    ingestion_id,
                );
            }
            if identity.source_contract != SOURCE_CONTRACT {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "SOURCE_IDENTITY_CONTRACT_MISMATCH",
                    format!(
                        "source identity contract '{}' is not supported",
                        identity.source_contract
                    ),
                    ingestion_id,
                );
            }
            if identity.source_size != ingestion.initial_source_size {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "SOURCE_IDENTITY_SIZE_MISMATCH",
                    format!(
                        "source identity size {} differs from initial_source_size {}",
                        identity.source_size, ingestion.initial_source_size
                    ),
                    ingestion_id,
                );
            }
            if !is_prefixed_blake3_hash(&identity.full_source_hash) {
                accumulator.add(
                    VerifyStatus::Corrupt,
                    "SOURCE_IDENTITY_HASH_INVALID",
                    "source identity full_source_hash is not a blake3 hex digest",
                    ingestion_id,
                );
            }
            let evidence_covers_full_source =
                u64::try_from(ingestion.initial_source_size).ok() == Some(reconstructed_source_len);
            if evidence_covers_full_source && identity.full_source_hash != source_hasher.finalize()
            {
                accumulator.add(
                    VerifyStatus::Corrupt,
                    "SOURCE_IDENTITY_HASH_MISMATCH",
                    "stored full source hash differs from reconstructed full-source evidence",
                    ingestion_id,
                );
            }
        }
        None if legacy => {}
        None => accumulator.add(
            VerifyStatus::MetadataInconsistent,
            "SOURCE_IDENTITY_MISSING",
            "non-legacy ingestion has no source identity row",
            ingestion_id,
        ),
    }

    match state {
        IngestionState::Complete => {
            if ingestion.complete != 1
                || invalid_records > 0
                || ingestion.failure_code.is_some()
                || ingestion.failure_message.is_some()
            {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "INGESTION_STATUS_INCONSISTENT",
                    "complete ingestion has inconsistent status, invalid records or failure metadata",
                    ingestion_id,
                );
            }
        }
        IngestionState::Failed => {
            if ingestion.complete != 0 || ingestion.failure_code.is_none() || invalid_records == 0 {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "INGESTION_STATUS_INCONSISTENT",
                    "failed ingestion lacks failure metadata or invalid record evidence",
                    ingestion_id,
                );
            }
            let matching_failure = invalid_records == 1
                && matches!(
                    &invalid_issue,
                    Some((Some(code), Some(message)))
                        if ingestion.failure_code.as_deref() == Some(code.as_str())
                            && ingestion.failure_message.as_deref() == Some(message.as_str())
                );
            if !matching_failure {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "FAILURE_METADATA_MISMATCH",
                    "failed ingestion failure metadata does not match its invalid record",
                    ingestion_id,
                );
            }
        }
        IngestionState::InProgress => {
            if ingestion.complete != 0 || ingestion.failure_code.is_some() || invalid_records > 0 {
                accumulator.add(
                    VerifyStatus::MetadataInconsistent,
                    "INGESTION_STATUS_INCONSISTENT",
                    "in-progress ingestion has inconsistent status or invalid records",
                    ingestion_id,
                );
            }
        }
    }
    Ok(records_count)
}

impl StoredEmptyLine {
    fn term_len(&self) -> u64 {
        self.terminator.len()
    }
}

fn parse_terminator(
    value: &str,
    ingestion_id: &str,
    accumulator: &mut VerifyAccumulator,
) -> Terminator {
    match value {
        "LF" => Terminator::Lf,
        "CRLF" => Terminator::CrLf,
        "NONE" => Terminator::None,
        other => {
            accumulator.add(
                VerifyStatus::Corrupt,
                "INVALID_TERMINATOR_VALUE",
                format!("unknown terminator value '{other}'"),
                ingestion_id,
            );
            Terminator::None
        }
    }
}

fn load_records(
    conn: &Connection,
    ingestion_id: &str,
    accumulator: &mut VerifyAccumulator,
) -> Result<Vec<StoredRecord>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT record_index, line_number, payload_start, payload_len, payload_end,
                    terminator, terminator_len, next_offset, payload, payload_hash,
                    record_hash, validation_status, issue_code, issue_message
             FROM records WHERE ingestion_id = ?1 ORDER BY record_index",
        )
        .map_err(|error| StoreError::corrupt(format!("cannot query records: {error}")))?;
    let raw_rows = stmt
        .query_map(params![ingestion_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, Vec<u8>>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, String>(10)?,
                row.get::<_, String>(11)?,
                row.get::<_, Option<String>>(12)?,
                row.get::<_, Option<String>>(13)?,
            ))
        })
        .map_err(|error| StoreError::corrupt(format!("cannot query records: {error}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| StoreError::corrupt(format!("cannot read record row: {error}")))?;
    let mut records = Vec::with_capacity(raw_rows.len());
    for row in raw_rows {
        let to_u64 = |value: i64, field: &str| -> Result<u64, StoreError> {
            u64::try_from(value)
                .map_err(|_| StoreError::corrupt(format!("negative {field} in stored record row")))
        };
        let terminator = parse_terminator(&row.5, ingestion_id, accumulator);
        records.push(StoredRecord {
            record_index: to_u64(row.0, "record_index")?,
            line_number: to_u64(row.1, "line_number")?,
            payload_start: to_u64(row.2, "payload_start")?,
            payload_len: to_u64(row.3, "payload_len")?,
            payload_end: to_u64(row.4, "payload_end")?,
            terminator,
            terminator_len: to_u64(row.6, "terminator_len")?,
            next_offset: to_u64(row.7, "next_offset")?,
            payload: row.8,
            stored_payload_hash: row.9,
            stored_record_hash: row.10,
            validation_status: row.11,
            issue_code: row.12,
            issue_message: row.13,
        });
    }
    Ok(records)
}

fn load_empty_lines(
    conn: &Connection,
    ingestion_id: &str,
    accumulator: &mut VerifyAccumulator,
) -> Result<Vec<StoredEmptyLine>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT line_number, payload_start, terminator, terminator_len, next_offset
             FROM empty_lines WHERE ingestion_id = ?1 ORDER BY line_number",
        )
        .map_err(|error| StoreError::corrupt(format!("cannot query empty lines: {error}")))?;
    let raw_rows = stmt
        .query_map(params![ingestion_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(|error| StoreError::corrupt(format!("cannot query empty lines: {error}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| StoreError::corrupt(format!("cannot read empty line row: {error}")))?;
    let mut empties = Vec::with_capacity(raw_rows.len());
    for row in raw_rows {
        let to_u64 = |value: i64, field: &str| -> Result<u64, StoreError> {
            u64::try_from(value).map_err(|_| {
                StoreError::corrupt(format!("negative {field} in stored empty line row"))
            })
        };
        let terminator = parse_terminator(&row.2, ingestion_id, accumulator);
        empties.push(StoredEmptyLine {
            line_number: to_u64(row.0, "line_number")?,
            payload_start: to_u64(row.1, "payload_start")?,
            terminator,
            terminator_len: to_u64(row.3, "terminator_len")?,
            next_offset: to_u64(row.4, "next_offset")?,
        });
    }
    Ok(empties)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safe_path::DatasetRoot;
    use std::fs;
    use tempfile::tempdir;

    fn open_dataset(root: &Path, relative: &str) -> File {
        DatasetRoot::open(root)
            .expect("dataset root")
            .open_file(relative)
            .expect("dataset file")
    }

    fn start_partial(dir: &Path, input: &[u8], stop_after_commits: usize) -> (PathBuf, Store) {
        fs::write(dir.join("data.jsonl"), input).expect("dataset");
        let store_path = dir.join("store.db");
        let store = Store::init(&store_path).expect("init store");
        let mut file = open_dataset(dir, "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let mut commits = 0usize;
        let error = store
            .ingest_file_inner(
                &mut file,
                size,
                "data.jsonl",
                JsonlLimits::default(),
                1,
                |_| {
                    commits += 1;
                    if commits >= stop_after_commits {
                        Err(StoreError::io(
                            "simulated interruption between transactions",
                        ))
                    } else {
                        Ok(())
                    }
                },
            )
            .expect_err("simulated interruption");
        assert_eq!(error.code(), "STORE_IO_ERROR");
        (store_path, store)
    }

    #[test]
    fn resume_after_interruption_completes_without_duplicates_or_omissions() {
        let dir = tempdir().expect("tempdir");
        let input = b"{\"a\":1}\n\n{\"b\":2}\r\n{\"c\":3}";
        let (store_path, store) = start_partial(dir.path(), input, 1);
        let inspection = store.inspect().expect("inspect partial");
        assert_eq!(inspection.ingestions.len(), 1);
        assert_eq!(inspection.ingestions[0].state, IngestionState::InProgress);
        let partial = inspection.ingestions[0]
            .checkpoint
            .clone()
            .expect("checkpoint");
        assert_eq!(partial.next_offset, 8);
        assert_eq!(partial.record_count, 1);
        assert_eq!(partial.empty_line_count, 0);
        assert!(!partial.complete);
        drop(store);

        let store = Store::open(&store_path).expect("reopen");
        assert_eq!(
            store.verify().expect("verify partial").status,
            VerifyStatus::Intact
        );
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let outcome = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect("resume");
        assert!(outcome.resumed);
        assert_eq!(outcome.report.status, IngestStatus::Complete);
        assert_eq!(outcome.report.records_found, 3);
        assert_eq!(outcome.report.records_valid, 3);
        assert_eq!(outcome.report.records_invalid, 0);
        assert_eq!(outcome.report.empty_lines, 1);
        assert_eq!(outcome.report.bytes_processed, input.len() as u64);
        assert_eq!(outcome.checkpoint.next_offset, input.len() as u64);
        assert_eq!(outcome.checkpoint.record_count, 3);
        assert_eq!(outcome.checkpoint.empty_line_count, 1);
        assert_eq!(
            outcome.checkpoint.prefix_hash,
            crate::hashing::prefix_hash(input)
        );
        assert!(outcome.checkpoint.complete);
        let report = store.verify().expect("verify complete");
        assert_eq!(report.status, VerifyStatus::Intact, "{:?}", report.issues);
        assert_eq!(report.records_checked, 3);

        let conn = Connection::open(&store_path).expect("sqlite");
        let indices: Vec<i64> = conn
            .prepare("SELECT record_index FROM records ORDER BY record_index")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        assert_eq!(indices, vec![0, 1, 2]);
        let empties: i64 = conn
            .query_row("SELECT COUNT(*) FROM empty_lines", [], |row| row.get(0))
            .expect("empty count");
        assert_eq!(empties, 1);
        let state: (String, i64) = conn
            .query_row("SELECT status, complete FROM ingestions", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("ingestion state");
        assert_eq!(state, ("complete".to_owned(), 1));
        drop(conn);

        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("already complete");
        assert_eq!(error.code(), "INGESTION_ALREADY_COMPLETE");
    }

    #[test]
    fn resume_rejects_changed_truncated_extended_or_reconfigured_sources() {
        let input = b"{\"a\":1}\n{\"b\":2}\n";

        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        fs::write(dir.path().join("data.jsonl"), b"[{\"a\":1}\n{\"b\":2}\n").expect("prefix edit");
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("changed prefix");
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");
        assert_eq!(error.exit_code(), 16);

        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        fs::write(dir.path().join("data.jsonl"), b"{\"a\":1}\n{\"b\":2}\n\n")
            .expect("extended source");
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("extended source");
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");

        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        fs::write(dir.path().join("data.jsonl"), b"{\"a\":1}\n").expect("truncated source");
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("truncated source");
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");

        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let changed = JsonlLimits {
            max_record_bytes: 3,
            ..JsonlLimits::default()
        };
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", changed)
            .expect_err("config changed on resume");
        assert_eq!(error.code(), "INGESTION_CONFIG_MISMATCH");
        assert_eq!(error.exit_code(), 17);
    }

    #[test]
    fn resume_rejects_corrupt_or_missing_checkpoints() {
        let input = b"{\"a\":1}\n{\"b\":2}\n";

        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute("UPDATE checkpoints SET record_count = 9", [])
            .expect("corrupt counter");
        drop(conn);
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("corrupt checkpoint counters");
        assert_eq!(error.code(), "INTEGRITY_CHECKPOINT_INVALID");
        assert_eq!(error.exit_code(), 15);

        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute("DELETE FROM checkpoints", [])
            .expect("delete checkpoint");
        drop(conn);
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("missing checkpoint");
        assert_eq!(error.code(), "INTEGRITY_CHECKPOINT_INVALID");
    }

    #[test]
    fn resume_rejects_corrupted_last_record_hash_without_rewriting_it() {
        let dir = tempdir().expect("tempdir");
        let input = b"{\"a\":1}\n{\"b\":2}\n";
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        let bogus = format!("blake3:{}", "0".repeat(64));
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE checkpoints SET last_record_hash = ?1",
            [bogus.as_str()],
        )
        .expect("corrupt last hash");
        drop(conn);
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("corrupt checkpoint must block resume");
        assert_eq!(error.code(), "INTEGRITY_CHECKPOINT_INVALID");
        assert_eq!(error.exit_code(), 15);
        let conn = Connection::open(&store_path).expect("sqlite");
        let stored_hash: String = conn
            .query_row("SELECT last_record_hash FROM checkpoints", [], |row| {
                row.get(0)
            })
            .expect("checkpoint hash");
        assert_eq!(
            stored_hash, bogus,
            "resume must not overwrite corrupt checkpoint hash"
        );
        let (status, complete): (String, i64) = conn
            .query_row("SELECT status, complete FROM ingestions", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("state");
        assert_eq!(status, "in_progress");
        assert_eq!(complete, 0);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1);
    }

    #[test]
    fn resume_rejects_corrupted_evidence_hashes_without_writing() {
        let input = b"{\"a\":1}\n{\"b\":2}\n";
        let bogus = format!("blake3:{}", "0".repeat(64));
        for column in ["payload_hash", "record_hash"] {
            let dir = tempdir().expect("tempdir");
            let (store_path, store) = start_partial(dir.path(), input, 1);
            drop(store);
            let conn = Connection::open(&store_path).expect("sqlite");
            conn.execute(
                &format!("UPDATE records SET {column} = ?1 WHERE record_index = 0"),
                [bogus.as_str()],
            )
            .expect("corrupt evidence hash");
            drop(conn);
            let store = Store::open(&store_path).expect("open");
            let mut file = open_dataset(dir.path(), "data.jsonl");
            let size = file.metadata().expect("metadata").len();
            let error = store
                .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
                .expect_err("corrupt evidence must block resume");
            assert_eq!(error.code(), "STORE_CORRUPT", "{column}");
            assert_eq!(error.exit_code(), 13, "{column}");
            let conn = Connection::open(&store_path).expect("sqlite");
            let stored: String = conn
                .query_row(
                    &format!("SELECT {column} FROM records WHERE record_index = 0"),
                    [],
                    |row| row.get(0),
                )
                .expect("stored hash");
            assert_eq!(stored, bogus, "resume must preserve {column}");
            let (status, complete): (String, i64) = conn
                .query_row("SELECT status, complete FROM ingestions", [], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .expect("state");
            assert_eq!(status, "in_progress");
            assert_eq!(complete, 0);
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
                .expect("count");
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn resume_rejects_same_size_suffix_change_and_allows_restore() {
        let dir = tempdir().expect("tempdir");
        let input = b"{\"a\":1}\n{\"b\":2}\n";
        let data = dir.path().join("data.jsonl");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        fs::write(&data, b"{\"a\":1}\n{\"b\":3}\n").expect("same-size suffix mutation");
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("changed suffix must be rejected");
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");
        assert_eq!(error.exit_code(), 16);
        let conn = Connection::open(&store_path).expect("sqlite");
        let (status, complete, count): (String, i64, i64) = conn
            .query_row(
                "SELECT status, complete, (SELECT COUNT(*) FROM records) FROM ingestions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("state");
        assert_eq!((status.as_str(), complete, count), ("in_progress", 0, 1));
        drop(conn);

        // Restoring the original version allows a safe resume; no record is lost or duplicated.
        fs::write(&data, input).expect("restore original source");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let outcome = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect("resume original version");
        assert!(outcome.resumed);
        assert_eq!(outcome.report.status, IngestStatus::Complete);
        assert_eq!(outcome.report.records_found, 2);
        assert_eq!(store.verify().expect("verify").status, VerifyStatus::Intact);
    }

    #[test]
    fn modification_during_ingestion_is_detected_and_never_marks_complete() {
        let dir = tempdir().expect("tempdir");
        let input = b"{\"a\":1}\n{\"b\":2}\n";
        fs::write(dir.path().join("data.jsonl"), input).expect("dataset");
        let store = Store::init(dir.path().join("store.db")).expect("init store");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let data_path = dir.path().join("data.jsonl");
        let limits = JsonlLimits {
            read_buffer_bytes: 1,
            ..JsonlLimits::default()
        };
        let mut commits = 0usize;
        let error = store
            .ingest_file_inner(&mut file, size, "data.jsonl", limits, 1, |_| {
                commits += 1;
                if commits == 1 {
                    let mut changed = fs::read(&data_path).expect("read source");
                    let pos = changed
                        .iter()
                        .rposition(|byte| *byte == b'2')
                        .expect("second record digit");
                    changed[pos] = b'3';
                    fs::write(&data_path, changed).expect("mutate source during ingestion");
                }
                Ok(())
            })
            .expect_err("concurrent source mutation must fail");
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");
        assert_eq!(error.exit_code(), 16);
        let conn = Connection::open(dir.path().join("store.db")).expect("sqlite");
        let (status, complete, count): (String, i64, i64) = conn
            .query_row(
                "SELECT status, complete, (SELECT COUNT(*) FROM records) FROM ingestions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("state");
        assert_eq!((status.as_str(), complete, count), ("in_progress", 0, 1));
        drop(conn);

        fs::write(&data_path, input).expect("restore original source");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let outcome = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect("resume restored source");
        assert!(outcome.resumed);
        assert_eq!(outcome.report.status, IngestStatus::Complete);
        assert_eq!(outcome.report.records_found, 2);
        assert_eq!(store.verify().expect("verify").status, VerifyStatus::Intact);
    }

    #[test]
    fn resume_rejects_corrupted_record_offset_and_prefix_hash_without_repair() {
        let input = b"{\"a\":1}\n{\"b\":2}\n";
        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "UPDATE records SET line_number = 99 WHERE record_index = 0",
            [],
        )
        .expect("tamper line");
        drop(conn);
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("tampered line must block resume");
        assert_eq!(error.code(), "INTEGRITY_CHECKPOINT_INVALID");
        let conn = Connection::open(&store_path).expect("sqlite");
        let line: i64 = conn
            .query_row(
                "SELECT line_number FROM records WHERE record_index = 0",
                [],
                |row| row.get(0),
            )
            .expect("line");
        assert_eq!(line, 99, "resume must not repair evidence");

        let dir = tempdir().expect("tempdir");
        let (store_path, store) = start_partial(dir.path(), input, 1);
        drop(store);
        let bogus = format!("blake3:{}", "0".repeat(64));
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute("UPDATE checkpoints SET prefix_hash = ?1", [bogus.as_str()])
            .expect("tamper prefix hash");
        drop(conn);
        let store = Store::open(&store_path).expect("open");
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let size = file.metadata().expect("metadata").len();
        let error = store
            .ingest_file(&mut file, size, "data.jsonl", JsonlLimits::default())
            .expect_err("tampered prefix hash must block resume");
        assert_eq!(error.code(), "INTEGRITY_CHECKPOINT_INVALID");
        let conn = Connection::open(&store_path).expect("sqlite");
        let stored: String = conn
            .query_row("SELECT prefix_hash FROM checkpoints", [], |row| row.get(0))
            .expect("prefix hash");
        assert_eq!(stored, bogus);
    }

    #[test]
    fn final_source_hash_guard_blocks_complete_without_metadata_change() {
        let dir = tempdir().expect("tempdir");
        let input = b"{\"a\":1}\n";
        let data_path = dir.path().join("data.jsonl");
        fs::write(&data_path, input).expect("dataset");
        let store_path = dir.path().join("store.db");
        Store::init(&store_path).expect("init store");
        let limits = JsonlLimits::default();
        let config = config_fingerprint(&limits);
        let ingestion_id = ingestion_id("data.jsonl", &config);
        let conn = Connection::open(&store_path).expect("sqlite");
        conn.execute(
            "INSERT INTO ingestions(
                ingestion_id, dataset_path, config_fingerprint,
                max_file_bytes, max_record_bytes, max_records,
                initial_source_size, status, complete, failure_code, failure_message
             ) VALUES (?1, 'data.jsonl', ?2, 268435456, 1048576, 100000, 8,
                       'in_progress', 0, NULL, NULL)",
            params![ingestion_id, config],
        )
        .expect("insert ingestion");
        conn.execute(
            "INSERT INTO checkpoints(
                ingestion_id, next_offset, next_line_number, record_count,
                empty_line_count, prefix_hash, last_record_hash,
                config_fingerprint, schema_contract, hash_contract
             ) VALUES (?1, 0, 1, 0, 0, ?2, NULL, ?3, ?4, ?5)",
            params![
                ingestion_id,
                PrefixHasher::new().finalize(),
                config,
                STORE_SCHEMA_VERSION,
                HASH_CONTRACT
            ],
        )
        .expect("insert checkpoint");
        let mut conn = conn;
        let mut file = open_dataset(dir.path(), "data.jsonl");
        let source_probe = file.try_clone().expect("probe");
        let expected_metadata = SourceMetadata::from_file(&source_probe).expect("metadata");
        let mut reader = JsonlReader::with_start(&mut file, limits, 0, 1, 0);
        let zeros = format!("blake3:{}", "0".repeat(64));
        let mut state = IngestState {
            ingestion_id,
            config_fingerprint: config,
            limits,
            next_offset: 0,
            next_line_number: 1,
            record_count: 0,
            empty_line_count: 0,
            prefix_hasher: PrefixHasher::new(),
            source_hasher: SourceHasher::new(),
            full_source_hash: zeros,
            last_record_hash: None,
            report: IngestReport::new(),
        };
        let error = match process_batch(
            &mut conn,
            &mut state,
            &mut reader,
            256,
            &source_probe,
            &expected_metadata,
        ) {
            Ok(_) => panic!("final EOF source hash guard must fail"),
            Err(error) => error,
        };
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");
        assert_eq!(error.exit_code(), 16);
        let (status, complete, count): (String, i64, i64) = conn
            .query_row(
                "SELECT status, complete, (SELECT COUNT(*) FROM records) FROM ingestions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("state");
        assert_eq!(
            (status.as_str(), complete, count),
            ("in_progress", 0, 0),
            "failed final batch must roll back and not mark complete"
        );
    }

    #[test]
    fn source_scan_reports_read_failure_size_change_and_mutation_during_verification() {
        struct Failing;
        impl Read for Failing {
            fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("simulated source read failure"))
            }
        }
        let Err(error) = scan_source_identity(&mut Failing, 10, 0) else {
            panic!("read failure must surface");
        };
        assert_eq!(error.code(), "STORE_IO_ERROR");
        assert_eq!(error.exit_code(), 3);

        let Err(error) = scan_source_identity(&mut &b"short"[..], 10, 0) else {
            panic!("short source must fail identity verification");
        };
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");
        assert_eq!(error.exit_code(), 16);

        let original = vec![b'a'; 20_000];
        let stored_full = crate::hashing::source_hash(&original);
        let stored_prefix = crate::hashing::prefix_hash(&original[..8_192]);

        // The reader returns the first chunk from the original version and then
        // mutates the still-unread suffix before the next read (simulating a
        // writer changing the source while it is being verified).
        struct MutatingSource {
            bytes: Vec<u8>,
            pos: usize,
            mutated: bool,
        }
        impl Read for MutatingSource {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.pos >= self.bytes.len() {
                    return Ok(0);
                }
                let n = (self.bytes.len() - self.pos).min(buf.len()).min(8_192);
                buf[..n].copy_from_slice(&self.bytes[self.pos..self.pos + n]);
                self.pos += n;
                if !self.mutated {
                    self.mutated = true;
                    for byte in &mut self.bytes[12_000..] {
                        *byte = b'b';
                    }
                }
                Ok(n)
            }
        }
        let mut reader = MutatingSource {
            bytes: original.clone(),
            pos: 0,
            mutated: false,
        };
        let scan = scan_source_identity(&mut reader, original.len() as u64, 8_192)
            .expect("scan mutated source");
        assert_ne!(scan.full_source_hash, stored_full);
        let error = check_source_scan(&scan, &stored_prefix, &stored_full)
            .expect_err("mutated source must fail verification");
        assert_eq!(error.code(), "RESUME_SOURCE_CHANGED");
        assert_eq!(error.exit_code(), 16);
    }
}
