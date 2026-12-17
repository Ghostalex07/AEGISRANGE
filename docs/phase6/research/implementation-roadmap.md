# Phase 6.0 — Proposed Implementation Roadmap

**Status:** Proposal only (2026-12-17). No Phase 6.1 work has started. All phases below require separate authorization; none changes Phase 5 contracts retroactively. The sequence intentionally proves the core capture/contract hypothesis before attempting detection-backend integration.

## 1. Is the suggested first vertical slice a good milestone?

The suggested idea — capture synthetic telemetry at two stages, preserve exact evidence, introduce a controlled normalization/loss, compare stages, localize first divergence, decide expected/unexpected, produce a reproducible report — is a **good first milestone only if narrowed** as follows:

- Two stages with **modern, verified existing ingestions** as captures; no live pipeline, no collector plugin, no new database schema.
- **Explicit opaque capture-link keys** supplied in a bounded capture bundle; no content/position identity guessing. Ambiguity cases are part of the slice.
- A **tiny closed declarative contract** covering a handful of relations (at minimum preserve/rename/remove/add/value or type/timestamp representation; observation of drop/duplicate/reorder); no scripts, regex backreferences or general normalizer language.
- **Valid strict JSON captures under the existing ingestion contract only**; malformed/unparseable external stage output, non-UTF-8/raw-byte capture and arbitrary binary logs are deferred (they need a separate raw-capture contract and must not silently expand ingestion assumptions).
- **Read-only comparison with an ephemeral canonical report**; no published report catalog, no SQLite migrations, no SQLite result tables, no UI.
- **No detection execution and no Sigma/SIEM integration** in the first slice. The report identifies telemetry changes relevant to detection engineers, but does not claim detection impact. That is added only through the conditional gate below.

This narrower slice can falsify the central claims quickly: can exact evidence plus explicit links plus closed contracts produce a reproducible report with no false confident pairings and no false loss/equivalence claims? It is implementable on the laptop and can be reviewed/benchmarked like Phase 5.

## 2. Phase 6.1 — Two-stage verified capture comparison pilot (vertical slice)

- **Objective:** Validate the smallest end-to-end evidence-backed cross-stage diagnosis workflow on two existing captures, with conservative correspondence and contract statuses.
- **User-visible result:** A read-only library/CLI capability (exact command name and additive exit mapping to be defined in a bounded contract ADR) that accepts two verified captures + a capture bundle + declared contract and emits a deterministic canonical JSON or text report. Report shows evidence identities/hashes/verification levels, link protocol, record/field/framing observations, statuses, first observed boundary, and fixed limitations.
- **Required inputs:** two complete modern `aegis.store/v1` ingestions (read-only, verified with existing rules), a bounded capture bundle with explicit opaque link keys for each record index, a bounded closed-vocabulary contract for the stage edge, and path arguments to stores/bundle.
- **Expected outputs:** ephemeral report only; no modifications to stores, captures, bundles or contracts. Existing input evidence unchanged.
- **Architectural changes:** proposed new sidecar contracts (working names `aegis.pipeline.capture.v1` / contract/report; final naming/version/exit codes require an ADR); strict bounded parser/canonical codec; read-only capture verification; alignment using explicit link keys; two-stage record/field/framing comparison; contract lookup/classification; deterministic report renderer. New module(s) in the Rust monolith; no schema change, no new production dependency/unsafe code.
- **Dependencies:** Phase 5 read-only `ReplaySource`/evidence verifier, raw store schema/hash/framing, strict JSON/canonicalization and JSON Pointer logic, path/regular-file safeguards, existing CLI/output patterns. No dependency on Sigma, SIEM, live collectors or network.
- **Tests:** deterministic oracle fixtures for identity/no-op; declared rename/remove/add/type/timestamp-representation/truncation; undeclared versions; representation-only whitespace/key-order/time spellings; drop/duplicate/reorder with explicit links; missing/colliding/duplicate links; identical payloads with distinct keys; reversion/three-stage only if cheap, otherwise two-stage boundaries; read-only hash checks; determinism across cwd/env; malformed/oversized/depth/duplicate-key/FIFO/device/path-alias cases; legacy/internal-only behavior; limit failures fail closed. Preserve all existing tests.
- **Security risks:** false confident linkage (mitigate by explicit keys/ambiguity), false loss/equivalence claims (closed relations/conservative fallback), contract-as-code (no execution), temp/sensitive residue (stream, private best-effort files, no raw values in report), path/TOCTOU (reuse Phase 5 patterns), resource exhaustion (caps/checked arithmetic).
- **Acceptance criteria:** all oracle expected statuses/counts exact; zero confident alignment in ambiguity fixtures; byte-identical repeated reports with no environment leakage; all capture stores/sidecars unchanged; all malformed/invalid bindings fail closed; existing 387 tests remain green (plus new tests), fmt/clippy/build gates pass; a short local release benchmark records time/RSS and confirms bounded streaming behavior; a contract ADR is accepted only after this evidence.
- **Complexity:** Medium (new parser/comparator module and contracts; no storage/runtime infrastructure).

