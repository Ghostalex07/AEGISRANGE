# Phase 5.2 — Deterministic Transformation Engine Infrastructure & Derived Record Writer

**Status:** Phase 5.2 implemented infrastructure only (2026-12-15). **The nine v1 operations, `experiment run` CLI, manifests, publication, verification, comparison and fault injection are not implemented.** No SQLite schema/dependency/unsafe changes.

**Baseline:** `main` at `9dea2ab7d5d958194685466a5ae483bacdb70fe2` (Phase 5.1; 271 tests; CI run `49597364245` success). Phase 5.2 adds 22 tests (293 total).

## 1. Initial and final repository state

- Initial: `main`, clean tree, synchronized with `origin/main`, HEAD `9dea2ab7d5d958194685466a5ae483bacdb70fe2`, Phase 5.1 CI success.
- Final: same branch and linear history. Phase 5.2 is delivered as a scoped commit on `main`, pushed to `origin/main`; the exact commit SHA and actual GitHub Actions run are recorded in the delivery summary and the working tree is clean after delivery. (While this report was being written the changes were still uncommitted.)
- Existing Phase 0–5.1 tests/audit reports preserved. No Cargo.toml/Cargo.lock change, no Rust/MSRV change, no `unsafe`, no SQLite schema/evidence access change.

## 2. Architecture implemented

- `src/transform.rs` (new): public input/record/frame model + provenance data, selector resolution, incremental `DerivedWriter`, public `TransformError`/`StreamStats`/`StepSummary`, shared canonical JSON wrappers usage; internal `TempSpool`/`SpoolReader` file-backed working stream, internal `TransformOperation`/`StepContext`/`PipelineReport` and `run_pipeline` infrastructure, with test-only internal operations.
- `src/experiment_contract.rs`: added `parse_json_value` and `canonicalize_json_value` wrappers over the Phase 5 strict exact-number JSON parser/canonical encoder for shared record-codec use. Existing definition validation/golden identities unchanged.
- `src/hashing.rs`: additive selector-rank function/domain (`aegis.experiment.select.v1\0`) and `ExperimentStreamHasher`/`experiment_stream_hash` (`aegis.experiment.stream.v1\0`); existing Phase 3/4 hash domains/functions unchanged.
- `src/validation.rs`: additive `EXIT_TRANSFORMATION_FAILED = 28`; existing 0, 2–27 unchanged.
- `src/lib.rs`: exports `transform`.
- `tests/transform_api.rs` (10 integration tests) + 12 module unit tests in `src/transform.rs`.

No new public CLI command was added (only Phase 5.1 `experiment validate` remains).

## 3. Internal record/frame model

- `InputFrame::{Record(SourceRecord), EmptyLine(SourceEmptyLine)}` keeps non-empty JSON records and empty lines distinct. `SourceRecord` stores exact payload bytes, terminator (`LF`/`CRLF`/`NONE`), record index, physical line number, and recomputed `payload_hash`/`record_hash` using existing domains. `SourceEmptyLine` has line number + `LF`/`CRLF` only; empty payload records, `NONE` empty lines and line 0 are rejected. `InputFrame::from_replay_record` maps verified `ReplayRecord` frames without conflating empty lines/records; it never reads the original dataset file.
- Internal working frames separate **payload** from **frame-slot terminator** (`RecordFrame { slot_terminator, record }` + `EmptyLineFrame`) so future drop/duplicate/reorder operations can preserve slot framing and empty-line positions without rewriting the model.
- `WorkingRecord` holds exact payload bytes, `PayloadState::{Original, Canonical}` and immutable `RecordLineage`: `source_record_index`, `source_line_number`, `copy_ordinal` (0 for original), `original_terminator`, `original_payload_hash`, `original_record_hash`, and `last_application: Option<RecordApplication { step_index, transform_id, op }>`. Untouched records remain `Original`; a canonical rewrite updates bytes/state/last-application but preserves original identity/hashes.
- `RecordLineage`/`RecordApplication`/`PayloadState`/`SourceRecord`/`SourceEmptyLine`/`InputFrame` types are available for later phases; internal spool helpers are crate-private. `SourceRecord::new` rejects raw LF/CR bytes inside payload to enforce one-physical-line framing (JSON semantic validation remains the `ReplaySource`/Phase 5.4 boundary; direct callers remain responsible for valid JSON when their operations parse payloads).

