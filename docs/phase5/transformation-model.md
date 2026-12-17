# Phase 5 — Transformation Model and Deterministic Semantics

**Status:** Phase 5.0.1 design decisions closed; Phase 5.1 implemented structural validation/canonical JSON; Phase 5.2 implemented the frame/record model, selectors, incremental derived writer, limits, spool-backed ordered engine and provenance/step-summary primitives; Phase 5.3 implemented all nine v1 operation semantics ([phase5-3-report.md](phase5-3-report.md)); **Phase 5.4 integrates the pipeline with read-only evidence, `aegis experiment run`, manifest generation and manifest-last publication** ([phase5-4-report.md](phase5-4-report.md)); **Phase 5.5 implements independent verification/reexecution against actual output and optional read-only evidence** ([phase5-5-report.md](phase5-5-report.md)); **Phase 5.6 implements observational comparison and first-divergence attribution** using an additive crate-private trace API and the Phase 5.5 gate ([phase5-6-report.md](phase5-6-report.md)); **Phase 5.7 hardens input/temp/writer boundaries, adds deterministic property/adversarial tests and release benchmarks, and closes Phase 5** ([phase5-7-report.md](phase5-7-report.md)).

## 1. Input model and frame preservation

Input is a verified, eligible ingestion reconstructed from one read-only SQLite snapshot exactly as in Phase 4 (`ReplaySource`/frame verification). The stream consists of ordered **frames**:

- **Record frame:** one non-empty JSON payload (strict UTF-8/JSON, no BOM, duplicate keys rejected, depth ≤127) with its original bytes and original terminator (`LF`, `CRLF`, `NONE`; `NONE` only final).
- **Empty-line frame:** terminator bytes `LF`/`CRLF`, no payload.

All records are interpreted through the existing validation boundary (`interpret_payload`) for semantic revalidation; malformed/corrupt evidence is rejected before any output with existing Phase 4 codes (13/14/15/21/22/23). AEGIS envelopes and plain JSON records are both valid input. Input is never written, repaired or reserialized in place.

The transformation engine works on a **logical record stream** (record frames only, 0-based current positions) plus immutable framing slots (empty lines and terminators). Empty-line frames are never selected, removed, duplicated or reordered by v1 transformations; they stay at their original frame positions relative to the frame slots of surviving/reordered record frames.

### Byte output rule

- A record that is never rewritten by a field transformation is emitted with its **exact original payload bytes** and slot terminator.
- A record selected by a field transformation is rewritten: its JSON value is modified, then emitted with `aegis.canonical-json.v1` bytes and its slot terminator. This canonical reserialization happens even if the replacement value is equal to the old value; the trace records whether output bytes differ from input bytes. Whitespace/key-order/escape changes are therefore explicit effects of touching the record.
- Empty-line frames emit their exact original terminator bytes.
- A zero-transformation baseline emits the exact original byte stream (byte-identical to reconstruction).

**Frame-slot rules for structural operations:**

1. `drop_record`: selected record frames are removed; empty-line frames remain in place. Removing the final `NONE` record leaves the previous frame as the new end; if the final remaining frame is an empty line its `LF`/`CRLF` is valid.
2. `duplicate_record`: for each selected record in ascending current position, a copy of its current payload is emitted immediately after the source frame, before any following empty line. If the source terminator is `NONE`, the source slot is changed to `LF` and the new copy slot uses `NONE`; otherwise the copy uses the source terminator. Thus `NONE` remains only final and the output remains valid framing. Duplicated copies share the source record's provenance and are distinguished by deterministic derived-instance order.
3. `reorder_records`: `order` lists current record indices, unique and at least 2, defining the selected slots (the sorted set of listed indices). The record payloads/provenance in those slots are placed in the sequence given by `order`; slot terminators and empty-line positions stay in place. Thus framing remains valid (`NONE` stays at the final slot if originally final), even if a record moves to a different slot terminator. A listed index out of range or a duplicate index fails with `TRANSFORM_ORDER_INVALID`/`TRANSFORM_TARGET_MISSING`.

Structural operations change the current record positions for subsequent transformations. Field transformations preserve current positions. All preconditions use the stream state from preceding transformations (left-to-right sequential composition).

### Explicit framing behavior matrix (implemented Phase 5.3 engine semantics)

The Phase 5.3 engine distinguishes payload bytes, `LF`, `CRLF`, missing final terminator (`NONE`), and empty-line frames as follows:

