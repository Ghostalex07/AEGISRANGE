# Phase 6.1 — Two-Stage Capture Comparison Pilot Report

**Status:** Implemented and locally verified (2026-12-17); final delivery/CI verification is recorded in the delivery summary. This report covers only the Phase 6.1 two-stage capture comparison pilot authorized from Phase 6.0 Direction A. No Phase 6 detection-impact analysis, three-plus-stage graph, live collector, schema migration, Sigma engine or UI was implemented.

## A. Initial repository state

- Confirmed clean `main` at expected commit `73f01e2b88693072fee9568a8be6080c0c373a2a` (`docs(phase6.0): research detection pipeline diagnosis`), tracking `origin/main`, with no pre-existing user changes.
- Baseline suite: **387 passed / 0 failed / 0 ignored** (Phase 5.7 closure); baseline Phase 5.7 report, ADR-0023, Phase 6.0 research documents and live docs were read.
- Inspected actual Phase 4/5 ingestion, store, replay/verification, comparison, path safety and CLI code before implementation. Existing evidence, hashing, manifest and exit-code contracts were preserved.

## B. Architecture and ADR decisions

- **ADR-0024** (`docs/decisions/0024-capture-bundle-two-stage-comparison.md`) was written before public format/CLI implementation and fixes the capture bundle, contract vocabulary, limits, trust model, hash domains, exit codes and compatibility decisions.
- Implemented **Option A** from Phase 6.0: external sidecar capture bundle over unchanged `aegis.store/v1` evidence. No SQLite schema/migration, Cargo dependency, MSRV or `unsafe` change.
- New modules/entry points: `src/capture.rs` (strict bundle parser, contract evaluator, comparison engine/report types, validation/compare APIs), `src/cli.rs` (`capture validate|compare` + deterministic text/JSON renderers), `src/hashing.rs` additive capture bundle hash/ID domains, `src/replay.rs` crate-private indexed verified record read + sidecar-free snapshot open, `src/store.rs` immutable read-only capture connection when no active WAL sidecar exists, `src/validation.rs` additive exits 32/33.
- Reused existing Phase 4/5 read-only evidence verification (`verify_evidence_connection`/Phase 4 snapshot semantics), schema/metadata/orphan/checkpoint/source checks, strict Phase 5 JSON parser/canonicalizer (`parse_json_value`/`canonicalize_json_value`), path-alias helpers and CLI output/error discipline.
- Clean closed stores are opened via SQLite immutable read-only URI (`mode=ro&immutable=1`) resolved from canonical path so `validate`/`compare` do not create or update `-wal`/`-shm` sidecars. If a non-empty active WAL/SHM/journal exists, the capture path falls back to the existing SQLite read-only snapshot opener so committed WAL state is not ignored (documented limitation/operational guidance).

## C. Capture bundle contract

- Implemented `aegis.capture.bundle/v1` with exactly the ADR fields: `bundle_contract`, `bundle_id`, `stage_a`, `stage_b`, `links`, `contract`; strict duplicate-key/unknown-field/missing-field/type/version validation, UTF-8/no-BOM, depth ≤127, raw/canonical size ≤16 MiB, nonblocking regular-file input read.
- Stage fixed fields `{stage_id, store_path, ingestion_id}`; distinct valid stage IDs; `ing_`+32 lowercase hex IDs; paths relative to bundle parent or absolute (no paths in report); aliases/FIFO/device/directory/SQLite sidecar conflicts rejected before SQLite opens.
- Deterministic identity: canonical body excluding `bundle_id` → `capture_bundle_hash` (`aegis.capture.bundle-hash.v1\0`, `blake3:<64 hex>`) → `capture_bundle_id` (`aegis.capture.bundle-id.v1\0`, length-prefixed hash, `bnd_`+32 hex). Declared `bundle_id` mismatch rejected.
- Limits: 100,000 links; 128-byte printable ASCII no-whitespace link keys; 256 contract rules; 1024-byte RFC 6901 pointers; 64 KiB canonical fixed add literals; truncate limit 1..=1,048,576 bytes; 500 finding/500 record detail caps; report ≤4 MiB; pointer display cap 512 bytes with truncation flag.
- Full format reference: `docs/phase6/capture-bundle-format.md`.

## D. Correspondence and identity semantics

