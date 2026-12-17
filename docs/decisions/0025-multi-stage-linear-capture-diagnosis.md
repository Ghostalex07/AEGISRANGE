# ADR-0025 — Strict Linear Multi-Stage Capture Diagnosis and Conservative Restoration Observations (Phase 6.2)

- **Status:** Accepted for Phase 6.2 (2026-12-17), pending final hardening/CI evidence in [phase6-2-report.md](../phase6/phase6-2-report.md).
- **Baseline:** Phase 6.1 implementation at `9748b78a15cb1e15cb6911c7281bb26a9ee5ab3c`; [ADR-0024](0024-capture-bundle-two-stage-comparison.md).
- **Related:** ADR-0023 (provenance/verification/comparison), ADR-0024 (two-stage capture bundle/contract), Phase 6.0 research [architecture-options.md](../phase6/research/architecture-options.md).

## Context

Phase 6.1 implemented a deliberately narrow two-stage comparison (`aegis.capture.bundle/v1`) over existing verified read-only evidence, explicit one-to-one opaque links and a closed semantic contract. Phase 6.2 must support three or more captured pipeline stages, report the earliest observed boundary where expectations are not satisfied, and preserve subsequent observations such as disappearance, duplication, ambiguity and apparent restoration without weakening the trust boundaries or guessing correspondence.

The critical constraints are: no content/position-based identity, no weak or hidden ambiguity resolution, no root-cause claims, no SQLite schema/dependency/unsafe changes, and backward compatibility with all Phase 4/5/6.1 contracts and exit codes.

## Decision

1. **Strict linear pipeline graph only.** Add `aegis.capture.bundle/v2` with exactly `bundle_contract`, `bundle_id`, `pipeline_id`, `stages`, `boundaries`.
   - `stages` contains 3..=16 stages in execution order, each reusing the v1 stage shape (`stage_id`, `store_path`, `ingestion_id`) with unique stage IDs.
   - `boundaries` contains exactly `stages.len() - 1` entries in order; `boundaries[i]` must name `from_stage = stages[i].stage_id` and `to_stage = stages[i+1].stage_id`, with unique `boundary_id` values.
   - Cycles, branching, skipping, missing/duplicate/reordered boundaries are rejected as invalid bundles. A general DAG is rejected: branch/merge correspondence has no safe unique-earliest semantics in this phase and would require a larger data model.
   - Each boundary carries `links` and an unchanged closed `aegis.capture.contract/v1`. Rule IDs are unique within a boundary, may repeat across boundaries, and total rules across all boundaries are capped at 256. Total link declarations are capped at 100,000.

2. **Explicit multi-stage correspondence semantics.** Each boundary link is `{key, from_record, to_record}` with the same opaque printable-ASCII key rules as v1.
   - **Unique one-to-one:** one link per source and target; normal contract evaluation.
   - **Explicit one-to-many duplication:** multiple links with the *same source record and same key* to distinct target records are accepted. The source receives `explicit_duplication_source`; each target copy is compared independently and classified; target copies count as `duplicated_target_records`. This is the only allowed non-one-to-one correspondence and is explicit.
   - **Duplicate key across different source records:** all links using that key are `ambiguous`; no contract evaluation and no lineage/restoration edges are created for them.
   - **Many-to-one** (two links to the same target record), duplicate exact links, and conflicting links for one source record with different keys are rejected as invalid (`CAPTURE_BUNDLE_INVALID`, exit 32).
   - Records with no link declaration are `unlinked` (`disappearance` on a source side; `appearance_without_continuity` on a target side). No content, hash, timestamp or position matching is ever used. Unlinked records are never reconnected or treated as proven missing/added events.

