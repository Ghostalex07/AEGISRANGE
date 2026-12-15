# ADR-0021 — Deterministic Reconstruction and Stateless Replay (Phase 4)

- **Status:** **Accepted; implemented in Phase 4 (P4-0..P4-8)**. See implementation reports `docs/phase4/p4-0-report.md`..`p4-8-report.md`, especially the closure/benchmark report `docs/phase4/p4-8-report.md`.
- **Date:** 2026-12-15
- **Baseline:** Phase 3.2.1 (`main` at `6e50822feaae9149c71ed8efda5cdd2df9e51d2b`), 170 tests; final Phase 4 suite 236 tests
- **Related:** ADR-0011, ADR-0017, ADR-0018, ADR-0019, ADR-0020; `docs/phase4/`

## Context

The persistent evidence store now preserves exact payload bytes, terminator metadata, empty-line rows, offsets, ordering, hashes, checkpoints, source identity and verification rules. AEGISRANGE's next objective is to reconstruct the original telemetry input from evidence and replay it deterministically while proving correspondence to the original evidence, creating a foundation for later controlled fault injection and divergence diagnosis.

The design must preserve existing contracts and explicit migration behavior, stay local-first/synchronous/bounded-memory, avoid schema churn, and be honest about unkeyed BLAKE3 limitations (AUDIT3-009). This ADR was proposed for design review and subsequently accepted with implementation; implementation evidence and validation are recorded in `docs/phase4/p4-8-report.md`.

## Decision

Adopt a **read-only, two-operation, stateless Phase 4**:

1. **`store reconstruct <STORE> <INGESTION_ID> [--output FILE]`** — exact physical byte reconstruction from persisted frames (`records.payload` + reconstructed terminator bytes, plus `empty_lines` terminators) in strict `payload_start` order. No JSON parsing/reserialization or normalization. Verifies frame invariants, per-frame hashes, checkpoint prefix hash, counts and (modern) full source hash before emitting; refuses incomplete/failed ingestions (`INGESTION_NOT_COMPLETE`) and legacy stores requiring migration (`STORE_MIGRATION_REQUIRED`); supports modern complete, EOF-covering modern `in_progress` (`in_progress_at_eof`), and migrated legacy complete evidence (`legacy_migrated_internal_only`, null source fields; never `legacy_unverified` upgraded).
2. **`store replay <STORE> <INGESTION_ID> [--output FILE] [--manifest FILE]`** — deterministic exact-byte replay over semantically revalidated records using existing `interpret_payload` (`ValidDocument`/JSON boundary). Emits exact original bytes in original order via a streaming `ReplaySource` iterator; optionally writes a canonical JSON manifest (`aegis.replay.manifest.v1`) as the publication commit marker after successful output. Does not execute detection rules.
3. **`store verify-replay <STORE> <MANIFEST> [--output FILE] [--format text|json]`** — independently recomputes evidence, hashes, counts, verification level, manifest fields, canonical `manifest_hash` and `replay_id` from the store (read-only), validates the manifest, and optionally compares an output file byte-by-byte reporting the first differing offset. Never trusts manifest metadata alone; never upgrades legacy evidence classification.

**No SQLite schema change or migration in Phase 4.** Replay manifests are self-contained canonical JSON files; replay is a pure function of a consistent SQLite read snapshot + ingestion ID + versioned replay contract. Queryable replay history tables are deferred to a future explicit migration.

**Canonical manifest (Phase 4.1 refinement):** manifest body excludes `manifest_hash` and `replay_id`; canonical JSON rules are UTF-8/no BOM/no whitespace/no trailing newline, lexicographic member order, fixed complete field set, explicit null optional fields, strict strings/integers (no floats/negatives/exponents), no duplicate/unknown/missing fields. `manifest_hash = blake3:<hex>` over `"aegis.replay.manifest-hash.v1\0" || canonical_body_bytes`; `replay_id = rep_ + first 32 hex of BLAKE3("aegis.replay.id.v1\0" || lenprefixed(manifest_hash_string))`; full manifest includes body + both fields serialized canonically. Existing `input_evidence_hash`/`output_stream_hash` use `aegis.raw.source.v1`. Derivation is acyclic; semantic validation vs canonical-byte validation distinguished.

**Publication protocol (Phase 4.1 refinement):** single-file output is temp-exclusive/no-follow + sync + no-replace rename. Combined `--output` + `--manifest` uses **manifest-last commit marker**, not two-file atomicity: both complete temp files built/verified/synced before publish; output published first, then manifest; manifest publication failure after output publish attempts cleanup of just-published output and reports exit **26 `REPLAY_PUBLICATION_INCOMPLETE`** (explicit uncommitted output if cleanup fails); crash between renames leaves output without manifest = uncommitted. stdout is pre-verified before first byte; manifest only after complete stdout write/flush; broken pipe/failure with manifest → no manifest, exit 26/3; stdout cannot be rolled back. Manifest-only mode unsupported.

**Replay is atomic, not resumable.** No replay progress is stored; interruption/re-run from scratch; existing output/manifest paths never overwritten.

**New versioned domains** only for replay config/manifest body/replay ID; existing evidence hash domains/contracts unchanged: `aegis.replay.v1` (replay contract), `aegis.replay.manifest.v1` (manifest schema), `aegis.replay.config.v1\0` (config fingerprint), `aegis.replay.manifest-hash.v1\0` (canonical body hash; distinct from schema string to avoid domain/version confusion), `aegis.replay.id.v1\0` (replay ID). Input/output hashes reuse existing `aegis.raw.source.v1` domain.

## Alternatives considered