## 3. Phase 6.2 — Multi-stage graph and conservative semantic coverage

- **Objective:** Generalize the validated two-stage primitive to an explicit chain/DAG of captured stages and broaden the closed contract vocabulary only where oracle semantics are clear.
- **User-visible result:** Comparison across three or more captures reports earliest observed change boundary, persistence/reversion across stages, per-edge contract results, and aggregate/unlinked coverage; no causal attribution to unobserved transformations.
- **Inputs:** N existing verified captures and explicit links per stage; capture graph/order (linear chain first; branching only if justified); contracts per edge; richer bounded timestamp/type/truncation/added-default relation declarations.
- **Outputs:** deterministic multi-stage report with first observed boundary and per-edge statuses; existing Phase 6.1 reports/contracts remain supported (version additive).
- **Architectural changes:** stage-graph validation and bounded traversal; first-observed-boundary tracking with reversion handling; shared diff primitives with existing Phase 5 compare where safe; limits for stages/captures/edges/rules; no DB schema change.
- **Dependencies:** Phase 6.1 acceptance and lessons; no backend integration.
- **Tests:** three-stage injected change at first/middle/last boundary; reversion; change persisting from early stage; mixed declared/undeclared changes; ambiguous links in one edge; cycles/out-of-order edges rejected; limit/cap tests; deterministic reports; backward compatibility with 6.1 contract version.
- **Security risks:** graph errors/duplicate edges producing misleading first boundary; combinatorial metadata/CPU; ambiguous cross-edge identity; contract scope confusion. Mitigate with strict DAG validation, bounded counts, explicit edge scope, conservative fallback.
- **Acceptance criteria:** oracle first-boundary/reversion exact across multi-stage fixtures; no unobserved causality claims; all 6.1 invariants hold; caps/time/memory measured with release benchmark; all previous tests preserved.
- **Complexity:** Medium.

## 4. Phase 6.3 — Hardening, independent review, benchmarks and closure

- **Objective:** Treat the Phase 6 capture-diagnosis core as a releasable, evidenced increment before any detection track.
- **User-visible result:** Hardened read-only capture diagnosis with documented contracts, limitations, reproducible release benchmarks and audit disposition.
- **Inputs:** Phase 6.1/6.2 implementation, oracle suite, threat model, proposed new CLI/contracts.
- **Outputs:** security/correctness/resource review findings and fixes; deterministic property/adversarial tests (fixed-seed, no new dependency if possible); release benchmark results JSON + methodology; documentation/README/index updates; accepted ADR(s) for sidecar contracts/exit codes if justified; closure report.
- **Architectural changes:** hardening only; no unrelated feature scope, schema migration or dependency unless separately approved.
- **Dependencies:** 6.1/6.2, threat-model review, benchmark runner.
- **Tests:** FIFO/device/symlink/path alias; cap/fuzz-style malformed generated bundles/contracts; adversarial pointer/control-character output sanitization; large record/many captures/empty lines; read-only/store immutability; CLI integration/exit behavior; determinism under environment variation. No external fuzzing/formal-proof claim unless actually performed.
- **Security risks:** same as 6.1 plus report leakage, cap bypass, temp directory ownership, contract parser differentials. Independent reviewer shell-access limitations (if any) must be disclosed as in Phase 5.7.
- **Acceptance criteria:** no unresolved Critical/High; Medium/Low dispositioned; deterministic property/adversarial tests green; local release benchmarks recorded with environment/limitations; docs synced; CI green; no dependence on unavailable cloud/commercial services.
- **Complexity:** Medium (review and tooling; implementation limited to remediations).

