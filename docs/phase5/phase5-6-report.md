# Phase 5.6 — Observational Comparison and First-Divergence Attribution

**Status:** Phase 5.6 implemented read-only `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` over verified evidence, with the Phase 5.5 verifier as mandatory integrity gate, streaming byte/framing comparison, provenance-key record matching, deterministic RFC 6901 field diffs, conservative attribution, bounded reports, API/CLI/unit tests and live documentation updates (2026-12-16). Phase 5.7 hardening/benchmarks/closure remains unimplemented. Phase 5.6 is observational integrity/provenance reporting only: it is not detection, diagnosis, a PASS/FAIL verdict, or Phase 5 closure.

**Baseline:** `main` at `d4d0b61866cf964f953888bccb7b3f9a3c52509c` (Phase 5.5; 345 tests; CI run `49764781566` success).

## A. Initial and final repository state

- Initial: clean `main`, synchronized with `origin/main`, HEAD `d4d0b61866cf964f953888bccb7b3f9a3c52509c`, Phase 5.5 CI success.
- Baseline test suite: 345 passing.
- Changes are a scoped Phase 5.6 commit on `main`, pushed to `origin/main`; exact commit SHA and GitHub Actions run are recorded in the delivery summary. Tree is clean after delivery.
- Existing Phase 0–5.5 tests, golden vectors, manifests/reports and hash domains preserved. No `Cargo.toml`/`Cargo.lock`, dependency/MSRV, schema/migration, or `unsafe` changes.

## B. Scope and non-goals

**Implemented:**
- `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` (no external output argument; derived output is deterministically recomputed and verified).
- Mandatory Phase 5.5 integrity gate over private recomputed derived output and read-only store.
- Streaming byte/framing comparison with 0-based absolute offsets and payload/terminator/framing/position/truncation/extension classification.
- Provenance record matching by `(source_record_index, copy_ordinal)` (never JSON content), covering unchanged, modified, representation-only, framing-only, reordered, removed/removed-copies, duplicated, new-without-provenance and ambiguous states.
- Deterministic strict JSON diff with RFC 6901 escaped pointers and field classifications: added, removed, type-changed, value-changed, string-truncated, timestamp-shifted; rename observable remove+add with `observed_as_rename`.
- Conservative attribution: first observed divergence, first responsible transformation only when uniquely provable, last affecting transformation, otherwise `unknown` with reason; reverted byte-identical outputs retain provenance flags/steps.
- Deterministic success and failure text/JSON reports with IDs, hashes, counts, verification status/level, framing/record/field/step summaries, first difference, fixed limitations, and no timestamps/paths/environment data, raw sensitive values, or detection verdict.
- Additive crate-private trace pipeline in `src/transform.rs`; public `RecordLineage`, manifest/hash contracts and existing golden vectors unchanged.
- Comprehensive API/CLI/unit tests and live documentation/report updates.

**Non-goals / not implemented:**
- No detection/Sigma/diagnosis/PASS-FAIL/hypothesis/assertion engine.
- No external output path argument for compare; no persistent diff archive/database; no artifact mutation/repair/migration.
- No Phase 5.7 release benchmarks, property/fuzz hardening, ADR acceptance or closure report.
- No new transforms, manifest fields/hash domains, SQLite schema, Cargo dependencies, unsafe code, UI/API/network.

## C. CLI, library API and report contract

