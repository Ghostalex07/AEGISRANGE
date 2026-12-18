# AEGISRANGE Documentation Index

English is the primary language for current project documentation. Historical Phase 0–3.1 reports, audits and ADRs are preserved in Spanish for traceability; English Phase 3.2 documents summarize the current state and resolutions.

## Start here

- [Project README](../README.md) — overview, quick start, architecture, security and status
- [README (Español)](../README.es.md)
- [Phase 3.2 Report](phase3-2/report.md) — source identity/immutability and repository professionalization
- [Phase 3.2 Source Identity Design](phase3-2/source-identity-design.md)
- [Phase 3.2 Test Matrix](phase3-2/test-matrix.md)
- [Phase 3.2.1 Report](phase3-2-1/report.md) — verification and explicit migration hardening
- [Phase 3.2.1 Verification Hardening](phase3-2-1/verification-hardening.md)
- [Phase 3.2.1 Migration Contract](phase3-2-1/migration-contract.md)
- [Phase 3.2.1 Security Review](phase3-2-1/security-review.md)
- [Phase 3.2.1 Test Matrix](phase3-2-1/test-matrix.md)
- [Phase 3.2 Security Review](phase3-2/security-review.md)
- [Phase 4 Closure Report and Benchmarks](phase4/p4-8-report.md) — implemented reconstruction/replay/verify-replay, hardening and measured results
- [Phase 5.0 Design Report](phase5/report.md) — controlled fault injection research/design; Phase 5.0.1 decisions closed
- [Phase 5.1 Implementation Report](phase5/phase5-1-report.md) — experiment definition contract/validator and deterministic identity
- [Phase 5.2 Implementation Report](phase5/phase5-2-report.md) — internal deterministic engine/derived writer/selector/spool infrastructure
- [Phase 5.3 Implementation Report](phase5/phase5-3-report.md) — all nine v1 operation semantics and library-only pipeline
- [Phase 5.4 Implementation Report](phase5/phase5-4-report.md) — read-only evidence run CLI, canonical manifest and manifest-last publication
- [Phase 5.5 Implementation Report](phase5/phase5-5-report.md) — independent `experiment verify` (strict parser, hash/ID recomputation, streaming output verification, optional read-only store provenance/reexecution)
- [Phase 5.6 Implementation Report](phase5/phase5-6-report.md) — observational `experiment compare` (Phase 5.5 integrity gate, streaming byte/framing/record/JSON Pointer comparison, provenance matching, conservative attribution)
- [Phase 5.7 Implementation Report](phase5/phase5-7-report.md) — security hardening, deterministic property/adversarial tests, independent static audit remediation, release benchmarks and Phase 5 closure
- [Phase 5 Benchmark Results](phase5/benchmark-results.json) — reproducible release-mode measurements (environment, workloads, repetitions, RSS/throughput; local observations)
- [Phase 6.0 Research Final Report](phase6/research/phase6-0-final-report.md) — Detection Pipeline Diagnosis research/design only (CONDITIONAL GO for a narrow cross-stage semantic-integrity pilot)
- [Phase 6.1 Implementation Report](phase6/phase6-1-report.md) — two-stage capture comparison pilot (`aegis capture validate|compare`), capture bundle/contract, conservative correspondence, adversarial tests, audit and benchmarks
- [Phase 6.1 Capture Benchmark Results](phase6/benchmark-results.json) — reproducible local release measurements (environment, workloads, repetitions, RSS/report sizes)
- [Phase 6.2 Implementation Report](phase6/phase6-2-report.md) — strict linear multi-stage pipeline diagnosis (`aegis capture diagnose`), explicit cross-stage correspondence, earliest divergence/restoration observations, tests, audit and benchmarks
- [Phase 6.2 Pipeline Benchmark Results](phase6/pipeline-benchmark-results.json) — reproducible local multi-stage release measurements
- [Phase 6.4 Implementation Report](phase6/phase6-6-report.md) — optional Bubblewrap/prlimit detection backend isolation, trust hardening, adversarial validation, real trusted/isolated validation and benchmarks
- [Phase 6.4 Isolation Benchmark Results](phase6/isolation-benchmark-results.json) — trusted vs isolated local release measurements
- [Phase 6.3 Implementation Report](phase6/phase6-3-report.md) — local Zircolite v4.11.0 detection-impact feasibility, contracts, adapter, correlation, real E2E and benchmarks (CONDITIONAL GO)
- [Phase 6.3 Detection Benchmark Results](phase6/detection-benchmark-results.json) — reproducible local Zircolite workload measurements