3. **Reproducible diagnosis report (`aegis.capture.diagnosis-report/v1`).** `diagnose_capture_bundle` opens every referenced store through the existing read-only capture SQLite path, verifies each stage and link index, and returns a deterministic report containing:
   - verified stage summaries and per-stage incoming/outgoing status counts;
   - per-boundary counts, byte comparisons and contract statuses;
   - record status counts, correspondence coverage, ambiguity/duplication/unlinked counts and aggregate pair counts;
   - earliest observed divergence and first observations for expected/unexpected, disappearance, duplication, ambiguity, unsupported and unevaluable cases;
   - bounded restoration observations over explicit unambiguous chains;
   - bounded findings/record details with no raw payload values, paths or timestamps;
   - fixed limitations and explicit non-claims.
   Per-boundary rule/byte evaluation reuses the v1 canonical JSON, JSON Pointer, contract evaluator, coverage and status precedence (`unexpected > unknown > unsupported > expected > representation_only/unchanged`). Parse-invalid payloads remain `unsupported` with `rule_evaluations = null`.

4. **Earliest boundary and reversion semantics.** Observations are ordered by boundary index then record indices. `earliest_observed_divergence` is the earliest observable divergence among unexpected changes, unknown/unevaluable contracts, unsupported comparisons, disappearance observations and ambiguity — never an expected transformation, duplication, appearance or restoration. It is an observation about captured boundaries, not the cause or origin of a fault. A later restoration restores a value to an earlier captured stage on the same explicit chain, records the first divergence boundary, and never erases the earlier divergence. Unlinked appearances start new chain roots; missing/ambiguous edges break continuity and are never bridged heuristically.

5. **Versioned hashing and read-only path safety.** Bundle identity uses new domains `aegis.capture.bundle-hash.v2\0` / `aegis.capture.bundle-id.v2\0` over canonical body bytes excluding `bundle_id` (`bnd_` + 32 hex). Bundle files remain bounded strict regular files (16 MiB, depth 127, no BOM/duplicate/unknown keys). All stages are verified with the Phase 6.1 immutable read-only/no-sidecar connection; bundle/store/sidecar alias conflicts and non-regular inputs fail closed. No schema migration, new dependency, unsafe code or write during validation/diagnosis.

6. **Backward-compatible CLI.**
   - `aegis capture validate <BUNDLE> [--format text|json]` accepts v1 and v2 (auto-detect) and returns the corresponding validation report (`validation-report/v1` or `/v2`).
   - `aegis capture compare <BUNDLE> [--format text|json]` remains the v1 two-stage comparison contract; v2 bundles are rejected (exit 32).
   - New `aegis capture diagnose <BUNDLE> [--format text|json]` accepts v2 only and renders the deterministic diagnosis report (success/differences exit 0). Existing exit codes 0, 2–31 are unchanged; additive exits remain 32 `CAPTURE_BUNDLE_INVALID` and 33 `CAPTURE_COMPARISON_FAILED`; inherited evidence/path errors preserve their existing codes (3/12/13/14/15/21/22/23). Report size caps map to exit 33 without partial output.

## Alternatives rejected

- **General DAG / multi-path pipeline:** requires deterministic topological ordering plus branch/merge semantics and cannot always give a unique earliest boundary or lineage; deferred until a concrete need is proven.
- **Stitching independent v1 bundle comparisons externally:** loses cross-boundary restoration history, shared ambiguity/duplication accounting and single manifest/binding checks; would push semantics into scripts.
- **Content/hash/position/order-based matching or automatic restoration:** unsafe under identical payloads, rename, drops, duplicates and reorder; violates the core conservative principle.
- **Silent many-to-one or conflicting-link resolution:** rejected explicitly; only same-source/same-key explicit duplication has defined semantics.
- **Rewriting v1 contracts in place:** would break existing Phase 6.1 bundles/reports; v2 is a new contract and `compare` retains v1 behavior.
- **New schema tables for stage history:** unnecessary for the sidecar/manifest model and explicitly contrary to the Phase 6 architecture constraints.

## Consequences

- Supports 3–16 captured stages with one deterministic bundle, exact evidence binding and bounded conservative diagnosis on a laptop.
- Multi-stage diagnosis is snapshot-based and observational; it cannot prove root cause, external component behavior, authenticity, absence of unobserved events, or semantic equivalence beyond the closed contract.
- Explicit duplication branches may produce multiple restoration observations; ambiguous or unlinked gaps stop lineage. Empty-line frames remain counted per stage, not paired.
- Detailed restorations/findings/record details are capped (500 each; restoration path visits capped) while aggregate counts remain complete; service limits (stages, rules, links, bundle/report sizes) remain documented and benchmarked.