- CLI: `ExperimentCommand::Compare { store, manifest, --format text|json }`; positional `<STORE> <MANIFEST>`; missing required args exit 2; no `--output`/transformed stdout.
- Library: `src/experiment_compare.rs` public `compare_experiment(store_path, manifest_path) -> Result<ExperimentCompareReport, ExperimentCompareError>`, `ExperimentCompareReport`, `ExperimentCompareFailureReport`, public error types, `MAX_COMPARE_RECORD_DETAILS = 100`, `MAX_COMPARE_FIELD_DETAILS = 100`, `MAX_COMPARE_POINTER_BYTES = 512`. Field details include `pointer_truncated` and truncate longer escaped RFC 6901 pointers at a UTF-8 boundary with `...` before both text/JSON rendering.
- Success report (`status:"compared"`, `verified:true`, `verification_status`, `scope:"store_verified"`): experiment/definition/run/manifest/ingestion IDs, ingestion state, source contract/full source hash (nullable legacy), input evidence hash, baseline/derived stream hashes, input/output byte/record/empty-line counts, `byte_identical`, `byte_difference_count`, framing summary, `first_difference` (0-based offset, kind, expected/actual byte, baseline/derived component, baseline/derived record indices, source record index, attribution), `record_changes` + capped `record_change_details`, `field_changes` + capped `field_change_details`, per-step summaries, provenance change/divergence flags, fixed limitations.
- Failure report (`status:"failed"`, `verified:false`): `error_code`, `error_message`, `issues`, limitations; no comparison metrics or valid-looking comparison status. The CLI renders it deterministically to stdout with the mapped exit code, keeping stdout/stderr policy (BrokenPipe on success preserved; stdout/stderr failures handled by existing controlled-write rules; text fields sanitized against control characters and truncated; JSON standard escaping).
- Exit semantics: differences exit 0; invalid/oversized manifest 29; verification/gate failure 30; inherited evidence/store 12/13/14/15/21/22/23; path conflicts/access/I/O 3; CLI usage 2. Transformation/limit failures preserve existing additive 28 where encountered before the gate completes; no failure path emits a valid-looking comparison report.

## D. Integrity gate and ordering

1. Reject manifest path aliases/equality with store or SQLite `-wal`/`-shm`/`-journal` sidecars (exit 3), and reject non-regular store paths (directory/FIFO/device) before SQLite open so special files cannot block; read bounded manifest and parse via Phase 5.5 strict parser (29/3).
2. Create private per-run `0700` temp directory under system temp (random suffix from `/dev/urandom` when available, fallback counter) and exclusive `0600` derived output file; open store read-only via `ReplaySource::open_with_summary` and execute deterministic trace pipeline with experiment limits.
3. Flush/close temp output. Call Phase 5.5's crate-internal `verify_experiment_parsed` over the exact parsed manifest bytes used for the report (no second path read), temp output, and read-only store as mandatory gate; any verification error preserves code/exit; any failed report becomes exit 30 failure with no comparison metrics.
4. Verify trace report matches manifest initial/output counts/hash and per-step fields after the gate; mismatch fails closed.
5. Reopen store read-only for baseline comparison and check snapshot summary/input evidence hash/counts/source/level still match manifest; mismatch fails closed.
6. Stream baseline/derived comparison, record/field analysis and attribution; defensively verify baseline stream hash/counts, derived payload hashes/stream hash/total bytes/empty-line/record counts, and frame/trace consistency.

Read-only guarantees: store opened `SQLITE_OPEN_READ_ONLY` + deferred snapshot; manifest/derived temp output read-only after recompute; no original dataset path read; no migration/repair; no write to existing output/manifest/store. Store/manifest/output bytes are asserted unchanged in tests.

## E. Streaming byte and framing comparison

- Baseline frames stream from verified store snapshot; only record frame spans are stored (frame/payload/terminator offsets plus record index). Contiguous empty-line frames are merged into compact `(start,end)` runs; runs are bounded by record count + 1 rather than raw byte/newline count. Derived temp output is scanned independently without loading full content, validating framing (raw CR/incomplete CRLF/oversize), enforcing expected record/empty-line counts early, recomputing each record payload hash and cumulative stream hash/total bytes against the verified trace/manifest, and pairing record spans with trace working indices/terminators; over-limit or mismatched counts/hashes fail closed before reporting.
- A background `BufReader` comparator consumes baseline raw bytes against derived output in chunks, tracking absolute 0-based offset, first expected/actual byte (or missing/extra), differing-byte count, and actual derived byte count.
- First-difference classification: `extension` (baseline EOF/expected none, derived byte present), `truncation` (expected baseline byte, derived EOF), `terminator` (both at terminator bytes), `framing` (payload/terminator boundary mismatch), `position` (both payload bytes but different provenance record keys), or `payload` (same/record payload difference).
- Framing summary reports baseline/derived empty-line counts, empty-line count identity, record terminator changes (derived slot terminator vs lineage original terminator), framing-only record count, and `framing_identical`.
- Defensive checks reject inconsistent frame spans, non-NONE final-only violations, raw CR, missing trace record alignment, or limit overflow rather than reporting comparison metrics.

