# Phase 6.2 — Multi-Stage Pipeline Diagnosis Implementation Report

**Status:** Implemented and locally verified (2026-12-17). **PASS for Phase 6.2 scope**; not production readiness. This is the Phase 6.2 implementation report required by the phase brief (sections A–S). No Phase 6.3 / detection impact / Sigma implementation was started.

## A. Executive result and verdict

**Verdict: PASS (Phase 6.2 scope).** The two-stage Phase 6.1 pilot is extended to deterministic strict-linear multi-stage diagnosis over verified read-only captures, with explicit cross-stage correspondence, boundary contracts, earliest observed divergence, restoration/reappearance observations, conservative ambiguity/duplication/unlinked handling and reproducible local benchmarks.

- Implemented: v2 bundle/graph parser/verifier, multi-stage correspondence, per-boundary semantic evaluation, earliest/first observations, explicit-chain restoration, deterministic diagnosis report, CLI `capture diagnose`, auto-dispatch `capture validate` for v1/v2, ADR-0025 and docs.
- Tested: **429 tests passing, 0 failed, 0 ignored** (416 baseline + 11 API + 2 CLI). Existing Phase 5/6.1 contracts and tests remain green.
- Audited: independent static review findings are recorded in §O; runtime gates were run by the operator (audit execution restrictions disclosed there).
- Benchmarked: local release workloads 3–8 stages, 100–10,000 records/stage; raw JSON in [pipeline-benchmark-results.json](pipeline-benchmark-results.json).
- Not implemented: detection execution/Sigma, DAG branching/merging, live collector capture, raw malformed capture outside valid AEGIS evidence, authentication/signing, UI/network/schema changes.
- **PASS does not mean production readiness**, external certification, causal root-cause proof or formal verification.

## B. Initial repository state and baseline

- Baseline branch `main`, clean working tree, `HEAD == origin/main` at `9748b78a15cb1e15cb6911c7281bb26a9ee5ab3c` (`feat(phase6.1): implement two-stage capture comparison`), confirmed as ancestor of current HEAD.
- Read `AGENTS.md`, Phase 6 index, Phase 6.1 report/ADR-0024, all Phase 6.1 reference docs, `src/capture.rs`, `src/store.rs`, `src/replay.rs`, `src/cli.rs`, hashing/validation modules, tests and benchmark tooling before editing.
- Baseline suite: 416 passing tests; Phase 6.1 v1 `aegis.capture.bundle/v1`, `compare`, reports, exit codes 32/33, read-only no-sidecar SQLite path and all Phase 5 contracts/golden vectors preserved.
- Working tree clean before Phase 6.2 edits; no unrelated user changes encountered or discarded.

## C. Architecture decision and ADR

[ADR-0025](../decisions/0025-multi-stage-linear-capture-diagnosis.md) (Accepted for Phase 6.2):

1. Strict linear pipelines only: 3..=16 stages, exactly N-1 adjacent ordered boundaries; no DAG/branching/merge/cycles.
2. New versioned `aegis.capture.bundle/v2`; v1 format/behavior untouched; v2 uses new hash/ID domains and keeps the closed `aegis.capture.contract/v1` per boundary.
3. Explicit correspondence only; no content/hash/position inference; defined one-to-many duplication only when same source+key; duplicate key across sources = ambiguous; many-to-one/conflicting/duplicate claims rejected.
4. Deterministic `aegis.capture.diagnosis-report/v1`, earliest observed divergence, bounded restoration over explicit unambiguous chains, no causality/root-cause claims.
5. Read-only existing Phase 6.1 evidence/path/no-sidecar controls, no SQLite schema migration, no new dependency, no unsafe code.
6. `capture validate` auto-detects v1/v2; `capture compare` remains v1; new `capture diagnose` is v2-only; exits 0, 2–31 unchanged, additive 32/33 reused.

Alternatives rejected: general DAG (branch/merge can lack a unique earliest path and require larger semantics); external stitching of v1 comparisons (loses cross-boundary history/binding); content/position/automatic matching (unsafe under identical payload/drop/reorder); silent conflict resolution; schema tables for stage history.

## D. Multi-stage data model

