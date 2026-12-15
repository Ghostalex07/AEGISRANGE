# Phase 4 — Storage and Migration Design

**Status:** implemented in Phase 4 with **no SQLite schema change**; see [p4-8-report.md](p4-8-report.md). Read-only access and explicit legacy migration behavior are unchanged.

## 1. Decision: no new SQLite tables in Phase 4

Replay and reconstruction are **deterministic read-only functions** of an immutable evidence snapshot:

```text
replay_input + replay_contract/config  ->  bytes + manifest + replay_id
```

Persisting replay runs in SQLite would add mutable state, write permission requirements for replay/verify, foreign keys/orphan checks, retention/cleanup, and a schema migration for every existing store, while adding no guarantee needed to verify a
reconstruction or manifest. The manifest is therefore a **self-contained deterministic JSON artifact** produced only on explicit `--manifest <FILE>`; the store remains read-only during reconstruction/replay/verify-replay.

Consequences:

- No SQLite schema migration or schema contract change in Phase 4. Read-only validation was extended in Phase 4.1 so `reconstruct`, `replay` and `verify-replay` enforce the same existing orphan/five-table, ingestion-metadata and exact schema-structure checks as `verify` (shared read-only helpers; exit 14/13, no writes or repair).
- The explicit migration contract from Phase 3.2.1 (`STORE_MIGRATION_REQUIRED`, exit 21; explicit `store migrate`) remains intact and unchanged.
- Existing evidence tables/hash contracts/schema version `aegis.store/v1` are not reinterpreted or modified.
- Ledger/history of multiple replay runs is deferred; replay manifests are files that can be archived/bundled by the operator. If a future phase requires queryable replay history, it must introduce an explicit additive migration; a non-binding sketch is provided in §5.

## 2. Read-only access strategy

Phase 4 read commands use `open_read_only_connection(path)` (`src/store.rs`):

- SQLite open flag `SQLITE_OPEN_READ_ONLY` (and/or documented URI `mode=ro` approach; no network/file writes), `busy_timeout`, `foreign_keys=ON` read checks; do **not** execute `PRAGMA journal_mode=WAL` or schema DDL on this connection.
- Validate `schema_meta`, exact core schema objects/DDL, source identity tables and migration state reading only. Legacy/unmigrated stores still return `STORE_MIGRATION_REQUIRED` (21) and require explicit `store migrate`; verify/inspect/replay never migrate. Invalid/missing/extra schema objects or altered DDL fail closed before evidence reads.
- Validate ingestion metadata (canonical dataset path, limits/config fingerprint, ingestion ID), all five child tables for orphan rows using `NOT EXISTS` independent of foreign-key pragma, ordered frame invariants, checkpoint and source identity before any output.
- Start one read transaction (first `SELECT`) and keep it open for both pre-verification and emission/verification passes, so SQLite provides a consistent historical snapshot while other connections may write; no write locks are taken. (SQLite read transaction snapshot behavior: `sqlite.org/lang_transaction.html`.)
- `store verify`/`inspect` existing behavior is not changed in Phase 4 except if a later hardening step chooses to migrate them to read-only open; this design proposes using read-only open for the new Phase 4 commands without altering existing CLI contracts.

## 3. Evidence queries and indexes

Existing schema already supports ordered frame reads:

- `records`: primary key `(ingestion_id, record_index)`, index `idx_records_ingestion_start(ingestion_id, payload_start)`;
- `empty_lines`: primary key `(ingestion_id, line_number)`, index `idx_empty_lines_ingestion_start(ingestion_id, payload_start)`;
- `ingestions` unique `dataset_path` and PK `ingestion_id`;
- `checkpoints` PK `ingestion_id`;
- `source_identities` PK `ingestion_id`.

Phase 4 uses two prepared `SELECT` queries per ingestion ordered by `payload_start`, merging them with a streaming iterator:

```sql
SELECT record_index, line_number, payload_start, payload_len, payload_end,
       terminator, terminator_len, next_offset, payload, payload_hash,
       record_hash, validation_status, issue_code, issue_message
FROM records WHERE ingestion_id = ?1 ORDER BY payload_start;

SELECT line_number, payload_start, terminator, terminator_len, next_offset
FROM empty_lines WHERE ingestion_id = ?1 ORDER BY payload_start;
```

No new indexes are required. Queries are read-only, parameterized and bounded to one ingestion; no full-table scans are needed with existing indexes. Per-record `payload` BLOB is read one row at a time; memory is O(largest record + fixed buffers), not O(N).

## 4. Manifest file storage and safety

Manifest is a **canonical JSON file** (exact serialization and hashes in `replay-contract.md` §3–6), written only when `--manifest <FILE>` is requested after successful replay output. Phase 4.1 defines the combined public protocol as **manifest-last commit marker**, not two-file atomicity:

- explicit user-selected output and manifest paths; both must be absent, distinct, non-symlink, and not resolve to the SQLite store or source dataset (physical identity checks where possible);
- output and manifest temp files are created exclusively via `OpenOptions::create_new` on hidden sibling names in their target parents (`O_CREAT|O_EXCL` on a new leaf; no explicit `O_NOFOLLOW` flag, though an exclusively created new leaf cannot be a pre-existing symlink; same filesystem for rename); both are fully written/verified/synced **before** either target is published;
- publish output first with no-replace rename, then publish manifest with no-replace rename; manifest existence is the commit marker for a completed replay; if manifest publish fails after output publish, attempt to remove the just-published output (safe because it did not exist before) and report distinct `REPLAY_PUBLICATION_INCOMPLETE` (exit 26); if cleanup fails, report the uncommitted output path explicitly;
- process termination between renames leaves output without manifest = uncommitted output; temp files may remain; never treat it as committed;
- stdout+manifest: pre-verify all evidence; emit stdout bytes; write/publish manifest only after stdout completes; stdout failure/broken pipe means no manifest and exit 26 when manifest was requested (stdout cannot be rolled back); stdout only retains existing BrokenPipe policy;
- manifest-only without output is not supported; `verify-replay` only reads/verifies manifests;
- canonical manifest JSON uses strict UTF-8/no BOM/no whitespace/lexicographic keys/etc.; parsed manifest input is hard-capped at 65,536 bytes (`MAX_MANIFEST_BYTES`) and must be a regular file for `verify-replay`; `manifest_hash` covers canonical body excluding `manifest_hash`/`replay_id`; `replay_id` derives from `manifest_hash`; no recursion and no timestamps/paths/host values.

No database transaction spans output files; evidence snapshot consistency is provided by the SQLite read transaction. Single-file output publication is atomic via temp+no-replace rename; two-file publication is manifest-last commit marker with explicit incomplete/failure outcomes, not atomic two-file transaction.

## 5. Deferred future schema sketch (NOT proposed for Phase 4)

If later phases need queryable replay history/experiments (e.g., Phase 5/6), an additive explicit migration could add a table like the sketch below. It is **not** part of Phase 4 and must not be implemented without a review/ADR and migration tests:

```sql
-- FUTURE SKETCH ONLY, NOT IMPLEMENTED
CREATE TABLE replays (
    replay_id TEXT PRIMARY KEY,
    ingestion_id TEXT NOT NULL REFERENCES ingestions(ingestion_id) ON DELETE CASCADE,
    replay_contract TEXT NOT NULL,
    manifest_contract TEXT NOT NULL,
    ingestion_state TEXT NOT NULL CHECK (ingestion_state IN ('complete','in_progress_at_eof')),
    verification_level TEXT NOT NULL CHECK (verification_level IN ('modern_source_verified','legacy_migrated_internal_only')),
    source_contract TEXT,
    full_source_hash TEXT,
    replay_config_fingerprint TEXT NOT NULL,
    input_evidence_hash TEXT NOT NULL,
    output_stream_hash TEXT NOT NULL,
    manifest_hash TEXT NOT NULL,
    byte_count INTEGER NOT NULL CHECK (byte_count >= 0),
    record_count INTEGER NOT NULL CHECK (record_count >= 0),
    empty_line_count INTEGER NOT NULL CHECK (empty_line_count >= 0),
    status TEXT NOT NULL CHECK (status = 'complete'),
    CHECK ((verification_level = 'modern_source_verified' AND source_contract IS NOT NULL AND full_source_hash IS NOT NULL)
        OR (verification_level = 'legacy_migrated_internal_only' AND source_contract IS NULL AND full_source_hash IS NULL))
);
CREATE INDEX idx_replays_ingestion ON replays(ingestion_id);
```

Such a future migration would require: schema version/validation updates, `verify_orphans` coverage, explicit migration behavior compatible with Phase 3.2.1, read-only verify/inspect handling, migration rollback tests and schema CHECK tests. It is intentionally out of Phase 4 scope.

## 6. Compatibility and migration behavior

| Situation | Phase 4 behavior |
|---|---|
| Current store (schema `aegis.store/v1`, source tables present) | Read-only access; no migration; reconstruct/replay/verify-replay available for eligible ingestions |
| Legacy store without source tables | Existing `STORE_MIGRATION_REQUIRED` (exit 21), no writes; explicit `store migrate` required first |
| Partial source-identity migration state | Existing `STORE_CORRUPT` (13), fail closed |
| Legacy complete ingestion after `store migrate` | Internal verification only; manifest/report marks `verification_level=legacy_migrated_internal_only`, `source_contract=null`, `full_source_hash=null`; no modern source proof |
| Legacy in-progress/failed ingestion | Not reconstructable/replayable; existing resume restrictions remain |
| Older/newer store schema or hash contract | Reject with existing incompatible-version/integrity error; never reinterpret hashes/rows |
| Existing evidence DB with extra future replay table ignored/unknown schema | Not in Phase 4; future migration must validate exact schema; Phase 4 does not create or expect replay tables |

## 7. Transaction boundaries and integrity invariants

- Store reads: single read transaction snapshot for verify+emit; no writes; no repair.
- File writes: temp-file lifecycle independent for `--output` and `--manifest`; both temp files are completely built/verified/synced before either target is published. Output is published (no-replace) before manifest; the manifest content reflects the fully emitted/recomputed output hash and counts and is the commit marker.
- No persisted replay state to become partially committed; crash/interruption leaves at most a temp file (cleanup best-effort) and no false manifest; re-run from scratch is safe/idempotent.
- Existing evidence transaction/checkpoint/migration logic in `src/store.rs` untouched; no migration means no migration failure mode added.

## 8. Why not SQLite manifest persistence now (summary)

1. Replay verification can recompute everything from evidence, so a DB row is not needed as proof.
2. Adding tables breaks read-only simplicity and requires migration/version handling for all stores, including legacy explicit-migration semantics and orphan/schema validation.
3. Replay history/query needs are not yet defined (Phase 4 scope is a single deterministic replay/manifest).
4. A JSON manifest is portable, reviewable/attachable to a report, and does not mutate the evidence store; a future SQLite history table can index/import manifests if needed.
