# Phase 5 — Problem Definition and Scope

**Status:** Phase 5.0 design only. No fault-injection implementation exists in the repository. This document defines the problem, boundaries and terminology used by the Phase 5 design package.

## 1. Research question

AEGISRANGE already preserves exact telemetry bytes, verifies source identity, reconstructs the original stream and performs deterministic exact-byte replay with independently verifiable manifests (Phases 3–4.1). The next question is deliberately narrower than building a detection engine:

> Given immutable stored telemetry evidence, can we apply a declared, deterministic sequence of semantic corruptions to a **separate derived stream**, preserve the original untouched, and independently reproduce and verify exactly which transformation changed which bytes or values?

A Phase 5 experiment must make it possible to answer:

- What happens when a field is removed, added, renamed, retyped, nulled, truncated or replaced?
- What happens when a timestamp is shifted or reformatted?
- What happens when records are dropped, duplicated or reordered?
- Which transformation first caused a particular byte, record or field divergence?
- Can another machine reproduce the same derived bytes and manifest from the same store evidence, experiment definition and binary/contract version?

Detection evaluation (for example Sigma) and diagnosis of detection loss are **not** part of Phase 5. Phase 5 produces controlled, observable and verifiable changes; later phases may interpret those changes against assertions or detection rules.

## 2. Existing baseline and constraints

Verified on 2026-12-15:

- Branch `main`, HEAD `12156ad47f7e37eac860fb3b5e440668d153a4cb`, clean working tree; GitHub Actions run `49573861112` completed successfully.
- Rust 1.91.1, edition 2024, synchronous, `#![forbid(unsafe_code)]`, no new dependency is proposed by this design.
- `aegis.store/v1` has an exact structural/DDL allowlist. `init`, `open`, `verify`, `inspect`, `reconstruct`, `replay` and `verify-replay` reject unexpected tables, views, triggers, indexes or altered DDL. Read-only Phase 4 commands open SQLite with `SQLITE_OPEN_READ_ONLY`, never migrate and never repair evidence.
- Existing hash domains, evidence framing, checkpoints, source identity, explicit legacy migration and replay manifest contracts are frozen v1 contracts.
- Existing tests: 243 passing locally (63 library unit tests plus integration suites).
- `aegis.experiment/v0.1` is a minimal validated document (`id`, semver `version`, `title`, optional `description`, `seed`, `dataset.path`, `dataset.format`). It has no fault or transformation fields.
- Phase 0 documents contain a broader proposed experiment format and ADR-0006 is marked “accepted for Phase 5”. They describe stage-boundary faults (`after_ingest`, `after_normalize`, `after_replay`), `faults[]`, derived `record_id`s, assertions, and store growth. Those pieces were **not implemented**, and `after_normalize` does not exist in the implemented Phases 0–4.1.

The design must not silently reinterpret any of these contracts.

## 3. Goals

1. Apply a small, strictly validated set of deterministic semantic transformations to an eligible, verified stored ingestion.
2. Keep original evidence immutable: Phase 5 reads the store read-only and never modifies, repairs, deletes or appends evidence rows.
3. Make every run reproducible from: source evidence, canonical experiment definition, versioned transformation/canonicalization contracts and seed. No clocks, paths, hostnames or environment values enter identities or outputs.
4. Distinguish five layers without conflation: original evidence, experiment definition, applied transformations, generated derived output, verification/comparison results.
5. Produce a canonical, self-contained run manifest and publish derived output plus manifest with an explicit manifest-last commit protocol and failure semantics.
6. Independently verify a manifest and optional output file by recomputing everything from the store, without trusting manifest fields.
7. Report the first byte/record/field divergence and the earliest transformation step responsible, without claiming detection diagnosis.
8. Remain bounded in memory and input size, fail closed with typed errors, and preserve all existing tests and exit codes.

## 4. Non-goals and anti-goals

