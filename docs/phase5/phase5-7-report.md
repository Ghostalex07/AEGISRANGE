# Phase 5.7 — Security Hardening, Benchmarks, Documentation and Phase 5 Closure

**Status:** Phase 5.7 completed (2026-12-17). The complete Phase 5 experiment subsystem (definition validation, deterministic engine and all nine v1 operations, read-only evidence run/publication, independent read-only verification, observational comparison/attribution) received a static independent security/correctness/resource review, proportionate remediations with regression tests, deterministic in-tree property/adversarial tests, reproducible local release benchmarks, live documentation consolidation and formal ADR disposition. **Phase 5 is closed; Phase 6 has not started.**

**Baseline:** clean `main` at `569ff8f4d38c10914920c9c0b0718df453586857` (`feat(phase5.6): implement observational experiment compare`; baseline 376 tests; GitHub Actions run `49774767993` success).

## A. Initial and final repository state

- Initial: clean `main`, synchronized with `origin/main`, HEAD `569ff8f4d38c10914920c9c0b0718df453586857`, Phase 5.6 CI success.
- Baseline test suite: 376 passing tests. Final test suite: **387 passing tests, 0 failed, 0 ignored**.
- Changes are a scoped Phase 5.7 commit on `main`, pushed to `origin/main`; exact commit SHA and final GitHub Actions run are recorded in the delivery summary. Tree is clean after delivery.
- Existing Phase 0–5.6 tests, golden vectors, JSON/experiment/replay/manifest contracts, hash domains and exit codes 0, 2–31 preserved. No `Cargo.toml`/`Cargo.lock`, dependency/MSRV, SQLite schema/migration or `#![forbid(unsafe_code)]` changes.

## B. Scope and non-goals

**Implemented:**
- Independent static security/correctness/resource review of complete Phase 5 and disposition of all findings.
- Hardening of canonical-definition limits, manifest semantic invariants before publication, compare pre-trace self-consistency gating, nonblocking/non-regular input/store path handling, temporary/spool naming, writer/spool payload framing, pointer/diagnostic escaping, field attribution/classification and benchmark tooling safety.
- Deterministic fixed-seed in-tree property/adversarial regression tests (`tests/phase5_hardening.rs`) plus targeted regression tests in comparison and manifest modules.
- Reproducible local release benchmark runner (`scripts/benchmark_phase5.py`), release engine helper (`examples/bench_phase5_engine.rs`) and recorded results (`docs/phase5/benchmark-results.json`).
- Consolidation of live Phase 5 documentation, `README.md`/`README.es.md`, `AGENTS.md`, `SECURITY.md`, `docs/README.md`, Phase 5 design documents and ADR-0022/ADR-0023; historical reports preserved.
- Formal acceptance of ADR-0023 at Phase 5.7 closure and this A–S closure report.

**Non-goals / not implemented:**
- No Phase 6, detection/hypothesis/assertion engine, Sigma integration, diagnosis, normalization/event-ID pipeline, UI, network, signing, external anchoring or SQLite schema change.
- No new production or test dependency; no external `proptest`/`cargo-fuzz` campaign, formal proof, coverage percentage, production stress certification or external security certification.
- No promise that unkeyed BLAKE3 proves authenticity, that temporary/spool data cannot remain in plaintext after a crash, or that compare provides diagnosis or PASS/FAIL detection verdicts.

## C. Independent audit methodology and limitations

A static independent `security-auditor` review of complete Phase 5 source, tests and live documentation was performed on 2026-12-17. **The auditor's shell/execution access was denied (`Permission denied: shell`)**, so the review was static-only: it did not run builds, tests, git commands, benchmarks or runtime probes. Runtime gates and benchmarks recorded below were executed by the operator on the final code. Security scanners (`cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`) were unavailable locally and were not run.

**Audit result:** no Critical or High findings; 13 Medium/Low/Info findings were raised and dispositioned below.

## D. Independent static audit findings and disposition

