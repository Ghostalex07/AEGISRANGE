# Phase 6.3 — Detection Impact Feasibility & Local Backend Evaluation Report

**Status:** Implemented and locally verified feasibility spike (2026-12-18). **Verdict for Phase 6.3 scope: CONDITIONAL GO.** Not production readiness, not a new detection engine/SIEM/Sigma implementation, not proof of root cause or rule correctness.

## A. Executive result and verdict

**CONDITIONAL GO.** A real, locally executable open-source Sigma detection backend — **Zircolite v4.11.0** — was selected, pinned, integrated through a narrow adapter, and validated on a controlled three-stage synthetic pipeline. Actual Sigma rules executed, produced machine-readable outcomes, changed across stages in correlation with Phase 6.2 telemetry observations, and produced byte-identical outcome/comparison results on repetition. No Cargo/dependency, SQLite schema, migration, unsafe or Phase 5/6.1/6.2 contract changes were made.

Conditions/limits for broader integration:
1. Zircolite is an operator-supplied external standalone distribution (large bundled Python runtime), not vendored and not a mandatory CI dependency; version/hash verification is not code signing/sandboxing.
2. Rule support/correlation semantics beyond the tested native Sigma JSONL case remain backend-owned and not exhaustively validated; unsupported/partial outputs must continue to fail closed or compare as incomplete.
3. Detection outcome changes are evidence-bound observations, not causation, missed-incident proof, false-negative rates or rule correctness verdicts.

- Implemented: strict experiment/outcome/comparison contracts; pipeline inspection helper; Zircolite adapter; CLI `detection validate|run|compare`; correlation report; fixture/rules; seal example; benchmark runner; ADR-0026 and docs.
- Tested: **441 tests passing, 0 failed, 0 ignored** (429 prior + 11 detection API + 1 detection CLI); real Zircolite end-to-end executed separately; deterministic repeats verified.
- Benchmarked: 5 workloads × 3 reps with real backend; raw JSON in [detection-benchmark-results.json](detection-benchmark-results.json).
- Audited: independent static review (shell denied; operator reran gates) found no Critical; one High, five Medium and seven Low findings were fixed/dispositioned in §N.
- Not implemented: native/Sigma parser/engine, SIEM, live collection, network services, UI, distributed execution, automatic root-cause/remediation, arbitrary scripts, persistence in SQLite, signing/key management.

## B. Initial repository state and baseline

- Confirmed clean `main`, synchronized with `origin/main`, at `8af99a7f7522accc9c791c43879d6bfe42e6e141` (`feat(phase6.2): implement multi-stage pipeline diagnosis`), ancestor of delivered HEAD.
- Read Phase 6.2 report, ADR-0025, pipeline bundle/diagnosis/CLI/trust docs and inspected actual capture pipeline, hashing, replay/evidence, CLI and test code before changes.
- Environment had no installed `sigma`, `chainsaw`, `hayabusa`, `yara` or `pipx`; Zircolite v4.11.0 standalone Linux x64 release was downloaded outside the repository, SHA-256 verified, extracted under `/tmp/opencode/phase63-zircolite/`, and exercised as the real backend.
- Cargo dependencies/MSRV (`1.91`, edition 2024), bundled SQLite schema `aegis.store/v1`, existing golden vectors and `#![forbid(unsafe_code)]` unchanged.

## C. Architecture decision and ADR

- [ADR-0026](../decisions/0026-local-detection-backend-integration.md) accepted for the bounded local feasibility integration: Zircolite v4.11.0, opt-in adapter, external canonical artifacts, no SQLite detection history, no native engine/parser, additive error codes.
- Backend selection evidence and rejected alternatives are in [detection-backend-evaluation.md](detection-backend-evaluation.md).
- Distinct BLAKE3 domains were added for detection experiment/backend config/ruleset/input projection/outcome/backend executable hashes; no existing domain was reused. Golden experiment vector: hash `blake3:1d48e62130c60b55dcff1e59f5507c1bb68835db069bca66d0842fbafd4187e6`, ID `det_d8e812245fe8b7f8a9edf7f48a8c1aea`.

## D. Backend evaluation and selection

