# ADR-0023 — Experiment Provenance, Independent Verification and First-Divergence Comparison (Phase 5.0)

- **Status:** **Proposed — architecture direction approved in Phase 5.0.1; run-manifest creation/publication implemented in Phase 5.4; independent verification and comparison remain pending implementation and verification (Phases 5.5–5.6).**
- **Date:** 2026-12-15
- **Baseline:** Phase 4.1 (`main` at `12156ad47f7e37eac860fb3b5e440668d153a4cb`, 243 tests, CI run `49573861112` success)
- **Related:** ADR-0005 (deterministic replay), ADR-0006 (fault semantics), ADR-0017 (store/hashing), ADR-0021 (replay manifest/publication/verification), ADR-0022 (experiment contract)
- **Design package:** [provenance-and-integrity.md](../phase5/provenance-and-integrity.md), [comparison-model.md](../phase5/comparison-model.md), [execution-architecture.md](../phase5/execution-architecture.md), [security-review.md](../phase5/security-review.md), [test-matrix.md](../phase5/test-matrix.md)

## Context

ADR-0022 defines declarative external experiments over immutable evidence. To be useful as verifiable laboratory evidence, the system must not merely produce a mutated file with a claimed report: it must separate original evidence, definition, applied steps, derived output and verification result; bind them deterministically; publish artifacts safely; and independently recompute/catch tampering and locate first divergence. Existing Phase 4 replay manifests are intentionally fixed to 16 fields/no arrays and cannot be reused for experiment definitions/steps.

## Decision

1. **Five non-conflated layers:** original evidence (store, immutable), experiment definition (`aegis.experiment/v0.2`), applied transformations (derived/recomputed per-step summaries), generated output (external derived file), verification/comparison result (ephemeral recomputed report). No layer substitutes for another; output is never evidence; reports are not proof inputs.
2. **Self-contained canonical run manifest (`aegis.experiment.manifest.v1`):** embeds the parsed canonical definition and records contract strings, `definition_hash`, `experiment_id`, source binding (`ingestion_id`, state, verification level, source fields), input/output hashes/counts, and ordered per-step summaries. Body excludes `manifest_hash`/`run_id`; canonical hash and `run_id` derived acyclically using new domains. Hard cap 262 144 bytes; strict bounded parser; semantic formatting/key-order accepted with `canonical_format` diagnostic; producer emits canonical.
3. **Versioned hash/domain additions:** `aegis.experiment.definition-hash.v1\0` (definition hash), `aegis.experiment.id.v1\0` (experiment ID), `aegis.experiment.select.v1\0` (seeded selector rank), `aegis.experiment.stream.v1\0` (derived cumulative/final stream hashes), `aegis.experiment.manifest-hash.v1\0` (manifest body hash), `aegis.experiment.run-id.v1\0` (run ID). Input evidence hash reuses existing `aegis.raw.source.v1`; existing Phase 3/4 domains unchanged. Exact vectors are generated/pinned in implementation, not invented in design.
4. **Manifest-last publication for `experiment run`:** `run` requires new `--output FILE` and `--manifest FILE`; no transformed stdout mode. Build/fully verify/sync both temps (exclusive create-new sibling, no-replace rename), publish output first then manifest (commit marker); manifest publish failure after output publish attempts cleanup and exits **31** `EXPERIMENT_PUBLICATION_INCOMPLETE`, reporting uncommitted output if cleanup fails. Crash between renames leaves output without manifest; temp/spool residue documented; no two-file atomicity claim. `verify`/`compare` never write/mutate.
5. **Independent verification:** `experiment verify <STORE> <MANIFEST> [--output FILE] [--format text|json]` parses manifest strictly/bounded, recomputes definition/experiment/manifest/run hashes/IDs, verifies store schema/orphans/metadata/evidence/eligibility/levels read-only, re-executes transforms and compares step/output fields/hashes, optionally streaming-compares external output and reports first differing 0-based offset/lengths/hashes/bytes. Fixed first-mismatch order: manifest parse/schema/contracts (29) → self/ID hashes (30) → store/evidence eligibility (21/22/23/13/14/15) → recomputed binding/steps/final output (30) → external output compare (30). Never trusts manifest fields; legacy never upgraded; no repair.
6. **Comparison:** `experiment compare <STORE> <MANIFEST> [--format text|json]` verifies first, then compares verified original baseline vs each cumulative step/final output: raw byte first-difference offset, record provenance counts (modified/dropped/duplicated/reordered), JSON Pointer field differences where applicable, and earliest responsible transformation step/ID. Baseline zero-transform is byte-identical; transforms that revert bytes still show non-empty provenance. Observations are not detection PASS/FAIL or diagnosis; differences yield exit 0, invalid/unverifiable inputs use proper error codes. Bounded report/spooling; no persistent diff archive.
7. **Exit codes additive:** 27 `EXPERIMENT_DEFINITION_INVALID`, 28 `TRANSFORMATION_FAILED`, 29 `EXPERIMENT_MANIFEST_INVALID`, 30 `EXPERIMENT_VERIFICATION_FAILED`, 31 `EXPERIMENT_PUBLICATION_INCOMPLETE`; existing codes 0, 2–26 unchanged.
8. **Threat-model honesty:** unkeyed BLAKE3/manifests provide consistency/tamper-evidence, not signatures/authenticity against a coherent writer (AUDIT3-009); no external anchoring/transparency; operator-trusted parent dirs/TOCTOU accepted; derived output/spool plaintext sensitive; no detection/Sigma/network/kernel/disk injection or Phase 6 diagnosis.

