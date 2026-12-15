# P4-6 — Manifest-Last Publication Protocol and Replay CLI Report

**Status:** P4-6 completed. Combined output/manifest publication protocol and `aegis store replay` CLI implemented. No `verify-replay` command yet (P4-7).

## Implemented

### Publication primitives (`src/publication.rs`)

- Refactored `AtomicNewFile` with labelled targets, canonical parent/filename collision checks (distinct output/manifest targets and evidence-store collision, including path aliases), absent-target/no-symlink/directory validation, exclusive hidden sibling temp creation, `prepare` (`sync_all` + close), no-replace `publish`, and parent directory fsync.
- Added `build_and_publish_replay_pair` for combined output + manifest:
  - Validates both targets before creating temps.
  - Builds output and manifest temps completely; either staging failure cleans both temps and leaves both targets absent.
  - Syncs both temps before publishing either.
  - Publishes output temp no-replace, syncs output parent directory, then publishes manifest temp no-replace as the commit marker, then syncs manifest parent directory.
  - If output parent sync or manifest publication fails after output publish, attempts to remove the just-published output and returns exit 26 `REPLAY_PUBLICATION_INCOMPLETE`; cleanup failure explicitly reports the uncommitted output path. Never overwrites/deletes pre-existing targets; temp cleanup best-effort on drop.
  - If manifest parent sync fails after manifest publication, returns exit 26 with explicit durable-commit-not-confirmed status rather than claiming durable commit.
- Existing single-file `sync_and_publish` retained for `store reconstruct --output`.

### Replay CLI (`src/cli.rs`)

- Added `aegis store replay <STORE> <INGESTION_ID> [--output FILE] [--manifest FILE]`:
  - **stdout only:** raw exact replay bytes; pre-verification/semantic revalidation before first byte; BrokenPipe exits 0; other write failures exit 3.
  - **`--output` only:** exclusive temp, exact replay bytes, no-replace publish, cleanup on failure.
  - **`--output` + `--manifest`:** uses manifest-last pair protocol; stdout empty; canonical manifest bytes written to manifest temp; commit marker published last.
  - **stdout + `--manifest`:** validates/creates manifest temp before emitting bytes; emits stdout; writes/syncs/publishes canonical manifest only after complete stdout write+flush. BrokenPipe stdout with manifest returns exit 26 `REPLAY_PUBLICATION_INCOMPLETE` and no manifest; non-pipe stdout write error remains exit 3 and no manifest; post-stdout manifest temp/publish/parent-sync failure returns exit 26 with explicit status and never rolls back/implicitly claims stdout rollback.
  - No manifest-only mode exists; unknown options such as `--manifest-only` are clap usage errors (exit 2).
  - Raw stdout contains only replay bytes; diagnostics/errors on stderr with `error[CODE]: message`.

## Tests

- `src/publication.rs` unit tests (7): pair success proves neither target exists before both temps built; manifest staging failure cleans both temps; manifest publish failure/race after output publish removes output, preserves racing file, returns 26; cleanup failure reports uncommitted output path; simulated interruption between renames leaves output without manifest committed and rerun to fresh paths succeeds; output publish race leaves existing output unchanged and cleans manifest temp; same-target alias/store collision/orphan temp collision handling.
- `tests/cli_replay.rs` integration tests (9):
  - stdout exact raw bytes/determinism; output only; output+manifest canonical bytes and repeated deterministic publication; help/unknown manifest-only usage error.
  - Existing output/manifest files, symlink destinations, directory destinations, same-path and symlinked-parent physical aliases, evidence-store and source-dataset collisions all refused with exit 3 and targets untouched/temps cleaned.
  - stdout+manifest success manifest bytes match library canonical manifest and canonical parser; bad manifest target rejected before any stdout.
  - BrokenPipe stdout-only exits 0; BrokenPipe stdout+manifest exits 26 with no manifest; non-pipe `/dev/full` exits 3 with no manifest; temp cleanup checked.
  - Missing ingestion (22), partial modern (23), unmigrated legacy (21), legacy partial (23), and hash-consistent semantically invalid evidence (13) all reject without creating output/manifest; stdout failures emit no bytes.
  - Modern EOF-covering in-progress manifest records `in_progress_at_eof` + `modern_source_verified`; migrated legacy complete manifest records `legacy_migrated_internal_only` with null `source_contract`/`full_source_hash`; never upgraded.
- Existing `tests/cli_reconstruct.rs` and all prior tests preserved.

## Acceptance

- Output-only, combined output+manifest, stdout, and stdout+manifest protocols implemented per architecture §8; manifest is commit marker; exit 26 documented/tested; no overwrite of existing targets; no SQLite writes/schema changes/dependencies/unsafe added.