| Operation/state | Record payload | Terminator | Empty lines |
|---|---|---|---|
| Untouched record | Exact original payload bytes | Exact original slot terminator (`LF`/`CRLF`/`NONE`) | Unchanged/locked |
| Field modified record | Canonical JSON bytes via `aegis.canonical-json.v1` | Original slot terminator unchanged | Unchanged/locked |
| `drop_record` | Frame removed | Its terminator bytes removed with the frame | Remaining empty lines untouched in place |
| `duplicate_record` | Copy of current payload bytes immediately after source frame | If source slot `NONE`: source slot becomes `LF`, new copy slot uses `NONE`; otherwise copy uses source slot terminator (`LF`/`CRLF`) | Empty lines after source remain after inserted copy |
| `reorder_records` | Payloads/provenance permuted among listed slots | Slot terminators stay attached to slots | Empty lines stay at their frame positions |
| Baseline (no transforms) | Exact original bytes for every frame | Exact original terminators | Exact original empty lines |

`LF` (`0x0A`) and `CRLF` (`0x0D 0x0A`) are distinct bytes and metadata; empty lines are not records and are never counted as records or selected. `NONE` is legal only for the final record frame; the rules above preserve that invariant. Modified records never retain original whitespace/key order/escapes because touching a record invokes the canonical encoder, while untouched records remain byte-exact.

### Per-record provenance requirement (implemented primitives Phase 5.2/5.3)

The transformation engine must preserve a deterministic, recomputable relationship between: (1) original record identity (`source_record_index`, original payload/terminator and record hash/frame reference from the read-only snapshot), (2) ordered transformation definitions, (3) every transformation application (`step_index`/`transform_id`, targeted source/working record, instance ordinal for duplicates, before/after record or payload hashes), (4) each intermediate cumulative state, and (5) final derived record/frame. This relation must be stable for identical inputs/definitions and sufficient to identify the earliest transformation step and `transform_id` that caused any byte, record or field divergence, including after reorder/drop/duplicate and transform-away-and-back cases. Per-record details may be recomputed rather than persisted, but must be deterministic and bound to the verified cumulative-step hashes in the future run manifest; the detailed trace format is an implementation-dependent Phase 5.2–5.5 decision (see ADR-0023). Phase 5.1 does not implement provenance execution.

## 2. Transformation catalogue (v1)

All transformations require unique `id` and `op`; unknown fields are rejected statically. Field mutations target object members only (final JSON Pointer token); parent traversal may pass through arrays (numeric tokens without leading zeros per RFC 6901). A missing parent/member is `TRANSFORM_TARGET_MISSING` unless specified; no implicit creation.

| `op` | Fields | Preconditions and effect |
|---|---|---|
| `remove_field` | `selector`, `pointer` | Pointer identifies an existing object member in every selected record; remove it. Missing/wrong endpoint → 28. |
| `add_field` | `selector`, `pointer`, `value` | Parent container exists; final member does not exist; add `value` (any valid JSON literal, strict duplicate-free). Existing target → `TRANSFORM_TARGET_EXISTS`; missing parent → `TRANSFORM_TARGET_MISSING`. |
| `rename_field` | `selector`, `from`, `to` | `from` exists as object member; `to` parent exists and destination member is absent. Move the value and remove `from`. If `from == to` or destination exists → 28; no partial mutation on failure. |
| `replace_value` | `selector`, `pointer`, `value` | Existing object member; replace its value with `value` (may change type or set `null`). Covers type/value/null/normalization/schema-version recipes. |
| `truncate_string` | `selector`, `pointer`, `max_bytes` | Target exists, is a JSON string, and `max_bytes` is 0..≤`limits.max_output_record_bytes`. If UTF-8 byte length > max_bytes, cut at the largest UTF-8 scalar boundary ≤ max_bytes. Non-string/wrong type → `TRANSFORM_TYPE_MISMATCH`; missing → `TRANSFORM_TARGET_MISSING`. |
| `shift_timestamp` | `selector`, `pointer`, `delta_ms` | Target exists and is a string in the strict RFC 3339 subset defined below; shift by signed integer milliseconds. Output is UTC canonical `YYYY-MM-DDTHH:MM:SS[.fraction]Z`, preserving the number of fractional digits (0 if none) and normalizing/offsetting into UTC; result year must remain 0001–9999 else `TRANSFORM_TIMESTAMP_INVALID`/`TRANSFORM_TIMESTAMP_OVERFLOW`. |
| `drop_record` | `selector` | Remove selected record frames as defined above. Empty selection (e.g., `all` on empty stream or out-of-range index) fails with `TRANSFORM_TARGET_MISSING`. |
| `duplicate_record` | `selector` | Duplicate each selected record once as defined above. Empty/invalid target fails 28. |
| `reorder_records` | `order` | `order` is a non-empty array of ≥2 unique current record indices; slots sorted, records assigned in listed order. Invalid indices/duplicates → `TRANSFORM_ORDER_INVALID`/`TRANSFORM_TARGET_MISSING`. |