## 4. Engine design

- Internal `TransformOperation` contract: `transform_id()`, `op()`, and `apply(&StepContext, &TempSpool, &mut TempSpool) -> Result<u64 /* affected_count */, TransformError>`. This is a closed internal trait, not a public plugin framework. Phase 5.3 can implement the nine operations against this point and `StepContext`/`TempSpool` without rewriting the engine/writer.
- `run_pipeline` streams input frames into an exclusive temporary spool, validates input sequence invariants (record index sequential 0.., physical line number sequential 1.., no record/empty frame after `NONE`, empty-line LF/CRLF), executes steps in declared order, computes per-step before/after stream hashes and counts, preflights final output limits, then streams final frames to `DerivedWriter`.
- Each step gets a `StepContext` with step index, transform id, op, seed, limits, current record/empty-line counts; `resolve_selector` returns deterministic current-position indices; errors can carry step/transform/working-record/source-record context. `StepSummary` records step index, id, op, affected record count, before/after cumulative stream hashes (`aegis.experiment.stream.v1`), output byte/record/empty counts.
- Temporary spool files are exclusive create-new hidden files in a caller-supplied trusted directory (`0600` on Unix via safe `OpenOptionsExt`), prefixed with fixed magic; frames encode payload state, payload bytes, slot terminator, lineage hashes/fields and last application. Readers clone the held descriptor and use offset-based reads (`read_at`) rather than reopening paths, so path replacement/symlinks cannot hijack a reader; the directory is canonicalized at creation for cleanup. Files are removed best-effort on Drop; path cleanup still assumes an operator-trusted directory; a crash may leave plaintext spool residue (documented; not a commit marker). All record counts/offsets/byte sums use checked arithmetic.
- Each step output spool is **limit-aware** (`create_limited`): per-frame payload length, record count and byte count are checked against `ExperimentLimits` before writing the offending frame, so future duplicate/repeated-step amplification stops before crossing limits. Spool decoding bounds declared payload length by the largest payload actually written by this spool instance; no attacker-controlled allocation length is trusted. The initial input spool is not constrained by output limits because later transformations may drop/truncate records; its resource bound is the caller's verified/persisted evidence limits (Phase 5.4 passes read-only `ReplaySource` frames). No-step/final output limits are additionally preflighted before writing any output bytes.
- Internal tests use a test-only `Canonicalize` operation (parses exact JSON value and writes canonical bytes preserving framing) and `Fail` operation to exercise ordering, provenance, errors and determinism. Neither is exposed as a supported v1 operation; no `remove_field`/`add_field`/`rename_field`/`replace_value`/`truncate_string`/`shift_timestamp`/`drop_record`/`duplicate_record`/`reorder_records` execution is implemented.

## 5. Selection strategy

`resolve_selector(&Selector, record_count, seed, step_index)`:

- `All`: returns `0..record_count` ascending; empty stream fails `TRANSFORM_TARGET_MISSING`.
- `Indices`: validates non-empty, unique strictly ascending (structurally guaranteed by Phase 5.1, rechecked), all `< record_count`; out-of-range fails `TRANSFORM_TARGET_MISSING`; malformed selector fails `TRANSFORM_SELECTOR_INVALID`.
- `Sample { count }`: `count >= 1`, `count <= record_count`; ranks every working index by BLAKE3 domain `aegis.experiment.select.v1\0 || u64be(seed) || u64be(step_index) || u64be(working_index)`, keeps the smallest `count` keys with deterministic `(key, index)` ordering via bounded heap of size `count`, returns selected indices sorted ascending. No PRNG, HashMap iteration, time, locale or external randomness. Golden vectors: `record_count=8,count=3`: seed 42/step 0 → `[1,3,5]`; seed 7/step 0 → `[3,4,7]`; seed 42/step 1 → `[1,2,5]`; max seed `u64::MAX`, n=4, k=2 → `[0,3]`.
- Selector golden values and stream hashes (`{"a":1}\n` → `blake3:044c5efc54836fce77d281003def8c5f8a2f5320399f894921cd18aee204bb70`; empty stream → `blake3:bc8e6fc57202a43583b3382ef7a19bd249f43a974eb2bf672403a1b03c7d9923`) were derived with an independent Python BLAKE3 reference implementation and pinned in tests.