## F. Record matching, JSON Pointer diffs and data minimization

- Baseline original identity is `(source_record_index, 0)`; derived copies use deterministic copy ordinal. Matching uses identity only; content-equal records with distinct origins remain distinct (tested), duplicated records are added emissions, dropped originals/copies remain baseline removals/copy counts, conflicting keys are ambiguous/unknown.
- Primary record statuses: `unchanged`, `modified`, `representation_only` (bytes differ but strict JSON values equal), `framing_only` (payload bytes equal, terminator changed), `reordered` (reorder transform moved final working index), `removed`, `duplicated`, `new_without_provenance`, `ambiguous`; removed copies aggregated with first detailed. Flags/counts separately track matched originals, moved records, payload-changed, framing-changed and structural-changed records. Record details are non-unchanged only, capped at 100; aggregate counts remain complete.
- For matched originals whose strict JSON differs, deterministic recursion over sorted object keys/array indices emits RFC 6901 escaped pointers (`~`→`~0`, `/`→`~1`; root non-object pointer `""`), classifications `field_added`/`field_removed`/`type_changed`/`value_changed`/`string_truncated`/`timestamp_shifted`. Rename is observable remove+add; `observed_as_rename` is set when an applied rename targets that pointer. Array append/truncation and nested objects are tested.
- Field details carry only type names and safe summaries (`string(bytes=N)`, `array(len=N)`, `object(fields=N)`, `number`, `boolean`, `null`), never raw sensitive values, titles, paths or IDs of data. Field details capped at 100; aggregate counts by classification remain complete. Duplicate copies are record-matched but not field-diffed against their source.

## G. Attribution model and limitations

- Additive crate-private trace records per final record: lineage, working index, slot terminator, payload hash, original position, bitmasks for applied/observable/payload-change/framing-change/reorder-move steps, added step; removed originals with step/transform/op; removed copy count/first copy; per-step removed counts. New copy records start from the new addition step (deliberate reset, avoiding stale parent/original mask inheritance); reused copy ordinals also reset to the new addition step.
- For records/first differences: first observed is earliest observable/removed/added step; first responsible is proven only when candidate collection yields a unique transformation (earliest payload/framing/reorder/removal/addition step for primary record status; position/framing/terminator/payload first differences collect all contributing mask/removal/addition candidates and report `unknown` when multiple distinct transformations could explain the difference); last affecting maps `lineage.last_application()` (or removal/addition step). Multi-bit masks distinguish earliest observed from a uniquely responsible transformation; missing/ambiguous trace yields `unknown` with reason.
- For fields: candidate transformations are filtered by applied+payload-change bit and operation/pointer rules (exact member pointer; replace ancestor coverage; rename from/to; structural ops excluded). A unique candidate proves first responsible; multiple candidates produce `unknown` with candidate step list; no candidate produces `unknown` with reason. `last_affecting` remains the record's last application. This is explicitly conservative because per-step/per-field intermediate values are not persisted; first observed field divergence is the earliest candidate step when available, otherwise the record-level earliest observable step.
- Tests cover single step, multiple steps, rename+replace, ambiguous/multiple candidates, drop, duplicate, repeated duplicate copies, reordered content-equal records, combined drop+reorder unknown attribution, duplicate-after-drop-modify-duplicate copy reset, recreated copy ordinal, drop-last truncation, reverted output, non-object unchanged roots, long-pointer truncation, 10k compact empty lines, FIFO store rejection and gate failures. No causality is inferred merely from definition order.