### Frozen `shift_timestamp` contract (implemented Phase 5.3; not implemented in Phase 5.1)

- **Accepted input:** exactly one strict RFC 3339 timestamp string with an explicit offset: `YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)`. The date-time separator is uppercase `T`; seconds are `00..=59` (no leap-second `60`); year is four digits `0001..=9999`; month/day/time must be a real proleptic-Gregorian calendar value; offsets are `+`/`-` with `HH 00..=23`, `MM 00..=59`; fractional seconds are optional `.` followed by 1–9 digits; `-00:00` is rejected as ambiguous; `Z` and `+00:00` are both accepted and normalize to UTC.
- **Rejected inputs (examples):** missing date/time (`2026-12-15`), missing offset (`2026-12-15T10:00:00`), space separator or lowercase `t`/`z` (`2026-12-15 10:00:00Z`), invalid date/time (`2026-02-29T00:00:00Z`, `2026-13-01T00:00:00Z`, `2026-12-15T24:00:00Z`), more than 9 fractional digits (`2026-12-15T10:00:00.1234567890Z`), offset out of range (`+24:00`, `+01:60`), ambiguous `-00:00`, and years outside `0001..=9999`. All fail explicitly with `TRANSFORM_TIMESTAMP_INVALID`; no guessing, no timezone database, no host locale/timezone.
- **Arithmetic:** convert the valid timestamp to an exact UTC value with integer nanoseconds since a fixed epoch (no floating-point arithmetic, no `SystemTime`, no local clock). `delta_ms` is a signed 64-bit integer number of milliseconds; add `delta_ms * 1_000_000` nanoseconds using checked integer arithmetic. If the result falls outside years `0001..=9999` or cannot be represented, fail with `TRANSFORM_TIMESTAMP_OVERFLOW`; never saturate or wrap.
- **Canonical output:** exactly one format `YYYY-MM-DDTHH:MM:SS[.fraction]Z` in UTC, with the same number of fractional digits as the accepted input (0 if input had no fraction; leading/trailing zeros within that fixed width are preserved because the fractional width is recorded). Example: `2026-12-15T10:00:00+02:00` shifted by `-3_600_000` ms → `2026-12-15T07:00:00Z`; `2026-12-15T10:00:00.005Z` shifted by `+1` ms → `2026-12-15T10:00:00.006Z`.
- **Implementation constraint:** no floating-point arithmetic and no new dependency are planned; P5.3 must implement a small bounded integer/date parser-arithmetic module or explicitly justify an approved dependency (MSRV/license/maintenance/security) before adding it. Phase 5.1 validates `delta_ms` as a signed 64-bit integer only and does not parse timestamps.

### Selectors and deterministic seed ranking

For `all` and `indices`, selection is exactly the described set/order. For `sample` with `count = k` on a current stream of `n` records (`k <= n`):

```text
for each working record index i in 0..n:
    key_i = BLAKE3("aegis.experiment.select.v1\0"
                   || u64be(seed)
                   || u64be(step_index)
                   || u64be(i))
selected = first k records sorted by (key_i raw bytes ascending, i ascending)
```

The selected working indices are then processed in ascending current position order (for `duplicate_record`, insertions happen after all pre-operation positions are determined). There is no PRNG state, platform `rand`, hash-map iteration or float sorting. Different seeds select different samples; same seed/definition/stream/step index selects identically across machines. The selector domain is a hashing domain; it does not produce a user-visible hash string.

## 2.1 Phase 5.3 implementation semantics (closed ambiguities)

