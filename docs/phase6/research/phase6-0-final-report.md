# Phase 6.0 — Final Report: Detection Pipeline Diagnosis Research

**Status:** Research and architecture design completed (2026-12-17); **no Phase 6 production code, dependency, schema, contract or CLI has been implemented.** Repository baseline inspected: clean `main` at Phase 5.7 commit `88666040884621f835486cab09d5aaa18d56b516`; Phase 5 closure report and ADR-0023 preserved. External sources are listed with URLs in the companion documents and were accessed on 2026-12-17; limitations are stated below.

## 1. Executive verdict

# **CONDITIONAL GO**

**Primary direction:** **Direction A — contract-aware multi-stage telemetry semantic integrity**, implemented as a narrow, local, sidecar-based vertical slice using existing Phase 5 evidence. Direction B (detection impact analysis) is a **deferred, separately gated** extension that may only consume pinned external backend outcomes; AEGIS must not implement a Sigma engine or become a Sigma wrapper. Direction C (end-to-end platform with live collectors and detection engines) is **deferred/rejected for the current scope**.

**Why conditional rather than straight GO:** the problem is real and meaningfully differentiated only at the intersection of exact cross-stage evidence, explicit record correspondence, closed declarative contracts and first-captured-boundary reports. But value depends on operator-supplied stage captures/link keys/contracts, a careful conservative vocabulary, and refusal to overclaim information loss or causality. The local-detection-backend question for Direction B remains unresolved. A small pilot can resolve these questions without schema migrations, new dependencies or distributed infrastructure.

## 2. What the research found

### 2.1 Problem

Security telemetry changes across collectors, parsers/normalizers, enrichers, queues, routers, indexes and detection backends. Existing tools cover live collection/transformation (OpenTelemetry, Fluent Bit, Vector, Logstash), rule formats/translation/execution (Sigma, pySigma, Wazuh, Elastic Security, Splunk, Hayabusa, Chainsaw), schema evolution and data quality/lineage (Schema Registry, JSON Schema, Great Expectations, OpenLineage), and deterministic replay (rr, simulation projects). In the official documentation reviewed, they do not combine **exact immutable multi-stage captures + explicit cross-capture correspondence + declared closed-vocabulary semantics + deterministic first-observed-boundary comparison + optional pinned external detection-outcome comparison** in one local artifact. See [problem-definition.md](problem-definition.md), [competitive-analysis.md](competitive-analysis.md) and [technical-landscape.md](technical-landscape.md).

Three hard insights drive the design:

1. **Content is not identity.** CloudEvents requires producer-unique `source`+`id`, allows duplicate resends to reuse `id`, and treats `id` as opaque; content changes under normalization, drops, duplicates and reorders. Cross-capture pairing needs explicit opaque link keys under a declared protocol; otherwise only aggregate/unknown observations are defensible.
2. **Expected is relative to a declared contract.** Fluent Bit's parser can drop unkept fields by default; Logstash's mutate documents operation ordering and non-guaranteed multi-rename order; Vector allows arbitrary VRL; timestamps can change precision/offset/instant. A rename or removal is not inherently a loss or fault. AEGIS must classify against a small, versioned, closed vocabulary (`declared_expected`, `undeclared_change`, `representation_only`, `ambiguous`, `unknown`), not infer intent or executable normalizer semantics.
3. **Detection outcome is backend-specific.** Parsing/validating/translating a Sigma rule is not executing it; a lost backend match on an unlabelled event is an observed change, not a proven false negative; a translated query is not a detection verdict.

### 2.2 Differentiation — honest answer to "why not combine tools?"

- **If a user only needs to transform/route logs:** use Vector/Fluent Bit/OpenTelemetry Collector/Logstash. AEGIS adds no value there and should not become another normalizer.
- **If a user only needs to write/translate/execute Sigma rules in a SIEM:** use the SIEM/backend and Sigma tooling. AEGIS is not a Sigma engine.
- **If a user needs dataset-level lineage or data quality assertions:** OpenLineage/Great Expectations/Schema Registry are appropriate and often better integrated with data stacks.
- **Where AEGIS can differ:** reproducing an evidence-backed comparison of **independently captured pipeline stages** from immutable raw evidence, with explicit bounded linkage, declared expectations, conservative ambiguity handling, exact byte/framing/value observations and an independently recomputable report — and later, binding pinned external detection outcomes to the same evidence. Existing Phase 5 already makes its own transformation provenance reproducible; Phase 6 extends *observation-based* diagnosis to external captures without pretending to have a trace of them.

