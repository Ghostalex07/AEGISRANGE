# Phase 6.2 — Multi-Stage Capture Bundle, Contract and Diagnosis Report

**Status:** Implemented Phase 6.2 (2026-12-17). Normative for v2 bundles and diagnosis reports. Phase 6.1 v1 two-stage formats remain unchanged and are documented in [capture-bundle-format.md](capture-bundle-format.md). Source: [`src/capture_pipeline.rs`](../../src/capture_pipeline.rs), [`src/capture.rs`](../../src/capture.rs), [`src/hashing.rs`](../../src/hashing.rs).

## 1. `aegis.capture.bundle/v2`

Strict UTF-8 JSON, no BOM, no duplicate keys, no unknown/missing fields, depth ≤127, canonical body ≤16 MiB. Root fields are exactly:

```json
{
  "bundle_contract": "aegis.capture.bundle/v2",
  "bundle_id": "bnd_...",
  "pipeline_id": "normalizer-lab-v1",
  "stages": [
    {"stage_id":"raw","store_path":"raw.db","ingestion_id":"ing_..."},
    {"stage_id":"collector","store_path":"collector.db","ingestion_id":"ing_..."},
    {"stage_id":"normalizer","store_path":"normalizer.db","ingestion_id":"ing_..."}
  ],
  "boundaries": [
    {
      "boundary_id": "raw-to-collector",
      "from_stage": "raw",
      "to_stage": "collector",
      "links": [
        {"key":"opaque-source-key-1","from_record":0,"to_record":0}
      ],
      "contract": {
        "contract_version": "aegis.capture.contract/v1",
        "rules": [{"id":"preserve-id","op":"preserve","pointer":"/id"}]
      }
    }
  ]
}
```

### Graph and limits

- Strict linear execution order only: **3..=16 stages**; `boundaries.len() == stages.len() - 1`.
- Stage IDs and boundary IDs are unique; `stage_id`/`boundary_id`/`pipeline_id` are 1..=64 bytes from `[A-Za-z0-9._:-]`.
- `boundaries[i].from_stage` and `to_stage` must equal `stages[i].stage_id` and `stages[i+1].stage_id`. Missing, reordered, branching, skipping, duplicate or cyclic relations are rejected — there is no DAG support.
- `store_path` uses the Phase 6.1 rules (relative to the bundle parent or absolute, ≤4096 bytes, no control chars) and must resolve to a distinct regular file from the bundle, other stages and SQLite sidecars.
- Total link declarations ≤100,000 across all boundaries; total contract rules ≤256 across all boundaries.
- `pipeline_id`: 1..=64 bytes ASCII `[A-Za-z0-9._:-]`.

### Identity

`bundle_id` is excluded from the canonical body; `bundle_hash = BLAKE3("aegis.capture.bundle-hash.v2\0" || canonical_body_bytes)` formatted `blake3:<hex>`, and `bundle_id = "bnd_" + hex(truncated/domain-derived id from "aegis.capture.bundle-id.v2\0")` via [`src/hashing.rs`](../../src/hashing.rs). Pinned golden vector for the canonical minimal body is tested in [`tests/capture_pipeline_api.rs`](../../tests/capture_pipeline_api.rs):

- hash `blake3:29259cfbe1b427b9db3e4deae59689fbb299f82b58719b241aa495d738ccc27b`
- ID `bnd_310b69afe80296eacbe3154a3ac82616`.

### Correspondence (`links`)

Each entry has exactly `{key, from_record, to_record}` with the v1 opaque key rules (1..=128 printable ASCII bytes `0x21..=0x7e`) and record indices within the verified stages.

| Link pattern | Meaning and handling |
|---|---|
| Unique source → unique target | Normal explicit correspondence; contract evaluated. |
| Same source + same key → multiple distinct targets | Explicit one-to-many duplication. Source status `explicit_duplication_source`; each target copy gets independent pair classification and contract evaluation; extra targets count as `duplicated_target_records`. |
| Same key → different source records | Ambiguous key group. Every link using the key gets `ambiguous`; no contract evaluation and no lineage/restoration edge. |
| Same target referenced twice (many-to-one) | Rejected as invalid bundle (exit 32). |
| Same source with different keys | Rejected as conflicting/invalid bundle (exit 32). |
| Exact duplicate link `(key, from_record, to_record)` | Rejected (exit 32). |
| Source or target not referenced by any link | `unlinked` on that side (`disappearance` / `appearance_without_continuity`). |

