# P4-4 — Canonical Replay Manifest Codec Report

**Status:** P4-4 completed. Canonical manifest codec, semantic parser, schema validation and hash/id derivation implemented; no replay engine, manifest publication or verify-replay CLI yet.

## Implemented

- `src/hashing.rs`: additive Phase 4 contracts/functions — `REPLAY_CONTRACT="aegis.replay.v1"`, `MANIFEST_CONTRACT="aegis.replay.manifest.v1"`, `replay_config_fingerprint()`, `manifest_hash(canonical_body_bytes)`, `replay_id(manifest_hash_value)`, strict BLAKE3 hash-format helper. Existing Phase 3 domains/constants unchanged.
- `src/reconstruct.rs`: `VerificationLevel::parse` for manifest/enumeration round-trips.
- `src/replay_manifest.rs` (new):
  - `IngestionState`, `ManifestBody` (14 canonical body fields), `Manifest` (body + derived `manifest_hash`/`replay_id`, getters, canonical body/full byte serialization), `ParsedManifest`.
  - `canonical_body_bytes`, `derive_manifest`, `parse_manifest_semantic`.
  - Canonical JSON output: UTF-8/no BOM/no whitespace/no trailing newline, lexicographic key order, fixed complete field set, explicit nulls, strict string escaping (short escapes and lowercase `\u00xx`), direct non-ASCII UTF-8, u64 decimal only.
  - Strict parser: rejects invalid UTF-8/BOM, duplicate keys, nested objects/arrays, booleans, floats/negatives/plus/leading zeros/exponents/overflow, malformed strings/escapes/surrogates, missing/unknown keys and wrong types as `REPLAY_MANIFEST_INVALID` (exit 24). Accepts semantically equivalent pretty/reordered/escaped manifests and reports `canonical_format`.
  - Schema checks: exact contracts, ingestion/record ID format, status `complete`, hash formats, modern `aegis.source.v1` + non-null full source hash vs legacy both-null consistency. Structurally valid hash/id/config/output-hash mismatches reject as `REPLAY_VERIFICATION_FAILED` (exit 25) with specific diagnostics.
  - Acyclic derivation: body excludes `manifest_hash`/`replay_id`; manifest hash binds canonical body; replay ID binds manifest hash.
- `src/lib.rs`: exports `replay_manifest`.

## Tests

- Module unit tests (3): canonical string escaping/Unicode/control characters; strict flat parser malformed forms; schema contract/null-level combinations.
- `tests/replay_manifest.rs` (10): P4-CAN-001..012 coverage. Golden canonical body/full bytes, manifest hash and replay ID vectors were generated from this implementation, reviewed and pinned as constants in the test file (including legacy null-field vectors). Tests cover sorted keys/no trailing newline, semantic acceptance of pretty/reordered/escaped input, u64 boundaries and invalid numeric forms, BOM/UTF-8/duplicate/malformed rejection, missing/unknown/unsupported/future contracts/fields, derivation non-recursion, tampered hash/id/body, legacy null/level rules, and field-swap/config/output-hash mismatch detection.
- Total suite after P4-4: 198 tests (52 lib unit + 146 integration), all passing; fmt check, clippy `-D warnings`, locked test suite and release build pass.

## Not yet implemented

- No replay engine/`ReplaySource` (P4-5).
- No two-file manifest-last publication or `store replay` CLI (P4-6).
- No `store verify-replay` (P4-7); no store-level manifest recomputation yet.
- No SQLite schema changes, dependencies, or unsafe code.
