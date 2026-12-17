# Phase 5 — Provenance, Integrity and Independent Verification

**Status:** Phase 5.0.1 design decisions closed; Phase 5.1 implemented definition canonicalization/hash/ID ([phase5-1-report.md](phase5-1-report.md)); Phase 5.2 implemented record lineage primitives/cumulative hashes/spool engine ([phase5-2-report.md](phase5-2-report.md)); Phase 5.3 implemented all nine operations and lineage updates ([phase5-3-report.md](phase5-3-report.md)); Phase 5.4 implemented canonical `aegis.experiment.manifest.v1` generation and publication ([phase5-4-report.md](phase5-4-report.md)); **Phase 5.5 implemented independent `aegis experiment verify`** ([phase5-5-report.md](phase5-5-report.md)); **Phase 5.6 implemented observational `aegis experiment compare` and first-divergence attribution** ([phase5-6-report.md](phase5-6-report.md)); **Phase 5.7 completes hardening, benchmarks and Phase 5 closure** ([phase5-7-report.md](phase5-7-report.md)).

## 1. Five non-conflated layers

| Layer | Artifact/location | Mutability | Identity/binding |
|---|---|---|---|
| **Original evidence** | `aegis.store/v1` SQLite rows for selected ingestion | Immutable; read-only snapshot; never repaired | `ingestion_id`, frame hashes, checkpoint, source contract/full source hash, `verification_level` |
| **Experiment definition** | External JSON file (`aegis.experiment/v0.2`) | Immutable input; canonicalized for hash | `definition_hash`, content-derived `experiment_id` |
| **Applied transformations** | Declarative `transformations[]` in definition + ordered step summaries in run manifest; detailed per-record effects are recomputable, not trusted from a separate cache | Recomputed proof; manifest records expected step digests | `transform_contract`, step `before_stream_hash`/`after_stream_hash`, counts, `transform_id` |
| **Generated output** | External derived JSONL file | New file, not evidence; never written into store | `output_stream_hash` under derived-stream domain, lengths/counts |
| **Verification/comparison result** | Recomputed stdout/report (text/JSON) | Ephemeral; never accepted as input proof | Recomputed from store + definition/manifest + optional output; no manifest field says “verified” |

No layer may substitute for another: a manifest hash is not evidence authenticity; a verification report is not stored proof; derived output is never promoted to original evidence; a definition is not a transformation trace of actual execution unless recomputed and matched.

## 2. Run manifest contract (`aegis.experiment.manifest.v1`)

Canonical JSON document using `aegis.canonical-json.v1`, hard-capped at **262 144 bytes** (`MAX_EXPERIMENT_MANIFEST_BYTES`). It embeds the parsed definition and is self-contained for verification. Semantic parser accepts insignificant whitespace/key ordering with `canonical_format` diagnostic; producer emits canonical bytes.

### Body fields (all fields except `manifest_hash` and `run_id`)

| Field | Type | Derivation/validation |
|---|---|---|
| `manifest_contract` | string | Constant `aegis.experiment.manifest.v1`; unsupported → manifest invalid 29 |
| `transform_contract` | string | Constant `aegis.transform.v1`; must match embedded definition; unsupported → 29 |
| `canonical_json_contract` | string | Constant `aegis.canonical-json.v1`; used for definition/record/manifest encoding |
| `definition_hash` | `blake3:<64hex>` | Recomputed from canonical embedded definition bytes |
| `experiment_id` | `exp_[0-9a-f]{32}` | Recomputed from `definition_hash` |
| `definition` | object | Parsed embedded `aegis.experiment/v0.2` definition, strict schema/limits/IDs/pointers; canonical object ordering rules apply |
| `ingestion_id` | `ing_[0-9a-f]{32}` | Must equal `definition.source.ingestion_id`; verified against store |
| `ingestion_state` | `complete` or `in_progress_at_eof` | Recomputed from verified store evidence eligibility |
| `verification_level` | `modern_source_verified` or `legacy_migrated_internal_only` | Propagated from store; never upgraded |
| `source_contract` | `aegis.source.v1` or `null` | Non-null iff modern level; legacy null |
| `full_source_hash` | `blake3:<64hex>` or `null` | Non-null iff modern level; legacy null; recomputed source identity check |
| `input_evidence_hash` | `blake3:<64hex>` | Existing source-domain hash of reconstructed original bytes (`aegis.raw.source.v1`) |
| `input_byte_count` | u64 | Reconstructed original byte length |
| `input_record_count` | u64 | Non-empty record frames |
| `input_empty_line_count` | u64 | Empty-line frames |
| `output_stream_hash` | `blake3:<64hex>` | New derived-stream domain hash of final output bytes |
| `output_byte_count` | u64 | Final derived output bytes |
| `output_record_count` | u64 | Final derived record frames |
| `output_empty_line_count` | u64 | Final derived empty-line frames (v1 preserves input count) |
| `steps` | array of step objects | One per transformation in order (empty for baseline), bounded by ≤64 transforms |
| `status` | string | Only `complete`; unsuccessful runs produce no manifest |