## Phase 6.4 detection backend isolation, trust hardening and adversarial validation (implemented)

- [Phase 6.4 Implementation Report](phase6/phase6-6-report.md)
- [Backend Isolation Design](phase6/backend-isolation-design.md)
- [Backend Execution Trust Model](phase6/backend-execution-trust-model.md)
- [Linux Isolation Requirements](phase6/linux-isolation-requirements.md)
- [CLI Detection Isolation Guide](phase6/cli-detection-isolation.md)
- [Adversarial Testing Guide](phase6/adversarial-testing-guide.md)
- [Isolation Benchmarking](phase6/isolation-benchmarking.md) and [raw results](phase6/isolation-benchmark-results.json)
- [ADR-0027: detection backend isolation and trust hardening](decisions/0027-detection-backend-isolation-and-trust-hardening.md)

## Phase 6.3 local detection backend feasibility and outcome correlation (implemented; CONDITIONAL GO)

- [Phase 6.3 Implementation Report](phase6/phase6-3-report.md)
- [Local Detection Backend Evaluation](phase6/detection-backend-evaluation.md)
- [Detection Experiment Contract](phase6/detection-experiment-contract.md)
- [Detection Outcome Manifest](phase6/detection-outcome-manifest.md)
- [CLI: Detection Validate, Run and Compare](phase6/cli-detection.md)
- [Experimental Dataset and Synthetic Rules](phase6/detection-dataset.md)
- [Detection Trust Model and Limitations](phase6/detection-trust-and-limitations.md)
- [Detection Benchmark Methodology](phase6/detection-benchmarking.md) and [raw results](phase6/detection-benchmark-results.json)
- [ADR-0026: local detection backend integration](decisions/0026-local-detection-backend-integration.md)

## Phase 6.2 linear multi-stage pipeline diagnosis (implemented)

- [Phase 6.2 Implementation Report](phase6/phase6-2-report.md)
- [Multi-Stage Bundle, Contract and Diagnosis Report Format](phase6/pipeline-bundle-format.md)
- [Correspondence, Earliest Divergence and Restoration Semantics](phase6/pipeline-diagnosis-semantics.md)
- [CLI: Capture Validate, Compare and Diagnose](phase6/cli-capture-pipeline.md)
- [Trust Model, Evidence Safety and Limitations](phase6/pipeline-trust-and-limitations.md)
- [Multi-Stage Benchmark Methodology](phase6/pipeline-benchmarking.md) and [raw results](phase6/pipeline-benchmark-results.json)
- [ADR-0025: strict linear multi-stage capture diagnosis](decisions/0025-multi-stage-linear-capture-diagnosis.md)

## Phase 6.1 two-stage capture comparison pilot (implemented; v1 compatible)

- [Phase 6.1 Implementation Report](phase6/phase6-1-report.md)
- [Capture Bundle Format and Semantic Contract](phase6/capture-bundle-format.md)
- [CLI Usage Guide](phase6/cli-capture.md)
- [Trust Model and Limitations](phase6/capture-trust-and-limitations.md)
- [Reproducible Benchmarks](phase6/capture-benchmarking.md) and [benchmark results](phase6/benchmark-results.json)
- [ADR-0024: two-stage capture bundle and comparison](decisions/0024-capture-bundle-two-stage-comparison.md)
- [ADR-0024: two-stage capture bundle and semantic comparison contract](decisions/0024-capture-bundle-two-stage-comparison.md)

## Phase 6.0 research and design (research only; no implementation)

- [Research final report](phase6/research/phase6-0-final-report.md) — verdict, conditions, primary direction, first slice, risks and limitations
- [Problem definition](phase6/research/problem-definition.md) — precise gap and non-goals
- [Competitive analysis](phase6/research/competitive-analysis.md) — observability, detection, schema/lineage, replay and evidence ecosystems
- [Technical landscape](phase6/research/technical-landscape.md) — standards, identity, semantics and reproducibility constraints
- [Architecture options](phase6/research/architecture-options.md) — sidecar bundles (recommended), storage-native graph, live adapters
- [Detection impact analysis](phase6/research/detection-impact-analysis.md) — Direction B feasibility, Sigma/backend boundary and gate
- [Threat model](phase6/research/threat-model.md) — consistency/integrity/authenticity/provenance/causality limits
- [Benchmark and validation plan](phase6/research/benchmark-and-validation-plan.md) — oracle criteria, measurable validation, laptop feasibility
- [Implementation roadmap](phase6/research/implementation-roadmap.md) — proposed narrow Phase 6.1 vertical slice and conditional detection track