- Pipeline identity: `pipeline_id` (ASCII id 1..=64, `[A-Za-z0-9._:-]`).
- Ordered stages: 3–16 unique `{stage_id, store_path, ingestion_id}` records, each verified as existing read-only evidence; stage identity is independent of display position.
- Boundaries: exactly one per adjacent stage pair, unique `boundary_id`, explicit `from_stage`/`to_stage`, `links[]` and unchanged v1 `contract`.
- Each boundary link is `{key, from_record, to_record}` with opaque printable-ASCII key rules and record indices checked against verified stage record counts.
- Evidence availability/verification: every stage is opened with `ReplaySource::open_with_summary_no_sidecars` (immutable read-only SQLite URI, refused existing sidecar files, schema/evidence verification); reports include each `CaptureStageSummary` (`verification_level`, `ingestion_state`, source contract/hash, evidence hash, byte/record/empty-line counts).
- Graph violations (missing/reordered/duplicate/skipped/branching boundaries, duplicate stages, wrong stage references) are rejected as exit 32; path/alias conflicts exit 3.

## E. Bundle and contract compatibility

- v1 `aegis.capture.bundle/v1`, `validate`/`compare` behavior, reports and golden vector unchanged. `capture validate` now dispatches by the strict `bundle_contract` field to the v1 or v2 validator while retaining bounded single-file reads/checks. `capture compare` remains v1-only and rejects v2 (exit 32).
- v2 fields are exactly `bundle_contract`, `bundle_id`, `pipeline_id`, `stages`, `boundaries`; strict JSON (UTF-8/no BOM/no duplicate/unknown keys/depth ≤127), raw/canonical body ≤16 MiB.
- v2 identity: `aegis.capture.bundle-hash.v2\0` over canonical body excluding `bundle_id`, and `aegis.capture.bundle-id.v2\0`; pinned golden hash `blake3:29259cfbe1b427b9db3e4deae59689fbb299f82b58719b241aa495d738ccc27b`, ID `bnd_310b69afe80296eacbe3154a3ac82616`.
- Contract: each boundary reuses the closed v1 vocabulary (`preserve`, `rename`, `remove`, fixed `add`, exact integer⇄string conversions, strict uppercase-T `timestamp_normalize` with UTC/offset/fraction-width rules, UTF-8 scalar `truncate`). Rule IDs are unique per boundary, may repeat on different boundaries, total rules across boundaries ≤256. No new semantic relation or script/regex language was added.
- Reference: [pipeline-bundle-format.md](pipeline-bundle-format.md).

## F. Correspondence model and ambiguity handling

Implemented and tested behaviors:

| Declaration / pattern | Result |
|---|---|
| One unique source → one unique target | Normal pair classification and contract evaluation. |
| Same source + same key → multiple distinct targets | Explicit one-to-many duplication; source bucket `explicit_duplication_source`; each target independently compared; extra copies counted in `duplicated_target_records`/`explicit_duplication_groups`; copies may later drop/change independently. |
| Same key across different source records | All links with that key are `ambiguous`; no contract evaluation, no byte comparison and no lineage/restoration edge. |
| Many-to-one (same target referenced more than once) | Rejected (exit 32, `CAPTURE_BUNDLE_INVALID`). |
| Same source with different keys | Rejected as conflict (exit 32). |
| Exact duplicate link declaration | Rejected (exit 32). |
| Record not referenced on one side | Counted `unlinked` on that side; `disappearance` on source side, `appearance_without_continuity` on target side. No proof of event loss/creation and no automatic reconnection. |
| Identical payloads with different keys | Never merged by content; remain separate/unlinked/ambiguous per explicit claims. |
| Reordered records | Paired solely by explicit key; reorder never breaks pair matching. |

No payload value, hash, timestamp, order or similarity is used as an identity fallback. Unlinked/ambiguous records cannot seed restoration continuity across the missing/ambiguous boundary.

## G. Semantic contract implementation