## 5. Conditional track — Detection-impact outcome comparison (only after separate gate)

### Phase 6.D0 — Local backend feasibility spike (research/spike, no production dependency)

- **Objective:** Determine whether a pinned, free/local detection backend can reproducibly execute representative rules on the same captured JSONL telemetry and emit a verifiable outcome manifest without cloud/commercial services or reimplementing Sigma.
- **Inputs:** candidate local backend(s), representative synthetic rules/telemetry, candidate outcome manifest schema, threat model.
- **Outputs:** spike report with reproducibility evidence or a clear no-go; no AEGIS production code/dependency unless authorized.
- **Tests/acceptance:** pinned backend/config/rules produce repeatable observed outcomes; failures/unknowns are representable; version/config/input binding detects mismatch; license and laptop feasibility documented.
- **Security risks:** executing external tools/binaries (command injection/path abuse, untrusted rules, resource limits) and tool version drift; run in a controlled harness, never from telemetry field content.
- **Complexity:** Medium/spike; **decision gate:** if no suitable local backend exists without turning AEGIS into an engine, stop here and keep detection impact as advisory analysis only.

### Phase 6.D1 — Detection-outcome sidecar comparator (only if D0 passes)

- **Objective:** Compare baseline and after-stage backend outcomes bound to the same telemetry/capture/rule/backend identities and correlate observed changes with verified stage diffs.
- **User-visible result:** read-only report listing per-rule observed outcome changes (`both_match`, `both_no_match`, `lost_match`, `gained_match`, `indeterminate`/`unknown`) and first captured telemetry boundary, without claiming rule correctness or false negatives without labels/scope.
- **Inputs:** verified captures/stage report, bounded rule-bundle/backend identity metadata, validated backend outcome manifest from the pinned harness (or adapter result), optional labelled fixture metadata separate from production evidence.
- **Outputs:** deterministic outcome-comparison report and limitations; no persistent DB schema; no invented sigma semantics.
- **Architectural changes:** strict outcome manifest parser/binding; optional local adapter only if D0 justified it; comparison logic reuses capture/report evidence; no parsing/translation/execution reimplementation.
- **Tests:** outcome status matrix; mismatched evidence/rule/backend/version/config fails or returns unknown; backend error/absent outcome; labelled loss vs unlabelled lost match; determinism; secret-safe output; no false-negative/causality text.
- **Security risks:** forged outcome claims, untrusted backend output/rules, process execution boundary, result/config mixing; bindings/unknown/fail-closed + controlled harness.
- **Acceptance criteria:** outcome oracle exact; mismatch/unknown fail closed; no Sigma parser/detector implemented; independent review of adapter threat model; user value demonstrated beyond Phase 6.1–6.3 reports.
- **Complexity:** Medium–High depending on backend integration; separate authorization required.

## 6. Explicitly deferred/non-roadmap items

- SQLite schema migration/evidence graph (Option B) and live capture adapters/daemon/collector plugins (Option C).
- General log parser/normalizer engine, arbitrary VRL/SQL/regex script evaluation, Sigma rule parser/translator/detector, SIEM/dashboard/alert interface.
- Signing/key management/external transparency logs unless a concrete adversary/requirement emerges.
- Cloud deployment, distributed queueing, multi-tenant/service API, UI.
- Production throughput/SLO guarantees without measured pilot and workload-specific justification.