## Phase 5 design, validation, engine, operations, run/publication, verification, comparison and closure (completed through Phase 5.7)

- [Phase 5 Report](phase5/report.md) — architecture, taxonomy, provenance, comparison, security and roadmap
- [Phase 5.1 Implementation Report](phase5/phase5-1-report.md) — `aegis experiment validate`, strict experiment definition contract, canonicalization/hash/ID
- [Phase 5.2 Implementation Report](phase5/phase5-2-report.md) — internal frame/record model, selectors, incremental `DerivedWriter`, limits, spool-backed ordered engine, provenance/step summaries
- [Phase 5.3 Implementation Report](phase5/phase5-3-report.md) — all nine v1 operations, JSON Pointer semantics, UTF-8 truncation, integer timestamp shifting, framing/provenance/limits/composition tests and `execute_experiment_definition`
- [Phase 5.4 Implementation Report](phase5/phase5-4-report.md) — `aegis experiment run`, read-only evidence eligibility/snapshot, canonical manifest golden vectors/hash/run ID, 0600 manifest-last publication and exit 31 cleanup/reporting
- [Phase 5.5 Implementation Report](phase5/phase5-5-report.md) — `aegis experiment verify`, bounded strict manifest parser/canonical diagnostic, independent hash/ID recomputation, streaming output/framing/JSON verification, read-only SQLite provenance/reexecution, structured reports and exit 29/30 mapping
- [Phase 5.6 Implementation Report](phase5/phase5-6-report.md) — `aegis experiment compare`, Phase 5.5 gate reuse, private recomputed output, streaming byte/framing/record/JSON Pointer diffs, provenance-key matching, bounded details, conservative attribution, deterministic failure reports and exit 0/3/13/21/22/23/29/30 mapping
- [Phase 5 Research](phase5/research.md)
- [Problem Definition](phase5/problem-definition.md)
- [Fault Taxonomy](phase5/fault-taxonomy.md)
- [Experiment Contract](phase5/experiment-contract.md)
- [Transformation Model](phase5/transformation-model.md)
- [Execution Architecture](phase5/execution-architecture.md)
- [Provenance and Integrity](phase5/provenance-and-integrity.md)
- [Comparison Model](phase5/comparison-model.md)
- [Security Review](phase5/security-review.md)
- [Test Matrix](phase5/test-matrix.md)
- [Implementation Plan](phase5/implementation-plan.md)
- ADRs: [ADR-0022: declarative fault experiment contract (accepted for design; Phase 5.1 contract validation implemented)](decisions/0022-declarative-fault-experiment-contract.md), [ADR-0023: provenance, verification and comparison (accepted at Phase 5.7 closure; run/verify/compare implemented Phases 5.4–5.6)](decisions/0023-experiment-provenance-verification-and-comparison.md)

## Phase 4 implementation (Phase 4.1 contracts, implemented)

- [Phase 4 Report](phase4/report.md) — design overview with Phase 4 implementation closure
- [Phase 4 Architecture](phase4/architecture.md)
- [Reconstruction Contract](phase4/reconstruction-contract.md)
- [Replay Contract](phase4/replay-contract.md)
- [Storage and Migration](phase4/storage-and-migration.md)
- [Security Review](phase4/security-review.md)
- [Test Matrix](phase4/test-matrix.md)
- [Implementation Plan](phase4/implementation-plan.md)
- [Research Notes and Benchmarks](phase4/research.md)
- [ADR-0021: Deterministic Reconstruction and Stateless Replay (accepted)](decisions/0021-reconstruction-and-deterministic-replay.md)
- Implementation reports: [P4-0](phase4/p4-0-report.md), [P4-1](phase4/p4-1-report.md), [P4-2](phase4/p4-2-report.md), [P4-3](phase4/p4-3-report.md), [P4-4](phase4/p4-4-report.md), [P4-5](phase4/p4-5-report.md), [P4-6](phase4/p4-6-report.md), [P4-7](phase4/p4-7-report.md), [P4-8](phase4/p4-8-report.md)
- Audit remediation reports: [P4.1.1 integrity validation](phase4/p4-1-1-report.md), [P4.1.2 manifest/schema hardening](phase4/p4-1-2-report.md), [P4.1.3 docs/benchmarks](phase4/p4-1-3-report.md), [P4.1.4 re-audit closure](phase4/p4-1-4-report.md)
- Audit and reproducer: [Phase 4 independent audit](audits/phase4-independent-audit.md), [Phase 4.1 independent re-audit](audits/phase4-1-independent-reaudit.md), [reproducible benchmark script](../scripts/benchmark_phase4.py), [benchmark results](phase4/benchmark-results.json)