- **Persist replay manifests in SQLite immediately:** rejected for Phase 4; adds schema/migration/read-only-write complexity, historical mutable state and retention problems, while verification can recompute from evidence. Revisit only if queryable replay history/experiments require it, via explicit additive migration.
- **Replay as parsed/reserialized JSON events:** rejected for Phase 4; reserialization loses exact original bytes and would conflate replay with transformation. Semantic revalidation uses `interpret_payload` but preserves bytes; parsed-event pipeline replay deferred to Phase 5–7.
- **Reconstruction and replay as one command:** rejected; physical byte reconstruction is distinct from semantic replay/provenance and should remain independently usable.
- **Checkpointed/resumable replay:** rejected; no requirement, no multi-run state needed, complicated partial-output/duplicate/idempotency semantics; re-run from scratch is deterministic and simpler.
- **Snapshot/copy of SQLite or dataset:** unnecessary; SQLite read transaction provides consistent evidence snapshot and replay reads only stored evidence, never the original dataset.
- **Trust manifest/checkpoint hashes without recomputation:** rejected; verification recomputes hashes/bytes/offsets from evidence.
- **Allow partial/failed reconstruction by default:** rejected; presenting a prefix as original telemetry is misleading. Deferred explicit partial mode if ever needed.
- **Use SHA-256 or custom canonical serialization:** no new algorithm needed; reuse BLAKE3 with versioned domains; deterministic binary field encoding for IDs, not JSON canonicalization.

## Phase 4.1 refinement summary

This continuation review resolved four ambiguities without changing the high-level decision:

1. **Canonical manifest serialization:** exact UTF-8/whitespace/escaping/field-order/integer/null rules; canonical body excludes `manifest_hash`/`replay_id`; `manifest_hash` uses dedicated domain; `replay_id` derives from manifest hash; semantic vs canonical-byte validation separated; golden vectors to be generated during P4 implementation, not invented.
2. **Publication protocol:** grouped output+manifest uses manifest-last commit marker with explicit incomplete-publication exit 26 and uncommitted-output handling; stdout pre-verified, manifest only after complete stdout; single-file output atomic; manifest-only unsupported; no false two-file atomicity claim.
3. **Legacy trust/verification levels:** `verification_level` (`modern_source_verified` vs `legacy_migrated_internal_only`) replaces ambiguous `source_identity_status`; eligibility/operations matrix explicit; verify never upgrades legacy; security terminology distinguishes reconstruction correctness, evidence consistency, source identity verification, cryptographic authenticity and malicious DB write.
4. **Terminology:** reconstruction vs Phase 4 exact-byte replay vs future semantic replay vs future transformed replay fixed across docs/CLI descriptions; no detection engine/fault injection in Phase 4.

Implementation plan P4-0..P4-8 now orders legacy eligibility tests before replay, canonical codec before manifest CLI, publication semantics before combined CLI, reconstruction independently before replay, and verification independent of manifest trust. Details: `docs/phase4/` refined docs.

## Consequences and security implications

- **Positive:** exact-byte contracts, deterministic replay/manifests, read-only evidence access, no schema migration, portable manifest artifact, independent verify-replay, receiver-friendly stdout/file modes, bounded memory streaming, preserved existing CLI/exit codes (additive Phase 4 codes 22–26: 22 `INGESTION_NOT_FOUND`, 23 `INGESTION_NOT_COMPLETE`, 24 `REPLAY_MANIFEST_INVALID`, 25 `REPLAY_VERIFICATION_FAILED`, 26 `REPLAY_PUBLICATION_INCOMPLETE`).
- **Limits:** no cryptographic authenticity (AUDIT3-009 remains); manifest/hash/replay_id not signatures; legacy evidence is `legacy_migrated_internal_only` with null source identity; no partial/failed reconstruction; no resumable replay; output+manifest publication is manifest-last commit marker, not two-file atomic; stdout cannot be rolled back; output/manifest path trust remains operator responsibility although existing/symlink/collision/no-follow/no-replace protections apply; concurrent external output modification detected only on later `verify-replay --output`; actual benchmark results are recorded in `docs/phase4/p4-8-report.md` (no external audit/fuzzing claimed).
- **Guarantees:** a successful modern replay/reconstruction's emitted bytes hash to stored evidence and `full_source_hash`; corrupt/missing/duplicate/reordered/altered evidence is rejected before successful output; verification catches manifest/output mismatch and reports first differing 0-based offset; no existing evidence is modified or repaired.

## Rejected alternatives summary

Schema persistence now, parsed-event replay output, unified reconstruct+replay command, resumable replay, trusting manifest metadata, partial-by-default, and new hash algorithms all rejected as above.

## Evidence

Design documents: `docs/phase4/{report,architecture,reconstruction-contract,replay-contract,storage-and-migration,security-review,test-matrix,implementation-plan,research}.md`.

Implementation evidence: P4-0..P4-8 implementation reports under `docs/phase4/` (`p4-0-report.md`..`p4-8-report.md`), Phase 4.1 audit remediation reports `p4-1-1-report.md`..`p4-1-3-report.md` plus re-audit, implementation modules `src/reconstruct.rs`, `src/replay_manifest.rs`, `src/replay.rs`, `src/publication.rs`, additive Phase 4 hashing domains/CLI commands/exit codes, and test suites preserving all 170 prior tests plus Phase 4/4.1 coverage (243 tests total locally). Final release-binary benchmark measurements, hard-gate validation status and accepted limitations are recorded in `docs/phase4/p4-8-report.md`; reproducible benchmark tooling/results are in `scripts/benchmark_phase4.py` and `docs/phase4/benchmark-results.json`. No SQLite schema/migration, dependency addition or unsafe code was introduced.
