# Phase 3.2.1 — Test Matrix

All new tests are deterministic and use temporary SQLite stores/datasets outside the repository.

## AUDIT32-001 — EOF full-source verification

| Test | Setup / operation | Expected | Result |
|---|---|---|---|
| `verify_checks_full_source_hash_for_eof_covering_non_complete_states` | complete store → set `in_progress` at EOF → corrupt `full_source_hash`; verify | corrupt 13, `SOURCE_IDENTITY_HASH_MISMATCH`, hash not repaired | PASS |
| same test | failed ingestion with invalid record at EOF → corrupt `full_source_hash`; verify | corrupt 13, `SOURCE_IDENTITY_HASH_MISMATCH` | PASS |
| same test | genuinely incomplete checkpoint (`RECORD_TOO_LARGE`, offset 3/10); verify | intact, not misclassified | PASS |
| `in_progress_with_final_checkpoint_is_recoverable_not_corrupt` | valid in-progress EOF state; verify + resume | intact; resume completes | PASS |
| existing `verify_detects_source_identity_tampering` | complete ingestion with corrupted full source hash | corrupt 13 `SOURCE_IDENTITY_HASH_MISMATCH` | PASS |
| `final_source_hash_guard_blocks_complete_without_metadata_change` (unit) | after first batch commit, tamper stored `full_source_hash` without touching source file metadata; continue to EOF | final guard returns `RESUME_SOURCE_CHANGED` 16; not complete; state in_progress; verify corrupt 13 | PASS |

## AUDIT32-002 — Orphans in all tables

| Test | Setup / operation | Expected | Result |
|---|---|---|---|
| `verify_detects_orphan_source_identity_and_legacy_tables` | `PRAGMA foreign_keys=OFF`; insert orphan `source_identities` only | metadata_inconsistent 14 `ORPHAN_SOURCE_IDENTITIES`; row preserved | PASS |
| same test | insert orphan `legacy_source_ingestions` only | metadata_inconsistent 14 `ORPHAN_LEGACY_INGESTIONS`; row preserved | PASS |
| same test | insert both orphan types | metadata_inconsistent 14 both codes; rows preserved | PASS |
| existing `verify_detects_orphan_records_empty_lines_and_checkpoints` | orphans in records/empty_lines/checkpoints | metadata_inconsistent 14 existing codes | PASS |
| existing valid new and migrated legacy store verify tests | normal modern store and migrated legacy store | intact 0 | PASS |

## AUDIT32-003 — Explicit migration

| Test | Setup / operation | Expected | Result |
|---|---|---|---|
| `legacy_store_migrates_evidence_and_blocks_resume_without_source_identity` | legacy store; `Store::open` and `Store::init` | `STORE_MIGRATION_REQUIRED` 21; no tables written | PASS |
| same test | explicit `Store::migrate` twice; `Store::open`; verify; new ingestion | idempotent; intact 2 records; legacy row 1; new source identity row 1 | PASS |
| `legacy_in_progress_ingestion_without_source_identity_is_not_resumed` | legacy partial store; open requires migration; migrate; verify; resume | open 21; verified intact legacy; resume 16 `SOURCE_IDENTITY_UNAVAILABLE`; state unchanged | PASS |
| `partial_migration_state_is_rejected_without_losing_evidence` | only one migration table present; open and migrate | `STORE_CORRUPT` 13; 2 records preserved | PASS |
| `failed_source_identity_migration_can_be_retried_without_losing_evidence` | legacy read-only; open returns 21 without write; migrate fails 20 and rolls back; fix perms; migrate retry | no tables after failed migrate; retry succeeds; verify intact; legacy row 1 | PASS |
| `cli_legacy_store_requires_explicit_migration_even_read_only` | CLI verify/inspect/init/migrate on chmod 444 legacy store; restore; migrate; verify/inspect | verify JSON `migration_required` 21; inspect/init 21; migrate read-only 20; no tables created; post-migration verify/inspect 0; 2 records preserved | PASS |

## AUDIT32-004 — Legacy trust model

| Test / documentation | Expected | Result |
|---|---|---|
| `legacy_marker_tampering_is_detected_or_limited_consistently` | deleting source identity alone → `SOURCE_IDENTITY_MISSING` 14; adding legacy row + deleting source identity → accepted under unauthenticated DB-write limitation (AUDIT3-009) | PASS; documented in `security-review.md`, `SECURITY.md`, ADR-0019/0020 |
| README/README.es/SECURITY/ADR/audit remediation wording | no claim of authenticated legacy markers or malicious-DB-admin protection | Updated |

## Full suite

Previous 165 tests preserved; 5 new regression tests added, total **170** (44 lib unit, 11 cli_ingest, 10 cli_store, 20 cli_validate, 8 hashing_api, 22 ingest_api, 23 store_api, 32 validation_api). Migration tests were updated to the explicit-migration contract without weakening assertions.