## Architecture and roadmap

- [Architecture overview](architecture/overview.md)
- [Testing strategy](architecture/testing-strategy.md)
- [Local installation](architecture/local-install.md)
- [Roadmap](architecture/roadmap.md)
- [Risks](architecture/risks.md)
- [Event model (Phase 0 vision)](architecture/event-model.md)
- [Experiment format (Phase 0 vision)](architecture/experiment-format.md)

## Research

- [Competitive analysis](research/competitive-analysis.md)
- [Originality analysis](research/originality-analysis.md)
- [Technology evaluation](research/technology-evaluation.md)
- [GitHub references and prior art](research/github-references.md)
- [Rust ecosystem](research/rust-ecosystem.md)
- [Research log](research/research-log.md)

## Architecture Decision Records

All ADRs live in [docs/decisions/](decisions/):

- [ADR-0001](decisions/0001-rust-modular-monolith.md) — Rust modular monolith
- [ADR-0002](decisions/0002-sqlite-rusqlite.md) — SQLite with synchronous rusqlite
- [ADR-0003](decisions/0003-json-experiment-format.md) — canonical JSON experiment format
- [ADR-0004](decisions/0004-event-identity-and-hashing.md) — event identity and hashing vision
- [ADR-0005](decisions/0005-deterministic-replay.md) — deterministic replay
- [ADR-0006](decisions/0006-fault-injection-semantics.md) — fault injection semantics
- [ADR-0007](decisions/0007-no-async-tokio-phase1.md) — no async/Tokio in Phase 1
- [ADR-0008](decisions/0008-sigma-integration-deferred.md) — Sigma integration deferred
- [ADR-0009](decisions/0009-evidence-store.md) — evidence store
- [ADR-0010](decisions/0010-phase1-identity-correction.md) — Phase 1 identity correction
- [ADR-0011](decisions/0011-original-bytes-and-jsonl-contract.md) — original bytes and JSONL contract
- [ADR-0012](decisions/0012-duplicate-keys-and-json-depth.md) — duplicate keys and JSON depth
- [ADR-0013](decisions/0013-safe-dataset-path-resolution.md) — safe dataset path resolution
- [ADR-0014](decisions/0014-validation-boundary.md) — validation boundary
- [ADR-0015](decisions/0015-jsonl-ingestion-and-safe-open.md) — JSONL ingestion and safe open
- [ADR-0016](decisions/0016-phase2-1-ingestion-hardening.md) — Phase 2.1 ingestion hardening
- [ADR-0017](decisions/0017-persistent-evidence-store.md) — persistent evidence store, hashing and checkpoints
- [ADR-0018](decisions/0018-phase3-1-integrity-hardening.md) — Phase 3.1 integrity hardening
- [ADR-0019](decisions/0019-source-identity-and-immutability.md) — Phase 3.2 source identity and immutability
- [ADR-0020](decisions/0020-explicit-legacy-migration-and-verification-hardening.md) — Phase 3.2.1 explicit legacy migration and verification hardening
- [ADR-0021](decisions/0021-reconstruction-and-deterministic-replay.md) — Phase 4 deterministic reconstruction and stateless replay (accepted, implemented)
- [ADR-0022](decisions/0022-declarative-fault-experiment-contract.md) — Phase 5 declarative fault experiment contract and external derived artifacts (accepted for design Phase 5.0.1; Phase 5.1 validation implemented)
- [ADR-0023](decisions/0023-experiment-provenance-verification-and-comparison.md) — Phase 5 provenance, independent verification and first-divergence comparison (**accepted at Phase 5.7 closure**; run/manifest Phase 5.4, verify Phase 5.5, compare Phase 5.6, hardened/benchmarked Phase 5.7)

