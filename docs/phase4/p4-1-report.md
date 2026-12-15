# P4-1 — Read-Only Snapshot and Ordered Evidence Reader Report

**Status:** P4-1 completed. Production code added for read-only SQLite access, ordered frame merge/invariant validation and evidence classification. No CLI command, reconstruction output, replay, manifest or schema migration implemented yet.

## Implemented

- `src/store.rs`: `open_read_only_connection` using `SQLITE_OPEN_READ_ONLY`, busy timeout, `foreign_keys=ON`, existing schema/migration validation via `load_meta`; no WAL/DDL/write pragmas.
- `src/reconstruct.rs` (new module): `VerificationLevel`, `Phase4Error` (exit codes 22–26 add enterprise in validation.rs), read-only snapshot transaction, ingestion/source-identity/legacy/checkpoint metadata validation, ordered streaming merge of `records` and `empty_lines` by `payload_start`, frame invariant checks (offset continuity, no gaps/overlaps/duplicates, payload/framing lengths, terminators, NONE-only-final, sequential line/record indices, validation status, counts/checkpoint), and state classification (`complete`, `in_progress_at_eof`, modern verified vs migrated legacy internal-only, partial/failed/unmigrated rejection).
- `src/lib.rs`: exports `reconstruct`.
- Unit tests: ordered framing/counts; modern EOF in-progress; partial modern rejection; migrated legacy classification; corrupt line rejection; missing ingestion; gap rejection.

## Not yet implemented

- No reconstruction output engine/API writer (P4-2).
- No CLI `store reconstruct` or publication primitives (P4-3).
- No manifest/canonical codec (P4-4), replay (P4-5/6), verify-replay (P4-7).
- No schema changes/migration. Existing 170 tests preserved.

## Acceptance checks

- Database is opened read-only; no writes/migrations; snapshot transaction held for a scan.
- Frame order deterministic; memory bounded per row (one record/pending row plus metadata).
- Invalid evidence/offsets/framing/counts/eligibility rejected with typed Phase4Error codes/exit codes.
- Existing CLI commands and tests unchanged; build/test/fmt/clippy validation recorded in final phase report/commit.