- **JSON Pointer runtime resolution:** Phase 5.1 validates pointer syntax; Phase 5.3 decodes every token once (`~1` → `/`, `~0` → `~`) and resolves only schema-approved object-member endpoints. Parent traversal may pass through objects and arrays; an array token must be `"0"` or decimal without leading zeros and in bounds. A missing object member, malformed/out-of-range array index, or traversal through a scalar/null parent fails `TRANSFORM_TARGET_MISSING`. If the final parent exists but is not an object (e.g., final target is an array element), the operation fails `TRANSFORM_TYPE_MISMATCH`. `null` is an existing value, never missing. `remove_field` removes only the named member; `add_field` rejects existing members (including explicit `null`) with `TRANSFORM_TARGET_EXISTS` and never creates intermediate containers; `replace_value` requires an existing member; `rename_field` validates source/destination on a copy before committing, rejects source missing, destination existing (including same path) with `TRANSFORM_TARGET_EXISTS`, missing destination parent, and a destination parent inside the moved value with `TRANSFORM_TYPE_MISMATCH`, preserving the value unchanged and leaving the record untouched on failure.
- **Derived JSON depth:** after any field mutation (`remove_field`/`add_field`/`rename_field`/`replace_value`/`truncate_string`/`shift_timestamp`), the resulting JSON value must remain within the 127-container `MAX_JSON_DEPTH` contract, including combined depth when a definition literal is inserted into a nested record. Exceeding the limit fails closed with `TRANSFORM_JSON_DEPTH_EXCEEDED` (28, step/transform/record/line context) before canonicalization; the record and final output remain unchanged.
- **String truncation:** `max_bytes` is a UTF-8 **byte** limit on the string value; longer strings are shortened to the longest prefix ending on a UTF-8 scalar boundary ≤ `max_bytes`. Empty strings and strings already within the limit are valid; combining sequences are not normalized or kept together (no Unicode normalization or grapheme-cluster policy); multibyte/emoji never split. A selected record is rewritten canonically even when truncation changes no bytes.
- **Timestamp precision rule:** internal arithmetic is exact integer nanoseconds and preserves the input fractional digit width (0–9). If the exact shifted result has non-zero nanoseconds below the input width resolution (for example width 0 with `delta_ms` not a multiple of 1000, or width 1 with a 1 ms shift), the result is not representable without rounding; Phase 5.3 fails explicitly with `TRANSFORM_TIMESTAMP_INVALID` rather than silently dropping precision. Whole-width-representable shifts work (e.g., `.5Z` +100 ms → `.6Z`; `.5Z` +2500 ms → `10:00:03.0Z`). Invalid input dates/offsets/precision fail `TRANSFORM_TIMESTAMP_INVALID`; year/result range overflow fails `TRANSFORM_TIMESTAMP_OVERFLOW`.
- **Structural operations and provenance:** `drop_record` removes selected record frames and their terminators, leaving empty lines and all unselected frames untouched; removing the final `NONE` record leaves the preceding LF/CRLF frame valid. `duplicate_record` inserts one copy after each selected source frame before any following empty line; LF/CRLF copies inherit the source slot terminator, while a `NONE` source is changed to `LF` and the copy receives `NONE`. Copy ordinal is deterministic and unique per source record: new copies receive `max(existing copy_ordinal for that source) + 1`; copies inherit payload/state/original identity hashes, get `last_application = duplicate step`, and the `NONE` original also records the duplicate application because its framing changed. `reorder_records` treats `order` as source record indices (must be unique, length ≥2, within current record count, otherwise `TRANSFORM_ORDER_INVALID` / `TRANSFORM_TARGET_MISSING`) placed into the sorted selected slots; destination slot terminators and empty-line positions stay fixed, payload bytes/state/original lineage are preserved from source records, and selected records record the reorder application. Reorder uses a spool record-offset index and descriptor-based random reads, keeping memory bounded per frame plus O(record_count) offsets rather than loading all payloads.

## 3. Ordering, target and conflict semantics

- Transformations apply strictly in array order; `step_index` is 0-based. A later transformation sees earlier edits, drops, duplicates and reorders.
- Multiple transformations may target the same record/field; this is intentional sequential composition, not a conflict. Conflicts for a single operation (e.g., `add_field` on existing member, `rename_field` destination exists, `duplicate_record` output limit) fail the whole run before publication.
- If any selected record fails a precondition, the whole transformation fails; no partial result is published. Temp files are cleaned best-effort.
- There is no silent skip/no-op for missing targets. `truncate_string` whose string already fits is allowed and changes no value; trace marks affected count but the resulting payload may still be canonically rewritten if selected by a field op (because field selection triggers canonical serialization).
- Record indices in definitions are **current runtime positions**, not original evidence `record_index` values. The manifest/trace records both original source record index and working position for reproducibility/inspection. A definition is reproducible against the same stream; editing input evidence changes positions/outcomes and changes the run manifest.

## 4. Canonical modified-record representation

Only records touched by a field transformation are reserialized with `aegis.canonical-json.v1`:

- strict parsed JSON with unique keys; root may be object, array, string, number, boolean or null (consistent with existing `interpret_payload` plain JSON support); AEGIS envelope records are ordinary JSON objects for transformation purposes and may become schema-invalid;
- sorted object keys, preserved array order, no insignificant whitespace, UTF-8, no trailing newline inside payload (the terminator remains a frame property);
- strings/booleans/null/integers/non-integer finite numbers follow `experiment-contract.md` §3 and the implementation's pinned golden vectors. No NaN/Infinity. Negative zero handling is pinned by P5.2 tests.

