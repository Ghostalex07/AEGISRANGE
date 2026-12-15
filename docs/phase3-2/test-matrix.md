# Phase 3.2 — Adversarial Test Matrix

All tests use temporary SQLite stores/datasets and are deterministic (no sleeps or timing races). Synchronization uses the internal after-commit hook or a chunked `Read` implementation.

## 1. Mandatory scenarios

| ID | Scenario | Initial conditions | Operation | Expected result | Actual result |
|---|---|---|---|---|---|
| T3.2-01 | Same-size modification in unprocessed suffix | Partial store: first record (`{"a":1}\n`) committed; source `{"a":1}\n{"b":2}\n` | Rewrite suffix to `{"b":3}\n` (same size); resume | Reject before writes, exit 16, state `in_progress`, 1 record | `resume_rejects_same_size_suffix_change_and_allows_restore`: exit 16 `RESUME_SOURCE_CHANGED`, state unchanged |
| T3.2-02 | Same-size modification in processed prefix | Partial store; processed prefix `{"a":1}\n` | Rewrite prefix byte same size; resume | Reject exit 16 / checkpoint invalid before writes | Existing `resume_rejects_corrupted_record_offset_and_prefix_hash_without_repair` and source prefix check; rejected |
| T3.2-03 | Truncation | Partial store; 16-byte file | Truncate to 8 bytes; resume | Reject exit 16 | Existing `resume_rejects_changed_truncated_extended_or_reconfigured_sources`: `RESUME_SOURCE_CHANGED` |
| T3.2-04 | Extension | Partial store; 16-byte file | Append `\n`; resume | Reject exit 16 | Same existing test: `RESUME_SOURCE_CHANGED` |
| T3.2-05 | Atomic rename/replacement | Partial store; source path | Write replacement temp same size/different suffix and `rename` over source; resume | Reject exit 16 | `cli_resume_rejects_same_size_mutation_atomic_replacement_and_hardlink`: exit 16 `RESUME_SOURCE_CHANGED` |
| T3.2-06 | Symlink replacement | Partial store | Remove source and replace with symlink to same-content file; ingest again | Path layer rejects symlink exit 3 before store | `cli_resume_rejects_deleted_replaced_symlink_and_unreadable_sources`: exit 3 `SYMLINK_REJECTED` |
| T3.2-07 | Hardlink mutation | Partial store | Create hardlink alias; modify content through alias same size; resume via original path | Full hash mismatch exit 16 | `cli_resume_rejects_same_size_mutation_atomic_replacement_and_hardlink`: exit 16 |
| T3.2-08 | Modification while ingestion is running | Fresh ingest, buffer=1, batch=1 | Deterministic after-commit hook mutates unread suffix to same-size new version; continue | No `complete`; exit 16; mixed batch rolled back; only committed prefix remains | `modification_during_ingestion_is_detected_and_never_marks_complete`: exit 16, state `in_progress`, 1 record; restoring original suffix resumes to complete |
| T3.2-09 | Modification immediately before resume | Partial store with stored full hash of version 1 | Replace source with version 2 same size; resume immediately | Reject exit 16 without DB writes | T3.2-01 test: rejected, checkpoint/records unchanged |
| T3.2-10 | Modification during source verification | Stored full hash of original 20,000-byte source | `MutatingSource` returns original first chunk then mutates unread suffix; scan + `check_source_scan` | Full hash differs; verification rejects exit 16 | `source_scan_reports_read_failure_size_change_and_mutation_during_verification`: `RESUME_SOURCE_CHANGED` |
| T3.2-11 | Process interruption and resume | Fresh ingest batch=1 | After-commit hook injects simulated interruption after first batch; reopen and resume | Resume completes, no duplicates/omissions; checkpoint coherent | Existing `resume_after_interruption_completes_without_duplicates_or_omissions`: passes; source identity verified |
| T3.2-12 | Source deletion | Partial store | Delete dataset path; run ingest | Exit 3 `OPEN_IO_ERROR`, store unchanged | `cli_resume_rejects_deleted_replaced_symlink_and_unreadable_sources`: exit 3 |
| T3.2-13 | Permission changes | Partial store, Unix non-root | `chmod 000` source; run ingest; restore permissions | Exit 3 `OPEN_IO_ERROR` when OS denies read; no store mutation | CLI test: exit 3 `OPEN_IO_ERROR` in non-root environment (skips read assertion only if privileged process can still read) |
| T3.2-14 | Inability to establish source identity | `Failing` reader / short source | Scan source identity; expect error | Read failure `STORE_IO_ERROR` exit 3; size mismatch `RESUME_SOURCE_CHANGED` exit 16 | `source_scan_...` unit test: codes/exits as expected |
| T3.2-15 | Recovery after failed verification | Partial store; source mutated to v2 | First resume fails (T3.2-01); restore original v1 bytes; resume | Fails preserve state; restored source resumes to complete without duplicates | `resume_rejects_same_size_suffix_change_and_allows_restore`: resume succeeds after restore; `verify` intact |
| T3.2-16 | Source identity tampering in store | Complete store | Tamper `full_source_hash`, `source_contract`, `source_size`, or delete row; `verify` | `SOURCE_IDENTITY_HASH_MISMATCH`/contract/size/missing; non-intact; no repair | `verify_detects_source_identity_tampering`: all 4 cases detected (Corrupt 13 or MetadataInconsistent 14) |
| T3.2-17 | Legacy v1 migration (complete) | Store from Phase 3.1 with source tables dropped | Open with new binary; verify; ingest second dataset | Additive migration preserves evidence; legacy complete intact; new ingestion has source identity | `legacy_store_migrates_evidence_and_blocks_resume_without_source_identity`: passes |
| T3.2-18 | Legacy v1 migration (in progress) | Partial old store without source tables | Open/migrate; attempt resume | Reject `SOURCE_IDENTITY_UNAVAILABLE` exit 16; evidence/checkpoint unchanged | `legacy_in_progress_ingestion_without_source_identity_is_not_resumed`: passes |
| T3.2-19 | Partial/interrupted migration state | Store with only `source_identities` table (one of two) | Open store | Fail closed `STORE_CORRUPT`; evidence remains 2 records | `partial_migration_state_is_rejected_without_losing_evidence`: passes |
| T3.2-20 | Failed migration and retry | Old store chmod 0444 | Open (migration fails, rollback); chmod writable; open again | First fails without creating tables/losing records; retry migrates, verify intact, legacy row present | `failed_source_identity_migration_can_be_retried_without_losing_evidence`: passes |
| T3.2-21 | Source hash domain separation | In-memory input | `source_hash` vs `prefix_hash`/`payload_hash`, incremental vs direct, 1-byte change | Distinct domains; incremental equals direct; 1-byte change changes hash | `source_hash_uses_its_own_domain_and_is_incremental`: passes |

## 2. Regression suite

Existing 154 tests for Phases 0–3.1 are preserved and pass. Total suite after Phase 3.2: **165 tests**:

- `src/` unit tests: 43
- `tests/cli_ingest.rs`: 11
- `tests/cli_store.rs`: 9 (2 new)
- `tests/cli_validate.rs`: 20
- `tests/hashing_api.rs`: 8 (1 new)
- `tests/ingest_api.rs`: 22
- `tests/store_api.rs`: 20 (5 new)
- `tests/validation_api.rs`: 32

## 3. Determinism and limitations

- No sleeps or wall-clock timing assertions.
- Concurrent ingestion mutation uses the internal deterministic `after_commit` hook with `read_buffer_bytes=1` so the unread suffix is actually re-read after modification.
- Modification during verification uses a custom `Read` that mutates unread content between chunks, not thread timing.
- Permission-change test relies on standard non-root Unix permissions; privileged roots may bypass file mode checks and that assertion is skipped only in that case.
- No real power-loss/hardware-flush test; no filesystem-level snapshot or OS lock test because the implementation neither uses nor claims them.
