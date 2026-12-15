# P4-2 — Reconstruction Engine Report

**Status:** P4-2 completed. Exact-byte reconstruction library implemented and tested; no CLI command, publication primitives, replay, manifest or schema migration yet.

## Implemented

- `src/reconstruct.rs`: `ReconstructReport` and `reconstruct_to_writer` over a single read-only SQLite snapshot.
- Two-pass flow: pre-verification scans and validates every frame/hash/checkpoint/source-identity before any byte is written; emission pass writes exact payload + terminator bytes and recomputes emitted source hash/byte count; mismatch fails.
- Per-record stored `payload_hash`/`record_hash` recomputed and compared; checkpoint prefix hash and last-record hash verified; modern full source hash verified against reconstructed source-domain hash; legacy complete evidence verified internally with null full source hash claim; modern EOF-covering `in_progress` allowed; partial/failed/legacy-partial rejected (23); missing ID rejected (22); unmigrated legacy 21; no repair.
- Bounded streaming writes through `Write`; no JSON reserialization; no full-file buffer; no output before verification.
- Tests `tests/reconstruct_api.rs` (4 integration): all `fixtures/phase4/framing-cases.json` byte-exact cases (mixed framing/empty lines/empty file/Unicode), modern EOF in-progress valid/corrupted, partial/failed/missing rejection, migrated legacy complete/partial, corrupted payload/hash/checkpoint/source hash/delete checkpoint all reject with empty output.

## Acceptance results

- Byte-exact fixtures, empty file/lines, mixed framing, modern complete, EOF in-progress, migrated legacy complete pass; partial legacy/modern and failed rejected; corrupted evidence rejected before output; bounded streaming; module tests 5 and integration tests 4 pass.
- No existing tests weakened; full suite count 179 (49 lib unit + integration suites) after P4-2.
- No schema change, no dependencies, no unsafe; existing Phase 3 domains unchanged.