## Alternatives considered

1. **Trust manifest summaries without re-execution.** Cheaper but violates core verification goal; cannot catch forged step counts/hashes or modified source binding. Rejected.
2. **Persist per-record trace entries in SQLite or manifest.** Large/unbounded and requires schema/retention design; deterministic re-execution/recomputation can derive per-record effects and step digests bound to cumulative hashes. Persist only bounded step summaries; detailed field/record differences recomputed on demand. Rejected for v1.
3. **Use Phase 4 replay manifest parser/domains for experiments.** Manifest shape/number/no-array constraints and replay config differ; reusing would blur contracts/versioning. New versioned manifest/domains required. Rejected.
4. **Allow transformed stdout plus manifest.** Non-rollbackable stdout with mandatory provenance/commit marker causes complex failure states; requiring file output+manifest removes this for derived experiments while Phase 4 retains exact-byte stdout. Rejected for Phase 5 v1 (could be reconsidered with a carefully designed stdout preflight/dry-run contract).
5. **Two-file atomic publication or output cleanup guarantees.** Portable filesystems do not provide atomic two-file rename/transaction; document manifest-last commit marker and incomplete-publication exit 31 with cleanup attempts, matching Phase 4. Rejected overclaim.
6. **Comparison as detection verdict/diagnosis or always writing a comparison report artifact.** Conflates observation with diagnosis and adds archive requirements; comparison is a read-only recomputed report; Phase 6 can add assertions/diagnosis explicitly. Rejected.
7. **Signed manifests/MAC/transparency log now.** Would require key management/trust anchors not in scope; unkeyed hashes honestly documented as consistency, signatures deferred to explicit future ADR. Rejected now.

## Consequences

### Positive

- Experiment results become self-contained, reproducible, independently verifiable artifacts linked to immutable original evidence without schema migration.
- A verifier can pinpoint tampering/mismatch ordering and first differing byte/record/field/step; baseline identity property gives a strong sanity check.
- Publication failure semantics are explicit, non-overwriting and consistent with Phase 4.1; no partial stdout for transformed runs.
- Clear separation enables future Phase 6 diagnosis/Sigma without redefining evidence/provenance now.

### Costs and limitations

- Users manage external files and explicit output/manifest targets; no queryable DB experiment catalog (future ADR/migration Option C).
- Re-execution in verify/compare can be slower than reading stored trace (performance measured in P5.7, no invented numbers).
- Temp/spool files may contain derived plaintext and remain after crash; no secure-erase claim.
- Canonical non-integer JSON serialization must be pinned by golden vectors and kept versioned; cross-language independent verifiers need the contract/golden vectors.
- Unkeyed provenance remains unauthenticated against malicious coherent writers; local artifacts not third-party transparency.
- Proposed design only; implementation must add tests/reports/golden vectors and review before acceptance.

## Phase 5.0.1 status clarification

The architecture direction (External artifacts/Option A, canonical self-contained manifests, manifest-last publication, independent recomputation fixed order, first-divergence comparison, additive exits) is approved for planning. Because manifest/verification/comparison contracts remain implementation-dependent and unverified, this ADR stays **Proposed** until Phases 5.4–5.6 implement and verify them; any contract adjustment discovered during implementation must be documented rather than hidden. Per-record provenance requirement (deterministic original→applications→intermediate→final attribution) is approved and recorded in `transformation-model.md`/`provenance-and-integrity.md`; detailed trace representation remains pending implementation.

## Phase 5.1 implementation note

Phase 5.1 implements only definition canonicalization/hash/ID portions from ADR-0022 (new `aegis.experiment.definition-hash.v1\0` / `aegis.experiment.id.v1\0` domains and `aegis experiment validate`). Phase 5.2 adds internal selector/stream hash domains (`aegis.experiment.select.v1\0`, `aegis.experiment.stream.v1\0`), per-step `StepSummary`/`StreamStats`, `RecordLineage`/`RecordApplication` primitives and spool-backed engine infrastructure ([phase5-2-report.md](../phase5/phase5-2-report.md)). Phase 5.3 implements all nine operation semantics and the pipeline with lineage/copy-ordinal/last-application updates and bounded step summaries ([phase5-3-report.md](../phase5/phase5-3-report.md)). Phase 5.4 implements canonical run-manifest generation (manifest hash/run ID golden vectors), read-only evidence integration and manifest-last publication with exit 31 ([phase5-4-report.md](../phase5/phase5-4-report.md)); independent verification and first-divergence comparison remain unimplemented. Therefore this ADR's status remains **Proposed** until Phases 5.5–5.6 implement and verify those contracts.

## Evidence

Design documents listed above; repository baseline verified 2026-12-15 clean `main` at `12156ad47f7e37eac860fb3b5e440668d153a4cb`, CI run `49573861112` success, 243 tests passing. Phase 5.1 implementation raised the local suite to 271 tests; Phase 5.2 internal engine/writer infrastructure raised it to 293 tests; Phase 5.3 operation primitives raised it to 313 tests; Phase 5.4 run/manifest/publication raised it to 331 tests with no SQLite schema/dependency/unsafe changes; see [phase5-1-report.md](../phase5/phase5-1-report.md), [phase5-2-report.md](../phase5/phase5-2-report.md), [phase5-3-report.md](../phase5/phase5-3-report.md) and [phase5-4-report.md](../phase5/phase5-4-report.md).
