# Phase 5.1 — Experiment Contract, Strict Validation and Deterministic Identity

**Status:** Phase 5.1 implemented (2026-12-15). Scope is strictly experiment-definition validation and deterministic identity. Transformation execution, fault injection, derived output, run manifests, publication, verification and comparison are **not implemented**.

**Baseline:** `main` at `498d2caa0d2a16271b7a54e67527f0362329dd94` (Phase 5.0.1 design closure), 243 existing tests; Phase 5.1 adds 28 tests (271 total).

## 1. Implemented architecture and files

- `src/experiment_contract.rs` (new): bounded strict JSON parser with exact-number representation, typed `aegis.experiment/v0.2` definition model, static schema/semantic validation, canonical JSON encoder for definitions, deterministic definition hash/experiment ID, bounded regular-file reader and `validate_experiment_file`.
- `src/hashing.rs`: additive domains/functions `experiment_definition_hash` (`aegis.experiment.definition-hash.v1\0`) and `experiment_id` (`aegis.experiment.id.v1\0`); no existing domain/bytes changed.
- `src/validation.rs`: additive exit code constant `EXIT_EXPERIMENT_DEFINITION_INVALID = 27`; existing 0, 2–26 unchanged.
- `src/cli.rs`: `aegis experiment validate <EXPERIMENT> [--format text|json]` and deterministic text/JSON report; no store/SQLite access; existing commands unchanged.
- `src/lib.rs`: exports `experiment_contract`.
- `src/replay_manifest.rs`: only visibility of the existing canonical string escape helper changed to `pub(crate)` for reuse by Phase 5; Phase 4 canonical behavior/golden tests unchanged.
- `tests/experiment_contract.rs` (15 tests) and `tests/cli_experiment.rs` (9 tests); 4 module unit tests in `src/experiment_contract.rs`.

## 2. Experiment schema (`aegis.experiment/v0.2`)

Existing `aegis.experiment/v0.1` remains frozen and unchanged. The Phase 5 definition is a root JSON object with exact fields; unknown fields at every schema object are rejected:

- `schema_version`: exact `"aegis.experiment/v0.2"`.
- `transform_contract`: exact `"aegis.transform.v1"`.
- `title`: string 1–200 Unicode scalar values.
- `description`: optional string 1–2 000 Unicode scalar values; absent or present, empty/null rejected.
- `seed`: unsigned integer `0..=9_007_199_254_740_991` (2^53−1).
- `source`: object with exact `ingestion_id` matching `ing_` + 32 lowercase hex characters.
- `limits`: exact unsigned 64-bit fields:
  - `max_output_bytes` ≤ 268 435 456 (0 allowed);
  - `max_output_records` ≤ 100 000 (0 allowed);
  - `max_output_record_bytes` 1–1 048 576.
- `transformations`: array of 0–64 strict transformation objects.

All nine planned operations are validated structurally without execution: `remove_field`, `add_field`, `rename_field`, `replace_value`, `truncate_string`, `shift_timestamp`, `drop_record`, `duplicate_record`, `reorder_records`. Each has unique `id` (`^[A-Za-z][A-Za-z0-9_-]{0,63}$`), exact allowed fields, required parameters, selector/pointer/order/parameter validation. Selectors support `all`, non-empty unique strictly ascending `indices`, and `sample` with `count >= 1`. JSON Pointers are RFC 6901 syntax-checked and capped at 1 024 bytes; final object-member resolution and `rename_field` destination/`from == to` checks remain runtime transformation semantics (future phases). `max_bytes` is bounded by `limits.max_output_record_bytes`; `delta_ms` is a signed 64-bit integer; `order` requires at least 2 unique unsigned integers; `value` is an arbitrary JSON literal subject to the definition size/depth/number policy.

## 3. Canonical JSON rules (`aegis.canonical-json.v1`)