| Candidate | License | Scope/result |
|---|---|---|
| **Zircolite v4.11.0** | LGPL-3.0-or-later (code); bundled rules keep their sources' licences | **Selected.** Standalone offline Linux x64; JSONL/JSON/CSV/XML/EVTX/Auditd/Sysmon; native Sigma YAML/directory or compiled JSON; machine-readable detection JSON + performance JSON; version pinning and SHA-256 verification possible; deterministic tested detections; Python dependency bundled (large archive ~97 MB). |
| Chainsaw v2.18.1 | GPL-3.0 | Rejected for this phase: Windows forensic artefact hunting/EVTX focus; heavier integration for general JSONL pipeline stage telemetry. |
| Hayabusa v4.5.2 | Reciprocal Public License 1.5 | Rejected: Windows event-log/EVTX threat hunting/timeline focus and reciprocal licence constraints; not a generic JSONL stage backend. |
| Sigma CLI v4.2.0 / pySigma v2.5.0 | LGPL-2.1 | Rejected as execution backend: parse/translate/convert only, no detection execution/outcome evaluation. |

Verified Zircolite properties: `--version` prints `Zircolite - v4.11.0`; standalone release archive SHA-256 checked against published `SHA256SUMS` (`461ff87d...`); exit 0 may mean complete **or partial** scan, so adapter checks `--performance-json` top-level `status == complete`; `--nolog` suppresses detections and is not used; detection JSON rule objects expose `id` and `matches[].row_id`; malformed rule missing `id` can execute with empty id, so adapter rejects missing/empty ids rather than fabricating identity. No assumption is made that Sigma conversion is portable across backends.

## E. Detection experiment model and contract

Contract `aegis.detection.experiment/v1` is a strict, canonical, bounded external descriptor bound to an existing Phase 6.2 v2 pipeline bundle, one regular native Sigma ruleset file, and the exact supported backend name/version/config profile. It contains no executable path, shell command, URL, script or plugin configuration; per-field schema and validation are in [detection-experiment-contract.md](detection-experiment-contract.md). Validation never executes the backend. Experiment ID uses `det_` + 32 hex; limits are 64 KiB descriptor, 1 MiB ruleset, bounded regular nonblocking reads and strict JSON/depth/duplicate-key/unknown-field rejection.

## F. Detection outcome manifest

Contract `aegis.detection.outcome/v1` is a bounded canonical artifact per execution (8 MiB max, exclusive no-replace publication, existing target refused), binding experiment/pipeline/ruleset/backend/config/executable/stage/evidence/projected-input identities. It records `complete` vs `partial`, raw backend scan status/exit code, rule error count, safe diagnostics, rule IDs, match counts and 0-based stage record indices only — no raw event payloads, paths, hostnames, timestamps or stderr bodies. Zero matches with complete scan is distinct from partial/error/invalid output. Details: [detection-outcome-manifest.md](detection-outcome-manifest.md).

## G. Backend adapter, reproducibility and security boundaries

- Operator supplies `--backend <PATH>`; bundle/experiment cannot select an executable. Adapter checks regular executable + exact version string, records the BLAKE3 domain-separated executable hash (`aegis.detection.backend-executable.v1`, not a signature/trust proof) and re-hashes it after execution, invokes via structured process API (no shell), controlled minimal environment (`TZ=UTC`, `LANG/LC_ALL=C`, `PYTHONHASHSEED=0`, private `HOME/TMPDIR`), private temporary working directory, explicit arguments, no `--nolog`, timeout 120 s, bounded stdout/stderr/detection/performance outputs, and cleans temp files best-effort.
- Source evidence is read-only; stage input is a verified projection: non-empty payload + LF per record in order, empty-line frames omitted but counted and checked against summary; projected input hash/bytes are recorded. Raw framing/empty lines are not changed in evidence.
- Backend output is strictly parsed; missing/duplicate/empty rule IDs, invalid/duplicate/out-of-range row indices, count mismatch, malformed/oversized output, version mismatch, nonzero exit, timeout or partial status are handled distinctly (35 execution failure, 36 invalid outcome, 34 invalid experiment, inherited evidence errors preserved; comparison rejects partial outcomes).
- Trust limits: external backend process is trusted local software; hashes are unkeyed integrity identifiers, not authenticity; no sandbox/network confinement of the backend is claimed; temp residue may remain plaintext after crash. Full threat statement: [detection-trust-and-limitations.md](detection-trust-and-limitations.md).

## H. Detection outcome comparison and telemetry correlation

`detection compare` is read-only. It requires exactly one complete valid outcome per pipeline stage, verifies all bindings and recomputes stage projection identities, runs Phase 6.2 diagnosis read-only over the same verified pipeline, and emits deterministic `aegis.detection.comparison-report/v1` JSON/text. It reports changed rule-boundary entries, preserved/lost/gained matches, lost/gained matches without correspondence, ambiguous correspondence counts, bounded per-rule details and conservative telemetry observation codes (`detection_matches_preserved`, `telemetry_unexpected_change_at_boundary`, `telemetry_earliest_observed_divergence_here`, `telemetry_disappearance_at_boundary`, `telemetry_duplication_at_boundary`, `unlinked_matched_record_correspondence_missing`, plus report vocabulary for other observed boundary conditions). It never uses the word/code "caused", never overwrites Phase 6.2 diagnosis, and treats record reordering via explicit correspondence, not payload matching.

