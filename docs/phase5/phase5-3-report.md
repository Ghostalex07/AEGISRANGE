# Phase 5.3 — Deterministic Fault-Injection Primitives and Complete v1 Operation Semantics

**Status:** Phase 5.3 implemented all nine v1 transformation operation semantics and a library-only deterministic pipeline entry point `execute_experiment_definition` (2026-12-15). **`experiment run` CLI, SQLite/evidence integration, manifests, publication, verify/compare and end-to-end fault injection remain unimplemented (Phases 5.4–5.7).** No SQLite schema, Cargo dependency, Rust/MSRV or `unsafe` changes.

**Baseline:** `main` at `7b99fda8fafd12b2b97b1c4a880f8ccb3d1b27b3` (Phase 5.2; 293 tests; CI run `49607639296` success). Phase 5.3 adds 20 tests (313 total; see §12).

## 1. Initial and final repository state

- Initial: `main`, clean tree, synchronized with `origin/main`, HEAD `7b99fda8fafd12b2b97b1c4a880f8ccb3d1b27b3`, Phase 5.2 CI success.
- Final: same branch and linear history. Phase 5.3 is delivered as a scoped commit on `main`, pushed to `origin/main`; the exact commit SHA and actual GitHub Actions run are recorded in the delivery summary. The working tree is clean after delivery.
- Existing Phase 0–5.2 tests, golden vectors and audit reports are preserved. No `Cargo.toml`/`Cargo.lock` change, no dependency/MSRV change, no `unsafe`, no SQLite schema/storage/evidence change, and no change to historical hash domains or `aegis.store/v1`.

## 2. Scope and non-goals

**Implemented in scope:**
- All nine `aegis.transform.v1` operation semantics on the Phase 5.2 engine model: `remove_field`, `add_field`, `rename_field`, `replace_value`, `truncate_string`, `shift_timestamp`, `drop_record`, `duplicate_record`, `reorder_records`.
- Strict RFC 6901 JSON Pointer runtime resolution for schema-approved object-member endpoints, including parent traversal through objects and arrays.
- Library-only public pipeline entry point `execute_experiment_definition(definition, frames, spool_dir, output) -> Result<PipelineReport, TransformError>`; `PipelineReport` public with initial/steps/output summaries. No public operation enum or CLI execution surface.
- Adversarial and composition tests in `tests/transform_operations.rs` plus module unit tests in `src/transform.rs`.
- Documentation/status updates consistent with library-only operation primitive availability.

**Explicit non-goals / not implemented (Phase 5.4–5.7):**
- `aegis experiment run` CLI and definition/evidence loading integration.
- SQLite/store snapshot integration, evidence mutation, persisted experiment tables or migrations.
- Experiment manifests, manifest-last publication, independent verification, comparison/first-divergence attribution and exit codes 29–31.
- End-to-end fault injection over stored evidence or complete experiment execution.
- Any detection execution, diagnosis/Sigma, normalization pipeline or external scripting/eval.

## 3. Library API and engine integration

`src/transform.rs` adds private `Operation` variants for all nine operations implementing the existing closed `TransformOperation` trait; `execute_experiment_definition` constructs those variants from a validated `ExperimentDefinition` (`ExperimentDefinition::transformations()`, `limits()`, `seed()`), calls internal `run_pipeline`, and returns `Result<PipelineReport, TransformError>`. The existing spool-backed ordered pipeline, per-step stream hashes/counts, limit-aware step output spools, final limit preflight and `DerivedWriter` remain the execution path. Operation errors are wrapped by `wrap_step_error` with step index, transform id, working index, source record index, line number and output-limit context where applicable. No CLI, SQLite or evidence access is added.

## 4. JSON Pointer semantics