## H. Bounds, memory, temporary storage and complexity

- Manifest read capped 262,144 bytes; definition limits bound output to ≤100,000 records, ≤268,435,456 bytes, ≤1,048,576 bytes per record (dataset ingestion limits similarly bound input). Comparison never buffers whole streams.
- Memory: trace/final-record metadata, derived record spans and baseline record spans are O(records), bounded by experiment/ingestion record limits (≤100,000 output records); empty-line framing is merged into at most O(records) compact runs (not one span per empty line) and checked against expected empty-line counts during scanning. Key/location maps are O(records). Per-record payload/JSON allocations are bounded by the largest record (≤1 MiB) and released incrementally; fixed 64 KiB I/O buffers; report detail vectors capped at 100 record + 100 field entries and each field pointer capped at 512 bytes plus truncation marker. This is documented explicitly as linear bounded record metadata, not O(1) memory.
- Temporary storage: private per-run `0700` system-temp directory with exclusive `0600` output and spool files, best-effort cleanup; crash residue may contain plaintext derived data. TMPDIR parent is operator-trusted.
- Time: multiple streaming passes (trace recomputation, Phase 5.5 gate reexecution/comparison, baseline/derived comparison); linear in stream bytes/records times passes plus field traversal of modified records and bounded detail generation. No release benchmark numbers are claimed here (Phase 5.7).

## I. Security and limitations

- `#![forbid(unsafe_code)]`; no network/eval/command execution; no SQLite writes/migrations/repair; no original dataset reads; no existing artifact mutation.
- Path conflicts/sidecars rejected; bounded manifest/parser reused; private temp permissions; text report sanitization; strict JSON shared codec; checked/saturating counters; defensive private-output framing/limit checks.
- Report limitations: observational only (not detection/diagnosis/PASS-FAIL); unkeyed BLAKE3 consistency/integrity not authenticity; baseline from verified store evidence only; no persisted per-step/per-field history, conservative/unknown attribution; duplicate copies not field-diffed; matching by provenance identity with ambiguous/unknown honest reporting; capped details/pointers with complete aggregate counts; O(records) record metadata plus compact merged empty-line runs and plaintext temp crash residue; legacy internal-only/null source never upgraded; deterministic reports without timestamps/environment.
- Accepted residual limits remain: AUDIT3-009 coherent-writer threat, operator-trusted parent/temp TOCTOU, shared Phase 5.3 reexecution primitives (not an independent second implementation), no signatures/MAC/transparency, no Phase 5.7 hardening/benchmarks/closure.

## J. Independent static audit findings and disposition

Independent read-only `security-auditor` subagent reviewed the uncommitted Phase 5.6 code/tests statically. Its shell execution was denied in the reviewer environment (`Permission denied: shell`), so it could not run git/tests/clippy; runtime gates were executed by the implementation operator. No Critical or High findings were reported. Findings and disposition:

1. **Medium — manifest TOCTOU/mixed verification metadata.** Corrected: `src/experiment_verify.rs` factors `verify_experiment_parsed(parsed, output, store)`; compare gates the exact parsed manifest bytes used for the report (no second manifest-path read) while preserving path-conflict checks. Added helper remains crate-private.
2. **Medium — unbounded field pointer size in JSON reports.** Corrected: added `MAX_COMPARE_POINTER_BYTES=512`, `FieldChangeDetail.pointer_truncated`, UTF-8-boundary truncation with `...` applied before both text/JSON rendering; long 900-byte key test asserts bounded pointer/report size and flag.
3. **Medium — unbounded empty-line/frame metadata and late count checks.** Corrected: frame spans now store record frames only; contiguous empty-line frames merge into compact intervals bounded by records+1; derived scan enforces expected record/empty-line counts early, total bytes, each record payload hash and stream hash; baseline spans are record-only; 10,000-empty-line test validates compact metadata and identical comparison.
4. **Low — non-regular/FIFO store path could block SQLite open.** Corrected: compare metadata-checks store regular-file status (follows symlinks to regular files) before opening and rejects directory/FIFO/device paths exit 3; FIFO store test verifies no blocking.
5. **Low — reopened private derived output lacked payload/stream/count/hash revalidation and predictable temp names.** Corrected: derived scanner recomputes payload hashes against trace and cumulative stream hash/total bytes/empty count against manifest; record reader recomputes payload hash before use; private spool dir names add unpredictable `/dev/urandom` suffix when available (counter fallback). Gate-to-rescan same-user TOCTOU remains within documented trusted-temp residual risk.
6. **Low — over-eager positional/framing attribution with combined operations.** Corrected: first-difference attribution now collects unique candidates from removal/addition/reorder/framing/payload masks (deduplicated), reporting `proven` only for a singleton and `unknown` with reason for multiple candidates; combined drop+reorder test asserts unknown first responsible with observed step retained. Record/field tests remain green.
7. **Low — new copy trace state inherited masks from original instead of selected copy.** Corrected: new/recreated copy trace states deliberately reset masks to the current addition step only; test covers duplicate-after-drop-modify-duplicate (`copy_ordinal=2` attributed to the later duplicate, not stale history).
8. **Low — loose RFC 3339 heuristic accepted malformed timestamp-like strings.** Corrected: `looks_rfc3339_utc` now requires exact fixed fields and optional `.` + 1–9 fractional digits + `Z`; unit assertions reject garbage/10-digit fractions.
9. **Info — trace/manifest mismatch ran before Phase 5.5 gate.** Corrected ordering: parsed Phase 5.5 gate runs before trace-vs-manifest cross-check, so tampered manifests produce structured verification issues when the gate fails.
10. **Info — failure report messages can include operator-supplied path diagnostics.** Accepted residual limitation consistent with Phase 5.5 error reports; success reports contain no paths/timestamps/environment data. Text still escapes controls/truncates; codes/exit status remain stable.
11. **Info — predictable private temp names.** Corrected as part of finding 5 with `/dev/urandom` suffix + fallback; 0700/0600 permissions remain.
12. **Info — compare-specific edge-case tests.** Added long-pointer cap, 10k empty-line compact metadata, combined drop+reorder unknown attribution, FIFO store rejection and copy-after-drop-modify-duplicate tests.

No Critical/High/Medium findings remain unaddressed after corrections. Shell-denial limitation is recorded; runtime gates were rerun by the operator.

## K. Tests executed and results

- **31 new tests (376 total):**
  - `tests/experiment_compare_api.rs` (22): identical zero-transformation mixed LF/CRLF/empty-line compare and read-only byte identity; representation-only/framing-only/NONE-duplicate/no-op provenance; all field diff classifications with escaped pointers, nested arrays and non-object roots; reorder/drop/duplicate/combined statuses and attribution; single/multiple/rename+replace/ambiguous field attribution; repeated duplicate ordinals, recreated copy ordinal reset and duplicate-after-drop-modify copy reset; content-equal distinct origin; drop-last truncation; reverted byte-identical provenance flags/steps; gate failures (manifest 29, tampered gate 30, corrupt evidence inherited, alias conflict 3); legacy internal-only/no-upgrade; modern `in_progress_at_eof` + pretty manifest; report caps with complete counts; 400-record large dataset; limit failure without valid report; long JSON pointer cap/truncation; 10k compact empty lines; combined drop+reorder unknown attribution; FIFO store rejection; nonmutation.
  - `tests/cli_experiment_compare.rs` (4): help/usage shape; deterministic text/JSON differences exit 0 with read-only preservation; identical framing bytes JSON; failure reports/text/JSON and exit mapping 29/30/13/3.
  - `src/experiment_compare.rs` module tests (5): difference classification across all kinds; baseline matching ambiguity/repeated dispositions; matching helper dispositions; streaming comparator truncation/extension/diff counts; pointer/timestamp helper determinism; private output creation failure.
