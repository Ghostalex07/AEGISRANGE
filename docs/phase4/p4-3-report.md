# P4-3 — Publication Primitives and Reconstruction CLI Report

**Status:** P4-3 completed. Single-file atomic publication primitives and `aegis store reconstruct` CLI implemented. No manifest/replay CLI yet.

## Implemented

- `src/publication.rs`: `AtomicNewFile` target validation (refuses existing targets including symlinks/directories, missing/non-directory parent, store path conflict), exclusive hidden temporary sibling creation with incremental collision avoidance, `sync_all` before rename, Linux `renameat_with(RENAME_NOREPLACE)` no-overwrite publication, parent-directory fsync attempt (unsupported/invalid treated best-effort), Drop cleanup of temporary files.
- `src/cli.rs`: `aegis store reconstruct <STORE> <INGESTION_ID> [--output FILE]`:
  - default raw reconstructed bytes to stdout (no status text mixed); errors stderr `error[CODE]: message`; BrokenPipe exits 0; other stdout failures exit 3 `OUTPUT_IO_ERROR`.
  - `--output FILE` writes via exclusive temp file, exact bytes, publishes no-overwrite; existing/symlink/directory/store conflicts exit 3; evidence/eligibility/permission errors clean temp and return documented exits.
- Tests `tests/cli_reconstruct.rs` (6): exact raw stdout bytes; exclusive output/no-overwrite/cleanup; symlink/directory/missing-parent/store-path conflicts; corrupt evidence temp cleanup; missing/partial/unmigrated exits 22/23/21; broken stdout pipe + `/dev/full`; help.

## Acceptance

- No-overwrite, symlink resistance, directory/permission/disk-write failure paths, store/source collisions, temp cleanup, BrokenPipe and existing CLI compatibility verified; existing commands unchanged.
- No schema changes/dependencies/unsafe; existing Phase 3+4 tests preserved (total 185 after P4-3).
