# P4.1.2 — Bounded Manifest Input and Strict Schema Structure Report

**Status:** completed. Addresses AUDIT4-003 (unbounded manifest read/allocation) and AUDIT4-004 (schema validator accepted extra objects/altered DDL).

## Changes

- `src/replay_manifest.rs`:
  - Added `pub const MAX_MANIFEST_BYTES: usize = 64 * 1024` (65,536 bytes).
  - All semantic/verification manifest parses enforce the cap before BOM/UTF-8/JSON parsing, returning `REPLAY_MANIFEST_INVALID` (exit 24).
  - Parser skips JSON whitespace before the root `{` so leading and trailing insignificant whitespace have symmetric semantic behavior; canonical formatting remains a separate diagnostic (`canonical_format=false`).
- `src/cli.rs`: `verify-replay` now uses `read_manifest_bounded`: `metadata` regular-file check before opening (rejects directories/FIFOs/devices without blocking), metadata size cap, bounded `Read::take(MAX+1)` read, and oversize rejection as `REPLAY_MANIFEST_INVALID` (24). Missing/unreadable paths retain I/O exit 3.
- `src/replay.rs`: `verify-replay --output` validates the output path is a regular file before reading (pre-check avoiding FIFO block, plus opened-file metadata check) and rejects non-regular outputs with I/O exit 3 read-only.
- `src/store.rs`: `validate_schema_structure` now enforces an exact object allowlist and normalized expected DDL equality: required/optional tables and explicit indexes, SQLite autoindexes, exact columns/constraints/checks and FK definitions, rejecting extra tables/views/triggers/indexes and altered DDL while preserving valid modern and explicitly migrated legacy stores. No schema change or migration.
- `docs/phase4/replay-contract.md`: documented the hard manifest bound, regular-file read-only output requirement and whitespace semantics.

## Tests

`tests/phase4_1_hardening.rs` (3 integration tests):
- exact 65,536-byte bounded manifest accepted both through parser and CLI (non-canonical diagnostic), 65,537-byte parse/CLI rejected with exit 24, sparse 16 MiB malformed manifest rejected quickly with exit 24, leading/trailing whitespace equivalent;
- directory/FIFO manifest and directory/`/dev/zero` output paths rejected with exit 3 and structured `output_io_error` reports, no blocking or mutation;
- extra table/view/trigger/index and missing index rejected; altered `records` terminator `CHECK` with identical columns/index recreated rejected as altered DDL; reconstruct and replay both return `STORE_CORRUPT`/exit 13 with no output.

## Validation

- `cargo fmt --all -- --check`
- `cargo clippy --locked --all-targets --all-features -- -D warnings`
- `cargo test --locked` (243 tests)
- `cargo build --release --locked`
- `git diff --check`

No schema migration, dependencies or unsafe code added; existing Phase 4 tests and prior 170 tests remain green. AUDIT4-001/002 from P4.1.1 remain covered by `tests/phase4_1_integrity.rs`.