## 6. Writer and framing

`DerivedWriter<W: Write>` is incremental and does not retain the dataset:

- `write_record(payload, terminator)`, `write_empty_line(terminator)`, `write_input_frame(&InputFrame)`; `finish(self) -> StreamStats { byte_count, record_count, empty_line_count, stream_hash }`.
- Untouched/input records are written with exact payload bytes and exact original terminator; no JSON parse/reserialize/normalization. Modified canonical payloads are passed as bytes (helpers `parse_json_value`/`canonicalize_json_value` implement `aegis.canonical-json.v1`).
- No terminator or trailing newline is synthesized or added; empty output is valid. `LF`/`CRLF` are preserved; `NONE` is legal only for a final record. A frame after a `NONE` record, empty payload record, or empty line with `NONE` is rejected as `TRANSFORM_FRAME_INVALID` (28). Empty-line frames never become records.
- Slot terminators and empty lines are explicit in the model so future drop/duplicate/reorder rules can be integrated preserving framing. On finish, writer flushes and returns counts/hash; a writer that suffered any error becomes poisoned (`TRANSFORM_WRITER_STATE` on subsequent write/finish) so partial output cannot receive a success report.

## 7. Limits and errors

- Limits use existing `ExperimentLimits` (`max_output_bytes`, `max_output_records`, `max_output_record_bytes`). Byte limit includes payload + terminator bytes of all frames; record limit counts record frames (not empty lines); per-record limit counts payload bytes excluding terminator. All calculations use checked `u64` arithmetic and precheck before writing a frame; a frame that would exceed any limit writes zero bytes of that frame.
- Limits apply incrementally to every transformation step's cumulative output spool and to final output (so duplicate amplification cannot exceed limits even before later steps). The initial input spool is intentionally not constrained by output limits so drop/truncate experiments can reduce output; its input is bounded by verified store evidence limits in the Phase 5.4 integration. Engine preflights final output limits over the spool before invoking the output writer, so engine-level final limit failures produce no output bytes and report the offending working/source record; step spool limits are wrapped with current step/transform context. `DerivedWriter` independently enforces the same limits for direct callers.
- `TransformError` codes/exit: `OUTPUT_IO_ERROR` (3, writer I/O; `write_error_kind` preserves BrokenPipe) / `TRANSFORM_SPOOL_IO_ERROR` (3, internal spool I/O) / `TRANSFORM_FRAME_INVALID` (28) / `TRANSFORM_SELECTOR_INVALID` (28) / `TRANSFORM_TARGET_MISSING` (28) / `TRANSFORM_OUTPUT_LIMIT` (28, exposes kind/limit/attempted/step/working/source context) / `TRANSFORM_WRITER_STATE` (28) / operation codes (28, e.g. test failure/invalid record JSON with step/transform/working/source/line accessors; wrapped frame errors preserve source record and line). Existing exit codes 0, 2–27 unchanged. `DerivedWriter::stats()` returns `Result` and fails with `TRANSFORM_WRITER_STATE` after a writer error; `StreamStats` is otherwise obtained from successful `finish`.

## 8. Security