- Links are explicit zero-based `(stage_a_record, stage_b_record, key)` declarations. Duplicate/conflicting stage record references (same A or B twice) or out-of-range indices are rejected (`CAPTURE_BUNDLE_INVALID`, exit 32).
- Keys are opaque operator/harness claims, never authenticated event identity. Different record pairs sharing one key are accepted as a duplicate-key group and **all** such pairs become `ambiguous`; contract rules are not evaluated for them. No content, hash, timestamp or positional fallback exists.
- Records without a link are `unlinked_stage_a` / `unlinked_stage_b`, rounded out counts sum to verified record counts. Empty-line slots are reported by count only and never paired. Identical payloads with different explicit keys remain distinct; later-only records are called unlinked, not proven new events.
- Duplicate event behavior is exposed conservatively: duplicated content with repeated link key becomes ambiguous; no automatic dedupe/identity inference. Tests cover explicit mapping, swapped equal payloads, duplicate keys, conflicting/duplicate links and missing links.

## E. Semantic contract implementation

Implemented the closed `aegis.capture.contract/v1` vocabulary exactly as documented in ADR-0024/`capture-bundle-format.md`:

- `preserve` (structural equality at pointer; vacuous both-absent),
- `rename` (`from`→`to`, source removed at destination; overwrite semantics if A already contains target; source absent target present is `unknown`),
- `remove` (destination absent; source present removed is satisfied declared change),
- `add` (fixed literal only; no expressions/derived values; inserting/replacing is a declared change),
- `type_convert` with only exact `integer_to_string` (signed/unsigned, no float) and `string_to_integer` (canonical decimal, range checks, no `+`/leading zeros/`-0`),
- `timestamp_normalize` with strict uppercase-T RFC 3339-like parsing, valid calendar/clock (no leap seconds), rejection of `-00:00`, integer i128 nanosecond instant equality, canonical UTC `Z` destination and equal fractional digit width,
- `truncate` with deterministic UTF-8 scalar-boundary prefix ≤ `max_bytes` bytes.

Precise statuses emitted: `declared_and_satisfied`, `declared_but_violated`, `undeclared_change`, `unknown`, `unsupported`. Pointer traversal into non-containers/malformed array tokens is `unsupported`; uncovered recursive JSON differences are `undeclared_change`; no loss/incorrect/malicious/causality verdict is generated from bytes. Structural comparison uses exact Phase 5 JSON values; object key order/whitespace/terminator differences become representation-only when structure is equal.

## F. Comparison engine

1. Read/validate bundle; resolve both store paths relative to bundle parent; check distinct regular files and alias/sidecar conflicts.
2. Verify both stages through existing Phase 4/5 evidence checks before any record comparison; inherited evidence errors keep codes (12/13/14/15/21/22/23).
3. Validate every explicit link index against verified record counts; compute duplicate-key ambiguity groups.
4. Fetch linked records via indexed read-only record lookup from the already-verified snapshot (`ReplaySource::record_at`); no full-record collection is retained.
5. Compare payload bytes (exact differing-byte count), terminator, strict JSON structure recursively under RFC 6901 pointers, then rules sorted by ID; diffs under rule pointers are attributed to rule outcomes, uncovered diffs become undeclared findings.
6. Classify each stage record once with closed vocabulary and precedence unexpected > unknown > unsupported > expected/semantic difference > representation-only/unchanged; classify unlinked/ambiguous separately. All counts satisfy stage record-count sums.
7. Set `earliest_observed_boundary` to `stage_a_to_stage_b` with the smallest Stage-A linked record index with an observed payload/terminator/structural difference; never names unseen internal transforms.
8. Emit deterministic canonical JSON/text report; no store/bundle/input writes and no persisted conclusions.

## G. CLI commands and examples

Implemented minimal commands (no aliases):

```text
aegis capture validate <BUNDLE> [--format text|json]
aegis capture compare  <BUNDLE> [--format text|json]
```

- `validate` performs full bundle/contract/link-range + both evidence-store verification and prints validation summary (`aegis.capture.validation-report/v1`).
- `compare` performs validation then comparison report (`aegis.capture.report/v1`); differences still exit 0. `--format json` is compact deterministic one-line JSON; `--format text` is deterministic escaped human-readable rendering.
- New exit codes: 32 `CAPTURE_BUNDLE_INVALID`, 33 `CAPTURE_COMPARISON_FAILED`; 3 for I/O/path conflicts; inherited evidence codes preserved; CLI usage 2; success 0. Errors write `error[CODE]: message` to stderr only.
- Usage/examples: `docs/phase6/cli-capture.md`; helper `examples/capture_bundle_seal.rs` computes/seals `bundle_id` with `create_new` output refusal.