This differentiation is credible but not proven until a pilot shows that the capture bundle/contract workflow is usable and produces correct, conservative results on adversarial fixtures. It is not convincing as a generic SIEM, log parser or Sigma wrapper.

### 2.3 Evaluation of Directions A, B and C

- **A — Pipeline normalization and semantic integrity:** **Recommended primary.** Directly addresses undeclared normalization/loss, schema/value/time/cardinality changes and first captured divergence. Fits local Rust/SQLite/Phase 5 model, needs no new backend or schema, testable with synthetic captures. Main risk: contract expressiveness versus scope creep into a normalizer; solved by a small closed vocabulary and `unknown`/`unsupported` for the rest.
- **B — Detection impact analysis:** **Valuable but deferred.** AEGIS can own only outcome binding/validation and comparison; parse/validate/translate/execute belong to existing tools/backends. No generic local JSONL Sigma execution engine was identified as a minimal dependency; requiring Elastic/Splunk/Wazuh/cloud would break the local-first/laptop constraint; local Hayabusa/Chainsaw are artifact-scoped. A separate feasibility spike is required before any implementation. Static field-referenced heuristics are advisory at best and must not be presented as detection proof.
- **C — End-to-end multi-stage integrity and diagnosis with live pipeline instrumentation:** **Deferred/rejected for now.** Live adapter/daemon/collector plugins, distributed capture, automatic event propagation and integrated detection execution create heavy runtime/security/dependency scope. It can be reconsidered only after snapshot-based diagnosis proves value and a thin helper justifies itself.

## 3. Recommended architecture and why alternatives were not selected

**Recommended: Option A — sidecar capture bundles over unchanged `aegis.store/v1`**, using existing verified stores/ingestions and external bounded canonical manifests for stage descriptors, explicit link keys, contracts and (later) backend outcome results. Detailed in [architecture-options.md](architecture-options.md).

- Reuses Phase 4/5 read-only evidence verification (`ReplaySource`, integrity/schema/source checks), exact-byte framing and JSONL model, strict bounded canonical JSON/JSON Pointer primitives, path/regular-file safeguards and CLI output/report discipline.
- No new SQLite tables/migration, no new dependency/unsafe code, no collector/daemon, no network/cloud.
- Integrity stays honest: unkeyed BLAKE3 = consistency/tamper-evidence under the existing threat model, not authenticity; capture links/contracts/backend results are untrusted declared inputs whose bindings are verified, not proofs of what a pipeline did. See [threat-model.md](threat-model.md).

**Option B (storage-native graph)** was deferred: it requires a schema/migration and expands orphan/schema/verification/retention work without solving correspondence or contract semantics; revisit only if many durable capture-history records prove necessary. **Option C (live adapters)** was rejected now: it adds many runtime ecosystems, daemon/network trust, buffering/backpressure and infrastructure that cannot be proven on the available laptop.

## 4. Smallest valuable phase and exact functionality first

**Phase 6.1 — two-stage verified capture comparison pilot** (see [implementation-roadmap.md](implementation-roadmap.md)):

1. Accept two existing complete modern `aegis.store/v1` ingestions (read-only) and a bounded capture bundle declaring stage/edge + explicit opaque link key per record index; no content/position fallback.
2. Accept a bounded closed-vocabulary contract for that edge (initial candidate relations: preserve/rename/remove/add default/type conversion/timestamp normalization/truncation; record drop/duplicate/reorder observation policy). No scripts/regex execution/normalizer code.
3. Verify both captures through existing read-only evidence gates; reject bad bindings/legacy upgrade attempts; classify absent/colliding/duplicate/unlinked records conservatively.
4. Produce a deterministic canonical report (JSON/text) with evidence/verification bindings, record/field/framing observations, contract status, first observed boundary/reversion notes, coverage/unknown counts and fixed limitations; no inputs mutated, no persistent result catalog.
5. Keep detection/Sigma/SIEM/live integration out of this phase; sidecar contracts/final command/exit codes require a future accepted ADR.

