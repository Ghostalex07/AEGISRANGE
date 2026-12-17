# Phase 5 — Experiment Contract (`aegis.experiment/v0.2`)

**Status:** Phase 5.0.1 design decisions closed; Phase 5.1 implemented the definition contract/validator and `aegis experiment validate` ([phase5-1-report.md](phase5-1-report.md)); Phase 5.2 implemented engine/writer infrastructure ([phase5-2-report.md](phase5-2-report.md)); Phase 5.3 implemented all nine v1 operation semantics ([phase5-3-report.md](phase5-3-report.md)); **Phase 5.4 implements read-only evidence integration, `aegis experiment run`, canonical `aegis.experiment.manifest.v1` generation and manifest-last publication** ([phase5-4-report.md](phase5-4-report.md)); **Phase 5.5 implements independent `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`** ([phase5-5-report.md](phase5-5-report.md)); **Phase 5.6 implements observational `aegis experiment compare <STORE> <MANIFEST>`** ([phase5-6-report.md](phase5-6-report.md)); **Phase 5.7 completes hardening, benchmarks and Phase 5 closure** ([phase5-7-report.md](phase5-7-report.md)). The normative rules below remain `aegis.experiment/v0.2`-compatible.

## 1. Decision summary

Phase 5 introduces a new strict JSON document schema, `aegis.experiment/v0.2`, rather than extending `aegis.experiment/v0.1` (which remains frozen and accepted for Phase 1). The v0.2 document is:

- **Declarative:** data only; no scripts, expressions, shell commands, templates, regexes or network/entity references.
- **Content-addressed:** `experiment_id` and `definition_hash` are derived from the canonical definition body; there is no timestamp, host, path or human identity field. Human-readable context is `title`/`description`.
- **Bound to verified evidence:** `source.ingestion_id` is the only source reference. Dataset files are never read by the experiment engine.
- **Bounded:** definition size, number of transformations, pointer/string lengths, selector indices and output limits are explicit and capped.
- **Independent of publication:** definitions contain no output paths, store paths, verification results or manifest hashes.

Existing `aegis.experiment/v0.1` validation and fixtures stay unchanged. `interpret_payload` behavior must not be changed by this design; a Phase 5.1 implementation that teaches the generic validator about v0.2 must do so additively and keep v0.1 exact validation intact.

## 2. Document shape

```json
{
  "schema_version": "aegis.experiment/v0.2",
  "transform_contract": "aegis.transform.v1",
  "title": "Remove process command line from one record",
  "description": "Optional human note; omitted or a bounded string.",
  "seed": 12345,
  "source": { "ingestion_id": "ing_0123456789abcdef0123456789abcdef" },
  "limits": {
    "max_output_bytes": 1048576,
    "max_output_records": 100000,
    "max_output_record_bytes": 1048576
  },
  "transformations": [
    {
      "id": "T-001",
      "op": "remove_field",
      "selector": { "kind": "indices", "indices": [0] },
      "pointer": "/process/command_line"
    }
  ]
}
```

### Field rules

| Field | Rule |
|---|---|
| `schema_version` | Required exact string `aegis.experiment/v0.2`. Unknown versions are rejected, not reinterpreted. |
| `transform_contract` | Required exact string `aegis.transform.v1`; selects transformation/selection semantics. |
| `title` | Required string, 1–200 Unicode scalar values; descriptive only, participates in definition hash. |
| `description` | Optional string, 1–2 000 Unicode scalar values; empty string and `null` are rejected; absent is distinct from present. Canonical encoding includes only present members; no hidden normalization. |
| `seed` | Required JSON unsigned integer, `0..=9007199254740991` (2^53−1, consistent with existing experiment schema); governs seeded selection only. |
| `source` | Required object with exactly `ingestion_id` matching `^ing_[0-9a-f]{32}$`. No paths, URLs, dataset names or hashes. |
| `limits` | Required object with exact fields `max_output_bytes`, `max_output_records`, `max_output_record_bytes`; all unsigned integers within hard ceilings: 268 435 456 / 100 000 / 1 048 576 respectively (default ingestion ceilings). `max_output_record_bytes >= 1`. |
| `transformations` | Required array, 0–64 elements. Empty array is a valid identity/baseline experiment. Each element is a strict operation object; unknown fields rejected. |

