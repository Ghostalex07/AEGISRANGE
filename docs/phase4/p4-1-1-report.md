# P4.1.1 — Integrity Consistency Remediation Report

**Status:** completed. Resolves AUDIT4-001 (orphan rows) and AUDIT4-002 (ingestion metadata validation) with shared read-only checks and regression tests. No SQLite schema changes, migration, dependency additions, unsafe code or hash-contract changes.

## Changes

- `src/store.rs`:
  - Added `OrphanIssue` and `find_orphan_rows(conn)` shared read-only query for all five child tables (`records`, `empty_lines`, `checkpoints`, `source_identities`, `legacy_source_ingestions`) using `NOT EXISTS` independent of `PRAGMA foreign_keys`. Existing `verify_orphans` now consumes this helper, preserving `store verify` issue codes/messages/behavior.
  - Added `ingestion_metadata_issues(...)` shared helper validating canonical `dataset_path`, non-negative stored limits matching `config_fingerprint`, and recomputed `ingestion_id(dataset_path, config_fingerprint) == ingestion_id`. Existing `verify_ingestion` consumes this helper, preserving `store verify` issue codes.
- `src/reconstruct.rs`:
  - `load_ingestion` now loads stored `max_file_bytes`/`max_record_bytes`/`max_records`.
  - `scan_evidence_connection` validates the selected ingestion exists, then validates ingestion metadata through the shared helper, then rejects any orphan row across all five child tables with `EVIDENCE_METADATA_INCONSISTENT` (exit 14) before emitting bytes or values. No rows are deleted or repaired; connection remains read-only.
  - All Phase 4 paths (`store reconstruct`, `store replay`/`ReplaySource`, `verify-replay`) use the shared scan and therefore enforce the same invariants.
- `tests/phase4_1_integrity.rs` (4 integration tests):
  - Inserts each of the five orphan types with `PRAGMA foreign_keys=OFF` and verifies `store verify`, reconstruct, replay and verify-replay reject consistently with exit 14, no output bytes/targets/manifests, and no repair.
  - Tampers `dataset_path`, `config_fingerprint`, each stored max limit, `ingestion_id` (with repointed child rows), `initial_source_size`, and source identity size; verifies all Phase 4 operations reject with exit 14 `EVIDENCE_METADATA_INCONSISTENT` without output. `store verify` independently rejects the same stores (metadata-inconsistent 14 or checkpoint-invalid 15 for the config fingerprint mismatch, matching existing Phase 3 behavior).
  - Exercises CLI commands for orphan and metadata tampering, checking no output bytes and final targets absent (temporary-file cleanup is covered by the CLI/publication suites).
  - Verifies legitimate migrated legacy complete evidence remains usable as `legacy_migrated_internal_only` with null source fields.

## Validation

- `cargo test --locked --test phase4_1_integrity` passed (4/4).
- Full validation gates: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, `cargo test --locked` (**240 tests**: 236 prior + 4 new), `cargo build --release --locked`, `git diff --check`.

## Acceptance

- AUDIT4-001 and AUDIT4-002 remediated; shared validation used by Phase 3 verify and Phase 4 read paths.
- Existing `store verify` behavior/issue codes retained; valid modern/legacy stores unaffected; read-only/no-repair preserved; no schema or hash-domain changes.