No payload hash, equality, timestamp, ordering or similarity is used to infer identity. A key is an opaque correspondence claim, not proof of event identity or authenticity.

### Contracts per boundary

Each boundary embeds the unchanged closed `aegis.capture.contract/v1` vocabulary (`preserve`, `rename`, `remove`, `add`, `type_convert` integer/string conversions, strict `timestamp_normalize`, UTF-8 `truncate`). Contract rules are boundary-scoped; rule IDs are unique within each boundary but may be reused on different boundaries; the total across the bundle is ≤256. Evaluation reuses the v1 canonical JSON/JSON Pointer/status precedence and limits. Unknown operations/fields are rejected; unsupported lookups and parse-incompatible values are reported conservatively as `unsupported`.

## 2. `aegis.capture.diagnosis-report/v1`

`diagnose_capture_bundle` (CLI `capture diagnose`) verifies all stages read-only, validates all boundaries/links, then emits one deterministic object (no timestamps, paths, raw values or environment data). Top-level fields:

- `report_contract`: `"aegis.capture.diagnosis-report/v1"`; `status`: `"diagnosed"`.
- `bundle_id`, `bundle_hash`, `pipeline_id`, `contract_version`.
- `stages`: ordered `CaptureStageSummary` evidence verification summaries (`stage_id`, `ingestion_id`, `verification_level`, `ingestion_state`, `source_contract`, `full_source_hash`, `input_evidence_hash`, `total_bytes`, `record_count`, `empty_line_count`).
- `stage_counts`: per stage `stage_id`, record/empty-line counts, optional `incoming_statuses` and `outgoing_statuses` (closed record status buckets).
- `boundaries`: per boundary `boundary_id`, `from_stage_id`, `to_stage_id`, `contract_version`, `counts`, `byte_comparison`, `contract_statuses`.
  - `counts` contains link counts, ambiguity/duplication counts, and `from_statuses`/`to_statuses` with buckets `matched_unchanged`, `matched_representation_only`, `matched_expected_change`, `matched_unexpected_change`, `matched_unknown`, `unsupported`, `unlinked`, `ambiguous`, `explicit_duplication_source`.
- `counts`: aggregate stage/boundary/link/ambiguity/duplication counts, `disappearance_observations`, `appearance_without_continuity_observations`, `restoration_observations`, pairs by classification (`pairs_unchanged`, `pairs_representation_only`, `pairs_expected_change`, `pairs_unexpected_change`, `pairs_unknown`, `pairs_unsupported`, `pairs_ambiguous`) and aggregate `contract_statuses`.
- `earliest_observed_divergence`: optional `{boundary_id, from_stage_id, to_stage_id, from_record_index, to_record_index, classification, reason_code}`.
- `first_observations`: optional first observation for each of `expected_transformation`, `unexpected_transformation`, `disappearance`, `duplication`, `ambiguity`, `unsupported_transformation`, `unevaluable_boundary`, `appearance_without_continuity`.
- `restoration_observations` (bounded to 500) + `restoration_observations_truncated`.
- `findings` (bounded 500) + `findings_truncated`; each finding includes `boundary_id`, from/to record indices, optional rule ID, op/status/reason, bounded RFC 6901 pointer (512 bytes + `...`), related pointer/truncation, type/length summaries only.
- `record_details` (bounded 500) + `record_details_truncated`; classification, boundary/indices/line numbers, reason, payload byte equality/count/hashes/bytes, terminators, structural equality/count, representation-only flag, rule evaluation count and findings count.
- `limitations`: fixed non-claims (observed boundaries not causality, link claims not identity, ambiguity not guessed, unsupported parse payloads, legacy never upgraded, unkeyed BLAKE3 not authenticity, empty lines unpaired, no detection/Sigma/live capture).

Aggregate counts always cover all verified records/links; detail/pointer/restoration vectors are capped independently. Serialized report >4 MiB is rejected (exit 33); CLI text rendering uses the same cap.

## 3. Backward compatibility

- v1 `aegis.capture.bundle/v1`, `compare` output (`aegis.capture.report/v1`) and validation report (`/v1`) are unchanged.
- `capture validate` auto-detects v1 or v2 and returns the matching validation report (`/v1` or `/v2`).
- v2 hash domains and contracts are additive; no Phase 5 manifest/hash/store contract changes.