### Step object fields

| Field | Meaning |
|---|---|
| `step_index` | 0-based transformation index (integer) |
| `transform_id` | Transformation `id` string |
| `op` | Exact operation name |
| `affected_record_count` | Number of records selected/addressed by the operation before applying it |
| `before_stream_hash` | Derived-stream domain hash of the cumulative stream entering this step (for step 0, hash of original bytes under derived domain) |
| `after_stream_hash` | Derived-stream domain hash after this step |
| `output_byte_count` | Cumulative derived byte length after step |
| `output_record_count` | Cumulative record count after step |
| `output_empty_line_count` | Cumulative empty-line count after step |

Full manifest adds `manifest_hash` and `run_id`, all fields serialized in lexicographic key order. `definition` remains a normal JSON object with its own canonical sorting; arrays preserve order per schema.

### Versioned hash domains (new; existing domains unchanged)

All domains are NUL-terminated ASCII prefixes to BLAKE3-256 like existing contracts; representation `blake3:<64 lowercase hex>`. Exact byte inputs/order to be implemented in `src/hashing.rs` and pinned by golden tests.

| Function/domain | Bytes hashed | Output |
|---|---|---|
| Definition hash | `"aegis.experiment.definition-hash.v1\0" || canonical_definition_bytes` | `blake3:...` |
| Experiment ID | `"aegis.experiment.id.v1\0" || u64be(len(definition_hash_string)) || definition_hash_string` | `exp_` + first 32 hex |
| Selector rank | `"aegis.experiment.select.v1\0" || u64be(seed) || u64be(step_index) || u64be(working_index)` | raw 32-byte sort key (no public string) |
| Derived stream/step hash | `"aegis.experiment.stream.v1\0" || stream_bytes` | `blake3:...` |
| Manifest body hash | `"aegis.experiment.manifest-hash.v1\0" || canonical_manifest_body_bytes` | `blake3:...` |
| Run ID | `"aegis.experiment.run-id.v1\0" || u64be(len(manifest_hash_string)) || manifest_hash_string` | `run_` + first 32 hex |

`input_evidence_hash` and `full_source_hash` retain existing Phase 3/4 source contract/domain and semantics. No existing `aegis.raw.*`, replay, config or ingestion domain/bytes are changed; changing this design's semantics later requires new contract/domain versions.

**Acyclic order:** parse/validate definition → canonical definition bytes/definition_hash/experiment_id → verify original evidence/input hash → execute steps with before/after stream hashes → build manifest body (without manifest_hash/run_id) → canonical body bytes/manifest_hash → run_id → serialize full manifest with all fields sorted. The definition never contains derived IDs; the body excludes only manifest_hash/run_id; no circular references.

## 3. Verification model

`experiment verify` and `compare` recompute from the store and embedded definition; they never trust manifest fields.

**Fixed mismatch order:**