- Syntax was validated in Phase 5.1; runtime decoding splits on `/`, decodes `~1` to `/` then `~0` to `~` (strict token decoding), and requires an object-member final endpoint.
- Intermediate traversal supports object members and arrays; array index tokens must be `"0"` or decimal without leading zeros, and must be in bounds. A missing object member, malformed/out-of-range array index, or traversal through a scalar/`null` parent fails `TRANSFORM_TARGET_MISSING` (28).
- If the final parent exists but is not an object (for example the final target would be an array element), `remove_field`/`add_field`/`replace_value`/`truncate_string`/`shift_timestamp` fail `TRANSFORM_TYPE_MISMATCH` (28).
- `null` is an existing value, not missing. `remove_field` removes only the named member; `add_field` rejects an existing member (including explicit `null`) with `TRANSFORM_TARGET_EXISTS` and never creates intermediate containers; `replace_value` requires an existing member; `rename_field` validates source and destination on a cloned record before committing: source must exist, destination must not exist (including same path), destination parent must exist, and a destination parent inside the moved value fails `TRANSFORM_TYPE_MISMATCH`. Failed rename leaves the record untouched.
- Field transformations parse record payload with the shared strict `parse_json_value` (`TRANSFORM_RECORD_JSON_INVALID` on invalid/duplicate-key JSON), mutate and serialize with `canonicalize_json_value`, then apply canonical payload state while preserving original hashes/framing. Selected records are rewritten canonically even when the field operation changes no bytes.
- After mutation, the resulting JSON value is checked against `MAX_JSON_DEPTH` (127 containers including the root container). Combined depths from an inserted definition literal and a nested record are enforced; exceeding the limit fails `TRANSFORM_JSON_DEPTH_EXCEEDED` (28) before canonicalization with no output.

## 5. Nine operation semantics

1. **`remove_field`**: removes an existing object member at the resolved pointer; missing/type errors as above.
2. **`add_field`**: adds a new object member with the definition's exact JSON value; rejects existing members/intermediate absence; preserves exact number semantics via canonical JSON (`-0.0`, large integers).
3. **`rename_field`**: atomically moves a member value from `from` to `to`; preserves value semantics and framing; rejects destination existence/collisions and descendant destination.
4. **`replace_value`**: replaces an existing object member's value with the definition value (including `null`); requires target existence.
5. **`truncate_string`**: resolves target string and truncates to at most `max_bytes` UTF-8 bytes.
6. **`shift_timestamp`**: parses strict RFC 3339 subset and adds `delta_ms` in exact integer nanoseconds; details §7.
7. **`drop_record`**: streams selected record frames away, preserving empty lines, unselected frames and their terminators. Removing the final `NONE` record leaves valid preceding LF/CRLF framing; all records selected leaves empty lines only.
8. **`duplicate_record`**: pre-scans existing copy ordinals per source record, inserts one copy immediately after each selected source frame and before any following empty line. LF/CRLF copies inherit the source slot terminator; a `NONE` source slot becomes `LF` and its copy receives `NONE`. New copy ordinal is deterministic unique `max(existing ordinal for source) + 1`.
9. **`reorder_records`**: validates `order` length ≥2 and unique (`TRANSFORM_ORDER_INVALID`, 28) and all indices `< record_count` (`TRANSFORM_TARGET_MISSING`, 28); places source records from `order` into the sorted selected slots. Slot terminators and empty-line positions stay fixed; payload bytes/state/original lineage transfer from source records. Uses a spool offset index and descriptor-based random reads so memory stays bounded per frame plus O(record_count) offsets.

Selectors follow Phase 5.2 semantics (`all`, `indices`, seeded BLAKE3-rank `sample`) against current working positions at each step; defined selectors fail `TRANSFORM_TARGET_MISSING` when they cannot match current records. Operations are applied in declared order; failures produce no final output and retain no partial success report.

## 6. Unicode and string truncation

`truncate_string` interprets `max_bytes` as a UTF-8 byte limit on the string value, not scalar count, grapheme clusters or normalized length. It returns the longest valid UTF-8 prefix with length ≤ `max_bytes`, truncating at a UTF-8 scalar boundary (`is_char_boundary`) so multibyte characters/emoji are never split. Empty strings and strings already within the limit are valid. There is no Unicode normalization, case folding or combining-sequence/grapheme grouping policy: for example `e\u0301x` truncated to 2 bytes yields `e` because the combining mark is a separate 2-byte scalar. Non-string values fail `TRANSFORM_TYPE_MISMATCH`; missing targets fail `TRANSFORM_TARGET_MISSING`.

## 7. Timestamp semantics and golden vectors