- Full regression: all 345 prior tests preserved; **376 passed, 0 failed** via `cargo test --locked`.
- Final local gates (rerun after audit fixes): `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets --all-features -- -D warnings`; `cargo test --locked` (376 passed); `cargo build --release --locked`; `git diff --check`.
- Total new = 22 + 4 + 5 = 31; 345 + 31 = 376.

## L. Compatibility and documentation

- Existing Phase 1–5.5 contracts, golden vectors, hash domains, store schema and CLI behavior unchanged; additive compare command/exit handling uses existing 0/2/3/12/13/14/15/21/22/23/29/30 plus inherited 28 on transform/limit failure.
- No Cargo/dependency/MSRV/unsafe changes. `src/experiment_verify.rs` changes are crate-visibility sharing only; `src/transform.rs` additions are crate-private trace API with public provenance unchanged.
- Created `docs/phase5/phase5-6-report.md`; updated `docs/phase5/{comparison-model,implementation-plan,execution-architecture,transformation-model,provenance-and-integrity,test-matrix,security-review,report}.md`, ADR-0023 status notes (still Proposed pending Phase 5.7 closure), `docs/README.md`, `AGENTS.md`, `SECURITY.md`, `README.md` and `README.es.md`. Historical Phase 5.1–5.5 reports and Phase 4 audit reports preserved.

## M. Known limitations and remaining work

- No Phase 5.7 hardening/property/fuzz suite, release benchmark measurements, final ADR acceptance or Phase 5 closure.
- Attribution is conservative; per-step/per-field intermediate values are not persisted, so multiple candidates yield `unknown` and duplicate copies are not field-diffed against source.
- Fixture coverage includes FIFO store rejection, long-pointer cap and 10k empty-line compact metadata; disk-full injection and compare-CLI device tests remain Phase 5.7 hardening opportunities. Existing Phase 5.5 streaming/path/evidence tests and Phase 5.2/5.3 spool/limit tests cover shared primitives; private-output missing-parent creation failure is tested.
- Failure reports can include operator-supplied manifest/store path text in error messages (consistent with Phase 5.5 diagnostics); success reports contain no paths/timestamps/environment data. Text output sanitizes control characters and truncates to 512 chars. Same-user trusted-temp TOCTOU and failure-diagnostic path text remain accepted residual limits.

## N. Recommendation

Proceed only to Phase 5.7 hardening/benchmarks/closure after review of this report; do not claim detection/diagnosis, PASS/FAIL, authenticity signatures, or Phase 5 closure from Phase 5.6.

## O. Delivery summary

- Scoped commit on `main`, pushed to `origin/main`; exact commit SHA, GitHub Actions run ID/conclusion and clean-tree verification are recorded in the delivery response. No history rewrite.

## P. Final status

**PASS within Phase 5.6 scope.** The implemented comparison command is deterministic, read-only, integrity-gated, streaming/bounded, provenance-aware and honest about limitations. It is observational reporting only; it does not implement detection, diagnosis, PASS/FAIL verdicts, Phase 5.7 hardening/benchmarks/closure or Phase 6.

## Q. Implemented / tested / documented separation

- **Implemented:** `src/experiment_compare.rs`; Phase 5.5 gate reuse; crate-private trace in `src/transform.rs`; `experiment compare` CLI/text/JSON and failure reports in `src/cli.rs`; module export in `src/lib.rs`; crate-visibility reuse in `src/experiment_verify.rs`.
- **Tested:** 31 new tests (`tests/experiment_compare_api.rs`, `tests/cli_experiment_compare.rs`, module unit tests) plus full 376-test regression; local fmt/clippy/test/release/git-diff-check gates; CI verified in delivery summary.
- **Documented:** this report plus `comparison-model.md`, `implementation-plan.md`, `execution-architecture.md`, `transformation-model.md`, `provenance-and-integrity.md`, `test-matrix.md`, `security-review.md`, `report.md`, ADR-0023 status note, `docs/README.md`, `AGENTS.md`, `SECURITY.md`, `README.md` and `README.es.md`.