Success is measured by exact correctness on the oracle matrix (0 confident misalignments, 0 false loss/equivalence claims, exact status counts), byte-identical repeated reports, unchanged inputs, fail-closed malformed/ambiguous/limit cases, and recorded local release time/RSS with bounded streaming behavior. No arbitrary latency/throughput SLO is invented; Phase 5.7 measurements are only baseline context. Full metrics/confounders are in [benchmark-and-validation-plan.md](benchmark-and-validation-plan.md).

## 5. Risks and unresolved decisions

| Risk / open decision | Why it matters | Proposed condition/disposition |
|---|---|---|
| Operators must capture stages and provide link keys/contracts | Without this, there is only byte diff or aggregate schema checking; content matching is unreliable | First slice requires explicit links; documentation/UX must make the capture protocol and scope explicit; pilot tests usability |
| Closed contract vocabulary may be too weak or grow into a normalizer language | Too weak = low value; too broad = script attack surface/semantic ambiguity | Start with minimal relations; `unsupported`/`unknown` for everything else; any expansion reviewed/tested separately |
| Malformed/non-JSON stage outputs and raw byte captures | Existing ingestion assumes strict JSONL evidence; external stages can emit invalid records | Deferred to a separate contract; first slice explicitly limits to valid JSON captures; do not silently guess |
| Capture links/contracts are unauthenticated claims | A malicious collector/operator can forge consistent metadata | Preserve threat limits; no authenticity claim; signing/key management separate ADR only if concrete adversary requires |
| Detection backend feasibility for Direction B | Sigma conversion is not execution; SIEM stacks break local-first constraint; local forensic tools are scoped | Phase 6.D0 spike/gate; if no pinned local backend, stop at advisory analysis and do not implement integration |
| Performance/scaling of multiple captures | O(captures × records) metadata/multi-pass time may grow | Bounded caps, streaming comparison and release benchmark plan; no production guarantee |
| Plaintext temp/sensitive report residue | Captures/reports may contain secrets | Reuse private temp/permissions/best-effort cleanup and no raw-value report summaries; document crash residue |
| Legacy/internal-only or unobserved stages | Misleading completeness | Never upgrade legacy; explicit coverage/limitations; first boundary only among captured stages |

No production ADR was accepted in this research phase. Before implementation, a bounded ADR must pin the capture/contract/CLI/exit-code design after the pilot evidence is available; Phase 5 contracts, exit codes 0, 2–31, golden vectors and schema remain untouched.

## 6. Method and research limitations

- **Sources:** official project documentation, specifications, repository READMEs/LICENSE files and GitHub API metadata accessed 2026-12-17; repository code inspected as source of truth for AEGIS claims. Focused review, not exhaustive systematic survey; no listed external tool was installed or executed, and no empirical comparison benchmark of external tools was run.
- **No fabricated facts:** absence statements are limited to "not described in reviewed official docs." Versions/maintenance snapshots may change after the access date.
- **No production implementation/validation:** Phase 6.0 created research documents only. No new tests, benchmarks, performance numbers or security certification apply to a non-existent Phase 6 implementation. Phase 5.7's static-audit limitations, deterministic in-tree property tests (no external fuzzing/formal proof/coverage claim) and accepted risks remain as recorded in [phase 5.7 report](../../phase5/phase5-7-report.md).
- **Repository preservation:** no `Cargo.toml`/`Cargo.lock`, SQLite schema, Rust code, CLI, tests or historical reports were modified.

## 7. Deliverables and final disposition

Companion documents in `docs/phase6/research/`: [problem-definition.md](problem-definition.md), [competitive-analysis.md](competitive-analysis.md), [technical-landscape.md](technical-landscape.md), [architecture-options.md](architecture-options.md), [detection-impact-analysis.md](detection-impact-analysis.md), [threat-model.md](threat-model.md), [benchmark-and-validation-plan.md](benchmark-and-validation-plan.md), [implementation-roadmap.md](implementation-roadmap.md), and this report. `docs/README.md` indexes them.

**Recommendation to proceed:** only with separate authorization for Phase 6.1 under the conditions above, beginning with the narrow two-stage capture/contract vertical slice. **Do not** authorize a live platform, Sigma engine or schema migration as part of that phase. If the pilot fails the confusion/ambiguity/contract honesty criteria or cannot be used without heavy instrumentation, the correct outcome is **NO-GO** for broader Phase 6 rather than accumulating features.
