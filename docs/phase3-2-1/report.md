# Phase 3.2.1 — Verification & Migration Hardening Report

**Date:** 2026-12-15

**Scope:** resolve AUDIT32-001…005 from the independent Phase 3.2 audit; no Phase 4 features.
**Status:** implemented, validated, committed and pushed. **170 tests passing.**

## 1. Overall status

**PASS.** Both MEDIUM findings are fixed with deterministic regressions; explicit migration resolves AUDIT32-003; legacy trust-model documentation is corrected (AUDIT32-004); regression coverage addresses AUDIT32-005.

## 2. AUDIT32-001 — Full source hash at EOF

- **Root cause:** `verify_ingestion` gated `SOURCE_IDENTITY_HASH_MISMATCH` on `state == IngestionState::Complete`, skipping EOF-reachable `in_progress` (and failed) evidence that covers the full source.
- **Fix:** track exact reconstructed source bytes (`payload.len() + terminator.len()` per record and empty-line terminators). Whenever `reconstructed_source_len == initial_source_size`, compare the source-domain hash reconstructed from persisted frames with `source_identities.full_source_hash`, regardless of status. Mismatch → `corrupt` 13 `SOURCE_IDENTITY_HASH_MISMATCH`. Genuinely incomplete checkpoints continue to verify as valid `in_progress` without false source-hash comparison.
- **Tests:** `verify_checks_full_source_hash_for_eof_covering_non_complete_states` (in_progress EOF valid/invalid? see test), `final_source_hash_guard_blocks_complete_without_metadata_change`; `in_progress_with_final_checkpoint_is_recoverable_not_corrupt`; existing complete invalid/valid hash tests.
- **Result:** corrupted `in_progress` at EOF now returns `corrupt` exit 13 with `SOURCE_IDENTITY_HASH_MISMATCH` (previously `intact`); hash preserved (no repair). Incomplete checkpoint still `intact`.

## 3. AUDIT32-002 — Orphan rows in all evidence tables

- **Root cause:** `verify_orphans` hard-coded only `records`, `empty_lines`, `checkpoints`.
- **Fix:** added `source_identities` → `ORPHAN_SOURCE_IDENTITIES` and `legacy_source_ingestions` → `ORPHAN_LEGACY_INGESTIONS` to the explicit `NOT EXISTS` orphan queries; rows are reported (metadata_inconsistent 14) and never deleted; works even when inserted with `PRAGMA foreign_keys=OFF`.
- **Tests:** `verify_detects_orphan_source_identity_and_legacy_tables` (source-only, legacy-only, both; rows preserved); existing orphans test for the other three tables; valid new and migrated legacy stores still verify intact.
- **Result:** each orphan case returns metadata_inconsistent exit 14 with the expected code(s).

## 4. AUDIT32-003 — Explicit and predictable legacy migration

- **Before:** `Store::open`/`open_connection` called `ensure_source_identity_schema`; `store verify`/`inspect` on a legacy store wrote schema tables and legacy rows and failed read-only legacy verification with `STORE_WRITE_ERROR`.
- **After:**
  - new error `STORE_MIGRATION_REQUIRED` (exit **21**), verify status `migration_required`;
  - `store verify`, `store inspect`, `store init` (existing legacy) and `Store::open` do not write or migrate; return explicit migration-required error;
  - explicit `aegis store migrate <STORE>` / `Store::migrate(path)` is the only migration writer; additive transactional migration, idempotent, validates header/core schema before writes, fails closed on partial state, rolls back on read-only/failure, preserves evidence;
  - read-only legacy files return migration-required (21) for verify/inspect without requiring write permissions; explicit migrate returns `STORE_WRITE_ERROR` (20) and leaves no tables until permissions allow retry.
- **Tests:** `legacy_store_migrates_evidence_and_blocks_resume_without_source_identity`, `legacy_in_progress_ingestion_without_source_identity_is_not_resumed`, `partial_migration_state_is_rejected_without_losing_evidence`, `failed_source_identity_migration_can_be_retried_without_losing_evidence`, `cli_legacy_store_requires_explicit_migration_even_read_only`.
- **Docs:** `migration-contract.md`, ADR-0020.

## 5. AUDIT32-004 — Corrected legacy trust model

- Updated security documentation/ADR to state that `legacy_source_ingestions` is **compatibility metadata, not an authenticated trust anchor**. Deleting `source_identities` alone yields `SOURCE_IDENTITY_MISSING` (14); adding a legacy row plus deleting source identity is accepted as legacy under the documented unauthenticated-database-write limitation AUDIT3-009. No MAC/signature/key management added; no claim that legacy markers resist a malicious database administrator.
- **Tests/docs:** `legacy_marker_tampering_is_detected_or_limited_consistently` documents both behaviors; corrected `docs/phase3-2/security-review.md`, Phase 3.2.1 security review, SECURITY.md, ADR-0019/0020 wording.

## 6. AUDIT32-005 — Regression coverage

Added 5 new tests (total **170**): 44 lib unit, 11 cli_ingest, 10 cli_store, 20 cli_validate, 8 hashing_api, 22 ingest_api, 23 store_api, 32 validation_api. Existing 165 tests preserved (migration tests updated to the new explicit contract, no assertions weakened). Deterministic temp stores/datasets only; no sleeps.

## 7. Validation

- `cargo fmt --all -- --check`: OK
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: OK
- `cargo test --locked`: **170 passed, 0 failed**
- `cargo build --release --locked`: OK
- `git diff --check`: OK
- Relative documentation links verified; Mermaid diagrams unchanged (manual review; `mmdc` Chrome unavailable in this environment).
- `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`: not installed, not executed.

## 8. Dependencies and compatibility

No dependency changes (`Cargo.toml`/`Cargo.lock` unchanged). New exit code 21 additive; existing exit codes 0, 2–20 unchanged. Core SQLite evidence tables and hash contracts unchanged; source identity contract `aegis.source.v1` unchanged; migration schema remains additive.

## 9. GitHub delivery

Repository public; branch `main`; implementation commit `d8f9cbbc7faa63cc7df456624c2307a8aeb462f4` (`fix(phase3.2.1): harden verification and legacy migration`) pushed to https://github.com/Ghostalex07/AEGISRANGE. The audit remediation addendum and this report are updated in a follow-up documentation-only commit recording that implementation hash. Phase 4 not started.

## 10. Phase 4 readiness

Phase 3.2.1 is ready for independent verification; Phase 4 design may begin after acceptance. Phase 4 was not started.
