# Phase 3.2.1 — Verification Hardening

## AUDIT32-001: full-source hash at EOF

`verify_ingestion` now maintains `reconstructed_source_len` by adding the exact bytes (payload + terminator, including empty-line terminators) reconstructed from every persisted frame. The full source hash check applies whenever:

```text
reconstructed_source_len == initial_source_size
```

regardless of ingestion `status`:

- `complete` with full evidence: checked (existing behavior, now generalized);
- `in_progress` at EOF (batch boundary/crash before final transaction): checked; corrupt `full_source_hash` → `SOURCE_IDENTITY_HASH_MISMATCH` (status `corrupt`, exit 13), valid hash remains `intact`;
- `failed` whose persisted invalid record reaches EOF: checked;
- genuinely incomplete `in_progress` (`reconstructed_source_len < initial_source_size`): not misclassified; remains a valid partial state, no full-source comparison possible yet;
- checkpoint/frame offsets or counts inconsistent: existing metadata/checkpoint issues still reported; verification never writes/repairs.

`store verify` output still distinguishes `intact`, `corrupt`, `metadata_inconsistent`, `checkpoint_invalid`, `incompatible_version`, `migration_required`, `storage_access_error`.

## AUDIT32-002: orphan rows in all evidence tables

`verify_orphans` now checks all five tables with an `ingestion_id` foreign key to `ingestions`:

| Table | Issue code |
|---|---|
| `records` | `ORPHAN_RECORDS` |
| `empty_lines` | `ORPHAN_EMPTY_LINES` |
| `checkpoints` | `ORPHAN_CHECKPOINTS` |
| `source_identities` | `ORPHAN_SOURCE_IDENTITIES` |
| `legacy_source_ingestions` | `ORPHAN_LEGACY_INGESTIONS` |

Queries use `NOT EXISTS` against `ingestions` rather than relying on `PRAGMA foreign_keys`, so rows inserted from another connection with foreign keys disabled are detected. Each orphan group yields `metadata_inconsistent` (exit 14); rows are left intact (no automatic deletion).

## Tests

See [test-matrix.md](test-matrix.md). Key regressions:

- `verify_checks_full_source_hash_for_eof_covering_non_complete_states`
- `verify_detects_orphan_source_identity_and_legacy_tables`
- `final_source_hash_guard_blocks_complete_without_metadata_change`
- `cli_legacy_store_requires_explicit_migration_even_read_only`
- existing in-progress-at-EOF valid hash, complete valid/corrupted hash, existing evidence orphan tests.