## H. Report schema and determinism

- Compare report includes `report_contract`, `status`, bundle ID/hash/contract version, both stage evidence summaries (verification level/state/source contract/full hash/evidence hash/bytes/counts/empty lines), link/record-status counts, byte-comparison summary, contract status counts, earliest observed boundary, bounded findings and record details, truncation flags and fixed limitations.
- No timestamps, random IDs, absolute paths, hostnames, environment details or raw payload values; only indices/line numbers, hashes, type names, lengths and bounded/truncated pointers/reasons.
- Research/evidence tests and CLI end-to-end compare produced byte-identical canonical JSON across repeated runs and varying process invocations. Report is recomputed from inputs; not persisted/trusted.

## I. Security and resource limits

- Inputs: nonblocking regular-file bundle read with opened-metadata recheck; FIFO/device/directory rejection before SQLite opens; path normalization/alias checks; raw/canonical bundle caps; strict JSON parser/duplicate-key/depth/UTF-8 rules; exact pointer validation.
- Read-only: both stores opened read-only with existing evidence verification; clean closed stores use immutable URI to avoid WAL/SHM creation; no repair/migration/overwrite/delete/write commands. Report generation uses no temp/report files.
- Correspondence/contract: no content identity fallback, no executable contract/script engine, closed relation set, conservative precedence; duplicate/ambiguous records remain visible.
- Limits/memory: bounded bundle/link map + at most one/two record payloads; indexed record lookup after verification; O(evidence + links × rules + structural traversal), no O(n²) matching; detail and report caps with complete aggregates; no unsafe/new dependency.
- Trust limits: unkeyed BLAKE3 not authenticity; link keys/contracts are declarations; no causality/internal-component/information-loss/detection correctness claims. Full statement: `docs/phase6/capture-trust-and-limitations.md`.

## J. Adversarial and regression tests

Added **29** new tests (**24** in `tests/capture_api.rs` + **4** in `tests/cli_capture.rs` + **1** CLI unit test; total **416 passed, 0 failed, 0 ignored**):

- `tests/capture_api.rs` (**24**): valid declared/undeclared relations and counts, deterministic repeated compare, duplicate-key ambiguity vs conflicting/duplicate link rejection, explicit reorder/identical-content unlinked behavior, timestamp/truncation boundaries, malformed/duplicate-key/unknown-field/wrong-version/range/pointer validation, inherited corrupt evidence, unknown/unsupported statuses, all relation violation paths, exact numeric/type conversions (u64 max/i64 min/canonical/overflow/float), timestamp timezone/calendar/precision failures, nested/array/null/empty-object/escaped-pointer diffs, empty/one-sided/swapped datasets, legacy internal-only + partial rejection, 501-record detail caps, truncation/framing/empty-line cases, year-0000/length timestamp rejection, JSON parse fallback, contract-only boundary behavior, multibyte pointer truncation, BOM/hardlink/sidecar-alias/active-WAL fail-closed cases and pinned bundle hash/ID vector.
- `tests/cli_capture.rs` (**4**) and one CLI unit test for text-report cap exit 33: full end-to-end fixture using real CLI `store init`/`ingest`/`capture validate|compare`, JSON/text deterministic output/read-only directory/store snapshot; invalid bundle exit 32/help/usage; store alias/FIFO rejection without blocking; symlink allowed/alias conflict/missing/directory/FIFO bundle paths.

No external fuzzing/coverage/formal-proof claim. Existing 387 tests and golden vectors still pass.

## K. End-to-end acceptance experiment