- No detection engine, Sigma parsing/evaluation, alert generation or “rule PASS/FAIL” scoring.
- No diagnosis of why a detection failed; first-divergence attribution is an observation, not a diagnostic verdict.
- No normalization pipeline or `after_normalize` stage.
- No network, REST API, dashboard, microservice, async runtime, OS/kernel/network/disk fault injection, privileged operations, command execution, embedded scripting or arbitrary code.
- No SQLite schema change, new table, migration, persisted experiment catalog or modification of `aegis.store/v1`.
- No mutation of original evidence, no “repair” command, no silent fallback/upgrade of legacy evidence.
- No automatic ingestion of derived output back into the evidence store; that would require a separate explicit design/ADR.
- No external signing/MAC/key management; unkeyed BLAKE3 remains integrity, not authenticity (AUDIT3-009).

## 5. Terminology decisions

| Term | Meaning in Phase 5 |
|---|---|
| **Original evidence** | Immutable rows and framing in `aegis.store/v1` for one eligible ingestion. |
| **Experiment definition** | Small declarative JSON document (`aegis.experiment/v0.2`) naming a source ingestion, seed, limits and an ordered list of transformations. |
| **Transformation** | One strict, versioned operation in the definition (`remove_field`, `reorder_records`, …). A *fault* is the taxonomy category/intent realized by transformations; there is no second executable “fault” entity. |
| **Derived output / derived stream** | The new JSONL byte stream generated by applying transformations to the original stream. It is not evidence and is never written to the store. |
| **Run manifest** | Canonical JSON artifact (`aegis.experiment.manifest.v1`) containing the embedded definition, input/output bindings, step hashes/counts and derived hashes/IDs. Its presence commits a combined output+manifest publication. |
| **Verification result** | Recomputed report describing whether manifest/definition/output correspond to the store. It is not stored as proof and is never trusted as an input. |
| **Comparison report** | Recomputed observation of differences between the original stream and each transformation step/final output; it is not a detection verdict or diagnosis. |

### Reconciliation with ADR-0006 and Phase 0 drafts

ADR-0006 remains the historical statement of intent for semantic fault injection. The implemented architecture forces explicit refinements:

- ADR-0006 mentioned `faults[]` in an experiment manifest, derived `record_id`s and store growth. With `aegis.store/v1` frozen, Phase 5 uses `transformations[]` in a separate definition and keeps derived output as external artifacts. No `records` rows or new tables are created.
- ADR-0006’s stage boundaries (`after_ingest`, `after_normalize`, `after_replay`) are not implemented pipeline stages. Phase 5 v1 has one ordered transformation pipeline over verified evidence frames. Stage-boundary experiments require a future explicit pipeline ADR.
- ADR-0006’s event-centric operations (`drop_event`, `drop_normalized_field`, etc.) assume the unimplemented normalized event model. Phase 5 operates on original JSON records using JSON Pointer field targets and record-level operations; taxonomy entries map to v1 primitives where possible.
- ADR-0006’s determinism, original-preservation, fail-on-missing-target and no-command-execution principles are retained.
- Existing `aegis.experiment/v0.1` remains unchanged and valid. The new contract uses a new schema version (`aegis.experiment/v0.2`), as required for incompatible shapes. Its content-derived `experiment_id` replaces human-assigned IDs as *identity*; humans may put descriptive titles in `title`.

See ADR-0022 for the experiment/artifact decision and ADR-0023 for provenance/verification/comparison.

## 6. Success criteria

Phase 5 is successful when, for every supported transformation and combination:

- original store bytes are unchanged after run/verify/compare (including read-only stores and migrated legacy stores);
- baseline (zero transformations) reproduces the original byte stream exactly;
- two independent runs with the same store, definition and contract version produce identical output bytes, manifest bytes, hashes and IDs;
- every declared precondition violation fails with a typed error and publishes no manifest;
- a verifier recomputes output, step hashes, definition/experiment IDs and manifest/run IDs from the store and catches any tampering;
- comparison identifies the first differing byte/record/field and attributes it to the earliest transformation step that introduced it, without overclaiming detection behavior;
- all existing 243 tests and exit codes 0, 2–26 remain intact; no schema migration, new production dependency or unsafe code is introduced.
