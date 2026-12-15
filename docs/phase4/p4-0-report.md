# P4-0 — Baseline, Contracts and Test Fixtures Report

**Status:** P4-0 completed (design/fixtures only). No production implementation, source modules, tests, Cargo files or schemas were changed.

## Baseline

- Repository `main` at `6e50822feaae9149c71ed8efda5cdd2df9e51d2b` (Phase 3.2.1).
- Existing 170 tests passing at baseline (confirmed by prior baseline validation; no executable code changed in P4-0).
- Uncommitted Phase 4/4.1 design documents (`docs/phase4/`, ADR-0021, docs index, README status references) preserved and included in this P4-0 delivery.
- Actual Phase 3 contracts confirmed from source: `aegis.store/v1`, `aegis.raw.v1`, `aegis.source.v1`, hash domains `aegis.raw.{payload,evidence,prefix,source}.v1`, config/ingestion domains.

## Contract ambiguity check

The refined Phase 4.1 contracts are implementable with the existing architecture:

- canonical manifest body excludes `manifest_hash`/`replay_id`; derivation is acyclic and uses dedicated manifest-hash/replay-id/config domains; existing `aegis.raw.source.v1` remains input/output stream hash domain;
- manifest-last commit marker + exit 26 is implementable with sibling exclusive/no-follow temp files and no-replace rename; no two-file atomicity claimed;
- verification levels and eligibility matrix are unambiguous (modern complete/EOF-in-progress verified; migrated legacy complete internal-only; invalid/incomplete rejected);
- no SQLite schema change or migration is required; read-only snapshot uses SQLite `SQLITE_OPEN_READ_ONLY` + one read transaction.

No contract contradiction requiring design stop was found. One implementation note recorded: Phase 4 will add a small read-only connection helper and use existing `hashing` functions/validation boundary; no existing CLI/exit codes or hash domains change.

## Fixtures and module mapping

Created `fixtures/phase4/framing-cases.json` and `fixtures/phase4/README.md` covering mixed CRLF/LF/NONE with empty line, empty file, empty-lines-only, and Unicode/spacing/repeated payloads. Expected frames/offsets/terminators/byte counts are defined; manifest golden hash/replay-ID vectors are intentionally deferred to P4-4 implementation generation.

Implementation mapping recorded in `docs/phase4/implementation-plan.md`: P4-1 `src/store.rs` read-only helper + `src/reconstruct.rs` frame reader; P4-2 reconstruction; P4-3 `src/publication.rs` + `src/cli.rs` reconstruct; P4-4 `src/replay_manifest.rs` + `src/hashing.rs` new domains; P4-5 `src/replay.rs`; P4-6 combined publication/replay CLI; P4-7 verify-replay; P4-8 hardening/docs.

## Acceptance

- Fixtures map to approved framing/reconstruction tests and avoid Git line-ending corruption.
- No production code or test code implemented in P4-0.
- Contracts remain unambiguous; ADR-0021 remains **Proposed** until implementation review.
- Existing historical reports/audits untouched.
- Validation for this docs/fixtures phase: JSON fixtures parse; relative documentation links checked; `git diff --check` clean; CI run verified after push.