- Per boundary, v1 canonical JSON/JSON Pointer/coverage/evaluator logic is reused. Closed statuses remain `declared_and_satisfied`, `declared_but_violated`, `undeclared_change`, `unknown`, `unsupported`.
- Pair classification precedence is unchanged: `matched_unexpected_change` (contract violation or undeclared structural diff) → `matched_unknown` → `unsupported` → `matched_expected_change` → `matched_representation_only` → `matched_unchanged`.
- Rule findings capture bounded pointer/related pointer, type/length summaries, status/reason and rule ID per boundary; undeclared structural diffs are emitted as `observed` findings using the same status vocabulary; parse-incompatible JSON payloads use `unsupported` with `rule_evaluations=null` and a parse finding.
- Contract-only violations with no record byte/structural difference are counted in findings/contract statuses without inventing a record-level earliest divergence.
- `has_unknown`/`has_unsupported` per pair are tracked separately from overall classification so `first_observations.unsupported_transformation`/`unevaluable_boundary` remain observable even when another rule drives the pair's precedence; aggregate count fields remain complete.

## H. Earliest observed divergence algorithm

- All per-boundary links are evaluated in deterministic order; unlinked records are counted by sorted index.
- `earliest_observed_divergence` selects the earliest observable category by `(boundary index, from_record_index, to_record_index)` among:
  - `unexpected_transformation`,
  - `evidence_insufficient` (matched unknown/unevaluable),
  - `unsupported_transformation`,
  - `disappearance`,
  - `ambiguous_correspondence`.
- Expected transformations, explicit duplication, appearance without continuity and restoration observations never become the earliest divergence field; they are reported separately in `first_observations`.
- Each first observation is independently minimized/recorded with boundary ID/from/record indices/classification/reason; duplication uses source record with `to_record_index=null`; disappearance uses source with `to_record_index=null`; appearance uses `from_record_index=null` and target index.
- The report includes only captured-boundary observations; no causal/origin claim is encoded in field names or limitations.

## I. Reversion, disappearance, duplication and reappearance semantics

- Restoration analysis traverses only explicit, unambiguous links (normal and explicit-duplication branches). Missing/disappearance edges and ambiguous links break chains; later records without incoming unambiguous links are roots, counted as appearance without continuity.
- A path records its first divergence boundary (`matched_unexpected_change`, `matched_unknown`, `unsupported`). On a subsequent boundary, changed JSON Pointers between previous/current records are compared with earlier nodes on the same path excluding the immediate previous node; a match (canonical value or both absent) emits `value_matches_earlier_capture` with current boundary, restored-to earlier stage, first divergence boundary, bounded pointer and record/stage indices.
- Earlier divergence is never cleared by restoration; counts retain it. The restoration boundary itself is still independently classified/findings-recorded.
- Explicit duplicate copy paths can yield independent restorations; copies that later drop are simply unlinked/disappearance observations.
- Reappearance after a missing stage is not linked to the prior record even if payload-identical; no restoration is fabricated across the gap.
- Observations are deduped by boundary/record pair/pointer, capped at 500, with traversal visits capped at 1,000,000 and truncation flag; aggregate restoration count is retained.

## J. CLI and report format

- `aegis capture validate <BUNDLE> [--format text|json]`: auto-detect v1/v2; returns `aegis.capture.validation-report/v1` or `/v2`.
- `aegis capture compare <BUNDLE> [--format text|json]`: unchanged v1 two-stage compare (`aegis.capture.report/v1`); v2 rejected (exit 32).
- `aegis capture diagnose <BUNDLE> [--format text|json]`: new v2 linear diagnosis (`aegis.capture.diagnosis-report/v1`), deterministic JSON/text from the same report, no raw values/paths/timestamps/random data, success/differences exit 0.
- Report fields include report/bundle/pipeline/contract IDs, stage evidence summaries, per-stage incoming/outgoing counts, per-boundary counts/byte comparison/contract statuses, aggregate counts, earliest observed divergence, first observations, restoration observations (bounded), findings (≤500), record details (≤500), truncation flags and fixed limitations.
- Exit mapping preserves 0,2–31; additive 32 (invalid bundle/graph/contract/correlation/limits/wrong version), 33 (comparison/diagnosis/report-size failure); inherited evidence codes 12/13/14/15/21/22/23 and path/I/O 3. Rendered report >4 MiB fails closed with no partial stdout; stderr sanitized `error[CODE]: ...`; stdout broken-pipe convention unchanged.
- Reference: [cli-capture-pipeline.md](cli-capture-pipeline.md), [pipeline-bundle-format.md](pipeline-bundle-format.md).

