use crate::hashing::{MANIFEST_CONTRACT, REPLAY_CONTRACT, replay_config_fingerprint};
use crate::ingest::interpret_payload;
use crate::jsonl::Terminator;
use crate::reconstruct::{
    EvidenceFrame, EvidenceFrameKind, Phase4Error, db_query_error, emit_verified_connection,
    verify_evidence_connection,
};
use crate::replay_manifest::{IngestionState, Manifest, ManifestBody, derive_manifest};
use crate::store::open_read_only_connection;
use rusqlite::{Connection, OptionalExtension, params};
use std::io::Write;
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
        let conn = open_read_only_connection(store_path)?;
        conn.execute_batch("BEGIN DEFERRED")
            .map_err(|error| db_query_error("cannot start replay source snapshot", error))?;
        if let Err(error) =
            verify_evidence_connection(&conn, ingestion_id, validate_frame_semantics)
        {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(error);
        }
        Ok(Self {
            conn,
            ingestion_id: ingestion_id.to_owned(),
            cursor: 0,
            done: false,
        })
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