| # | Severity | Finding | Disposition |
|---|---|---|---|
| 1 | Medium | Canonical JSON expansion could exceed the 65,536-byte definition cap even when raw input was bounded. | **Fixed.** `build_definition` checks canonical serialized length against `MAX_EXPERIMENT_DEFINITION_BYTES` and rejects overflow as `EXPERIMENT_BODY_TOO_LARGE` (27); regression test added. |
| 2 | Medium | Public manifest constructor could build structurally valid bodies violating verifier semantic invariants. | **Fixed.** Added `ExperimentManifestBody::validate_semantic_invariants` (source binding, embedded definition identity, modern source-hash binding, limits, zero-transform counts, step identity/count/order, selection/affected/output counts, empty-line preservation, hash chain, final output consistency); `run_experiment`/`execute_source_to_writer` call it before publication. Structural constructor/codec retained for pinned golden manifest vectors; unit negative test added. Boundary documented. |
| 3 | Medium/Low | Documentation implied actual output byte comparison ran only after reexecution, while verifier scans actual output earlier. | **Dispositioned/documented.** Implementation intentionally keeps cheap manifest self-consistency → store/evidence binding → actual output scan → reexecution → output byte comparison, collecting all issues; `output_verified` is output-layer match and overall `verified` requires no issues. Fail-closed behavior unchanged; no reordering. |
| 4 | Medium/Low | Compare could run the traced pipeline before rejecting cheap manifest self-consistency failures. | **Fixed.** `compare_experiment` runs `self_consistency_issues` before opening evidence/running trace and returns structured exit 30; regression test asserts failure is `STEP_INDEX_MISMATCH` (not a trace error). |
| 5 | Medium | Benchmark tooling could delete/truncate caller-supplied paths (`--work-dir`, engine output). | **Fixed.** `benchmark_phase5.py --work-dir` refuses an existing path with exit 2 and cleans only its own unique work directory; engine example opens output with `create_new(true)` refusing overwrite. Manually verified both guards. |
| 6 | Low | Field attribution `last_affecting_transformation` reported record-level last transformation rather than pointer-specific field effect. | **Fixed.** Field details now use pointer-targeted applied/payload-changing candidates; tests updated/added. Record and byte-level last-affecting remains record-level and is explicitly documented because per-byte/per-step intermediate values are not persisted. |
| 7 | Low | Untrusted JSON Pointer tokens/error messages could inject control characters into runtime/CLI diagnostics. | **Fixed.** Runtime pointer tokens are escaped/truncated (`display_pointer_token`); CLI validation stderr sanitizes control characters with `sanitize_report_text`; regression test added. |
| 8 | Low | Definition reader metadata check followed by blocking open had a FIFO race. | **Fixed.** Definition open uses nonblocking `rustix` open (`RDONLY|CLOEXEC|NONBLOCK`) plus opened-file metadata checks; FIFO rejection test added. Store paths reject non-regular files before SQLite open (trusted-parent TOCTOU remains accepted). |
| 9 | Low | Public derived writer/temp spool accepted payloads containing raw LF/CR. | **Fixed.** `DerivedWriter::write_record_inner` and `TempSpool::append` reject raw LF/CR bytes; writer poisoning/regression test added. |
| 10 | Low | Resource amplification and unchecked vector allocation in reorder/resource bounds. | **Fixed/documented.** Reorder offset allocation uses `try_reserve_exact`; remaining O(records) metadata, initial input spool bound (verified source/operator limits) and transient spool disk are documented in `transformation-model.md` and this report with measured benchmarks. No production stress guarantee claimed. |
| 11 | Low | Field classification heuristics could mislabel offsets or composed replace+truncate/shift operations; timestamp shape check was too narrow. | **Fixed.** Strict RFC 3339 shape check includes numeric offsets (rejects `-00:00`); `string_truncated`/`timestamp_shifted` require the last effective pointer operation to be the matching op, otherwise conservative `value_changed`. Regression test added. |
| 12 | Info/Low | Live documentation/phases carried stale pending/Proposed statements. | **Fixed.** Consolidated live docs, status/counts/ADR disposition; historical reports intentionally preserved. |
| 13 | Info | `output_verified` may be true while `steps_verified` is false/overall failed; failure report `scope` describes requested verification mode. | **Dispositioned/documented.** Semantics are fail-closed and clarified in `execution-architecture.md`, `provenance-and-integrity.md` and this report. |

Additional Phase 5.7 hardening: randomized temp/spool suffixes where `/dev/urandom` is available with fallback, canonical input/canonical-size cap consistency, non-regular store/definition checks, and compare's compact empty-line layout representation (already present in Phase 5.6) documented with resource bounds.