## K. Evidence integrity and security hardening

- Read-only immutable SQLite evidence path reused for all stages; existing WAL/SHM/journal sidecars or metadata errors fail closed before open; legacy migration never occurs, legacy levels never upgraded.
- Bundle/store/sidecar canonical alias checks rejected for all stages; symlinks/hardlinks to another stage's evidence detected via canonical/equivalent path checks; non-regular directories/FIFOs/devices rejected before blocking; bounded nonblocking bundle read.
- Strict parsing/bounds: raw & canonical bundle 16 MiB; 3–16 stages; exact adjacent boundaries; 100,000 total links; 100,000 links / 256 total contract rules per bundle; key/ID/path/pointer limits inherited from v1; depth 127; no BOM/duplicate/unknown fields.
- Report size cap 4 MiB (serialization and text/JSON renderer), 500 findings/500 details/500 restorations, pointer truncation 512 bytes, restoration traversal cap; no raw sensitive values by default.
- No new dependency, no Cargo/lockfile/MSRV change, no SQLite schema change, no `unsafe`, no network/commands/script evaluation; no temp/spool files are created by validation or diagnosis.
- Trust limits/non-claims: [pipeline-trust-and-limitations.md](pipeline-trust-and-limitations.md).

## L. Tests and regression results

**Final full suite: 429 passed, 0 failed, 0 ignored** (`cargo test --locked`; 35 test binaries/groups).

New Phase 6.2 tests (13: 11 API + 2 CLI):
- `tests/capture_pipeline_api.rs` (11):
  1. four-stage expected rename, unexpected changes, field/value restoration and repeated report determinism;
  2. three-stage explicit duplication, ambiguous key group, unlinked disappearance/appearance, identical records and record/finding detail caps;
  3. malformed strict-linear graphs and unsupported correspondence rejected (two-stage v2, missing/wrong-order/branch boundaries, duplicate stage IDs, many-to-one/conflicting links);
  4. semantic unknown/unsupported statuses, value restoration and conservative first observations;
  5. report caps (501 records), aggregate completeness, 17-stage limit and >256-rule limit;
  6. path aliasing/WAL/sidecar/duplicate-boundary/unknown-field rejection and no sidecars after clean diagnosis;
  7. symlink/hardlink/BOM/duplicate JSON keys/sparse oversized bundle rejection;
  8. pinned v2 golden hash/ID vector;
  9. boundary-scoped rules, invalid record references and >100,000-link limit rejection;
  10. contract-only violations/unknown on unchanged records (finding/status recorded, no fabricated observed first divergence/earliest/restoration);
  11. restoration cap/truncation (>500 candidates) and >1,024-byte generated pointer tokenization/truncation.
- `tests/cli_capture_pipeline.rs` (2):
  1. real CLI 4-stage fixture with preserved record, expected rename, intermediate unexpected change with restoration, disappearance, explicit duplication, appearance without continuity, ambiguous links, reordered record and multiple divergences; asserts validate auto-dispatch v2, repeated JSON byte identity, text rendering including `related_pointer`, v2 rejection by `compare`, store/bundle immutability, no sidecars and report fields;
  2. explicit v1 compatibility through CLI (`validate` report v1, `compare` report v1, `diagnose` exits 32).
- Existing 416 Phase 4/5/6.1 tests all still pass; no existing test removed/weakened/skipped; v1 golden vector/report behavior intact.

## M. Real end-to-end validation (actual commands and outputs)

Executed against built release binary (`target/release/aegis`) on real temporary SQLite evidence stores outside the repository; fixture and outputs generated in a temporary directory and removed/left outside repo:

```text
target/release/aegis store init <TMP>/raw.db
target/release/aegis store init <TMP>/collector.db
target/release/aegis store init <TMP>/normalizer.db
target/release/aegis store init <TMP>/storage.db
target/release/aegis ingest --root <TMP>/root-raw --store <TMP>/raw.db --format json data.jsonl
target/release/aegis ingest --root <TMP>/root-collector --store <TMP>/collector.db --format json data.jsonl
target/release/aegis ingest --root <TMP>/root-normalizer --store <TMP>/normalizer.db --format json data.jsonl
target/release/aegis ingest --root <TMP>/root-storage --store <TMP>/storage.db --format json data.jsonl
target/release/examples/capture_pipeline_bundle_seal <TMP>/body.json <TMP>/pipeline.json
target/release/aegis capture validate <TMP>/pipeline.json --format json
target/release/aegis capture diagnose <TMP>/pipeline.json --format json
target/release/aegis capture diagnose <TMP>/pipeline.json --format text
```