- Accepted subset: `YYYY-MM-DDTHH:MM:SS[.1..9 digits](Z|±HH:MM)` with uppercase `T`/`Z`, years `0001`–`9999`, hour `00`–`23`, minute/second `00`–`59` (no leap seconds), valid Gregorian dates including leap-year century rules, offset hours `00`–`23` and minutes `00`–`59`. `-00:00` is rejected; `+00:00` and `Z` normalize to UTC.
- Arithmetic uses exact `i128` nanoseconds derived from a deterministic civil-date algorithm; no floats, timezone database, process timezone or system clock. Inputs are normalized to UTC and shifted; output always uses uppercase `Z` and preserves the input fractional digit width (0–9).
- Precision rule: if the exact shifted result has non-zero nanoseconds finer than the input width can represent (for example width 0 with `delta_ms` not a multiple of 1000, `.5Z` + 1 ms, or `.12Z` + 1 ms), Phase 5.3 fails explicitly with `TRANSFORM_TIMESTAMP_INVALID` (28) rather than silently rounding/truncating. Shifts representable at the input width succeed and preserve width (for example `.5Z` +100 ms → `.6Z`, `.5Z` +2500 ms → `10:00:03.0Z`).
- Invalid dates/offsets/formats/precision fail `TRANSFORM_TIMESTAMP_INVALID`; resulting year outside `0001`–`9999` fails `TRANSFORM_TIMESTAMP_OVERFLOW`; non-string target fails `TRANSFORM_TYPE_MISMATCH`; missing target fails `TRANSFORM_TARGET_MISSING`.

Independently derived pinned vectors (Python `datetime` + integer nanosecond reference; not generated by the implementation under test) in `tests/transform_operations.rs` include:
- `2026-12-15T10:00:00Z` +0/+1000/-1000 ms → `2026-12-15T10:00:00Z` / `10:00:01Z` / `09:59:59Z`.
- `2026-12-15T10:00:00+02:00` +0/-3_600_000 ms → `2026-12-15T08:00:00Z` / `07:00:00Z`; `2026-12-15T10:00:00-05:30` +0 → `2026-12-15T15:30:00Z`; `+00:01` offset normalization.
- `2024-03-01T00:00:00.000Z` -1 ms → `2024-02-29T23:59:59.999Z`; `2025-01-01T00:00:00.000Z` -1 ms → `2024-12-31T23:59:59.999Z`; leap days `2024-02-29` and `2000-02-29`.
- Fractional widths 0–9 shifts including `.123456789Z` ±1 ms and width cases with `delta_ms=1234`.
- Range edges `9999-12-31T23:59:59.999Z` +0 and overflow +1 ms; `0001-01-01T00:00:00.000Z` -1 ms overflow.
- Invalid format/date/offset cases (space separator, lowercase, missing offset, date-only, non-leap Feb 29 and 1900 Feb 29, month 13, hour 24, leap second, invalid offsets, `-00:00`, 10 fractional digits, empty fraction, year 0000/10000).

## 8. Framing, cardinality and provenance

- `drop_record` preserves exact bytes/terminators of unselected records and all empty lines; selected records vanish; no newline is synthesized. Empty streams fail when no record can match (`TRANSFORM_TARGET_MISSING`).
- `duplicate_record` preserves slot model: copy is inserted after source record before following empty line; LF/CRLF source slots keep terminator for both; `NONE` source slot becomes `LF` for original and `NONE` for the appended copy. Copies inherit source payload bytes/state (`Original` or `Canonical`), original payload/record hashes and source lineage; `last_application` records the duplicate operation on copies and on a `NONE` original whose framing changed.
- `reorder_records` preserves payloads, original hashes, payload state, empty-line positions and slot terminators while moving records between selected slots; selected destination records record the reorder application. Unselected slots/empty lines remain untouched.
- Field/truncate/timestamp rewrites update payload bytes and `PayloadState::Canonical`, preserve original identity/hash metadata, and set last application to the operating step. JSON provenance is never injected into event payloads; hashes are not used as record identity; duplicate instances are distinguished by source record index plus copy ordinal.
- Per-step stream hashes use existing `aegis.experiment.stream.v1\0` domain and are cumulative consistency identities, not signatures.

## 9. Composition and ordering

`tests/transform_operations.rs` covers required composition cases: rename then replace new field; remove then rename to freed destination plus reverse-order failure; add then remove (with canonical rewrite); replace then truncate; duplicate then reorder (including duplicate lineage); drop then reorder with step hash continuity; shift twice; sequential same-record replacements; selector mismatch after a prior drop; selector index re-targeting after drop; failure in a later step discarding prior successful work with step/transform/record context; and invalid later JSON/limit failures producing no output. Ordering is binding; selectors operate on current working positions; no step succeeds partially into final output on failure.

