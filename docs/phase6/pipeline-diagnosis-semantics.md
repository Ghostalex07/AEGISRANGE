# Phase 6.2 — Correspondence, Earliest Divergence and Restoration Semantics

**Status:** Implemented semantics for `aegis.capture.diagnosis-report/v1` (2026-12-17). This document defines how to interpret multi-stage observations; it does not claim root cause or external pipeline correctness. Source: [`src/capture_pipeline.rs`](../../src/capture_pipeline.rs), tests [`tests/capture_pipeline_api.rs`](../../tests/capture_pipeline_api.rs), [`tests/cli_capture_pipeline.rs`](../../tests/cli_capture_pipeline.rs).

## 1. Explicit correspondence only

A record reaches a boundary only through an explicit `links[]` entry in the v2 bundle. Link keys are opaque printable ASCII claims supplied by the capture operator/harness. They are not authenticated identities and are never inferred from payload equality, hashes, timestamps, ordering or positions.

Within each boundary, correspondence is resolved as follows (also see [pipeline-bundle-format.md](pipeline-bundle-format.md) §1):

- **Normal one-to-one:** unique source record and target record. The pair is evaluated against that boundary's contract and the v1 byte/structural comparison rules.
- **Explicit duplication (one-to-many):** the same source record and same key link to multiple distinct target records. The source status is `explicit_duplication_source`; each target copy is paired and evaluated independently, and extra targets are counted in `duplicated_target_records` / `explicit_duplication_groups`. A duplicate copy can disappear or diverge later; that is observed on the copy's own explicit chain.
- **Ambiguous key group:** the same key appears for different source records. Every link using the key is `ambiguous`; no contract is evaluated, no byte comparison is counted and **no lineage/restoration edge is created**. The ambiguity is not silently resolved.
- **Rejected claims:** many-to-one links (same target), duplicate exact links, and one source with conflicting keys are invalid bundles (exit 32). There is no hidden precedence among conflicting claims.
- **Unlinked:** a record with no link at that boundary is `unlinked` on its side. On the source side the boundary contributes a `disappearance` observation; on the target side an `appearance_without_continuity` observation. These mean *no explicit correspondence was declared*, not that the event was proven lost or newly created.

Reorder is represented by explicit link indices: a source record may link to a target at any index; pairing follows the claimed key, never sorted position. Reordered records therefore compare their linked payloads and are not mispaired; an order change itself is visible through the differing from/to indices, but the report has no separate `reordered` classification in Phase 6.2.

Duplicate source statuses and target statuses are counted separately per side, and both sides sum to the verified stage record count for that role. Unlinked counts include records never referenced on that side; empty-line frames are counted per stage and are not paired.

## 2. Semantic contract evaluation per boundary

Each boundary independently applies its closed `aegis.capture.contract/v1` rules to each normal/explicit-duplication pair (ambiguous links are excluded). Contract semantics and statuses are unchanged from Phase 6.1:

- statuses: `declared_and_satisfied`, `declared_but_violated`, `undeclared_change`, `unknown`, `unsupported`;
- pair classification precedence: `matched_unexpected_change` (violation or undeclared structural difference) → `matched_unknown` → `unsupported` → `matched_expected_change` (structural difference fully covered by declared rules) → `matched_representation_only` (same canonical JSON value, differing bytes/framing) → `matched_unchanged`;
- parse-incompatible payloads are `unsupported` with `rule_evaluations = null` and one parse finding;
- findings and record details never include raw payload values, only type/byte-length/hash summaries and bounded JSON Pointers.

A boundary's `contract_statuses` counts each rule evaluation and each undeclared field observation; `byte_comparison` counts comparisons for unambiguous pairs only. Global `counts` aggregate boundary counts; pair buckets partition link declarations (excluding nothing: ambiguous links count as `pairs_ambiguous`).

## 3. Earliest observed divergence

`earliest_observed_divergence` is the earliest observation, ordered by `(boundary index, from_record_index, to_record_index)`, among these divergence categories:

- `unexpected_transformation` (`matched_unexpected_change`),
- `evidence_insufficient` (`matched_unknown` / unevaluable),
- `unsupported_transformation` (`unsupported`),
- `disappearance` (unlinked source record),
- `ambiguous_correspondence` (ambiguous key link).

Expected transformations, explicit duplication, appearance without continuity and restoration observations are tracked in `first_observations` but are not "divergence" for the earliest field. If a boundary has both a disappearance at a lower record index and an ambiguity at a higher index, the lower-index observation wins; the ordering is deterministic and is tested.

`first_observations` separately records the earliest observation for each category (`expected_transformation`, `unexpected_transformation`, `disappearance`, `duplication`, `ambiguity`, `unsupported_transformation`, `unevaluable_boundary`, `appearance_without_continuity`). A first duplication observation is anchored at the explicit duplication source record with `to_record_index = null`; a first disappearance uses the unlinked source index with `to_record_index = null`; an appearance uses `from_record_index = null` and the unlinked target index.

The label `earliest_observed_divergence` deliberately avoids claims that this is the external fault origin, the responsible component or the first real-world event loss. It is the first **captured boundary** whose declared relationship did not hold or could not be evaluated. Contract-only violations without any byte/framing/structural difference are findings in the boundary/record details but do not fabricate a record-level `earliest_observed_divergence`.

## 4. Restoration and reappearance

Restoration analysis runs only on explicit, unambiguous links (normal or explicit-duplication branches). Ambiguous boundaries and unlinked gaps break a chain; a record appearing at a later stage with no incoming explicit link starts a new root and is reported as `appearance_without_continuity`, never as the disappeared record.

For each root-to-leaf explicit path:

1. A path is marked with its first divergence boundary when a pair is `matched_unexpected_change`, `matched_unknown` or `unsupported`.
2. On a *subsequent* boundary along that path, the comparator inspects changed JSON Pointers between the immediately previous and current records.
3. If the current value at that pointer is equal (canonical JSON value equality, or both absent) to the value at an earlier node on the same path before the immediate previous node, a `CaptureRestorationObservation` is emitted with:
   - current `boundary_id`, `from_stage_id`, `to_stage_id`, `from_record_index`, `to_record_index`;
   - `restored_to_stage_id` (latest earlier matching stage);
   - `first_divergence_boundary_id` (the earlier divergence on the chain);
   - bounded `pointer`/`pointer_truncated`, reason `value_matches_earlier_capture`.

A restoration does not erase the earlier divergence or change its counts; the current boundary is still evaluated independently and may itself be undeclared/unexpected. A later appearance without an incoming link cannot be joined to an earlier record even if its payload is identical; no restoration is synthesized across a disappearance or ambiguous edge. Explicit duplication branches can produce independent restorations for each copy. Observations are deduplicated by `(boundary_id, previous_record, current_record, pointer)`, capped at 500, with traversal visits capped to avoid exponential blow-up; aggregate count and truncation flag are reported.

## 5. Non-claims and limits

- **No root-cause or external-component proof:** observations describe captured boundaries only; unobserved components, changed code/config or events before the first capture are outside evidence.
- **No authenticity:** unkeyed BLAKE3 hashes/bundle IDs are consistency/tamper-evidence, not signatures or proof of capture origin; link keys and bundle metadata are untrusted claims.
- **No proof of event loss or creation:** `disappearance`/`appearance_without_continuity` mean missing explicit link on a side; an event may have been intentionally filtered, merged, dropped before capture, or captured incompletely.
- **No semantic loss verdict from bytes:** declared removals/truncations can be intentional; undeclared changes are contract observations, not proof of incorrectness or tampering.
- **No detection impact:** no Sigma/SIEM execution, detection correctness or false-negative claim is made.
- **Scope:** strict valid JSONL/evidence under existing ingestion; malformed/non-JSON stage output is `unsupported` if present in valid evidence, and raw malformed capture is deferred. Empty lines are not paired. Linear 3–16 stage graphs only.