`tests/cli_capture.rs::cli_end_to_end_fixture_validate_compare_deterministic_and_read_only` creates two stores via the real CLI using existing ingestion, a 13-record-per-stage synthetic dataset containing unchanged event, expected rename/removal/addition/type conversion/timestamp normalization/truncation, unexpected field change, dropped event (A only), added event (B only), duplicate-key ambiguous correspondence, explicit reordering, and representation-only key-order difference. It seals a bundle with 12 explicit links and 7 contract rules, runs `capture validate` (valid; 13/13 records; 12 links; 2 ambiguous; 7 rules), runs `capture compare` twice (exit 0; byte-identical JSON; exact status counts unchanged 2, representation-only 1, expected 6, unexpected 1, unlinked A/B 1 each, ambiguous 2; expected findings and undeclared `/status`; reordered record indices 10↔11 visible), checks text output, and confirms store/bundle bytes and every directory file are unchanged (no SQLite sidecars created). The same production CLI comparison path is used; no test-only comparison shortcut.

## L. Performance benchmarks

Reproducible runner: `scripts/benchmark_phase6.py` + `examples/capture_bundle_seal.rs`; instructions/results: `docs/phase6/capture-benchmarking.md`, `docs/phase6/benchmark-results.json`. The runner measures only single `capture validate|compare` release CLI windows via `/usr/bin/time -f '%e %U %S %M'` (3 repetitions; setup/ingest/sealing excluded; generated data outside repo; clean closed stores).

Measured on Linux 6.8 x86_64, AMD Ryzen 5 PRO 5675U (12 CPUs), 31,617,712 KiB RAM, Rust/Cargo 1.91.1. Representative medians (see JSON for final measured build/hash and all samples):

| Workload | Records/stage | Links | Rules | Compare wall | Max RSS | Report bytes | Validate wall |
|---|---:|---:|---:|---:|---:|---:|---:|
| small_two_stage | 100 | 100 | 7 | 0.0082 s | 8,192 KiB | 241,268 | 0.0052 s |
| medium_two_stage | 2,000 | 2,000 | 7 | 0.0529 s | 10,656 KiB | 519,288 | 0.0223 s |
| large_two_stage | 10,000 | 10,000 | 7 | 0.2729 s | 24,056 KiB | 519,300 | 0.1019 s |
| high_unmatched_ratio | 2,000 | 100 | 7 | 0.0268 s | 10,112 KiB | 492,879 | 0.0198 s |
| large_link_table | 25,000 | 25,000 | 7 | 0.6721 s | 50,176 KiB | 519,304 | 0.2551 s |
| many_semantic_declarations | 1,000 | 1,000 | 71 | 0.1975 s | 12,768 KiB | 522,790 | 0.0693 s |

All repeated reports deterministic; no performance target/SLO invented. Single local machine/no CPU pinning/cache control/warmup; timings vary; not production stress certification. Final release benchmark was rerun after final code changes and JSON holds the authoritative hashes/values.

## M. Independent audit and findings

An independent `security-auditor` review was requested after implementation over actual source, tests and contracts. The auditor reported that **shell/runtime execution was denied by its harness (`permission.rejected`), so the audit was static source review only**; the operator ran all runtime gates below. No files were modified by the auditor. Audit result: **no Critical or High findings**; one Medium and Low/Info findings were remediated or explicitly dispositioned:

| # | Severity | Finding | Disposition |
|---|---|---|---|
| 1 | Medium | Capture sidecar detection used the lexical path and `metadata(...).unwrap_or(false)`, allowing a symlinked store target with active WAL/sidecars to be missed and `immutable=1` to read stale state; alias check shared the blind spot. | **Fixed.** `open_read_only_capture_connection` resolves canonical target, fails closed on canonicalize/permission errors, refuses any existing `-wal`/`-shm`/`-journal` sidecar (metadata errors other than NotFound fail closed) before SQLite opens; `check_capture_paths` uses canonical target sidecars and fails closed. Added active-WAL/sidecar-alias/hardlink tests. |
| 2 | Low | Active-WAL fallback used ordinary read-only SQLite and could still touch sidecars, conflicting with absolute no-write wording. | **Fixed by stronger refusal.** Any existing sidecar causes exit 3; no fallback; docs/trust/CLI/SECURITY/AGENTS now align and require quiescent/closed evidence stores. |
| 3 | Low | `timestamp_normalize` accepted year `0000` and had no maximum length guard, inconsistent with Phase 5 strict timestamp subset. | **Fixed.** Year must be `0001..=9999`, length 20..=40; regression test added. |
| 4 | Low | Text report size-cap error surfaced as exit 3 (`EXIT_IO`) instead of documented exit 33 (`CAPTURE_COMPARISON_FAILED`). | **Fixed.** Typed `CaptureReportTooLarge` marker maps text cap to `error[CAPTURE_COMPARISON_FAILED]`/exit 33; unit test exercises text cap and mapping. |
| 5 | Low | Parse-fallback records reported `rule_evaluations = Some(rule_count)` even though no rule was evaluated. | **Fixed.** Parse fallback reports `None` and one unsupported result; out-of-range JSON number regression test added. |
| 6 | Low | Contract-only violation with identical endpoints did not set `earliest_observed_boundary`, while ADR wording suggested contract-relevant differences might count. | **Dispositioned as documented decision.** Boundary means observed endpoint payload/terminator/structural difference; contract-only expectation violation is visible in classification/findings without inventing a boundary. ADR and format doc aligned; regression test added. |
| 7 | Low | Structural-diff coverage rescanned all rules per difference: O(links × diffs × rules), understated in docs. | **Fixed.** `CoverageIndex` indexes rule pointer prefixes; lookup walks pointer ancestor boundaries (O(path depth × log rules)); ADR/format complexity updated to O(evidence + links×rules + diffs×path depth×log rules). No O(n²) content matching. |
| 8 | Low | Tautological assertion `findings.len() == findings.len()`. | **Fixed.** Main fixture asserts exact findings count 9 plus specific finding expectations. |
| 9 | Low | Test gaps: no independent pinned hash vector, active-WAL/sidecar-alias/hardlink coverage, BOM/year 0000/parse fallback/pointer-truncation/exit-33 tests. | **Fixed.** Added pinned golden bundle hash/ID vector (`blake3:fbfa...`, `bnd_e78b...`), hardlink/sidecar alias/active WAL/BOM tests, UTF-8 multibyte pointer truncation test, year-0000/length test, parse-fallback test and text-cap exit-33 unit test. Sidecar metadata permission-error path is code-reviewed/fail-closed; no fault-injection harness for OS permission denial added (info limitation). |
| 10 | Low | Seal helper example metadata check followed by blocking open (TOCTOU/FIFO risk). | **Fixed.** Example now uses nonblocking `rustix` open, opened-file metadata regular/size check and bounded read; still `create_new` output refusal. |
| 11 | Info | Documentation inconsistency/absent report link; ADR/format boundary wording; no-write wording. | **Fixed.** Report created; ADR/format/trust/CLI docs aligned; link check clean. |

**Audit limitation:** static-only review (auditor shell denied); no independent runtime probe by the auditor. All runtime validation was performed by the operator and recorded below. No Critical/High or unresolved Medium findings remain.

## N. Compatibility with Phase 5

- No changes to `Cargo.toml`/`Cargo.lock`, dependencies, MSRV 1.91, `#![forbid(unsafe_code)]`, SQLite schema or Phase 5 public contracts/golden vectors. Existing 387 tests pass unchanged.
- Additive only: new module/API, new CLI commands, new hash domains (`aegis.capture.bundle-hash.v1\0`, `aegis.capture.bundle-id.v1\0`), new contract/report identifiers, additive exits 32/33. Existing codes 0, 2–31 unchanged.
- New capture evidence reader uses existing verification functions; existing `open_read_only_connection`/Phase 5 behavior left intact for other commands.
- Explicitly migrated legacy evidence stays `legacy_migrated_internal_only` and is never upgraded; partial/failed ingestions are rejected with existing codes.

## O. Documentation

Added/updated: ADR-0024; `docs/phase6/{capture-bundle-format,cli-capture,capture-trust-and-limitations,capture-benchmarking,phase6-1-report}.md`; `docs/phase6/benchmark-results.json`; `docs/README.md`; `README.md`/`README.es.md` (status/tests/roadmap/commands); `AGENTS.md` (commands/invariant/docs); `SECURITY.md` (Phase 6.1 trust/sidecar limits/links); Phase 6.0 research/Phase 5 historical reports untouched.

## P. Test and build gates