All object levels reject unknown fields (`additionalProperties: false` / `#[serde(deny_unknown_fields)]`). Duplicate object keys at any depth are rejected before typed deserialization using the existing unique-key parser path. Root JSON depth must satisfy the existing 127-container contract. Definition input size and canonical serialized size are both hard-capped at **65 536 bytes** (`MAX_EXPERIMENT_DEFINITION_BYTES`); canonical expansion beyond the cap (for example numeric literals expanding under canonicalization) is rejected with `EXPERIMENT_BODY_TOO_LARGE` (27), keeping validate/run/manifest embedding consistent. Reads use bounded regular-file checks, nonblocking open/fstat and `Read::take(limit+1)`. JSON syntax/UTF-8/BOM/duplicate-key/schema/contract/limit violations map to exit **27** `EXPERIMENT_DEFINITION_INVALID` (file I/O errors map to 3).

## 3. Canonical JSON and derived identifiers

Phase 5 defines **`aegis.canonical-json.v1`** (`CANONICAL_JSON_CONTRACT`) for experiment definitions, modified record payloads and run manifests. It is a new contract and does not change the narrower Phase 4 replay manifest canonical rules.

Rules:

- UTF-8, no BOM, no invalid UTF-8, no insignificant whitespace, no trailing newline.
- Object members sorted lexicographically by key UTF-8 bytes; arrays retain their semantic order. No duplicate keys.
- Strings use the Phase 4 minimal escaping rules: `"`/`\` escaped, control U+0000–U+001F using `\b \f \n \r \t` or lowercase `\u00xx`, non-ASCII emitted directly as UTF-8, `/` unescaped.
- Booleans and `null` use lowercase literals.
- **Numbers — approved Phase 5.0.1 policy:** the contract distinguishes the semantic numeric value from its canonical bytes. Number syntax is strict JSON (no leading `+`, no leading zeros except `0`, no `NaN`/`Infinity`).
  - **Integers** are lexical numbers without `.` or `e`/`E`. They are parsed exactly as signed 64-bit or unsigned 64-bit integers, never via `f64`: non-negative values `0..=u64::MAX` are `Unsigned(u64)`; negative values in `-2^63..=-1` are `Signed(i64)`; positive values in `i64::MAX+1..=u64::MAX` remain exact `Unsigned(u64)`. Values outside `i64::MIN..=u64::MAX` (including arbitrarily long integer tokens) are rejected with `EXPERIMENT_NUMBER_OUT_OF_RANGE` and are never rounded through binary64. Integer zero is canonical `0`; lexical `-0` is an integer zero with no negative value and canonicalizes to `0`.
  - **Non-integer numbers** are lexical numbers containing `.` or an exponent (`e`/`E`). Their semantic value is the nearest finite IEEE-754 binary64 value (correctly rounded JSON decimal parsing), not an arbitrary-precision decimal. A non-integer token whose finite magnitude overflows binary64, or whose non-zero significand underflows to zero, is rejected with `EXPERIMENT_NUMBER_OUT_OF_RANGE`. Non-integer values are distinct from integers: `1` is integer `1` (bytes `1`), while `1.0`/`1e0`/`1.00` are binary64 `1.0` (bytes `1.0`); likewise `1000` and `1e3`/`1000.0` are distinct semantic types and canonical bytes. Negative zero as a float (`-0.0`, `-0e0`) retains its sign bit and canonicalizes to `-0.0`; positive float zero canonicalizes to `0.0`.
  - **Canonical non-integer bytes** are produced by the existing pinned `serde_json 1.0.157` / `zmij 1.0.23` finite-f64 formatter (shortest round-trip decimal; integral float values include `.0`, e.g. `1.0`, `1000.0`; exponential forms use lowercase `e` with explicit sign and no leading exponent zeros, e.g. `1e+20`, `1e-6`, `5e-324`). Output depends only on the binary64 value, not on the input spelling or host locale. Golden vectors pin the exact behavior; changing formatter dependency/version requires contract review and new golden vectors.
  - **Implementation constraint:** default `serde_json::Value` is not used for definition numbers because its parser converts integer overflow to `f64`; globally enabling `serde_json/arbitrary_precision` would alter shared Phase 1–4 parsing behavior. Phase 5.1 therefore uses a scoped bounded strict JSON parser with exact number representation and no Cargo feature/dependency change. This parser is the only authority for experiment-definition numbers; semantic equality of supported non-integer values is binary64 equality, and no arbitrary-decimal exactness is claimed for non-integers.
- Semantic parsing of a definition or manifest accepts insignificant whitespace and reordered object members; canonical formatting is recomputed from parsed values for hashing, and canonical-format equality is reported as a diagnostic (`canonical_format`), not as a semantic failure. Producers always emit canonical bytes.

Derivation is acyclic and uses new versioned BLAKE3 domains; existing `aegis.raw.*` and `aegis.replay.*` domains are unchanged:

1. `canonical_definition_bytes = canonical_json(parsed definition object)` (no derived fields in the document).
2. `definition_hash = blake3:<hex>(BLAKE3("aegis.experiment.definition-hash.v1\0" || canonical_definition_bytes))`.
3. `experiment_id = "exp_" + first 32 lowercase hex of BLAKE3("aegis.experiment.id.v1\0" || u64be(len(definition_hash_string)) || definition_hash_string)`.
4. The run manifest body embeds the parsed definition object and its `definition_hash`/`experiment_id`; its hash/ID derivation is in `provenance-and-integrity.md` and ADR-0023.

`definition_hash`/`experiment_id` are derived, not user-supplied identity. The same semantic definition in pretty-printed or reordered form produces the same canonical bytes, hashes and ID. Changing title/description/seed/limits/any transformation changes identity; reusing a human label for different content is harmless because identity is content-derived.

## 4. Transformation objects

Every transformation has:

- `id`: string matching `^[A-Za-z][A-Za-z0-9_-]{0,63}$`, unique within the definition. Used in manifests/comparison reports; must not be reused after edits.
- `op`: exact operation name from the v1 set.
- Operation-specific fields described in `transformation-model.md`.

Common `selector` object for field and drop/duplicate operations:

```json
{ "kind": "all" }
{ "kind": "indices", "indices": [0, 3, 7] }
{ "kind": "sample", "count": 5 }
```

- `indices` entries are unsigned integers; the array must be non-empty or an empty selection is rejected, all entries unique and strictly ascending; indices refer to 0-based positions in the **current working record stream** (empty lines are not records). Index bounds are checked at execution, so a definition may be valid but fail with `TRANSFORM_TARGET_MISSING` (28) against a particular stream.
- `sample` count is an unsigned integer ≥ 1; if the current stream has fewer records, execution fails. Selection uses the versioned deterministic rank described in `transformation-model.md`; it never uses platform randomness.
- `all` selects every current record; an empty stream produces `TRANSFORM_TARGET_MISSING` for a transformation requiring targets (a zero-transformation baseline is valid on empty input).

Field operations use **JSON Pointer (RFC 6901)** syntax in `pointer` (or `from`/`to` for rename). Pointer length is capped at 1 024 UTF-8 bytes. Static validation in Phase 5.1 checks RFC 6901 syntax (leading `/`, valid `~0`/`~1` escapes, bounded length) and rejects the root pointer `""` as a mutation target. The final token must identify an **object member** (not an array element) and array indices may appear only in parent traversal; whether a token resolves to an object member or array element depends on the runtime record and is enforced by the Phase 5.3 transformation engine, not statically decidable from pointer text alone. Violations are definition-invalid (27) for syntax/shape; missing paths/values or non-object endpoints in a selected record are execution failures (28).

Structural transformation validation (Phase 5.1) enforces exact required/allowed fields per operation, `id` uniqueness/pattern, `selector` shape (`kind: all` has no additional fields; `kind: indices` has a non-empty, unique, strictly ascending unsigned-integer `indices` array; `kind: sample` has an unsigned `count >= 1`), `order` as an array of at least 2 unique unsigned integers, `pointer`/`from`/`to` pointer syntax, `max_bytes` as an unsigned integer `0..=limits.max_output_record_bytes`, `delta_ms` as a signed 64-bit integer, and arbitrary JSON `value` literals within the definition size/depth/number policy. It does not execute selection/mutation or resolve record positions; runtime preconditions (including `rename_field` `from == to`/destination conflicts and selector index bounds) are Phase 5.2/5.3 execution failures (28).

## 5. Validation boundary and errors

Validation happens in two layers:

1. **Static definition validation** (`experiment validate`): bounded read → strict unique-key parse → JSON Schema/typed validation (`deny_unknown_fields`) → canonicalization and derived ID computation → static semantic checks (contracts, limits ≤ hard ceilings, unique transformation IDs, valid pointers, valid selector/order shapes, literal JSON depth/size). It does not open a store and never resolves paths.
2. **Runtime preconditions** (`experiment run`): verify source evidence and execute operations; missing records/fields, existing `add_field` target, rename conflict, type mismatch, order not a permutation of selected slots, timestamp overflow, and output limit exceedance fail with exit **28** `TRANSFORMATION_FAILED`. No target is published and no manifest is produced.

Pinned Phase 5.1 definition-validation issue codes (all exit 27 except file/read `FILE_NOT_FOUND`/`IO_ERROR` exit 3): `EXPERIMENT_BODY_TOO_LARGE`, `EXPERIMENT_UTF8_INVALID`, `EXPERIMENT_SYNTAX_ERROR`, `EXPERIMENT_DUPLICATE_KEY`, `EXPERIMENT_RESOURCE_LIMIT`, `EXPERIMENT_ROOT_INVALID`, `EXPERIMENT_FIELD_MISSING`, `EXPERIMENT_FIELD_UNKNOWN`, `EXPERIMENT_FIELD_INVALID`, `UNSUPPORTED_EXPERIMENT_SCHEMA`, `UNSUPPORTED_TRANSFORM_CONTRACT`, `EXPERIMENT_LIMIT_EXCEEDED`, `EXPERIMENT_NUMBER_OUT_OF_RANGE`, `INVALID_TRANSFORM_ID`, `DUPLICATE_TRANSFORM_ID`, `UNKNOWN_TRANSFORM_OP`, `INVALID_SELECTOR`, `INVALID_JSON_POINTER`, `INVALID_TRANSFORM_PARAMETER`. Phase 5.2/5.3 runtime codes (exit 28 unless noted) include `TRANSFORM_FRAME_INVALID`, `TRANSFORM_SELECTOR_INVALID`, `TRANSFORM_TARGET_MISSING`, `TRANSFORM_TARGET_EXISTS`, `TRANSFORM_TYPE_MISMATCH`, `TRANSFORM_ORDER_INVALID`, `TRANSFORM_TIMESTAMP_INVALID`, `TRANSFORM_TIMESTAMP_OVERFLOW`, `TRANSFORM_RECORD_JSON_INVALID`, `TRANSFORM_JSON_DEPTH_EXCEEDED`, `TRANSFORM_OUTPUT_LIMIT`, `TRANSFORM_WRITER_STATE`; internal spool I/O is `TRANSFORM_SPOOL_IO_ERROR` (exit 3).

CLI Phase 5.1 behavior: `aegis experiment validate <EXPERIMENT> [--format text|json]` reads only the bounded regular definition file, writes a deterministic report to stdout (status, schema/contract versions, experiment ID/definition hash/transformation count on success; typed issue code/message on failure/error) without dumping title/description/source/value/pointer data, never opens SQLite or executes transformations, exits 0 valid / 27 invalid / 3 file-read error / 2 usage. Exact report fields/examples are in [phase5-1-report.md](phase5-1-report.md).

No default is silently injected for missing required fields. There are no environment variables, locale settings, absolute paths or timestamps in the contract.

## 6. Versioning and compatibility

- Adding/removing/changing fields or semantics requires a new `schema_version` and/or `transform_contract`; v0.2 rejects unknown fields and unsupported contract strings rather than ignoring them.
- Existing v0.1 experiment validation remains available and unchanged. v0.2 definitions are validated by the Phase 5 experiment validator/CLI; generic `aegis validate` behavior is not silently broadened by this design.
- `aegis.experiment/v0.2` is a document contract, not a JSONL telemetry event schema. Derived output is arbitrary JSON/JSONL (it may intentionally contain schema-invalid AEGIS-like objects); Phase 5 does not claim transformed output passes `aegis validate` or replaces original evidence.