## E. Security and correctness hardening changes

- `src/experiment_contract.rs`: canonical definition size cap and nonblocking definition open.
- `src/experiment_manifest.rs`: semantic invariant validator plus unit test; structural golden encoding preserved.
- `src/experiment.rs`: semantic invariant validation before publication.
- `src/experiment_verify.rs`: crate-private self-consistency helper reused by compare; documented actual fixed ordering.
- `src/experiment_compare.rs`: early self-consistency gate; pointer-targeted field.last_affecting_transformation; strict RFC 3339 offset-aware classification with conservative last-effective-op fallback.
- `src/transform.rs`: raw CR/LF writer/spool rejection, escaped/truncated pointer diagnostic tokens, randomized spool names, checked reorder reserve.
- `src/publication.rs`: randomized experiment temp names.
- `src/store.rs`: regular-file metadata check before read-only SQLite open.
- `src/cli.rs`: sanitized/truncated validation error stderr messages.

No production contract, hash domain or golden vector was changed.

## F. Property, adversarial and fuzzing-tooling evaluation

`tests/phase5_hardening.rs` adds **8** deterministic fixed-seed tests using an in-tree xorshift generator and adversarial fixtures:
1. Canonical JSON round-trip/idempotence over generated nested values.
2. Generated mixed LF/CRLF/NONE/empty-line frames across subsets of all nine operations: repeated-execution determinism, raw baseline preservation, footer/framing/empty-line/hash-chain/limit invariants and spool cleanup.
3. Malformed JSON parser/depth/UTF-8/number rejections and deterministic manifest byte-flip/truncation mutation loops.
4. Canonical-definition expansion cap rejection.
5. FIFO definition rejection without blocking.
6. `DerivedWriter` raw CR/LF rejection and poisoning behavior.
7. Escaped runtime pointer control-character diagnostics.
8. Duplicate-amplification limit failure with no targets/temp residue; FIFO/device/directory store path rejection for verify/run/compare.

Two regression tests were added to `tests/experiment_compare_api.rs` (24 total); one unit test was added to `src/experiment_manifest.rs`. Total increase: **11 tests → 387**.

**Tooling evaluation:** adding `proptest` or `cargo-fuzz`/`libfuzzer-sys` would change the dependency graph/MSRV or require a nightly/toolchain/native sanitizer setup and network access; it was not added. The deterministic fixed-seed generator gives reproducible property/adversarial coverage without dependency changes, but **no external fuzzing campaign, corpus run, sanitizer run, coverage percentage or formal proof is claimed**.

## G. Reproducible benchmark methodology and environment

- **Commands:** `cargo build --release --locked && cargo build --release --locked --example bench_phase5_engine`, then `python3 scripts/benchmark_phase5.py --output docs/phase5/benchmark-results.json`. Requires `/usr/bin/time`.
- **Timing:** every measured CLI/example invocation runs via `/usr/bin/time -f '%e %U %S %M'`; **3 repetitions**, reported as median, min, max and spread; exit code checked. Generated data and stores live outside the repository in a unique temporary working directory and are removed after the run (except the committed JSON results).
- **Excluded from measured windows:** dataset/store/definition/reference setup and ingestion.
- **Environment recorded:** Linux 6.8.0-155-generic x86_64, glibc 2.39, AMD Ryzen 5 PRO 5675U with Radeon Graphics (12 CPUs visible via affinity), 31,617,712 KiB memory, `rustc 1.91.1`, `cargo 1.91.1`.
- **Build provenance:** results were generated on `2026-12-17T08:32:10Z` while the tree was on baseline HEAD `569ff8f...` plus the uncommitted Phase 5.7 changes. `binary_sha256` `b06ef95dccad386eb32e8775150aabbba2ca283c728372841385cb9a01d9e132` and `engine_binary_sha256` `a509352c71868ea7851da790396be1d9f4dabcb3c0f35b87df9dc7e0976b7a37` match the final built release binaries used for this report; the commit SHA pins those sources.
- **Limitations:** single local machine; no CPU pinning, filesystem cache control, warmup iterations or statistical significance claim; RSS includes process startup/input preparation; transient spool disk is cleaned and not directly instrumented. Results are local observations, not production stress guarantees.

## H. Measured release benchmark results

### Definition validation (`aegis experiment validate`)

