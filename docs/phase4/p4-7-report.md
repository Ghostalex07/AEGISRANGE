# P4-7 — `store verify-replay` Independent Verification Report

**Status:** P4-7 completed. `aegis store verify-replay <STORE> <MANIFEST> [--output FILE] [--format text|json]` implemented and tested. No schema/dependency/unsafe changes.

## Implemented

- `src/replay_manifest.rs`: added `pub(crate) parse_manifest_for_verification` which preserves strict semantic JSON/schema/contract/manifest_hash/replay_id validation while deferring derived config-fingerprint and input/output hash equality checks until after verified store evidence. `parse_manifest_semantic` keeps its existing stricter standalone behavior (existing tests preserved).
- `src/replay.rs`:
  - Added `OutputComparison` (matches, expected/actual bytes, expected/actual source-domain hashes, first differing 0-based offset, expected/actual byte at offset) and `VerifiedReplay`.
  - Added bounded streaming `OutputComparator` implementing `Write`: reads the supplied output file read-only through a `BufReader`, compares emitted replay bytes chunk-by-chunk, hashes/lengths the actual file including trailing bytes, and accurately reports altered-byte, truncated and extended cases without loading the whole file or mutating it.
  - Added `verify_replay_manifest_detailed` / `verify_replay_manifest`: parses untrusted manifest bytes before store lookup, opens a read-only SQLite snapshot transaction, independently replays and semantically revalidates evidence, checks verification level/source identity/counts/state/hashes/config/contracts in deterministic order, and optionally compares output bytes. First manifest parse/schema errors are 24; structurally valid hash/id/derived field/level/output mismatches are 25; store/eligibility/evidence errors retain 21/22/23/13/14/15; output read/open failures are 3. Legacy is never upgraded; modern↔legacy level mismatch reports `VERIFICATION_LEVEL_MISMATCH`.
  - Output mismatch reports `OUTPUT_MISMATCH` with first differing 0-based offset, expected/actual lengths, hashes and bytes; structured comparison is returned to the CLI report.
- `src/cli.rs`: added `StoreCommand::VerifyReplay { store, manifest, output, format }` and `run_verify_replay_command`.
  - Semantic verification accepts equivalent pretty-printed/reordered manifest JSON; `canonical_format` is reported as informational diagnostic (`true`/`false`), not a failure.
  - Produces deterministic structured **text** and **JSON** reports on stdout for success and failures (status, `verified`, `canonical_format`, manifest/ingestion/verification/source hashes/counts, `output` comparison when supplied, and `issues`). Failure report statuses map manifest/verification/store/evidence/IO conditions; exit codes are preserved. Existing stdout policy applies (broken pipe preserves exit code; non-pipe stdout write failure exits 3; stderr write failure cannot hide verification result).
  - Verify-replay only reads store, manifest and optional output; it never creates a manifest or mutates inputs.
- `tests/cli_verify_replay.rs` (9 integration tests): valid manifest with/without output text+JSON; pretty/reordered semantic acceptance with `canonical_format=false`; structural invalid cases (empty/BOM/UTF-8/duplicate/unknown/missing/unsupported contracts/bad hash/float/negative/leading zeros) return 24 before store lookup; tampered hash/id and valid recomputed manifest mismatches (counts/config/output hash/ingestion) return 25 with deterministic codes; missing ingestion 22; output altered/truncated/extended reports first 0-based offset, lengths, hashes and bytes; large (>8 KiB) output diff; missing output file 3; modern EOF in-progress state; migrated legacy accepted only as `legacy_migrated_internal_only` with null source/full hash; legacy upgrade and modern downgrade rejected `VERIFICATION_LEVEL_MISMATCH`; corrupt evidence 13, metadata 14, checkpoint 15, partial 23, unmigrated legacy 21; verify does not mutate store/manifest/output bytes; help/usage exit 2; broken stdout pipe and `/dev/full` policy.

## Acceptance

- Manifest is never trusted alone: canonical values, `manifest_hash`, `replay_id` and all derived fields are independently recomputed; checks follow documented first-mismatch ordering.
- First differing output byte is deterministic, 0-based, with lengths and source-domain hashes for altered/truncated/extended files; comparison is streaming/bounded memory.
- No repair, no store writes, no manifest creation; fixed terminology and verification levels preserved.
- Full suite total **231 tests** after P4-7 (previous 222 + 9 new integration tests); fmt, clippy `-D warnings`, tests, release build and `git diff --check` pass.
- No SQLite schema migration, dependency additions, or unsafe code.
