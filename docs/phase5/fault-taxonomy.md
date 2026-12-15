# Phase 5 — Fault Taxonomy

**Status:** Phase 5.0 design only; no fault-injection code exists. This taxonomy classifies meaningful telemetry integrity faults and fixes the first-version implementation scope. It is not a catalogue of infrastructure chaos experiments.

## 1. Scope rule

A fault is a **deliberate semantic or structural change to derived telemetry**, not an attack simulation, kernel/network failure or detection rule change. Every implementable fault must be expressible as one or more deterministic transformations in `transformations[]` with strict preconditions and observable provenance. Faults that require unsupported stages or raw byte corruption are documented but outside v1.

A taxonomy entry does not add a new JSON operation automatically. The v1 operation set is intentionally small (`remove_field`, `add_field`, `rename_field`, `replace_value`, `truncate_string`, `shift_timestamp`, `drop_record`, `duplicate_record`, `reorder_records`). Several taxonomy entries are recipes over `replace_value` or other primitives, recorded under distinct semantic labels in reports.

## 2. Categories

### A. Structural faults (record shape)

| Fault | Meaning | v1 realization | Scope |
|---|---|---|---|
| Field removal | A field disappears from a record | `remove_field` | Supported |
| Unexpected field addition | A field not in the original schema/value is inserted | `add_field` | Supported |
| Field rename | A field changes path/name while keeping/changing its value | `rename_field` | Supported |
| Nesting/shape change | Move a value deeper/shallower or replace a container | `add_field`/`remove_field`/`replace_value` on object members | Supported via primitives; no arbitrary tree rewriting |
| Array/structure change | Replace an entire array/object value | `replace_value` with an array/object literal | Supported; no array-element insertion/deletion primitive in v1 |
| Required-field loss in a schema envelope | Remove an AEGIS envelope field such as `event_id` | `remove_field` on an AEGIS record | Supported; derived output is allowed to be schema-invalid |

### B. Type, value and normalization faults

| Fault | Meaning | v1 realization | Scope |
|---|---|---|---|
| Type change | String ↔ number ↔ object ↔ array ↔ boolean/null | `replace_value` with a different JSON type | Supported |
| Explicit nulling | Replace an existing value with `null` | `replace_value` with `null` | Supported; null is a real value, not delete |
| Value corruption/replacement | Change a scalar to a wrong or attacker-controlled value | `replace_value` | Supported |
| Incorrect normalization | Lowercase/uppercase, whitespace/case change, path/URL/IP-style rewriting | `replace_value` with a literal, or an explicit literal field transformation | Supported as literal replacement; no normalization engine or hidden rules |
| String truncation | Cut a string at a byte/character boundary | `truncate_string` (`max_bytes` UTF-8 boundary) | Supported; deterministic valid UTF-8, no replacement character |
| Additive/default values | Insert a synthetic default or side field | `add_field` | Supported |
| Non-integer/float rewriting | Change or set a fractional number | `replace_value` with JSON number; canonical encoder rules | Supported with the versioned canonical JSON number policy |

### C. Temporal faults

| Fault | Meaning | Realization | Scope |
|---|---|---|---|
| Timestamp shift | Move a timestamp by a signed delta | `shift_timestamp` (`delta_ms`, strict RFC 3339 subset) | Implemented Phase 5.3 with contract in `transformation-model.md`; no detected time zone guessing |
| Timestamp formatting/precision change | Change `Z`/offset, fractional precision or notation | `replace_value` with explicit literal, or canonical UTC normalization by `shift_timestamp` | Literal supported; arbitrary timestamp parser only for the documented strict subset |
| Timestamp removal/null/type change | Missing or wrong-type timestamp | `remove_field` or `replace_value` | Supported |
| Clock/ingest-time corruption | Alter ingestion metadata/host clock | — | Out of scope; ingestion times are not stored in evidence records and are not replayed |

### D. Cardinality and ordering faults