Because a field transformation operates on a parsed JSON value, duplicate keys/BOM/invalid UTF-8 in source records are rejected by the existing revalidation layer before transformation; transformation literals are parsed with the same unique-key/depth rules. Derived output is valid JSON per record by construction but is **not** claimed to validate against any AEGIS JSON Schema after intentional corruption.

## 5. Resource bounds and streaming

All limits are explicit and enforced before/during writes:

- Definition: ≤65 536 bytes, ≤64 transformations, strings/pointers bounded by schema, JSON depth ≤127, explicit selector indices bounded by array size/definition cap.
- Source: existing store ingestion limits (`max_file_bytes` ≤256 MiB default, `max_record_bytes` ≤1 MiB, `max_records` ≤100,000).
- Output: experiment `limits` fields enforce `max_output_bytes`, `max_output_records` (including duplicates), and `max_output_record_bytes`; exceeding any limit yields `TRANSFORM_OUTPUT_LIMIT` (28), before target publication. Canonical serialization of a modified record is checked against `max_output_record_bytes` before emitting.
- Empty-line frames contribute to `max_output_bytes` but not `max_output_records`.

**Memory/CPU/resource model (measured in Phase 5.7):** the engine does not load the whole input or output into memory; it buffers one parsed record plus bounded per-record/selector metadata and streams through exclusive temporary spool files (0600, randomized names where `/dev/urandom` is available, best-effort cleanup; plaintext crash residue documented). Record/selector metadata is O(input/output record counts) and bounded in default operation by verified ingestion limits (default ≤100,000 records, ≤256 MiB file, ≤1 MiB record; CLI limits are operator-configurable) and experiment output limits (hard caps ≤100,000 records, ≤268,435,456 bytes, ≤1,048,576 bytes/record). The initial input spool is bounded by verified source size (not experiment output limits) because drop/transform operations may reduce it; each intermediate/output spool is limit-checked incrementally. Writers reject empty or raw CR/LF payloads and check limits/checked arithmetic before writing. Phase 5.7 measured local release workloads, memory and throughput in `docs/phase5/benchmark-results.json`; measurements are local observations, not production stress guarantees.

### Phase 5.6 comparison trace notes

`src/transform.rs` adds crate-private `execute_experiment_definition_with_trace` and trace records used only by `experiment_compare`; it does not change `RecordLineage`, `PipelineReport`, operation semantics, manifest fields, hash domains or golden vectors. Each final record carries public lineage plus crate-private bitmasks (applied, observable, payload-change, framing-change, reorder-move; 64-bit corresponding to ≤64 transformations), added step, and working index; removed originals retain removal step/transform/op context and removed copies are counted with the first detailed. Copy ordinals follow Phase 5.3 `max+1` semantics; each new/recreated copy trace state deliberately starts with only the current addition step (no inherited masks from the original or a parent copy), avoiding stale-history attribution. Trace maps are O(record count) metadata (no payloads retained beyond bounded/current records); comparison stores record spans plus compact merged empty-line intervals (O(records) bounded), not per-empty-line metadata.

Comparison instrumentation is additive instrumentation of the same deterministic pipeline: masks record earliest/each step where payload/framing/reorder observably changed or last-application applied, enabling the report to distinguish first observed divergence, provable first responsible transformation and last affecting transformation without persisting full per-step values. Field-level attribution filters candidate transformations by applied+payload-change bit and pointer target (exact or ancestor rules; rename from/to), returning `unknown` when multiple candidates exist or no target match is provable rather than inferring causality from definition order alone.

## 6. Worked examples (non-normative bytes)

Input frames: `{"a":1}\n`, empty line `\n`, `{"a":2}` (NONE final). Transformations:

1. `replace_value` selector `{indices:[0]}` pointer `/a` value `"x"` → record 0 becomes canonical `{"a":"x"}\n`; empty line unchanged; record 1 untouched exact `{"a":2}` (NONE).
2. `duplicate_record` selector `{indices:[0]}` → canonical record copy follows original; original terminator LF, copy also LF (source LF), empty line follows copy.
3. `reorder_records` order `[1,0]` → swaps the two record payloads among their slots; slot terminators stay attached to slots, so final slot keeps `NONE`; empty-line slot remains unchanged.

These examples show byte preservation for untouched frames and deterministic framing; exact expected bytes will be pinned as fixtures in implementation.