- No `unsafe`, no new dependencies/features, no network, no scripting/eval, no SQLite writes/schema changes, no evidence reads/writes in Phase 5.2. Shared canonical JSON uses the exact-number Phase 5.1 parser; writer/engine never modify original evidence.
- Streaming writer and spool-backed engine keep memory bounded per frame (not O(dataset)); selectors use deterministic BLAKE3 ranks and bounded sample heap; counters/limits/overflow fail closed; bad input sequences are rejected before steps; failed writers/engines never report success.
- Limits prechecks prevent partial writes of offending frames; underlying I/O failures/partial writes still propagate as errors and poison the writer (partial bytes already accepted by a failing sink cannot be rolled back). `/dev/full`/BrokenPipe/partial-write behavior tested.
- Residual limitations: internal test-only operation is not a supported feature; no v1 operation execution, no store snapshot integration, no public run CLI/manifests/publication/verify/compare; spool/temp files contain derived plaintext and crash residue is possible (operator-trusted spool directory, best-effort cleanup; no secure erase/journaling); write failures can leave a physical partial prefix in the destination sink but never a success result; input spooling is bounded by persisted source evidence limits rather than experiment output limits (so later reductions remain possible); `SourceRecord` enforces one-line framing but JSON semantic validation for direct callers is their responsibility (Phase 5.4 uses verified replay frames); unkeyed stream/selector hashes are consistency identities, not signatures (AUDIT3-009). Independent adversarial review was static-only because the reviewer's shell was denied; runtime gates were executed by the implementation operator.

## 9.1 Independent review findings and corrections

An independent `security-auditor` subagent reviewed the uncommitted code statically; it could not execute shell commands due environment permissions. Findings and disposition:

1. **Medium — output limits only checked after all intermediate spool steps / unbounded spool read.** Corrected: every step output spool is now limit-aware and checks payload/record/byte limits before writing an offending frame; spool reader checks declared payload length against the maximum frame size actually written by that spool instance before allocation; added incremental limited-spool and descriptor-reader tests. Residual documented: the initial input spool is intentionally not constrained by experiment output limits (to permit later drop/truncate transformations) and is bounded by verified source evidence limits in Phase 5.4.
2. **Low — spool path-reopen TOCTOU.** Corrected: readers clone the held file descriptor and use offset-based `read_at` reads instead of reopening paths; spool directories are canonicalized for cleanup; tested path replacement with a symlink decoy. Cleanup remains path-based best-effort in an operator-trusted directory (documented).
3. **Low — wrapped frame errors discarded record/line context.** Corrected: `Operation` errors carry `line_number`; `wrap_step_error` preserves source record/line and adds current step/transform context; tested.
4. **Low — `stats()` returned plausible stats on poisoned writer.** Corrected: `stats()` now returns `Result<StreamStats, TransformError>` and fails with `TRANSFORM_WRITER_STATE` after an error; test updated.
5. **Info/Low — input boundary did not reject raw LF/CR payloads.** Corrected at framing boundary: `SourceRecord::new` rejects raw LF/CR in payload; JSON semantic validation remains the verified `ReplaySource`/Phase 5.4 boundary (documented, tested rejection).
6. **Info — report/type/code docs drift.** Corrected `RecordSource` → `SourceRecord`, aligned repository-state wording with actual delivery, updated test counts, and documented P5.2 error codes/limitations.

No critical/high findings were reported; runtime tests/gates were executed by the operator after fixes.

## 9. Tests executed and results