Final local gates after audit remediation and final code freeze:
- `cargo fmt --all -- --check` — pass.
- `cargo clippy --locked --all-targets --all-features -- -D warnings` — pass.
- `cargo test --locked` — **416 passed, 0 failed, 0 ignored** (387 historical + 29 Phase 6.1 tests); end-to-end CLI fixture included.
- `cargo build --release --locked` and `cargo build --release --locked --example capture_bundle_seal` — pass.
- Final release benchmark rerun — all six workloads × validate/compare × 3 repetitions succeeded with deterministic output; results updated in `docs/phase6/benchmark-results.json` and `capture-benchmarking.md`.
- Operator end-to-end CLI checks: real `store init`/`ingest`/`capture validate`/`compare` fixture, repeated compare byte equality, clean store directory snapshot without WAL/SHM sidecars, missing/FIFO/alias rejection, benchmark `--work-dir` refusal — pass.
- `git diff --check` — pass; no `Cargo.toml`/`Cargo.lock`/schema/unsafe changes.

## Q. Commit, push and CI

Not yet performed when this report was authored. Final scoped commit, `origin/main` push (no force), GitHub Actions run ID/conclusion and clean-tree verification are recorded in the final delivery response.

## R. Implemented / tested / benchmarked / audited / documented / deferred separation

- **Implemented:** Option A sidecar two-stage capture comparison; strict bundle/contract/limits; explicit links + ambiguity; seven contract relations; exact byte/structural/value/timestamp/truncation comparisons; record classifications/first observed boundary; read-only immutable store reading; deterministic JSON/text CLI reports; helper seal example; benchmark runner.
- **Tested:** 29 new tests including full CLI end-to-end fixture; total 416 local tests; inherited Phase 5 regressions pass.
- **Benchmarked:** six release workloads (small/medium/large/high-unmatched/large-link/many-declarations), 3 reps, environment/results/hashes/limitations in JSON/doc; no invented targets.
- **Audited:** pending independent review disposition (section M); local operator gates completed.
- **Documented:** ADR-0024, format/contract reference, CLI guide, trust/limits, benchmark instructions, report, live docs/index/readme/SECURITY/AGENTS.
- **Deferred/not implemented:** detection impact/Sigma, 3+ stage graphs, live collectors/daemons/network, raw/malformed non-JSON captures, arbitrary scripts/normalizers, UI, signing/key management, schema migrations, all-100k worst-case benchmark.

## S. Remaining limitations

- Explicit link keys are operator/harness claims, not authenticated identity; if reliable tokens/links cannot be produced, only unlinked/ambiguous/aggregate observations are available. Duplicate keys mark pairs ambiguous; there is no content/position guessing.
- Only two captures; earliest boundary is between them; no internal causality, transform attribution, loss intent or tamper conclusion. Declared contract satisfied means endpoint consistency with declaration, not safety.
- Contracts are global per linked pair (no per-record selectors/conditions in this pilot); a rule such as fixed `add` applies to every unambiguous pair. No arbitrary expressions/queries/scripts.
- Only valid JSONL evidence under existing ingestion contracts is supported; raw/malformed stage bytes deferred. Empty-line frames are counted, not paired.
- Clean closed stores read via immutable SQLite snapshot avoid sidecars; any existing WAL/SHM/journal sidecar or sidecar metadata error is refused fail-closed (exit 3) and must be closed/checkpointed before capture.
- Report details capped at 500 findings/500 records and pointers at 512 display bytes; full picture requires aggregate counts; no raw values exposed.
- Unkeyed BLAKE3 not authenticity; trusted-parent TOCTOU, coherent local rewrite, malicious collectors/forged bundles and plaintext evidence at rest remain outside protection.
- Detection correctness/Sigma impact not evaluated; no fuzzing/formal proof/production stress claim.

## T. Final verdict

**PASS** for the Phase 6.1 two-stage capture comparison pilot. All definition-of-done criteria are satisfied locally: two real persisted/verified stores are compared via the production CLI, explicit link keys are mandatory with no content/position fallback, the contract is closed and validated, expected/unexpected/unknown/unsupported/unlinked/ambiguous outcomes are distinguished, reports are deterministic/recomputable without raw values or paths, original evidence and sidecars remain unchanged, the full 416-test suite and Phase 5 golden vectors pass, the independent static audit found no Critical/High and all findings were resolved or documented (static-only auditor limitation recorded), documentation is synchronized, and benchmarks are reproducible. Remaining limitations in section S are accepted pilot scope/trust boundaries, not unmet Phase 6.1 acceptance criteria. Final commit/push/CI verification is recorded in the delivery response.
