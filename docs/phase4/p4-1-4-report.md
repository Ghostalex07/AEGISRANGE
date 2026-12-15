# P4.1.4 — Independent Re-Audit and Phase 4.1 Closure Report

**Status:** completed. Re-audit recorded in [Phase 4.1 Independent Re-Audit](../audits/phase4-1-independent-reaudit.md); all original findings AUDIT4-001..006 are remediated. No production code, SQLite schema/migration, dependency or unsafe-code changes in P4.1.4.

## 1. Re-audit summary

- Independent read-only `security-auditor` review at `cd4ed3381e8768806636a0430d0ad51c0665d411` inspected the remediated source/tests/docs for AUDIT4-001..006 and regressions (static only: reviewer shell access was denied).
- Operator runtime verification separately re-ran `tests/phase4_1_integrity.rs` (4 tests) and `tests/phase4_1_hardening.rs` (3 tests), tested a sparse 16 MiB malformed manifest (`verify-replay` exit 24, 0.00s, 4,608 KB max RSS), manually tampered an orphan row (reconstruct exit 14, zero stdout) and dataset path (replay exit 14, no output/manifest), and reran the benchmark script comparing all seven workloads' deterministic manifest fields.
- Final finding statuses: AUDIT4-001 **FIXED**, AUDIT4-002 **FIXED** (selected ingestion), AUDIT4-003 **FIXED**, AUDIT4-004 **FIXED**, AUDIT4-005 **FIXED** after P4.1.4 residual doc corrections, AUDIT4-006 **FIXED** after regenerating raw results with the committed script schema.
- Residual non-blocking items documented in the re-audit: operator-trusted parent directory/concurrent filesystem TOCTOU boundary, selected-ingestion metadata scope vs store-wide `verify`, repeated orphan scan cost, and single-run benchmark timing nature.

## 2. P4.1.4 residual corrections

- Added `docs/audits/phase4-1-independent-reaudit.md` and this report; added them to the docs index and updated README/docs links.
- Fixed `docs/phase4/report.md` malformed report link and status; preserved original audit findings unchanged.
- Corrected `docs/phase4/p4-1-1-report.md` temporary-file claim to match actual test assertions.
- Clarified `AGENTS.md` historical Phase 3.1 orphan scope vs Phase 3.2.1's five-table extension.
- Regenerated `docs/phase4/benchmark-results.json` using current `scripts/benchmark_phase4.py` so every measurement includes `time_utility_wall_s` and exact environment/binary/HEAD fields; updated `docs/phase4/p4-1-3-report.md` environment/table values for that single-run regeneration (manifest hashes/IDs deterministic and unchanged).

## 3. Final validation

- `cargo fmt --all -- --check`
- `cargo clippy --locked --all-targets --all-features -- -D warnings`
- `cargo test --locked` (243 tests, including all 170 pre-Phase-4 tests)
- `cargo build --release --locked`
- `git diff --check`
- Existing Phase 3 hash domains/schema `aegis.store/v1` unchanged; `#![forbid(unsafe_code)]`; no new dependencies; no Phase 5 features.

## 4. Acceptance

Phase 4.1 remediation P4.1.1–P4.1.4 complete with preserved audit history, concrete runtime/static evidence, reproducible benchmarks and honest accepted limitations; no external audit/fuzzing claim.