| Fault | Meaning | Realization | Scope |
|---|---|---|---|
| Record loss | Remove one or more record frames | `drop_record` | Supported; empty-line frames are preserved |
| Duplication | Emit a copy immediately after selected record(s) | `duplicate_record` | Supported; authoritative terminator rules in `transformation-model.md` |
| Reordering | Change record sequence among selected slots | `reorder_records` with explicit permutation | Supported; empty-line slots stay fixed; framing stays valid |
| Record truncation/partial line | Cut bytes inside a payload or syntactically truncate JSON | — | Out of scope for v1 semantic engine (derived serializer always emits valid JSON); deferred raw-byte/stream fault family |
| Coalescing/splitting events | Merge or split records | — | Out of scope; would require a new value model and explicit ADR |

### E. Encoding, framing and syntactic faults

| Fault | Meaning | Realization | Scope |
|---|---|---|---|
| Whitespace/key-order/escape normalization | Reserialize a record differently | Any field transformation rewrites selected records with `aegis.canonical-json.v1` | Supported as a documented side effect; unmodified records preserve exact bytes |
| Line-ending change | LF ↔ CRLF ↔ NONE changes | Record operations keep slot terminators; no direct terminator-mutation op | Deferred; terminator corruption belongs to raw-frame mutation |
| Invalid UTF-8 / invalid JSON / duplicate keys | Produce syntactically invalid bytes | — | Out of scope for v1; Phase 5 input evidence must be valid; deliberate raw-byte corruption is a future contract |
| Number lexeme corruption (`1e3`, leading zeros, precision loss) | Alter numeric lexical representation | `replace_value` with canonical JSON value | Supported only within canonical JSON number rules; arbitrary lexical spoofing deferred |

### F. Schema and contract/version faults

| Fault | Meaning | Realization | Scope |
|---|---|---|---|
| Schema-version corruption | Change `schema_version` in an AEGIS/other record | `replace_value` at a JSON Pointer such as `/schema_version` | Supported; output may no longer validate as an AEGIS document |
| Missing/extra schema field | Remove a required key or add an unknown key | `remove_field`/`add_field` | Supported |
| Experiment manifest tampering | Modify saved definition/manifest/output after publication | `experiment verify`/`compare` checks | Supported as verification tests, not a fault transformation |

### G. Provenance/transport/protocol faults (out of v1)

Duplicate delivery at a real transport, dropped bytes in a queue, retry/idempotency loss, clock skew between distributed agents, schema drift between pipeline versions, and detection-rule changes are real integrity concerns but either require a real pipeline/collector or belong to later phases. Phase 5 models their **observable semantic outcomes** (duplicate records, missing records, field changes) on stored evidence; it does not instrument live transport.

## 3. First-version scope and rationale

**In scope for the first implementation:** categories A, B, C (strict timestamp subset), D (record drop/duplicate/reorder), E only through deterministic reserialization of selected records, and F schema-field corruption via literals.

**Out of scope for v1:** raw byte/UTF-8/JSON-syntax corruption, line-ending mutation operations, arbitrary predicates/regex/scripts, normalization pipelines, network/kernel/disk/clock faults, detection/Sigma execution, and live telemetry interception.

Reasons: raw-byte faults cannot be represented as valid JSON transformations without a second byte-level contract and would complicate exact output framing; predicates/expressions create an evaluator/security surface; live pipeline faults violate the local synchronous lab model. Deferring them avoids overengineering and keeps every v1 fault fully deterministic and independently verifiable.

## 4. Expected observable signals (for later comparison/diagnosis phases)

These are **observations**, not Phase 5 PASS/FAIL diagnoses:

- field presence/absence, type and value differences at JSON Pointers;
- string length/byte truncation and timestamp delta;
- record count/order differences and duplicate source-record indices;
- first differing raw output byte/record/field and earliest step;
- manifest/output/evidence hash or length mismatches;
- future Phase 6 checks may map these to codes such as `REQUIRED_FIELD_MISSING`, `TYPE_CHANGED`, `VALUE_CHANGED`, `TIMESTAMP_SHIFTED`, `EVENT_MISSING`, `EVENT_DUPLICATED`, `ORDER_VIOLATION`, `SCHEMA_INVALID`, but Phase 5 does not emit detection verdicts.