- **22 new tests**: 12 module unit tests in `src/transform.rs` + 10 integration tests in `tests/transform_api.rs`; **293 total passing locally** (all previous 271 preserved).
- Engine tests: baseline mixed framing byte exact; ordered test-transform steps and chained step hashes/counts; original lineage/hashes/terminator/copy ordinal/last application; operation failure and invalid JSON with step/transform/working/source context and no output; output-limit preflight (byte/record/record-byte exact/over, combined, transformation context, empty output, zero limits) with no output; incremental limited-spool limit checks before offending frame writes; frame-error wrapping preserving source/line/step context; bad input sequence/NONE/line/record-index errors and spool cleanup; counter overflow fail-closed; 10,000-record incremental deterministic run with discarding sink; descriptor-based spool reader path-replacement test; spool drop cleanup.
- Public API tests: ReplayRecord→InputFrame record/empty-line distinction and exact bytes/hashes/rejections; selector all/indices/sample golden/fail-closed behavior; stream-hash golden vectors; writer exact LF/CRLF/NONE/empty-line/unicode/no trailing newline/empty output/single NONE; invalid framing/poisoned state; limit boundaries/no offending-frame bytes; write errors/partial writes/BrokenPipe/`/dev/full`; 15,000-record incremental writer sink; shared canonical JSON codec exact values/rejections.
- Local gates run: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, `cargo test --locked` (293 passed), `cargo build --release --locked`, `git diff --check`. Existing Phase 3/4/5.1 golden vectors and tests pass; no Cargo/lockfile/schema/audit-report changes.

## 10. Performance and memory

No benchmark performance numbers are claimed for Phase 5.2 (benchmark phase is 5.7). Structural properties: input is streamed frame-by-frame into a temporary spool; engine steps read spool frames sequentially and write a new spool, so peak process memory is O(largest frame + fixed buffers + selector metadata), not O(dataset); final writer streams frame-by-frame to `Write` without accumulating output. Tests exercise a 10,000-record engine run and 15,000-record writer run with discarding/counting sinks. Temp spool disk usage is O(intermediate stream size) and cleaned best-effort on drop; crash residue possible.

## 11. Design decisions

- Use a **private/file-backed spool + internal trait** rather than a public plugin system or in-memory full dataset; this supports future drop/duplicate/reorder without rewriting engine/writer while preserving bounded memory and determinism.
- Separate payload bytes from slot terminators and empty-line frames; retain exact original bytes for untouched records and canonical bytes only when a transformation marks a record canonical.
- Precheck engine output limits before writing output; writer also prechecks per frame and poisons on any failure to avoid partial-success interpretation.
- Keep the nine operation semantics and JSON Pointer mutation implementation strictly in Phase 5.3; only internal test-only operations exist in tests.
- Use existing `ExperimentLimits` and Phase 5.1 exact JSON codec; no new dependency/feature or SEL/unsafe.

## 12. Known limitations

- No nine v1 operations, no JSON Pointer mutation execution, no duplicate/drop/reorder execution, no timestamp semantics, no evidence snapshot integration, no public experiment run/manifest/publication/verify/compare CLI.
- Record provenance currently retains original identity/hashes/terminator/copy ordinal and last application plus bounded step summaries; full per-record application history/first-divergence attribution/manifest persistence not implemented (recomputation planned Phases 5.4–5.6).
- Temp spool plaintext/crash residue and best-effort cleanup; output sink partial writes on I/O failure are physical and not rolled back; no secure erase or two-file atomicity.
- No property-based/fuzzing/benchmark measurements in this phase beyond deterministic generated-stream tests; no external audit claim.

## 13. Remaining work for Phase 5.3

Implement all nine v1 operations and recipes against the internal `TransformOperation`/spool frame-slot model, JSON Pointer strict resolution/mutations, selector target preconditions, LF/CRLF/NONE/empty-line drop/duplicate/reorder rules, truncation/timestamp integer semantics, output limits/duplicate amplification, provenance updates for every application, and operation-specific golden/adversarial tests. Then Phase 5.4 adds read-only store snapshot integration, manifests and publication; Phase 5.5/5.6 verification/comparison; Phase 5.7 hardening/benchmarks/docs closure.

## 14. Verdict

**PASS (Phase 5.2 infrastructure scope).** The deterministic frame/record model, selector infrastructure, incremental derived writer with strict limits/framing, bounded spool-backed ordered pipeline, provenance primitives and test-only operation validation are implemented and verified locally with 293 passing tests and no regression to existing contracts. The nine operation semantics and all execution/publication/verification features remain explicitly unimplemented for subsequent phases. Independent review findings/corrections are recorded in the delivery summary.