## I. CLI

Implemented small explicit surface: `aegis detection validate <EXPERIMENT> [--format text|json]` (never runs backend), `aegis detection run <EXPERIMENT> --stage <STAGE> --outcome <FILE> --backend <PATH> [--format text|json]` (explicit execution; new outcome only), and `aegis detection compare <EXPERIMENT> --outcome <STAGE=FILE> ... [--format text|json]` (read-only correlated report). Details and exit mapping are in [cli-detection.md](cli-detection.md). Existing CLI/exit codes are unchanged; additive detection exits are 34/35/36.

## J. Controlled dataset and rules

Synthetic fixtures live under `fixtures/phase6_3/`: three 6-record JSONL stages exercising auth success/failure, root user, evil commands, field rename `User`→`username`, command truncation, record reordering, duplication and disappearance; five native Sigma rules in `rules.yml`. No real personal data. Details, expected changes, and reproduction commands: [detection-dataset.md](detection-dataset.md).

## K. Real Zircolite end-to-end validation

Executed real Zircolite v4.11.0 against three verified stores created from the fixture (exact commands/method in `detection-dataset.md`), backend outside repo under `/tmp/opencode/phase63-zircolite/`:

- Experiment validated and actual e2e result IDs/hashes: experiment `det_45cb7f5cca1127d5f1e026cfaf4d8313`, experiment hash `blake3:3c72016d035e6351ee3b6236326063f08f68b78532d94a75bed19ea1bbd6a4b5`, ruleset hash `blake3:d6bb9ac3c324bf4d08fc66619db63ab1172d316e2c14076675b44a3c95648729`.
- `raw`: complete, 4 rules / 5 matches (Evil [3,5], Root [2], Bob [1], LoginFailure [1]); repeated raw execution wrote byte-identical outcome manifest SHA-256 `8ad725c8019ae4d6410a6ee0af415b1dce5ba8d423311e4b123c36323daabd74`.
- `collector`: complete, 3 rules / 4 matches (Evil [3,5], Normalized Bob [1], LoginFailure [1]).
- `indexer`: complete, 2 rules / 2 matches (Normalized Bob [2], LoginFailure [2]).
- `compare`: deterministic repeated JSON output (SHA-256 `854b0f923d0c911c3fd9d1d0ac08c4510e25e0a3473fced74cd3123ff6f9df4f`), 2 boundaries, 8 rule-boundary changes, 4 changed, preserved 5, lost 3, gained 1, lost-without-correspondence 1, ambiguous 0; earliest raw-to-collector. Source stores/bundle/ruleset/experiment hashes unchanged; no SQLite sidecars created. This establishes real backend integration and outcome changes on the tested fixture, not rule correctness or security-incident causation.

## L. Tests and regression results

**Full suite: 441 passed, 0 failed, 0 ignored** (`cargo test --locked`; log `/tmp/phase63-final-tests.log`; 12 new detection tests: 11 in `tests/detection_api.rs`, 1 comprehensive CLI test in `tests/cli_detection.rs`).

- Contract tests: strict experiment/outcome schemas, unknown/duplicate fields, hashes, golden vector, no backend execution during validate, dependency-free fake backend adapter tests for success/zero/partial/wrong version/nonzero/timeout/malformed JSON/empty rule ID/bad row/huge stdout/stderr; comparison preserved/lost/gained/reorder/ambiguity/unlinked/binding mismatch/incomplete outcomes.
- Real backend tests/e2e executed with Zircolite v4.11.0 separately from fake executable unit tests; fake-adapter coverage is not presented as real backend validation.
- All 429 prior Phase 4/5/6.1/6.2 tests remain passing; no existing test removed/weakened/skipped; v1/v2 capture golden vectors and contracts preserved.

## M. Benchmarks and raw result location

Raw JSON: [`detection-benchmark-results.json`](detection-benchmark-results.json); methodology/limits: [detection-benchmarking.md](detection-benchmarking.md). Real Zircolite v4.11.0, 5 workloads × 3 reps, release CLI, `/usr/bin/time`; Zircolite dominated runtime (~2.59–4.46 s total per 3–4 stage run, peak ~69 MiB RSS); AEGIS validation ~0.00–0.03 s and compare ~0.01–0.21 s. Full table, binary/backend hashes, timestamp and limitations are in the docs/JSON; no production throughput claim.

