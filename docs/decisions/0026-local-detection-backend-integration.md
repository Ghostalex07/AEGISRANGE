# ADR-0026 — Bounded Local Detection Backend Integration (Phase 6.3)

- **Status:** Accepted for the Phase 6.3 opt-in local feasibility integration (2026-12-18).
- **Baseline:** Phase 6.2 (`main` at `8af99a7f7522accc9c791c43879d6bfe42e6e141`, 429 tests, CI run `50041173648` success).
- **Related:** ADR-0024, ADR-0025, [Phase 6.3 final report](../phase6/phase6-3-report.md), [backend evaluation](../phase6/detection-backend-evaluation.md), [experiment contract](../phase6/detection-experiment-contract.md), [outcome manifest](../phase6/detection-outcome-manifest.md), [trust model](../phase6/detection-trust-and-limitations.md).

## Context

Phase 6.2 diagnoses telemetry changes across verified linear capture stages but deliberately does not know whether those changes alter a real detection outcome. The Phase 6.0 research recommended a feasibility gate: connect AEGISRANGE evidence to a pinned, locally executable, open-source detection backend without building a SIEM, a Sigma engine, a parser or a rule translator, and without weakening existing evidence/trust boundaries.

## Decision

1. **Use Zircolite `v4.11.0` as the first, opt-in, pinned local backend.** It is an LGPL-3.0 standalone Linux x64 offline bundle that accepts JSONL events and native Sigma YAML (using bundled pySigma), emits machine-readable detection JSON and a performance/status report, and was actually executed in this phase. The operator supplies the executable path explicitly with `--backend`; no download, lookup from `PATH`, or execution occurs during validation.
2. **Add an external detection experiment contract (`aegis.detection.experiment/v1`).** It binds a verified Phase 6.2 pipeline bundle (ID/hash), a versioned native Sigma rule-set file (exact-byte BLAKE3 hash), backend name/version and a closed adapter configuration ID (`zircolite-jsonl-native-sigma-v1`). No SQLite schema or evidence contract changes; paths to the executable are never in the experiment.
3. **Add a canonical outcome manifest (`aegis.detection.outcome/v1`)** per stage execution. It records exact experiment/pipeline/ruleset/backend/config/executable hashes, stage ingestion and evidence verification level, a bounded record-only input projection hash, execution status (`complete`/`partial`), backend scan status/exit code, rule outcomes with rule IDs and matching 0-based record indices, diagnostics counters and limitations. It never stores raw event payloads, paths or secrets. Missing/empty rule IDs, malformed outputs, out-of-range row references, truncated outputs or incomplete statuses fail closed or remain explicitly `partial`; zero matches (`complete` with empty rules) is distinct from failure.
4. **Use a structured, bounded process adapter.** The adapter invokes the explicit regular executable via `Command` (no shell string), with a fixed closed argument list, private temporary working directory, isolated minimal environment (`TZ=UTC`, deterministic locale/hash seed, local tmp/home), no network dependency after the backend is installed, explicit timeout/kill behavior, bounded stdout/stderr/detection/performance outputs, version check via `--version`, and cleanup of temporary files. It never uses `--nolog` because Zircolite documents/suppresses detections output with it; it uses explicit `-o` and `--performance-json` files in the private directory.
5. **Feed a declared record projection.** Only non-empty verified stage records are projected as `payload + LF` (empty-line frames omitted and counted in the outcome). This produces deterministic 1-based Zircolite `row_id` mapping to 0-based capture record indices without relying on content identity. The source evidence is never modified.
6. **Add a read-only comparison/correlation report (`aegis.detection.comparison-report/v1`).** It validates outcome bindings against the experiment/pipeline/stage evidence, compares each rule's matched record references across stages, distinguishes preserved/lost/gained matches and missing/ambiguous correspondence, and juxtaposes observed Phase 6.2 boundary/telemetry observations (unexpected, unknown, unsupported, disappearance, appearance, duplication, ambiguity, earliest divergence). It never uses causal language or modifies Phase 6.2 diagnosis.
7. **Keep CLI small and explicit:** `aegis detection validate <EXPERIMENT>`, `aegis detection run <EXPERIMENT> --stage <STAGE> --outcome <FILE> --backend <PATH>`, and `aegis detection compare <EXPERIMENT> --outcome <STAGE=FILE> ...`. Validation never executes a backend; only `run` executes; `compare` is read-only.
8. **Additive exit codes** 34 (`DETECTION_EXPERIMENT_INVALID`), 35 (`DETECTION_EXECUTION_FAILED`), 36 (`DETECTION_OUTCOME_INVALID`); existing 0, 2–33 codes, v1/v2 capture contracts and golden vectors are unchanged.

## Alternatives considered

- **Chainsaw v2.18.1 / Hayabusa v4.5.2:** strong local Rust Sigma/Windows forensic tools, but the reviewed scope centers on Windows EVTX/artefact hunting/timelines rather than a generic JSONL-to-outcome implementation with a documented complete/partial status contract for this experiment. Not selected; not tested live.
- **Sigma CLI / pySigma:** parses and translates rules, but does not execute them; selecting it as a detector would require building an execution engine, which is explicitly out of scope.
- **Native detection engine:** rejected; would duplicate Sigma/backend semantics and violate the bounded integration goal.
- **Zircolite native Sigma YAML per stage vs compiled SQL ruleset:** native YAML keeps rule authoring backend-neutral and lets Zircolite convert; conversion may skip invalid/unsupported rules, which is surfaced as partial status/diagnostics rather than hidden. Compiled JSON schema coupling was rejected for v1.

## Consequences and limitations

- The network is not required after installing the standalone backend; **Zircolite is not vendored into the repository or required by CI**. CI tests use controlled fake executables and deterministic API/CLI tests; the real backend experiment is an operator-run integration check with the pinned v4.11.0 asset and recorded SHA-256.
- Backend version/hash checks detect accidental mismatches, not malicious replacement; unkeyed hashes are not authentication/trust anchors. The operator trusts the explicitly supplied local executable.
- Zircolite status `partial` can occur with exit 0; the adapter checks both exit code and performance JSON status and marks partial outcomes unusable for full comparison or reports them as partial (never as complete zero matches). Missing rule IDs or malformed detection output fail closed.
- No claim is made that Zircolite/pySigma semantics match another SIEM/backend; rule outcomes are observations of this pinned backend/config/input only. The tool may omit empty-line framing because the projection feeds records only; exact stage evidence also remains verified separately.
- Backend runtime dominates the local spike (~2.5–3.5 s for three/four stage runs at the tested sizes); AEGISRANGE does not reimplement or optimize the backend.
- No root-cause, detection-correctness, security-incident-miss or production-certification claim is made.

## Verification evidence

- Real Zircolite v4.11.0 end-to-end: 3 stages / 6 records / 5 multi-document Sigma rules; deterministic repeated outcome and comparison hashes; unchanged stores/rules/bundle/experiment; no SQLite sidecars; full details in [phase6-3-report.md](../phase6/phase6-3-report.md) §M.
- Golden experiment hash/id and domain vectors pinned in `tests/detection_api.rs`; strict contract/adapter/CLI tests added; full regression suite passes.
- Independent audit was static-only due shell permission rejection; findings and dispositions are recorded in the report §P. Runtime gates were executed by the operator.

**Final disposition:** **CONDITIONAL GO** for the opt-in local integration under the documented limits; broader productization (packaging/version authenticity, mandatory CI backend, additional backend semantics) requires explicit later authorization.