1. **Manifest read/parse/schema/contracts (exit 3/29):** bounded regular-file read; oversize, BOM, invalid UTF-8, duplicate key, syntax, unknown/missing field, wrong type, unsupported manifest/transform/canonical contracts, invalid embedded definition, step array shape/bounds → 29. Semantic whitespace/key order accepted; `canonical_format` is diagnostic only.
2. **Self-consistency (exit 30):** recompute canonical embedded definition bytes, `definition_hash`, `experiment_id`, manifest body hash, `manifest_hash`, `run_id`; compare supplied values in this order. Mismatch issue codes `DEFINITION_HASH_MISMATCH`, `EXPERIMENT_ID_MISMATCH`, `MANIFEST_HASH_MISMATCH`, `RUN_ID_MISMATCH`.
3. **Store/ingestion eligibility (existing codes 3/21/22/23/13/14/15):** read-only open/snapshot; validate exact schema/DDL, orphans, selected ingestion metadata, frames/checkpoint/source identity and semantic revalidation; missing/partial/failed/legacy-migrated rules unchanged. Unsupported level upgrade (e.g., legacy store vs modern manifest or vice versa) → 30 `VERIFICATION_LEVEL_MISMATCH` after eligibility; never silently upgrades legacy.
4. **Recomputed binding and transformation steps (exit 30):** recompute input hash/counts, verification level/state/source fields, then re-execute transformations deterministically; compare each step's `transform_id`, `op`, `affected_record_count`, counts and `before_stream_hash`/`after_stream_hash`; compare final output hash/counts and all derived manifest body fields in deterministic field order. A recomputation failure caused by a manifest-consistent source still maps to verification failure 30 where it indicates mismatch; source evidence failures retain 21/22/23/13/14/15.
5. **Actual output scan and byte comparison (exit 30):** output is opened read-only (regular-file checks/nonblocking open; missing/nonregular → exit 3) and scanned first for actual counts/hash/framing/JSON; deterministic reexecution then verifies input binding, step summaries and output fields, and compares expected bytes against actual output reporting first differing 0-based offset/expected/actual bytes (truncation/extension/modified/invalid). All issues are collected; overall `verified` requires no issues while `output_verified` is the output-layer match flag. Never mutate output/store/manifest.

The verification report is deterministic text/JSON and includes verified status, canonical format diagnostic, IDs/hashes, binding, step summary, optional output comparison and issues. It is never written into the manifest.

## 4. Evidence preservation invariants

- All experiment commands operate through `SQLITE_OPEN_READ_ONLY` + busy timeout + `foreign_keys=ON` and one read transaction snapshot; no PRAGMA journal/WAL writes, DDL, repair or migration. Unmigrated legacy stores return `STORE_MIGRATION_REQUIRED` (21) without writes.
- Original record bytes, terminators, empty lines, hashes, checkpoint and source identity are unchanged; tests blindly assert store file bytes/hash are identical before/after run/verify/compare/inspect-like operations.
- Input is reconstructed only from verified store frames, never from the original dataset path; corrupt/orphan/metadata-tampered evidence fails before output/manifest.
- Modern complete and EOF-covering `in_progress_at_eof` evidence are accepted as `modern_source_verified`; explicitly migrated legacy complete evidence is `legacy_migrated_internal_only` with null `source_contract`/`full_source_hash`, never upgraded. Partial/failed/legacy-partial/unmigrated are rejected.
- Baseline zero-transformation output is byte-identical to original reconstruction. Field-transformed records are canonicalized; untouched frames remain byte-exact. Derived output is always labeled/tracked as derived, never inserted into store.
- No authenticity claim: unkeyed BLAKE3/domain hashes detect inconsistency/corruption, not adversarial consistent rewrites (AUDIT3-009); manifests are not signatures; local provenance is not third-party transparency (research.md).

## 5. Provenance summary and limits

The provenance chain is:

```text
ingestion_id / input_evidence_hash / verification_level
  + definition_hash / experiment_id
  + transform_contract + canonical_json_contract
  -> ordered step before/after stream hashes and counts
  -> output_stream_hash + output counts
  -> manifest_hash -> run_id
```

The chain is deterministic and self-contained but **not** cryptographically authenticated against a writer who can rewrite both the store and artifacts coherently. No key management, signatures, MACs, external anchoring, Merkle transparency log or timestamping is added. Per-record detailed effects (field before/after values, pointer, source record index, working index) are recomputed by `compare`/inspection rather than persisted as a potentially unbounded trace; step summaries are bounded and sufficient to bind the complete cumulative streams. If future requirements need durable per-record trace archives, they require a separate artifact contract and resource/retention ADR.

### Phase 5.2 implemented provenance primitives

