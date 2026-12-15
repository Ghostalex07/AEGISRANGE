# ADR-0020 — Explicit Legacy Migration and Verification Hardening (Phase 3.2.1)

- **Date:** 2026-12-15
- **Status:** accepted
- **Addresses:** AUDIT32-001, AUDIT32-002, AUDIT32-003, AUDIT32-004, AUDIT32-005
- **Related:** ADR-0019, `docs/audits/PHASE32-INDEPENDENT-AUDIT.md`, `docs/phase3-2-1/`.

## Context

The independent Phase 3.2 audit confirmed the core source-identity fix for AUDIT3-008 but found four defects:

1. `verify` compared `full_source_hash` only for `Complete` ingestions, so an `in_progress` ingestion at EOF with a corrupted full source hash returned `intact`.
2. `verify_orphans` checked only `records`, `empty_lines` and `checkpoints`, ignoring the new `source_identities` and `legacy_source_ingestions` tables.
3. `Store::open`/`open_connection` implicitly migrated legacy stores, meaning `verify`/`inspect` wrote schema tables and failed on read-only legacy files.
4. The legacy marker was described as preventing database downgrade although it is ordinary unauthenticated SQLite metadata within the AUDIT3-009 limitation.

## Decisions

### 1. Explicit migration command; read-only operations never migrate

- Add CLI command `aegis store migrate <STORE>` and library method `Store::migrate(path)`.
- `Store::init` on an existing legacy store, `Store::open`, `Store::verify`, `Store::inspect` and `open_connection` never create source-identity tables or legacy rows. They validate the core schema and return `STORE_MIGRATION_REQUIRED` (exit code **21**) with a message pointing to `aegis store migrate <STORE>`.
- A store with only one of the two migration tables is corrupt (`STORE_CORRUPT`, 13), not auto-repaired.
- `store migrate` performs the additive transactional migration (create `source_identities` + `legacy_source_ingestions`, record existing ingestion IDs as legacy), is idempotent on already migrated stores, validates full schema afterwards, and leaves evidence untouched. Read-only migration fails with `STORE_WRITE_ERROR` (20) and rolls back without creating tables.
- `store verify --format json` on a legacy store emits structured status `migration_required` and exit 21; text and `inspect` errors report `STORE_MIGRATION_REQUIRED`.
- Trade-off: users of an old store must run one explicit migration command before verify/inspect; in return verification/inspection do not silently mutate databases and read-only legacy files produce a precise compatibility error rather than requiring write permissions.

### 2. Full-source hash verification whenever evidence covers the full source

`verify_ingestion` tracks `reconstructed_source_len` as payload+terminator bytes actually reconstructed from stored frames. Whenever it equals `initial_source_size` (independent of ingestion status: `complete`, EOF-reachable `in_progress`, or a failed ingestion whose last persisted invalid record reaches EOF), `full_source_hash` is recomputed from the reconstructed bytes and compared to `source_identities.full_source_hash`. Mismatch is `SOURCE_IDENTITY_HASH_MISMATCH` / `corrupt` (13). Genuinely incomplete checkpoints (reconstructed length below initial size) remain valid `in_progress` and skip the full-source comparison because the complete source is not yet represented in evidence.

### 3. Orphan detection across all child tables

`verify_orphans` checks every child table with a foreign key to `ingestions`:

- `records` → `ORPHAN_RECORDS`
- `empty_lines` → `ORPHAN_EMPTY_LINES`
- `checkpoints` → `ORPHAN_CHECKPOINTS`
- `source_identities` → `ORPHAN_SOURCE_IDENTITIES`
- `legacy_source_ingestions` → `ORPHAN_LEGACY_INGESTIONS`

All produce `metadata_inconsistent` (14), do not delete or modify rows, and work even when rows were inserted with `PRAGMA foreign_keys=OFF`.

### 4. Legacy trust model documentation

Legacy classification is compatibility metadata used for consistency checks, not an authenticated provenance marker. Adding a row to `legacy_source_ingestions` and deleting a source identity row can downgrade verification only under the already-documented AUDIT3-009 limitation (attacker with SQLite write access can rewrite evidence/hashes consistently). Documentation is corrected to state this explicitly; no MAC/signature/key management is introduced.

## Consequences

- New exit code **21** (`STORE_MIGRATION_REQUIRED`) and status `migration_required`; existing exit codes 0, 2–20 remain unchanged.
- `store verify`/`inspect` on modern stores remain read-only at the row/schema level; on legacy stores they return an actionable error without writing. `store migrate` is the only migration writer.
- Verification now rejects corrupted source identity in EOF-covering non-complete states and reports orphans in every child table.
- Tests preserve all previous behavior except the intentionally replaced implicit-migration expectation; 170 tests pass.
- Legacy complete evidence remains internally verifiable after explicit migration but still lacks retroactive source identity proof; legacy in-progress ingestions remain non-resumable.

## Evidence

`src/store.rs`, `src/cli.rs`, `src/validation.rs`, `tests/store_api.rs`, `tests/cli_store.rs`, `docs/phase3-2-1/*`, `docs/audits/PHASE32-INDEPENDENT-AUDIT.md` remediation section.