| Workload | Size | Median wall | Min–max (spread) | Median RSS |
|---|---:|---:|---:|---:|
| minimal_definition | 289 B | 3.56 ms | 3.06–4.36 ms (1.30 ms) | 5,376 KiB |
| complex_64_transformations | 6,281 B | 3.55 ms | 3.37–3.58 ms (0.21 ms) | 5,248 KiB |

### Transformation engine (`bench_phase5_engine`, in-process wall excluded setup)

| Workload | Count | Median engine wall | Min–max (spread) | Records/s (median) | Median RSS |
|---|---:|---:|---:|---:|---:|
| baseline_2000 | 2,000 | 0.102 s | 0.107 s wall (0.004 s) | 19,548 | 3,328 KiB |
| multi_2000 | 2,000 | 0.659 s | 0.663 s wall (0.017 s) | 3,035 | 3,328 KiB |
| multi_10000 | 10,000 | 3.302 s | 3.313 s wall (0.306 s) | 3,028 | 6,272 KiB |
| cardinality_2000 | 2,000 | 0.485 s | 0.490 s wall (0.090 s) | 4,121 | 3,328 KiB |
| mixed_framing_1000 | 1,000 | 0.049 s | 0.053 s wall (0.002 s) | 20,251 | 2,944 KiB |
| empty_lines_20000 | 20,000 empty | 0.218 s | 0.222 s wall (0.061 s) | 0 (empty lines) | 4,352 KiB |
| max_record_1MiB | 1 MiB | 0.017 s | 0.022 s wall (0.012 s) | 60 | 5,668 KiB |

### CLI workflows (`aegis experiment run|verify|compare`)

Median wall times in seconds; `verify-self` is self-contained without store, `verify-store` verifies against the read-only store, `compare` includes the integrity gate and trace. All successful, exit 0.

| Workload (size/count) | run | verify-self | verify-store | compare | Peak median RSS (compare) |
|---|---:|---:|---:|---:|---:|
| small_baseline_100 (6,480 B/100) | 0.023 | 0.004 | 0.015 | 0.033 | 7,936 KiB |
| medium_multi_2000 (135,780 B/2,000) | 0.798 | 0.006 | 0.792 | 1.773 | 12,000 KiB |
| large_multi_10000 (687,780 B/10,000) | 16.458 | 0.013 | 3.650 | 7.502 | 30,636 KiB |
| mixed_framing_1000 (67,493 B/1,000 + 143 empty) | 0.104 | 0.004 | 0.075 | 0.194 | 8,920 KiB |
| empty_line_heavy_20000 (30,000 B/0 records + 20,000 empty) | 0.580 | 0.003 | 0.539 | 1.486 | 9,460 KiB |
| max_record_1MiB (1,048,577 B/1) | 0.054 | 0.008 | 0.033 | 0.073 | 13,636 KiB |
| cardinality_2000 (135,780 B/2,000) | 0.679 | 0.010 | 1.144 | 2.236 | 11,284 KiB |

Observed spreads are highest on the 10k multi run (`run` 13.87–18.02 s, `verify-store` 3.50–8.25 s, `compare` 7.50–11.03 s) and cardinality run, consistent with no cache control/warmup and transient spool I/O. The recorded manifests show expected preservation counts and hashes: mixed framing input/output 67,493 B with 143 empty lines unchanged; empty-line-heavy input/output 30,000 B with 20,000 empty lines unchanged; cardinality output 135,717 B/1,999 records after duplicate/drop/reorder; max-record input/output 1,048,577 B/1 record. Full per-run samples, output hashes, run IDs and per-op RSS/rates are in [benchmark-results.json](benchmark-results.json).

## I. Resource, memory and scalability analysis