## 10. Limits, error codes and no partial output

Existing `ExperimentLimits` apply to every step's cumulative output spool and final output with checked `u64` arithmetic: `max_output_bytes` counts payload + terminator bytes, `max_output_records` counts record frames, `max_output_record_bytes` counts payload bytes excluding terminator. Offending frame is rejected before writing; final output is preflighted; failed pipelines return no output bytes (while underlying sink partial writes on I/O errors still poison the writer and cannot be rolled back).

New/used Phase 5.3 operation codes (all exit 28 unless noted): `TRANSFORM_RECORD_JSON_INVALID`, `TRANSFORM_JSON_DEPTH_EXCEEDED`, `TRANSFORM_TYPE_MISMATCH`, `TRANSFORM_TARGET_EXISTS`, `TRANSFORM_ORDER_INVALID`, `TRANSFORM_TIMESTAMP_INVALID`, `TRANSFORM_TIMESTAMP_OVERFLOW`, in addition to Phase 5.2 `TRANSFORM_TARGET_MISSING`, `TRANSFORM_OUTPUT_LIMIT`, `TRANSFORM_WRITER_STATE`, `TRANSFORM_FRAME_INVALID`, `TRANSFORM_SELECTOR_INVALID`; spool I/O is `TRANSFORM_SPOOL_IO_ERROR` (exit 3), writer I/O `OUTPUT_IO_ERROR` (exit 3). Record-scoped operation errors expose available source line context via `line_number()` in addition to step/transform/working/source indices; output-limit errors expose step/transform/working/source indices. Existing exit codes 0 and 2–27 are unchanged; no CLI exit behavior is added by Phase 5.3.

## 11. Security and independent review

- No `unsafe`, new dependencies/features, network, shell execution, eval/scripting, SQLite access or evidence mutation. All parsing/arithmetic is local deterministic Rust; exact-number JSON parser reused.
- Fail-closed pointer resolution/atomic rename, checked arithmetic/limits, UTF-8 boundary checks, strict timestamp validation with no floating point/timezone, bounded reorder offset index and descriptor-based spool reads, exclusive create-new spool files (0600 Unix) in caller-supplied trusted directory with best-effort cleanup and documented plaintext crash residue.
- An independent read-only `security-auditor` subagent reviewed the uncommitted implementation/tests/docs statically; shell execution was denied in its environment, so runtime gates were executed by the implementation operator. Findings and disposition are recorded in §11.1 and `docs/phase5/security-review.md`.

### 11.1 Independent review findings and disposition

1. **Medium — combined JSON depth could exceed 127 containers after field mutation.** Corrected: `apply_field_operation` now validates the mutated JSON tree with an iterative container-depth check against `MAX_JSON_DEPTH` before canonicalization and fails closed with additive `TRANSFORM_JSON_DEPTH_EXCEEDED` (28) and record/step/line context. Added integration test covering exactly depth 127 acceptance and depth 128 rejection for both `replace_value` and `add_field`; documented in `transformation-model.md`, `experiment-contract.md` and `security-review.md`.
2. **Low — operation errors lacked available source line context.** Corrected: record-scoped operation failures and duplicate/reorder/drop context errors now propagate source line via `error_with_line`, and `line_number()` covers the affected `Operation` errors; output-limit errors retain step/transform/working/source context without growing the public error enum. Expanded tests assert line context across field errors, JSON/composition failures and depth failures.
3. **Low — documentation drift.** Corrected: updated test-matrix status/counts, fault-taxonomy timestamp status, Phase 5.3 report filename in implementation plan, duplicate copy state wording (copies inherit source `Original`/`Canonical` state), pending-items text in `report.md`, and the audit placeholder; all README/README.es/test counts/links reconciled.
4. **Info — copy ordinal reuse after drops matches current formula.** Accepted/documented as a known nuance: ordinals are `max(existing for source in current stream)+1`; final-stream uniqueness is preserved, but lifetime-monotonic ordinals across dropped copies are not promised. Future per-record trace/recomputation requirements should treat this explicitly; no runtime bug.