## Ingestion

- [Phase 2 ingestion design](phase2/ingestion-design.md)
- [Phase 2 report](phase2/report.md)
- [Phase 2 security review](phase2/security-review.md)
- [Phase 2 test matrix](phase2/test-matrix.md)
- [Phase 2.1 hardening report](phase2-1/report.md)
- [Phase 2.1 security review](phase2-1/security-review.md)
- [Phase 2.1 test matrix](phase2-1/test-matrix.md)
- [Phase 1-1 integrity contract](phase1-1/integrity-contract.md)

## Persistence and integrity

- [Phase 3 design](phase3/design.md)
- [Phase 3 integrity and hashing contract](phase3/integrity-contract.md)
- [Phase 3 persistence schema](phase3/persistence-schema.md)
- [Phase 3 checkpoint and resume](phase3/checkpoint-and-resume.md)
- [Phase 3 report](phase3/report.md)
- [Phase 3 security review](phase3/security-review.md)
- [Phase 3 test matrix](phase3/test-matrix.md)
- [Phase 3.1 report](phase3-1/report.md)
- [Phase 3.2 source identity design](phase3-2/source-identity-design.md)
- [Phase 3.2.1 explicit legacy migration contract](phase3-2-1/migration-contract.md)

## Validation and CLI (earlier phases)

- [Phase 1 report](phase1/report.md)
- [Phase 1 architecture](phase1/architecture.md)
- [Event model v0.1](phase1/event-model.md)
- [Experiment model v0.1](phase1/experiment-model.md)
- [CLI validate](phase1/cli.md)
- [Dependencies and licenses](phase1/dependencies.md)
- [Phase 1.1 report](phase1-1/report.md)
- [Phase 1.1 hardening](phase1-1/hardening.md)
- [Phase 1.1 test matrix](phase1-1/test-matrix.md)

## Phase 4.1 audit remediation

- [P4.1.1 integrity validation report](phase4/p4-1-1-report.md)
- [P4.1.2 manifest/schema hardening report](phase4/p4-1-2-report.md)
- [P4.1.3 documentation and reproducible benchmarks report](phase4/p4-1-3-report.md)
- [P4.1.4 re-audit closure report](phase4/p4-1-4-report.md)
- [Phase 4 independent audit](audits/phase4-independent-audit.md)
- [Phase 4.1 independent re-audit](audits/phase4-1-independent-reaudit.md)

## Audits and benchmarks

- [Phase 0 report](PHASE0-REPORT.md)
- [Phase 4 independent audit](audits/phase4-independent-audit.md)
- [Phase 4.1 independent re-audit](audits/phase4-1-independent-reaudit.md)
- [Reproducible benchmark runner](../scripts/benchmark_phase4.py) and [raw results](phase4/benchmark-results.json)
- [Phase 5 reproducible benchmark runner](../scripts/benchmark_phase5.py), [engine helper](../examples/bench_phase5_engine.rs) and [raw results](phase5/benchmark-results.json)
- [Phase 1 technical audit](audits/PHASE1-TECHNICAL-AUDIT.md)
- [Phase 3 independent audit + Phase 3.1/3.2 resolution sections](audits/PHASE3-INDEPENDENT-AUDIT.md) — original findings preserved
- [Phase 3.2 independent audit + Phase 3.2.1 remediation section](audits/PHASE32-INDEPENDENT-AUDIT.md) — original findings and evidence preserved

## Testing

- [Phase 3.2 adversarial test matrix](phase3-2/test-matrix.md) — source identity, mutations, interruptions, migration
- [Phase 3 test matrix](phase3/test-matrix.md)
- [Phase 3.1 test matrix](phase3/test-matrix.md) — see Phase 3.1 section
- [Phase 2.1 test matrix](phase2-1/test-matrix.md)
- [Phase 2 test matrix](phase2/test-matrix.md)
- [Phase 1.1 test matrix](phase1-1/test-matrix.md)
- [Testing strategy](architecture/testing-strategy.md)

## Security and project policy

- [SECURITY.md](../SECURITY.md) — vulnerability reporting and security scope
- [CONTRIBUTING.md](../CONTRIBUTING.md) — development workflow and constraints
- [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md)
- [License MIT](../LICENSE-MIT) / [License Apache-2.0](../LICENSE-APACHE)