- `DerivedWriter` streams records with prechecked output limits (default hard experiment caps: ≤100,000 records, ≤268,435,456 output bytes, ≤1,048,576 bytes/record; CLI limits remain operator-configurable). It buffers at most one parsed record plus bounded buffers and checks arithmetic before writes.
- The transformation engine does not load the whole input/output into memory. Initial source spooling is bounded by verified source/operator limits (not experiment output limits) because drop/transform operations can shrink it; intermediate/output spools are limit-checked incrementally. Per-frame/selector/lineage metadata is O(records) within ingestion/experiment limits.
- Observed RSS grows from ~3.3 MiB (engine, 2k baseline) to ~6.3 MiB (10k multi) and ~5.7 MiB for a 1 MiB record; CLI processes are ~5.2–13.6 MiB. Compare at 10k records reached ~30.6 MiB because O(records) parsed record/field/layout metadata and trace bitmasks are retained; compact empty-line runs keep 20k empty lines at ~9.5 MiB. Reports cap detailed record/field vectors (100 each) and truncate long pointers, never buffering the full output stream.
- Straightforward per-record operations scale roughly linearly in bytes/records × number of passes; ordered pipelines, duplicate amplification, reorder and compare's gate+reexecution+traversal perform multiple passes and spool writes. Measured multi-step throughput (~3k records/s engine; ~600–4,300 records/s CLI run) reflects temporary disk I/O in this environment. No production capacity/stress bound beyond documented limits is claimed.

## J. Compatibility and preserved contracts

- Baseline HEAD `569ff8f...`; all 376 prior tests plus pinned golden vectors for Phase 4/5 contracts remain green (387 total).
- No change to `Cargo.toml`/`Cargo.lock`, dependencies, MSRV Rust 1.91.1, `#![forbid(unsafe_code)]`, SQLite schema/version, manifest/hash domains or existing exit codes. Additive behavior remains within Phase 5 contracts; hardening rejects invalid/non-regular inputs fail-closed (exit 27/30/3 as documented).
- Historical Phase 0–5.6 reports and audit records were not rewritten; live documentation was reconciled with actual behavior.

## K. Documentation consolidation and ADR disposition

Updated live docs: `docs/phase5/{implementation-plan,experiment-contract,execution-architecture,provenance-and-integrity,transformation-model,comparison-model,security-review,test-matrix,report}.md`, `docs/README.md`, `README.md`, `README.es.md`, `AGENTS.md`, `SECURITY.md`, `docs/decisions/0022-declarative-fault-experiment-contract.md` and `docs/decisions/0023-experiment-provenance-verification-and-comparison.md`. Counts, Phase 5.7 status, benchmark commands/results links, hardening behavior, actual verify ordering, pointer/field attribution scope, classification conservatism and static-audit limitations are synchronized.

**ADR-0023** moved from Proposed to **Accepted at Phase 5.7 closure (2026-12-17)**, with rationale/evidence and accepted limitations (unkeyed BLAKE3 integrity not authenticity, operator-trusted parents/TOCTOU, manifest-last not two-file atomicity, plaintext temp/spool crash residue, no signatures/external anchoring, legacy internal-only/no upgrade, record/byte-level attribution scope, conservative/unknown field attribution, duplicate copies not field-diffed, initial input spool source-bound, shared Phase 5.3 reexecution rather than an independent second implementation, observational compare not diagnosis/PASS-FAIL). ADR-0022 remains accepted for the definition contract and notes Phases 5.4–5.7 completion.

## L. Tests executed and results

- `cargo test --locked`: **387 passed, 0 failed, 0 ignored**. Groups: lib 96; CLI experiment 9; CLI experiment compare 4; CLI experiment run 3; CLI experiment verify 3; CLI ingest 11; CLI reconstruct 6; CLI replay 9; CLI store 10; CLI validate 20; CLI verify-replay 9; experiment_compare_api 24; experiment_contract 15; experiment_manifest 2; experiment_run_api 4; experiment_verify 11; hashing_api 8; ingest_api 22; phase4_1_hardening 3; phase4_1_integrity 4; phase4_hardening 4; phase5_hardening 8; reconstruct_api 4; replay_api 5; replay_manifest 10; store_api 23; transform_api 10; transform_operations 18; validation_api 32.
- New Phase 5.7 coverage: 8 deterministic property/adversarial tests, 2 compare audit regressions, 1 manifest semantic-invariant unit test.
- External fuzzing/coverage/formal verification not performed (see F).

## M. Final local gates and end-to-end verification