No critical/high findings were reported; the static reviewer's shell-denial limitation is recorded above.

## 12. Tests executed and results

- New `tests/transform_operations.rs`: 18 integration tests covering every operation, JSON Pointer edge cases, Unicode truncation, timestamp golden/invalid/overflow/precision vectors, mixed framing/empty lines, drop/duplicate/reorder cardinality, limits/line-number error context, combined JSON depth rejection, invalid JSON/duplicate keys, determinism and composition cases.
- New module unit tests in `src/transform.rs`: `real_duplicate_and_reorder_operations_preserve_lineage_and_copy_ordinals` and `reorder_rejects_short_and_duplicate_order_lists_at_runtime` (2 new; 14 transform module tests total).
- Suite total: **313** tests (293 prior + 20 new): library unit 81 (including 14 transform module tests), integration suites 232 including `transform_operations` 18. All 313 passed.
- Final gate results (rerun after audit fixes): `cargo fmt --all -- --check` passed (clean); `cargo clippy --locked --all-targets --all-features -- -D warnings` passed (no warnings); `cargo test --locked` passed (313 tests, 0 failed); `cargo build --release --locked` passed; `git diff --check` passed (no whitespace errors).

## 13. Performance and memory

Streaming engine/spool keeps memory bounded per frame except `reorder_records`, which holds an O(record_count) offset index (16-byte offsets/metadata per record) and performs descriptor-based reads; duplicate pre-scan holds O(record_count) max-ordinal map; selectors/sample use bounded heap/linear rank calculation. No benchmark claim is made; no new dependency or async runtime. Worst-case bounded by configured record/byte limits and caller-supplied spool directory capacity; offsets/spool metadata use checked arithmetic.

## 14. Compatibility and preserved contracts

- All 293 Phase 0–5.2 tests and golden vectors preserved; Phase 5.1 definition hash/ID golden values and Phase 5.2 selector/stream golden values unchanged.
- Historical hash domains (`aegis.raw.*`, `aegis.config.v1`, `aegis.ingestion.v1`, `aegis.replay.*`, `aegis.experiment.definition-hash.v1`, `aegis.experiment.id.v1`, `aegis.experiment.select.v1`, `aegis.experiment.stream.v1`) unchanged; no new hash domain added in Phase 5.3.
- `aegis.store/v1` schema/migrations, Phase 4 reconstruction/replay/verify-replay publication semantics, Phase 5.1 `aegis experiment validate` CLI, exit codes 0/2–27 unchanged; exit 28 constant already added in Phase 5.2.
- No Cargo/dependency/MSRV/unsafe change; docs English default with `README.es.md` kept aligned; historical docs preserved.

## 15. Known limitations and deferred work

- No `experiment run` CLI, no `ReplaySource`/store evidence loading, no manifest generation/publication, no independent verify/compare/first-divergence, no persistence of per-record application history; these remain Phase 5.4–5.6 and ADR-0023 stays Proposed until those contracts are implemented/verified.
- `execute_experiment_definition` is library-only and expects caller-supplied frames/spool directory/output sink; JSON semantic validation for direct callers remains caller responsibility (Phase 5.4 will supply verified replay frames). Input spooling is bounded by caller/evidence limits rather than experiment output limits so later reductions remain possible.
- Timestamp precision-width rule fails closed rather than rounding; no leap-second/timezone database support beyond explicit fixed offsets.
- Duplicate copy ordinals are unique per source in the current stream and assigned `max+1`; if a highest-ordinal copy is dropped by an earlier step, a later duplicate may reuse that ordinal (matches documented formula; lifetime-monotonic allocation across dropped instances is not promised).
- Spool files contain derived plaintext; crash residue possible; cleanup best-effort in operator-trusted directory; no secure erase/journaling. Unkeyed stream/selector hashes are consistency identities, not signatures.
- Phase 5.7 security hardening/benchmarks/closure remains deferred; no full experiment execution claim.

## 16. Verdict

Phase 5.3 implements and tests the complete deterministic v1 operation primitive set and library-only ordered pipeline integration while preserving all prior contracts, golden vectors, security boundaries and dependency/schema constraints. It does **not** implement end-to-end experiment execution; `experiment run`, evidence integration, manifests, publication, verification/comparison and fault-injection execution remain deferred to Phases 5.4–5.7.