## N. Independent audit findings and dispositions

The independent `security-auditor` review was **static-only** because shell execution was unavailable to the auditor; it inspected the implementation and tests without running builds/tests/probes. The operator executed all runtime gates, adapter/CLI tests, real Zircolite e2e checks, release build and benchmarks after remediation. **No Critical findings.** One High, five Medium and seven Low findings were dispositioned:

| Severity | Finding | Disposition |
|---|---|---|
| High | Outcome publication checked only the selected stage store, not sidecars of any stage store or experiment/bundle/ruleset/backend paths, allowing e.g. `--outcome <store>-wal` when absent. | **Fixed.** `check_outcome_target_conflicts` runs before temp work/publication and rejects outcome targets aliasing the experiment, pipeline bundle, ruleset, backend, every stage store and every `-wal`/`-shm`/`-journal` sidecar; publication still uses exclusive temp + no-replace rename. Regression test `outcome_target_conflicts_fail_closed_for_sidecars_and_pipeline_artifacts`. |
| Medium | Empty-line frame terminator handling could be inverted; valid empty-line frames carry LF/CRLF. | **Fixed/verified.** Projection counts every `record_index: None` frame as an empty-line frame, omits it from projection bytes/hash, and does not reject LF/CRLF terminators; test `empty_line_frames_are_counted_but_omitted_from_projection` passes. |
| Medium | Projection discarded the fresh verified `input_evidence_hash` and identity metadata, binding an earlier inspection snapshot to a later projection. | **Fixed.** `project_stage` checks fresh `input_evidence_hash`, verification level, ingestion state, source contract, full source hash, bytes/counts against the inspected stage before projecting, enforces record/empty-line limits, and emits the fresh identity; compare uses the same checks. |
| Medium | Timeout/output limits were checked only after backend exit; timeout killed only the direct child. | **Fixed.** Backend runs in its own Unix process group; timeout/limit/error kills the group (direct kill fallback), polls stdout/stderr/detection/performance file sizes during execution, and rejects overflow before completion. |
| Medium | Top-level `performance.json` status `complete` with missing/non-string or partial file statuses could produce a `complete` outcome. | **Fixed.** `parse_performance` requires a `files` array with string statuses in the closed vocabulary; failed/interrupted files are execution failures; missing/unknown status is invalid; any partial file sets `all_files_complete=false`, outcome and scan status become `partial`, and `backend_file_status_partial` is recorded. Test `top_level_complete_with_partial_file_status_is_not_complete`. |
| Medium | Version check was substring/loose-token based; docs described SHA-256 while code records a BLAKE3 executable hash. | **Fixed.** Version requires an exact trimmed line `v4.11.0` or `Zircolite - v4.11.0` (loose claims such as `not v4.11.0` rejected; test `loose_version_banner_claims_are_rejected`), executable is BLAKE3-hashed with its dedicated domain before and after execution, and docs now state BLAKE3 while release archive SHA-256 is clearly external distribution metadata. |
| Low | Outcome reader bounds/validation gaps (tautological projection byte check, unbounded counts, whitespace-only rule IDs, unsafe pre-cap allocations, weak backend identity strings). | **Fixed.** Projection bytes must be between record count and input cap; record/empty-line counts bounded; rule IDs must be non-blank printable; backend name/version use bounded ASCII identity validation; match/rule allocation caps checked before allocation; count checks are enforced. |
| Low | Compare rebuilt link sets inside every rule/boundary loop (O(rules×links)). | **Fixed.** Outgoing/incoming link sets are hoisted per boundary before the rule loop. |
| Low | Pipeline reload/diagnosis used `expect` and could panic on unexpected change. | **Fixed.** Missing stage outcomes, boundaries or telemetry entries return typed `DETECTION_OUTCOME_INVALID` errors; no panic path. |
| Low | Zero-match rules/outcomes semantics differed from docs. | **Dispositioned/documented.** Backend detection output lists only rules with matches; `rules[]` contains matched rules only, `matched_rule_count` and `total_matches` distinguish successful zero-match scans (`status=complete`, diagnostic `no_matches`) from omitted/unsupported rules (`rule_error_count`). Docs updated accordingly. |
| Low | Experiment/ruleset read failures were mapped to experiment-invalid 34 instead of inherited IO/path 3. | **Fixed.** `read_contract_input` maps access/open/read failures to IO exit 3 while size/schema issues remain definition-invalid where documented; pipeline validation errors retain inherited capture/evidence codes. |
| Low | Golden vectors covered experiment hash/ID but not all detection domains. | **Fixed.** Added pinned vectors for ruleset hash, backend config hash, executable hash, input-projection hash and outcome hash/ID; experiment vector remains pinned. |
| Low | Benchmark setup commands lacked timeouts and could overwrite `--output` silently. | **Fixed.** Script setup/run subprocesses have timeouts; existing `--output` is refused unless `--force` is given; work-dir refusal remains. |