Observed results from the release run (full values in `/tmp/phase62-e2e-summary.json`; temporary fixture):

- Sealed bundle: ID `bnd_24625a99406fd0c0594bfb5cdae31d40`, SHA-256 `bd696a39c7f9d16eac416029f3b8e37e3cd9054e08c0da36886b7dfbf9655374`, `2,342` bytes.
- All four stores/bundle SHA-256 unchanged; no `-wal`/`-shm`/`-journal` sidecars; both JSON diagnosis runs byte-identical (`29,376` bytes, report SHA-256 `81046d40d0d13a43ecf683c2e160968a61baaa855bfcc8aed144913358d2b544`); text report `17,889` bytes.
- Validation: `report_contract=aegis.capture.validation-report/v2`, `status=valid`, `pipeline_id=cli-four-stage`, 4 stages, 3 boundaries, 20 link declarations, 18 unique keys, 18 unambiguous, 2 ambiguous, 1 duplication group, 1 duplicated target record, 7 rules.
- Diagnosis counts: 4 stages, 3 boundaries, 20 links, 18 unique keys, 18 unambiguous, 2 ambiguous, 1 duplication group, 1 duplicated target record, 5 disappearance observations, 1 appearance-without-continuity observation, 1 restoration observation, pair buckets unchanged=15/representation=0/expected=1/unexpected=2/unknown=0/unsupported=0/ambiguous=2, contract statuses satisfied=43/undeclared=2; 3 findings, 26 record details.
- Earliest observed divergence: boundary `raw-to-collector`, source record `3`, classification `disappearance`, reason `no_explicit_outgoing_link`.
- First observations: expected `raw-to-collector` rec1; unexpected `collector-to-normalizer` rec2; disappearance `raw-to-collector` rec3; duplication `raw-to-collector` rec4; ambiguity `raw-to-collector` rec6→7; appearance without continuity `collector-to-normalizer` target5.
- Restoration observation: boundary `normalizer-to-storage`, rec2→rec2, pointer `/note`, restored-to stage `collector`, first divergence boundary `collector-to-normalizer`, `value_matches_earlier_capture`.

The same four-stage fixture and scenarios are automated in `tests/cli_capture_pipeline.rs` (`cargo test --locked --test cli_capture_pipeline`), which passes with byte-identical JSON assertions and read-only/no-sidecar checks.

## N. Benchmarks and raw result location

- Runner: [`scripts/benchmark_phase6_pipeline.py`](../../scripts/benchmark_phase6_pipeline.py); seal example: [`examples/capture_pipeline_bundle_seal.rs`](../../examples/capture_pipeline_bundle_seal.rs); raw JSON: [`docs/phase6/pipeline-benchmark-results.json`](pipeline-benchmark-results.json); methodology: [pipeline-benchmarking.md](pipeline-benchmarking.md).
- Release CLI measured with `/usr/bin/time -f '%e %U %S %M'`, 3 repetitions, synthetic data outside repo, validate vs diagnose split, 8 workloads:
  - small_three_stage (3 stages, 100 records/stage, 200 links, 12 rules): validate 0.00 s / diagnose 0.01 s median (9,296 KiB RSS).
  - medium_three_stage (3, 2,000, 4,000 links, 12 rules): 0.05 s / 0.22 s (14,392 KiB).
  - large_three_stage (3, 10,000, 20,000 links, 12 rules): 0.34 s / 0.83 s (40,672 KiB).
  - high_unmatched_ratio (3, 2,000, 200 links): 0.02 s / 0.11 s (11,648 KiB).
  - high_ambiguity_ratio (3, 2,000, 4,000 all-ambiguous links): 0.04 s / 0.15 s (14,380 KiB).
  - many_semantic_rules (3, 1,000, 79 extra fields, 160 rules total): 0.22 s / 1.06 s (15,232 KiB).
  - four_stage_pipeline (4, 1,000, 3,000 links, 17 rules): 0.03 s / 0.10 s (12,756 KiB).
  - eight_stage_pipeline (8, 1,000, 7,000 links, 37 rules): 0.07 s / 0.23 s (19,536 KiB).