- UTF-8 without BOM; strict JSON syntax; no insignificant whitespace or trailing newline in canonical bytes.
- Object members sorted lexicographically by UTF-8 key bytes; array order preserved.
- Strings escape only `"`/`\`, short control escapes `\b \f \n \r \t`, or lowercase `\u00xx`; non-ASCII emitted directly; `/` unescaped.
- Booleans/null lowercase; exact integer and non-integer numeric policy below.
- Semantic parsing accepts leading/trailing/inter-token whitespace and reordered object keys; canonical bytes are recomputed from parsed values. Canonical bytes always remove whitespace and sort keys, so different formatting/key order for the same semantic definition yields identical identity.

## 4. Numeric canonicalization policy

Inspection of the existing stack showed `serde_json 1.0.157` (without `arbitrary_precision`; `float_roundtrip` enabled by the shared `jsonschema` dependency) converts integer overflow beyond `i64`/`u64` to `f64`; enabling `arbitrary_precision` globally would change shared Phase 1–4 parsing/visitor behavior. No Cargo feature/dependency was added. Phase 5 uses a scoped strict parser with exact number representation; semantic numeric value is separated from canonical bytes:

- **Integers** (no `.`/`e`): exact 64-bit signed/unsigned support, never converted to `f64`. Non-negative `0..=u64::MAX` are `Unsigned(u64)`; negative `-2^63..=-1` are `Signed(i64)`; positive values in `i64::MAX+1..=u64::MAX` remain exact. Integers outside `i64::MIN..=u64::MAX` or overflowing 64-bit accumulation are rejected `EXPERIMENT_NUMBER_OUT_OF_RANGE`. Integer zero canonicalizes `0`; lexical `-0` is integer zero and canonicalizes `0` (no negative integer value).
- **Non-integers** (contain `.` or `e`/`E`): semantic value is nearest finite IEEE-754 binary64 (correctly rounded by Rust `str::parse::<f64>`); overflow/underflow of a non-zero significand and non-finite results are rejected `EXPERIMENT_NUMBER_OUT_OF_RANGE`. Integer/float distinction is preserved (`1` vs `1.0`, `1000` vs `1e3`). `1.0`/`1e0`/`1.00` all canonicalize `1.0`; `1e3` → `1000.0`; `1e20` → `1e+20`; `1e-6` → `1e-6`; float negative zero (`-0.0`, `-0e0`) preserves sign and canonicalizes `-0.0`.
- Canonical non-integer bytes use the existing pinned `serde_json 1.0.157` / `zmij 1.0.23` finite-f64 formatter (shortest round-trip; `.0` for integral floats; lowercase `e` with explicit sign/no leading exponent zeros). Exact outputs are pinned by golden tests. This is a binary64 semantic policy, not arbitrary-decimal exactness.

## 5. Hash and experiment ID derivation

- `canonical_definition_bytes = canonical_json(parsed definition)`.
- `definition_hash = "blake3:" + hex(BLAKE3("aegis.experiment.definition-hash.v1\0" || canonical_definition_bytes))`.
- `experiment_id = "exp_" + first 32 lowercase hex of hex(BLAKE3("aegis.experiment.id.v1\0" || u64be(len(definition_hash_string)) || definition_hash_string))`.
- Derivation is acyclic; the definition contains no derived fields; existing Phase 3/4 hash contracts/domains are unchanged.

## 6. Golden vectors and independent derivation

Pinned in `tests/experiment_contract.rs` (canonical bytes, definition hash, experiment ID):

| Vector | Canonical bytes length | Definition hash | Experiment ID |
|---|---:|---|---|
| Full (unicode/control escapes, `-0.0`, large integer, 5 ops) | 855 | `blake3:8dd02018a7d81b25c3cea576cdb8211f3b7fa0e25c4b33a58d79f866a9d095ce` | `exp_411750af9ae4d8461ae6e4127704595f` |
| Minimal baseline (zero transforms, zero output limits) | 289 | `blake3:544804185f9d72a9f2e879f77352ffec6086d411ba10ccc72ef0cbc2ba6647c0` | `exp_f5bc313eb8d3326e6990e881b91be5fe` |

**Independent derivation:** canonical bytes were constructed explicitly from the sorted JSON rules and exact domains with a standalone Python BLAKE3 reference implementation (not calling the product functions under test); the reference was checked against the official BLAKE3 empty-input vector (`af1349b9...f3262`) and existing repository golden vectors (`aegis.raw.payload.v1` empty `20bb4e...7d5`, `aegis.raw.source.v1` `{"a":1}\n` `96811d...f4594`). Exact canonical body strings and domain bytes are embedded in the test constants/comment; no expected value is computed by the function under test.

## 7. Validation rules and error categories (exit 27)

Bounded input: regular file check, `Read::take(MAX+1)`, max **65 536** bytes; exact boundary accepted, 65 537/sparse huge rejected before parsing (`EXPERIMENT_BODY_TOO_LARGE`). Invalid UTF-8/BOM: `EXPERIMENT_UTF8_INVALID`. Strict JSON syntax/depth (127 containers max; 128th rejected): `EXPERIMENT_SYNTAX_ERROR`/`EXPERIMENT_RESOURCE_LIMIT`. Duplicate keys at any depth detected after unescaping: `EXPERIMENT_DUPLICATE_KEY`.

Schema/field/semantic categories: `EXPERIMENT_ROOT_INVALID`, `EXPERIMENT_FIELD_MISSING`, `EXPERIMENT_FIELD_UNKNOWN`, `EXPERIMENT_FIELD_INVALID`, `UNSUPPORTED_EXPERIMENT_SCHEMA`, `UNSUPPORTED_TRANSFORM_CONTRACT`, `EXPERIMENT_LIMIT_EXCEEDED`, `EXPERIMENT_NUMBER_OUT_OF_RANGE`, `INVALID_TRANSFORM_ID`, `DUPLICATE_TRANSFORM_ID`, `UNKNOWN_TRANSFORM_OP`, `INVALID_SELECTOR`, `INVALID_JSON_POINTER`, `INVALID_TRANSFORM_PARAMETER`. File/read errors: `FILE_NOT_FOUND`/`IO_ERROR` exit 3. Messages do not echo experiment titles/values/description/pointers; unknown keys are escaped/truncated.

## 8. CLI behavior

```console
aegis experiment validate <EXPERIMENT> [--format text|json]
```

- Pure validation: no SQLite open/write, no network, no transformation execution, no file creation; reads only the bounded definition file.
- Exit 0 valid; exit 27 invalid definition; exit 3 file missing/non-regular/I/O (including directory without blocking FIFO); exit 2 CLI usage. Existing commands and exit codes 0, 2–26 unchanged.
- Report goes to stdout for success and validation/read failure; controlled `write_rendered_output` preserves BrokenPipe exit behavior and maps non-pipe stdout write failure to exit 3 with `error[IO_ERROR]` on stderr.
- **Text success fields:** `status: valid`, schema version, transform contract, canonical JSON contract, `experiment_id`, `definition_hash`, `transformation_count`, `issues:\n  (none)`. Invalid/error reports show `status: invalid|error`, unavailable identity fields as `none`, and `  - [CODE] message` issues.
- **JSON success:** single-line object `{valid,status,schema_version,transform_contract,canonical_json_contract,experiment_id,definition_hash,transformation_count,issues}` with trailing newline; failure/error uses `valid:false`, `status: invalid|error`, null identity/count fields and typed issue entries. Report intentionally excludes title, description, source ingestion ID and transformation values/pointers.

## 9. Tests and validation

New tests: 4 module unit tests (canonical sorting/escaping, numeric golden/rejections, escaped duplicate keys, pointer/serializer limits), 15 API integration tests (`tests/experiment_contract.rs`), 9 CLI tests (`tests/cli_experiment.rs`) = **28 new**; previous 243 tests preserved; **271 total passing locally**.

Coverage includes golden full/minimal bytes/hash/ID, whitespace/key-order equivalence, meaningful-change identity, all nine operations, missing/unknown/null/empty/long strings, seed/source/limits boundaries, selectors/pointers/order/delta/max_bytes errors, numeric decimal/exponent/large-integer/negative-zero/rejection vectors, 127/128 depth boundary, BOM/invalid UTF-8/syntax/escaped duplicate keys, 65 536/65 537 boundary, sparse huge file, directory/missing files, CLI text/JSON determinism, exit 27/3/2, no file mutation/creation, report data minimization, broken pipe and `/dev/full`.

Validation performed locally: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets --all-features -- -D warnings`; `cargo test --locked` (271 passed); `cargo build --release --locked`; `git diff --check`. Existing Phase 3/4 hash/replay/manifest tests and golden vectors remain green; no schema migration, Cargo/lockfile change, production dependency or `unsafe` code introduced. CI verification is recorded in the delivery summary.

## 10. Security limitations and deferred work

- No authenticity/signature claim (AUDIT3-009): hashes/IDs are unkeyed consistency identifiers, not signatures.
- Non-integer values use finite binary64 semantics; arbitrary-decimal precision beyond binary64 is intentionally not supported. Out-of-range integers/>u64 and overflowing/underflowing floats are rejected, not converted.
- Definition validation does not resolve target records/fields or timestamps; runtime precondition checks (`TRANSFORM_TARGET_MISSING`, etc.) and timing semantics belong to Phases 5.2–5.3. `shift_timestamp` is frozen in design but not executed/implemented.
- **Not implemented:** transformation engine/selectors/mutation execution, per-record provenance trace execution, experiment run/manifests, derived output publication, independent experiment verify, comparison/first-divergence reports, failure injection, streaming/spooling, benchmarks, fault injection experiments. Phase 5.2 is next; do not claim fault injection exists.