Executed by the operator on final code:
- `cargo fmt --all -- --check` — pass.
- `cargo clippy --locked --all-targets --all-features -- -D warnings` — pass.
- `cargo test --locked` — 387 passed, 0 failed, 0 ignored.
- `cargo build --release --locked` and `cargo build --release --locked --example bench_phase5_engine` — pass.
- Full 3-repetition release benchmark runner — exit 0 across all 7 definition/engine/CLI workload sets; all four CLI operations (run, verify-self, verify-store, compare) exit 0 for all 7 datasets; results recorded above.
- Tooling guard checks — `--work-dir /tmp` refused with exit 2 and wrote no output; engine helper refused existing output file with exit 1 preserving bytes; malformed arguments rejected.
- `git diff --check` and clean-tree/CI verification recorded in delivery summary.

## N. Known limitations, accepted risks and deferred work

- **Static-only independent audit:** shell denied; operator ran runtime gates. No external penetration test or security certification.
- **No external fuzzing/proof/coverage:** deterministic in-tree property/adversarial tests only.
- **Benchmark scope:** local single environment, 3 repetitions, no cache pinning/warmup, setup excluded, spool disk uninstrumented; observations not production stress limits.
- **Accepted integrity/security limits:** AUDIT3-009 unkeyed BLAKE3 is consistency/integrity not authenticity; coherent rewrite/store tampering in operator-trusted filesystem is outside protection; legacy evidence stays `legacy_migrated_internal_only` and is never upgraded; trusted-parent TOCTOU; plaintext crash residue possible for temp output/spools; manifest-last publication is not two-file atomic; no signing/external anchoring.
- **Analysis limits:** observational compare is not detection/diagnosis/PASS-FAIL; shared Phase 5.3 primitives are reexecuted (not a separate implementation); byte/record `last_affecting_transformation` is record-level while field attribution is pointer-targeted; ambiguous/untraceable attribution returns `unknown`; duplicate copies are not field-diffed; `output_verified` is independent of step verification and overall `verified` fails if any issue exists.
- **Deferred:** Phase 6 and all detection/Sigma/diagnosis/UI/network/schema/dependency work require separate explicit authorization and were not started.

## O. Recommendation

Proceed to Phase 6 only after explicit authorization. Within Phase 5 scope, the system is ready as a hardened, documented, locally benchmarked and test-covered experiment/integrity tool; do not represent it as production-certified, externally fuzzed or detection-validated.

## P. Delivery summary

- Scoped Phase 5.7 commit on `main`, pushed to `origin/main`; final commit SHA, GitHub Actions run ID and success conclusion are recorded in the delivery response, with clean tree and HEAD synced to `origin/main`.
- Baseline CI `49774767993` (success) covered Phase 5.6 commit `569ff8f...`; final CI must cover the new commit.

## Q. Final verdict

**PASS — within the Phase 5.7 hardening/benchmark/documentation/closure scope documented here.** No Critical/High audit finding remains open; Medium/Low findings are fixed or explicitly dispositioned and tested. The PASS verdict does not extend to production readiness, external fuzzing/security certification, detection/diagnosis capability or Phase 6.

## R. Implemented / tested / benchmarked / audited / documented separation

- **Implemented:** audit remediations and hardening across definition validation, manifest invariants, compare pre-gate and attribution/classification, transform writer/spool/pointer/reorder, temp randomization, store/definition nonblocking checks, CLI diagnostics, benchmark tooling and closure documentation.
- **Tested locally:** 387 tests pass (376 baseline + 11 new), including deterministic property/adversarial and regression tests; fmt/clippy/release build and end-to-end CLI benchmark workflows pass.
- **Benchmarked locally:** 3-repetition release measurements for definition validation, engine scenarios and 7 datasets × run/verify-self/verify-store/compare, recorded in `benchmark-results.json` with environment/methodology/limitations.
- **Audited:** independent static review (shell denied) of complete Phase 5; no Critical/High findings, all findings dispositioned.
- **Documented:** all live Phase 5/README/AGENTS/SECURITY/ADR/status/index docs updated; ADR-0023 accepted; historical reports preserved.

## S. Deferred / not verified separation

- **Deferred:** Phase 6 detection/diagnosis/Sigma/normalization/UI/network/signatures/schema or dependency upgrades — not started.
- **Not verified:** external fuzzing corpus/sanitizer run, formal verification, coverage percentage, production stress/capacity guarantees, external security certification/penetration test, dependency CVE scan (`cargo-audit`/`cargo-deny`/`gitleaks`/`trivy` unavailable), runtime behavior on platforms other than this local environment, and independent runtime execution by the auditor (static-only due shell denial).