- All validate/diagnose repetitions were deterministic. Environment: Linux 6.8 x86_64, AMD Ryzen 5 PRO 5675U (12 visible CPUs), 31,617,712 KiB RAM, rustc/cargo 1.91.1. Exact binary SHA-256/git state/timestamp are recorded in JSON; benchmark was run with uncommitted Phase 6.2 tree (`git_dirty=true`, head `9748b78...`) while the release binary hash pins the measured code (`binary_sha256` `ecd3309ece56c5fa13d9423c9f849033dbded46fd4f53c4b7efcd792ad5f1a90`, `seal_helper_sha256` `b8d02e94f5101eb84eaf449c6c7cf8b2eb4cb94396eb973e5d8fa627d4877cc3`, timestamp `2026-12-17T11:19:11Z`). Internal phase timings are not instrumented; the validate/diagnose difference is a derived end-to-end overhead. No production throughput/SLO claim is made.

## O. Independent audit findings and dispositions

The independent `security-auditor` review was **static-only** because its shell execution permission was rejected by the harness; it did not run tests, clippy, benchmarks or runtime probes. The operator executed all runtime gates and remediations below on the final code. The audit found **no Critical or High findings** and confirmed the strict graph validation, explicit-only correspondence, deterministic ordering, privacy bounds, path/sidecar checks, read-only evidence handling and v1 compatibility.

| Severity | Finding | Disposition |
|---|---|---|
| Medium | Unchanged records with a contract-only violation/unknown/unsupported rule were classified as contract drift and also populated observed first observations, earliest divergence and restoration anchors even with no payload/structural/framing difference. | **Fixed.** Pair changes now gate first observations, earliest candidate insertion and restoration edge classification on an actual observed difference (`!payload_equal || !terminator_equal || structural_equal == Some(false)`); contract statuses/findings/pair counts remain reported. Regression test 10. |
| Medium | Restoration traversal could do unbounded repeated record reads/parses per generated pointer, inserted dedup keys before respecting the 500-observation cap, and set truncated only after extra work. | **Fixed.** Each path node is read once and parsed/cached; evidence-read errors propagate; the cap is checked before dedup insertion; dedup is bounded to stored observations; traversal stops at cap and retains the 1M visit cap. Counts report stored observations (lower bound when truncated). Regression test 11 (550 restoration candidates => 500 stored/truncated). |
| Low | Restoration skipped generated JSON Pointers longer than the 1,024-byte contract pointer limit. | **Fixed.** Internal unlimited RFC 6901 tokenizer for generated diff pointers (contract pointers remain limited); report pointer is bounded to 512 bytes with truncation flag. Regression test 11 (>1,024-byte restored field). |
| Low | `validate_capture_bundle_any` double-read the bundle across dispatch/validation and echoed an arbitrary unsupported contract string. | **Fixed.** Single read then byte-based validation for v1/v2 (`prepare_capture_bytes`/`validate_capture_bundle_bytes`, `prepare_pipeline_bytes`/`validate_pipeline_bundle_bytes`); unsupported-contract errors are neutral. Existing v1/v2 and CLI tests cover dispatch and rejection. |
| Low | v2 byte/structural difference totals used saturating addition rather than v1-style checked failure. | **Fixed.** `evaluate_pair` returns `Result` and uses `checked_add` mapped to `CAPTURE_COMPARISON_FAILED` (33). No practical fixture can reach `u64` overflow under the 16 MiB bundle/limit caps; verified by code review/build and existing error-exit tests. |
| Low | CLI diagnosis text omitted `related_pointer` and its truncation flag used for rename rules. | **Fixed.** Text renderer includes sanitized `related_pointer`/`related_pointer_truncated`; CLI e2e asserts `related_pointer=/new`. |
| Low | Restoration traversal swallowed evidence-read errors with `.ok()` instead of propagating them. | **Fixed.** `dfs_restoration`/root traversal return `Result<(), CaptureError>` and propagate `get_record` errors; JSON parse-incompatibility remains conservatively `None`/unsupported as designed. |
| Low | Coverage gaps for explicit v1 CLI compatibility, contract-only unchanged records, oversized generated pointers and restoration cap. | **Fixed.** Added tests 10–11 and CLI test 2; existing 416 tests remain green. |
| Info | Seal example argument handling/output atomicity and benchmark `--output` overwrite/TOCTOU are operator-local helpers, not production paths. | **Dispositioned.** Examples open inputs bounded/nonblocking and outputs with `create_new` refusing overwrite; benchmark recognises existing `--work-dir` refusal and writes an operator-selected results file (overwrite by design, local trusted operator); no cloud/privileged surface. Documented in benchmark/trust docs; no further hardening required for Phase 6.2 scope. |