All High/Medium findings were remediated before this report; no Critical/High remains. Audit was static-only and does not constitute external penetration testing or certification.

## O. Documentation changes

Created:
- `docs/decisions/0026-local-detection-backend-integration.md`
- `docs/phase6/detection-backend-evaluation.md`
- `docs/phase6/detection-experiment-contract.md`
- `docs/phase6/detection-outcome-manifest.md`
- `docs/phase6/cli-detection.md`
- `docs/phase6/detection-trust-and-limitations.md`
- `docs/phase6/detection-dataset.md`
- `docs/phase6/detection-benchmarking.md`
- `docs/phase6/phase6-3-report.md`

Fixtures: `fixtures/phase6_3/{raw,collector,indexer}.jsonl`, `fixtures/phase6_3/rules.yml`.
Code/tests: `src/detection.rs`, hashing/validation/lib/capture_pipeline/CLI wiring, `tests/detection_api.rs`, `tests/cli_detection.rs`, `examples/detection_experiment_seal.rs`, `scripts/benchmark_phase6_3.py`, `docs/phase6/detection-benchmark-results.json`. Live docs updated: `docs/README.md`, `README.md`, `README.es.md`, `AGENTS.md`, `SECURITY.md`. Historical reports/audits unchanged.

## P. Git commit, push and GitHub Actions result

Final scoped commit, `origin/main` push (no force), CI run conclusion and clean-tree/HEAD synchronization are recorded in the delivery response after final gates.

## Q. Explicit limitations and deferred work

- External Zircolite runtime is not vendored or a mandatory CI dependency; backend installation/version/hash checks are operator-controlled; no sandbox/network isolation claim; trusted backend can fabricate outcomes.
- Native Sigma rules are not validated/translated by AEGISRANGE; backend rule support/correlation semantics and other backends are untested/deferred; compiled ruleset JSON schema and correlation-rule output shape were not adopted/validated in this phase.
- Outcome changes are observational; no root-cause, missed-incident, false-negative rate, rule correctness or attack coverage conclusion; gained/lost match without correspondence is not proof of fault/incident.
- Projection omits empty-line frames and uses LF for backend input; original capture evidence remains immutable and projection hash/counts are explicitly reported.
- No SQLite execution history, live collection, dashboard, network/cloud/paid API, signing/authenticity, arbitrary scripts, formal proof/fuzzing/certification.
- Benchmark is local single-machine/no-pinning observation; backend dominates; no SLO claim.

## R. Implemented / tested / benchmarked / audited / documented separation

- **Implemented:** experiment/outcome/comparison contracts; pipeline inspection helper; Zircolite adapter with explicit version/SHA, no-shell structured invocation, bounds/timeouts; CLI validate/run/compare; correlation with Phase 6.2; fixtures/rules/seal/benchmark tooling; ADR-0026.
- **Tested:** 441 local tests including 12 new detection contract/adapter/CLI tests; real Zircolite v4.11.0 three-stage e2e with repeat determinism, immutability and no sidecars; prior 429 tests green.
- **Benchmarked:** 5 workloads×3 reps real backend; raw results and methodology present; backend dominates.
- **Audited:** independent static review (shell denied; operator ran runtime gates/tests); no Critical; High/Medium/Low findings dispositioned in §N.
- **Documented:** backend evaluation, contracts, CLI, dataset/reproduction, trust/limitations, benchmark, ADR-0026, report, live indexes/readmes/security/agents.
- **Not implemented/deferred:** native detection engine/Sigma parser/converter, other backends, correlation-rule output support, SQLite detection history, live collection, network/UI/signing, production hardening/certification.

## S. Remaining risks and recommended next phase

Residual risk is trust/misuse of external backend outcomes and overbroad interpretation of outcome deltas. Keep `CONDITIONAL GO` boundaries: maintain exact backend/version/config/ruleset/evidence binding, fail closed on missing identity/partial/malformed output, keep no-shell/bounded execution, and document backend ownership of rule semantics. Recommended next step only if users require broader adoption: a separate hardening/integration phase for pinned backend installation/CI/optional packaging, additional supported Sigma feature/correlation-rule contract evaluation, and stronger independent review; do not turn AEGISRANGE into a SIEM or reimplement Sigma. No Phase 6.4/7 was started.