`src/transform.rs` now carries immutable `RecordLineage` per working record: `source_record_index`, `source_line_number`, `copy_ordinal` (0 for original; deterministic `max+1` copies assigned by `duplicate_record`), `original_terminator`, `original_payload_hash`, `original_record_hash`, and `last_application { step_index, transform_id, op }`. `PayloadState` distinguishes untouched `Original` bytes from canonical `Canonical` payloads. The internal spool-backed engine emits per-step `StepSummary` (step index, transform id/op, affected count, before/after cumulative `aegis.experiment.stream.v1` hashes, output byte/record/empty counts) and `StreamStats` (final counts/hash); original hashes remain bound to source records. Engine errors can carry step/transform/working/source context. Phase 5.3 extends these primitives through all nine operations: field/truncate/timestamp rewrites preserve original identity/hashes and update `last_application`; `drop_record` removes selected frames while step summary records affected count; `duplicate_record` assigns deterministic unique `copy_ordinal` per source (`max+1`), preserves original identity/hashes, and marks copies (plus a NONE original whose terminator changes) with the duplicate application; `reorder_records` carries source payload/state/lineage across slots, preserves slot terminators/empty lines, and marks selected records with the reorder application. `execute_experiment_definition` returns `PipelineReport { initial, steps, output }` with bounded per-step summaries and cumulative stream hashes. These primitives support future reconstruction of original→applications→intermediate→final provenance, but **full per-record application history persistence, manifest generation/publication, independent verification and first-divergence attribution are not yet implemented**. Detailed per-record traces remain recomputable/future Phase 5.5–5.6 work.

### Per-record transformation provenance requirement (approved Phase 5.0.1, implemented in P5.2–P5.5)

Every future application of a transformation to a derived record must maintain a deterministic relation: original stored record/frame identity and original hash → ordered definition step index/`transform_id`/`op` → selected working record and deterministic duplicate-instance ordinal when applicable → before-payload/record hash and after-payload/record hash (or before/after cumulative stream hash for drop/reorder/duplicate) → intermediate cumulative state → final derived record/frame and final cumulative output hash. The relation must be recomputable from the verified store, definition and versioned contracts, must survive reorder/drop/duplicate and transform-away-and-back cases, and must allow `experiment compare` to attribute the first byte/record/field divergence to the earliest responsible step and transformation ID without trusting stored trace fields. Detailed trace representation is implemented as an additive crate-private Phase 5.6 trace derived during comparison (not persisted in manifest/SQLite); Phase 5.3 implements lineage/application updates through all nine operations, Phases 5.4–5.5 add canonical manifests and independent verification, Phase 5.6 adds comparison attribution, and Phase 5.7 closes hardening/audit/benchmark evidence.


## Phase 5.6 comparison provenance note

`aegis experiment compare <STORE> <MANIFEST> [--format text|json]` is read-only over store, manifest and the deterministically recomputed private derived output. It first reuses the Phase 5.5 verifier as an integrity gate (manifest validation 29, failed verification 30, inherited evidence/store 12/13/14/15/21/22/23/3, path conflicts 3) and returns failure reports without comparison metrics if the gate fails. Baseline bytes come only from verified read-only store evidence; the original dataset path is never read. Comparison bands are matched by provenance identity `(source_record_index, copy_ordinal)`, not JSON content; content-equal records can have distinct origin identities, duplicated copies are reported as added emissions, dropped originals/copies remain baseline-context removals, and ambiguous/unknown trace matches are reported honestly. Additive crate-private trace metadata distinguishes first observed divergence, first responsible transformation only when uniquely provable, and last affecting transformation; per-step/per-field intermediate values are not persisted, so conservative `unknown` attribution and reverted-byte provenance flags are explicit limitations rather than causal claims. Field diffs report only RFC 6901 pointer/classification/type/length summaries (never raw sensitive values); details are capped at 100 record and 100 field entries while counts remain complete. Reports are deterministic text/JSON with no timestamps, paths or environment data, no detection PASS/FAIL, and no manifest/hash/provenance public contract change. Unkeyed BLAKE3 remains consistency/integrity, not authenticity; temporary `0700` directory/`0600` spool-output files and plaintext crash residue remain documented limits.