All Critical/High items: none. Medium/Low items fixed or explicitly dispositioned; full local gates, release build and benchmarks were rerun after remediation (see §L/§M/§N).

## P. Documentation changes

Created:
- `docs/decisions/0025-multi-stage-linear-capture-diagnosis.md`
- `docs/phase6/pipeline-bundle-format.md`
- `docs/phase6/pipeline-diagnosis-semantics.md`
- `docs/phase6/cli-capture-pipeline.md`
- `docs/phase6/pipeline-trust-and-limitations.md`
- `docs/phase6/pipeline-benchmarking.md`
- `docs/phase6/phase6-2-report.md` (this report)
- `docs/phase6/pipeline-benchmark-results.json`
- code/Tests/examples/scripts as listed below.

Updated live docs: `docs/README.md`, `README.md`, `README.es.md`, `AGENTS.md`, `SECURITY.md`. Historical Phase 0–6.1 reports/audits remain unchanged.

Code/files:
- Added `src/capture_pipeline.rs`; wired `src/lib.rs`, re-exports/helpers in `src/capture.rs`, v2 hash domains in `src/hashing.rs`, CLI commands/renderers in `src/cli.rs`, tests `tests/capture_pipeline_api.rs`, `tests/cli_capture_pipeline.rs`, example `examples/capture_pipeline_bundle_seal.rs`, benchmark `scripts/benchmark_phase6_pipeline.py`, results JSON.
- No `Cargo.toml`/`Cargo.lock`, migration, SQLite schema, existing golden vector or historical report changes.

## Q. Git commit, push and GitHub Actions result

Final scoped commit, `origin/main` push (no force-push/history rewrite), GitHub Actions run conclusion, HEAD synchronization and clean-tree verification are recorded in the delivery response after final gates.

## R. Explicit limitations and deferred work

- Strict linear 3–16 stages only; no DAG/branch/merge/cycle semantics.
- Captures must be existing valid AEGIS evidence; arbitrary malformed/non-JSON raw capture is deferred; parse-incompatible records within valid evidence are `unsupported`.
- Empty-line frames are counted per stage, not paired; explicit link keys are claims, not authenticated identity; value restoration is an observation, not legal/causal continuity proof.
- Unlinked disappearance/appearance counts mean missing explicit correspondence per side, not proven event loss/creation.
- No root-cause diagnosis, external component behavior proof, authenticity/signing, detection execution/Sigma, live collector/UI/network/cloud dependency, JSON Schema store change, or production stress guarantee.
- Benchmark separation is validate vs diagnose end-to-end, not internal microprofiling; no CPU pinning/warmup; local machine only.
- No external fuzzing/formal verification/coverage claim; tests are deterministic oracle/adversarial fixtures + baseline regression.

## S. Remaining risks and recommended next phase

- Largest residual risk is misuse of observations as root-cause/provenance proof: reports and docs explicitly state captured-boundary limits; future work must keep strict nomenclature.
- Contract expressiveness may need deliberate expansion only through a reviewed versioned closed vocabulary; do not drift into arbitrary scripts/normalizers.
- Large multi-stage/duplicate graphs are bounded by caps and restoration visit budget; monitor performance only if workloads approach declared limits.
- Recommended next gate (separate authorization): Phase 6.3 detection-impact feasibility/hardening spike (pinned local backend execution/outcome-manifest contract, no Sigma engine reimplementation), or additional hardening/closure only after user demand; DAG/live capture/signing/raw capture remain deferred.
