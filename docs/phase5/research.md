# Phase 5 — Research: Prior Art and Design Lessons

**Status:** Phase 5.0 design research. **Access date:** 2026-12-15 unless noted. This is a focused source review, not a systematic survey of all open-source projects; no source code was copied and no listed tool was installed or executed for this design except where explicitly noted (none were executed for Phase 5.0). Versions/dates below were observed on primary pages/registries on the access date; where not independently verified for reuse, they are labelled as documentation observations. Primary URLs are recorded for follow-up.

## 1. Chaos engineering, fault injection and deterministic simulation

### Principles of Chaos Engineering
- **Source:** https://principlesofchaos.org/ (page “Last Update: 2019 March”; accessed 2026-12-15).
- **What it does:** Defines chaos engineering as disciplined experiments on a system to build confidence under turbulent conditions: define steady state, hypothesize it continues in control and experiment, introduce realistic variables, try to disprove the hypothesis; advanced principles include real-world events, continuous automation and minimizing blast radius.
- **Relevance:** Vocabulary for separating hypothesis/control from injected variables, measurable steady state, and bounded blast radius. AEGISRANGE Phase 5 is offline semantic fault injection on derived data, not production chaos.
- **Reuse conceptually:** explicit declared experiment, baseline/control (zero-transform identity), measurable before/after state, deterministic repetition, strict containment.
- **Do not copy:** production traffic experiments, continuous fault orchestration, service-level steady-state metrics, automation against live systems.
- **AEGIS difference:** experiments target immutable stored telemetry and produce verifiable derived artifacts; “steady state” is evidence integrity and byte/hash correspondence, not production SLOs; no live blast radius.

### FoundationDB Simulation
- **Source:** https://apple.github.io/foundationdb/testing.html and https://github.com/apple/foundationdb/blob/main/AGENTS.md (docs label release 8.0.1; accessed 2026-12-15).
- **What it does:** Deterministic single-threaded in-process cluster simulation with simulated machines/disks/network and fault schedules; seeded RNG enables exact replay; `buggify()` injects failures; documentation notes code changes shift deterministic random sequences.
- **Relevance:** Seed + scenario + code version reproducibility; faults at explicit simulation seams; reproducible failure artifacts.
- **Reuse conceptually:** seed/version/input binding, deterministic ordering, scenario-driven failures, checkers/invariants.
- **Do not copy:** custom async runtime/whole-cluster simulator, assumption that a seed alone suffices across binary versions.
- **AEGIS difference:** synchronous local JSONL/SQLite pipeline; reproducibility requires content-addressed definition + contracts + store evidence, not a cluster simulation runtime.

### Antithesis
- **Source:** https://antithesis.com/docs/introduction/how_antithesis_works/ and https://antithesis.com/docs/resources/deterministic_simulation_testing/ (accessed 2026-12-15).
- **What it does:** Managed deterministic testing platform in a deterministic hypervisor explores many timelines with fuzzed inputs/fault injection/property checks; failure reproduction includes debugging artifacts.
- **Relevance:** explicit properties/invariants, branching counterfactual scenarios, reproducible failure artifacts.
- **Reuse conceptually:** property checking, scenario search concepts, parametrized experiment cases.
- **Do not copy:** hypervisor/service/cloud dependency, automated timeline search machinery, different exit semantics.
- **AEGIS difference:** local deterministic single-run verifier with explicit manifest/evidence; no managed platform or required throughput infrastructure.

### TigerBeetle VOPR
- **Source:** https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/internals/vopr.md (accessed 2026-12-15).
- **What it does:** deterministic simulator for production code; stubs clock/network/disk, seeded fault schedules, invariant/storage checkers including byte-identical storage.
- **Relevance:** byte-level storage checkers and seed+commit failure replay.
- **Reuse conceptually:** byte-identical checkers, pinning code revision/scenario, invariant checks after each step.
- **Do not copy:** consensus/cluster simulation or universal production assertions.
- **AEGIS difference:** exact-byte JSONL evidence/replay verification, no distributed consensus.

### Pumba
- **Source:** https://github.com/alexei-led/pumba (latest tagged release observed 1.6.0; accessed 2026-12-15).
- **What it does:** container/network/stress chaos CLI with kill/stop/pause, netem/iptables/stress, NDJSON events, dry-run preview, run IDs, ownership/target caps and cleanup reporting.
- **Relevance:** scoped fault actions, dry-run/preview mindset, run IDs, target caps, structured events, cleanup failure reporting.
- **Reuse conceptually:** explicit ownership/cleanup/status reporting, fail-closed missing prerequisites, bounded targets.
- **Do not copy:** Docker/privileged network/host chaos or live workload disruption.
- **AEGIS difference:** non-destructive semantic telemetry transformations with canonical output/manifests; no privileged host actions.

### AWS Fault Injection Service (FIS)
- **Source:** https://docs.aws.amazon.com/fis/latest/userguide/what-is.html and https://docs.aws.amazon.com/fis/latest/userguide/fis-actions-reference.html (accessed 2026-12-15).
- **What it does:** managed experiment templates with actions/targets/stop conditions/rollback, IAM/CloudTrail audit, warnings about affecting real resources.
- **Relevance:** declarative templates, target scope, guardrails, audit trail, planning vs execution separation.
- **Reuse conceptually:** experiment definitions, explicit limits/stop conditions (output caps/fail closed), action trace.
- **Do not copy:** cloud control plane/IAM/CloudWatch or destructive real-resource actions.
- **AEGIS difference:** local deterministic file artifacts and offline verification, no live infrastructure.

### Linux kernel fault-injection framework
- **Source:** https://docs.kernel.org/fault-injection/fault-injection.html (docs header 7.4.0-rc7; accessed 2026-12-15).
- **What it does:** debugfs injection of allocation/I/O/function errors with probability/interval/count/task filters and `/proc/<pid>/fail-nth` systematic nth-failure testing.
- **Relevance:** deterministic nth-failure/ordinal triggers and budgets.
- **Reuse conceptually:** explicit target counts/ordinals, bounded fault schedules, systematic sweeps.
- **Do not copy:** kernel/debugfs privileges, global process side effects, probabilistic defaults for core tests.
- **AEGIS difference:** semantic record transformations selected by explicit indices/seeded hash rank, no kernel interaction.

### Chaos Mesh
- **Source:** https://chaos-mesh.org/docs/basic-features/ and https://chaos-mesh.org/docs/simulate-io-chaos-on-kubernetes/ (accessed 2026-12-15).
- **What it does:** Kubernetes CRD chaos for pod/network/DNS/HTTP/stress/IO/time/kernel with workflows/scheduling and warnings that IO chaos can damage data.
- **Relevance:** taxonomy/structure of chaos categories; “mistake” IO notion analogous to controlled byte/value corruption.
- **Reuse conceptually:** explicit fault categories, workflow ordering, warnings/containment.
- **Do not copy:** Kubernetes controllers/privileged daemons or destructive cluster operations.
- **AEGIS difference:** controlled semantic JSON transformations over stored telemetry with immutable original evidence.

### Jepsen
- **Sources:** https://jepsen.io/ and https://github.com/jepsen-io/jepsen (site accessed 2026-12-15; latest GitHub tag observed via API: `v0.3.16`; prior repository research recorded license EPL-1.0).
- **What it does:** distributed-systems safety research and open-source safety-testing library; composes histories of operations, nemesis fault injection, and checkers; publishes system analyses and bug reports.
- **Relevance:** conceptual model of history + controlled fault + invariant/checker + reproducible evidence; separation of workload/nemesis/checker.
- **Reuse conceptually:** explicit histories/checkers, failure schedules, deterministic replay of a reported failure from recorded operations.
- **Do not copy:** JVM/Clojure distributed database testing runtime, live cluster disruption, or claiming a single trace proves all executions.
- **AEGISRANGE difference:** local synchronous JSONL/SQLite evidence and semantic transformations, not distributed database safety verification; verifier recomputes exact bytes/steps.

### LitmusChaos
- **Sources:** https://litmuschaos.io/ and https://github.com/litmuschaos/litmus (site accessed 2026-12-15; latest GitHub release observed via API: `3.33.0`).
- **What it does:** CNCF-hosted Kubernetes/cloud-native chaos engineering platform with declarative ChaosHub experiments, probes/steady-state hypotheses, scheduling/workflows and observability integrations.
- **Relevance:** declarative experiment/hypothesis/probes vocabulary, controlled fault scenarios, evidence of expected steady-state outcomes.
- **Reuse conceptually:** declarative experiment files, explicit hypotheses/probes, bounded scenario orchestration.
- **Do not copy:** Kubernetes operator/CRDs, cluster/cloud infrastructure faults, dashboards/SaaS/MCP integration or live workload disruption.
- **AEGISRANGE difference:** offline semantic telemetry transformations with immutable original evidence; no cluster/controller dependency; observations are not production resilience verdicts.

### Toxiproxy
- **Sources:** https://github.com/Shopify/toxiproxy and README at https://github.com/Shopify/toxiproxy/blob/main/README.md (latest GitHub release observed via API: `v2.13.0`; accessed 2026-12-15).
- **What it does:** Go TCP proxy plus HTTP client for deterministic/randomized network condition simulation (latency, down, bandwidth, slow close, timeout, reset peer, slicer, limit_data, packet loss) for testing/CI/development.
- **Relevance:** test-oriented controlled fault toggling, explicit fault parameters, isolation from production, repeatable CI use.
- **Reuse conceptually:** explicitly parameterized, bounded, test-oriented fault controls and deterministic configuration; fail closed on missing targets.
- **Do not copy:** network proxy/daemon/HTTP control plane, packet-level protocol/network chaos, or live-system usage.
- **AEGISRANGE difference:** operates on persisted telemetry records/framing and verifies evidence/provenance offline; no network service or proxy.

## 2. JSON transformation and patch standards

### RFC 6901 (JSON Pointer) and RFC 6902 (JSON Patch), RFC 7396 (JSON Merge Patch)
- **Sources:** https://www.rfc-editor.org/rfc/rfc6901.html, https://www.rfc-editor.org/rfc/rfc6902.html, https://www.rfc-editor.org/rfc/rfc7396.html (April 2013 / October 2014 RFCs; accessed 2026-12-15).
- **What they do:** 6901 defines character-level JSON paths (`~0`/`~1` escaping, array indices); 6902 defines ordered add/remove/replace/move/copy/test operations with unknown operation members ignored and no rollback guarantee; 7396 recursively merges objects with null-as-delete and does not preserve whitespace/member order/number precision.
- **Relevance:** JSON Pointer is a precise, familiar field-location vocabulary for our transformations and diff reports; JSON Patch shows ordered preconditions and the danger of implicit semantics; merge patch shows representation loss.
- **Reuse conceptually:** pointer syntax and ordered operation/precondition framing; explicit strict validation rather than permissive patch defaults.
- **Do not copy:** JSON Patch’s permissiveness (ignored unknown fields), no provenance/byte hashing, no immutable input/output identity; merge patch’s null-as-delete and array replacement; neither preserves original bytes or defines experiment verification.
- **AEGIS difference:** strict versioned operation contract, explicit null semantics, original immutable evidence, canonical modified-record encoding, per-step hashes and independent verifier; report separates logical field paths from physical byte offsets.

### jq
- **Source:** https://jqlang.org/manual/ and https://github.com/jqlang/jq/releases/tag/jq-1.8.2 (manual headed 1.8; release tag observed 2026-06-20; accessed 2026-12-15).
- **What it does:** expressive functional filter language over JSON streams; re-serializes outputs; manual warns number precision/handling can change with build/version.
- **Relevance:** ergonomic inspection/prototyping reference; cautionary example of interpreter/version-based serialization.
- **Reuse conceptually:** pointer/path selection ergonomics as inspiration only; optional external offline oracle in future experiments, not runtime authority.
- **Do not copy:** embedded interpreter, shell execution, multi-output ambiguity, non-strict schema/precision behavior.
- **AEGIS difference:** declarative data-only engine with canonical serializer pinned by contract/golden vectors and hash-bound provenance.

## 3. Telemetry pipelines, normalization and detection engineering

### OpenTelemetry Collector / Contrib
- **Source:** https://github.com/open-telemetry/opentelemetry-collector/releases/tag/v0.167.0 and https://github.com/open-telemetry/opentelemetry-collector-contrib/releases/tag/v0.167.0 (v0.167.0, releases observed 2026-12-09/10; accessed 2026-12-15).
- **What it does:** receiver → ordered processors → exporter pipelines per signal; transform processor (OTTL statements; warns about unsound transformations) and filter processor (drops matching telemetry; alpha per docs) exist. In the checked official docs/processor directories, no fault/inject/corrupt/chaos-named processor was found.
- **Relevance:** ordered per-signal pipeline shape, explicit transform vs drop separation, load-time config validation, processing counters, error posture.
- **Reuse conceptually:** ordered mutate/drop operation vocabulary, explicit counters for processed/selected/emitted records, warning about normalization loss.
- **Do not copy/overclaim:** not a documented controlled fault-injection framework; default ignore/continue error behavior and non-byte-preserving transformations; no original evidence chain/independent replay verifier.
- **AEGIS difference:** offline controlled experiments with immutable source, explicit transformation trace/hashes and independent verification; record loss is an explicit derived outcome, not opaque pipeline drop.

### Sigma / sigma-cli / pySigma
- **Sources:** https://github.com/SigmaHQ/sigma-specification/releases/tag/v2.1.0 (spec v2.1.0; document dated 2025-08-02), https://github.com/SigmaHQ/sigma-cli/releases/tag/v4.2.0 (4.2.0), https://github.com/SigmaHQ/pySigma/releases/tag/v2.5.0 (2.5.0) (accessed 2026-12-15).
- **What they do:** vendor-neutral YAML detection rule format with JSON-schema specification; sigma-cli converts rules to backends and documents offline matching against JSONL/JSON/CSV/EVTX (not production-scale engine per docs); pySigma parses/converts via backends/pipelines.
- **Relevance:** detection-engineering context and future external oracle; field/type/rename/loss faults are relevant test inputs to rules.
- **Reuse conceptually:** versioned rule/schema lineage, processing pipelines as explicit mappings, offline matching as future external test oracle.
- **Do not copy:** Sigma as a telemetry mutation language or provenance system; detection evaluation not part of Phase 5; no rule engine dependency now (MSRV/licensing concerns from prior research).
- **AEGIS difference:** records what bytes changed and how, independently of any rule; Phase 6 may evaluate detection hypotheses separately.

### OCSF and Elastic Common Schema (ECS)
- **Sources:** https://ocsf.io/ and https://github.com/ocsf/ocsf-schema/releases/tag/1.10 (schema 1.10 / version 1.10.0, release observed 2026-11-20); https://www.elastic.co/docs/reference/ecs and https://github.com/elastic/ecs/releases/tag/v9.6.0 (9.6.0, release observed 2026-12-07) (accessed 2026-12-15).
- **What they do:** OCSF is an open security-event schema framework (categories/classes/objects/attributes/profiles/extensions/metaschema); ECS defines common field names/datatypes/levels for Elasticsearch event data and permits custom fields.
- **Relevance:** vocabularies for structural/type/name faults and schema versions; useful future schema-aware fixtures.
- **Reuse conceptually:** field naming/required-field/type examples, versioned schema references.
- **Do not copy:** normalization is intentionally representation-changing/lossy; neither defines controlled mutations, immutable original bytes, replay manifests or first-divergence verification.
- **AEGIS difference:** treats schema-valid/invalid derived output separately from original exact evidence and pins original provenance across schema changes.

## 4. Provenance and integrity concepts

### in-toto
- **Source:** https://in-toto.io/docs/getting-started/ and https://github.com/in-toto/specification/blob/master/in-toto-spec.md (specification v1.0.0, Jun 2023; accessed 2026-12-15).
- **What it does:** supply-chain integrity with signed layout defining steps/artifacts/inspections and signed links recording materials/products/per-step metadata; verification of signatures/rules.
- **Relevance:** separation of plan (definition/layout) from execution evidence (manifest/link), input/output hashes and chaining.
- **Reuse conceptually:** immutable plan vs per-step materials/products hashes, rule-based verification.
- **Do not copy:** PKI/signature/layout authorization stack or claims of unforgeable provenance without keys/trust bootstrap.
- **AEGIS difference:** local single-process offline experiment with unkeyed BLAKE3 consistency hashes; no signer/key management (AUDIT3-009 honesty).

### SLSA provenance
- **Source:** https://slsa.dev/spec/v1.2/provenance and https://slsa.dev/spec/v1.2/build-provenance (v1.2 tag observed 2025-11-24; accessed 2026-12-15).
- **What it does:** verifiable provenance about artifact production; increasing levels depend on trusted control plane/unforgeable provenance.
- **Relevance:** distinguish “what was produced” from “how/with what inputs/parameters”; explicit trust-level language.
- **Reuse conceptually:** provenance schema with explicit inputs/parameters/outputs and honest trust boundary.
- **Do not copy:** SLSA level claims or trusted control-plane guarantees; local operator controls runner.
- **AEGIS difference:** manifest is recomputable local tamper-evidence, not signed SLSA-style provenance.

### W3C PROV
- **Source:** https://www.w3.org/TR/prov-dm/ and https://www.w3.org/TR/prov-o/ (W3C Recommendations 30 April 2013; accessed 2026-12-15).
- **What it does:** generic provenance graph model: entities, activities, agents, derivation/usage/generation relations, bundles.
- **Relevance:** conceptual model for source entity → transform activity → derived output, with provenance-of-provenance.
- **Reuse conceptually:** entity/activity/derivation clarity; bundle/verify concept.
- **Do not copy:** RDF/OWL stack or assumption that provenance assertions self-enforce.
- **AEGIS difference:** compact canonical JSON with strict bounded schema, hashes and recomputed verification rather than RDF graph.

### Merkle logs / Certificate Transparency (RFC 9162, obsoleting RFC 6962)
- **Sources:** https://www.rfc-editor.org/rfc/rfc9162.html (December 2021, Experimental; obsoletes RFC 6962 June 2013) (accessed 2026-12-15).
- **What it does:** append-only Merkle log with domain-separated leaf/node hashing, inclusion and consistency proofs, signed tree heads; acknowledges split-view/trust limitations.
- **Relevance:** domain separation discipline, append-only/hash-chain ideas for possible future experiment history; honest trust limits.
- **Reuse conceptually:** domain-separated hashing (already AEGISRANGE style), append-only/extensibility concepts.
- **Do not copy:** log server/network protocol/TLS/SCT integration or “transparency” claims from a single local log without independent witnesses.
- **AEGIS difference:** Phase 5 has no log/transparency service; manifests are self-contained files unless a future explicit persistence/logging ADR is approved.

## 5. Property-based and data-corruption testing

### QuickCheck (origin), Hypothesis, proptest, PyJFuzz
- **Sources:** https://www.cse.chalmers.se/~rjmh/QuickCheck/ (ICFP 2000, DOI 10.1145/351240.351266); https://hypothesis.readthedocs.io/ (docs accessed 2026-12-15); https://github.com/proptest-rs/proptest and https://crates.io/crates/proptest (1.12.0); https://hackage.haskell.org/package/QuickCheck (2.19.0.0, uploaded 2026-09-16); https://github.com/mseclab/PyJFuzz (README version 1.1.0; release date not verified) (accessed 2026-12-15).
- **What they do:** property-based testing with generated inputs, shrinking, reproducibility/counterexample persistence, state-machine/property abstractions; PyJFuzz shows JSON mutation/fuzz patterns.
- **Relevance:** invariants for exact bytes/determinism/no mutation/framing; shrinking and stateful testing of lifecycle; bounded malformed JSON tests.
- **Reuse conceptually:** explicit properties, deterministic regression fixtures, shrinking/minimal failures, state-machine tests.
- **Do not copy:** treating random sampling as proof; opaque version-unstable failure databases as source of truth; adding a production dependency for tests; hypothesis-jsonschema’s Draft 2020-12 support is not claimed (research notes drafts 04/05/07 tested), so don’t rely on it for AEGIS schemas.
- **AEGIS difference:** product contract is deterministic and testable without PBT library; Phase 5 golden vectors and explicit fixtures are authoritative; any PBT dev-tooling is optional and bounded.

## 6. Earlier AEGISRANGE research (context, not re-validated as current market state)

Prior Phase 0 research (`docs/research/competitive-analysis.md`, `originality-analysis.md`, `github-references.md`, dated 2026-12-14) identified adjacent tools including DetectTrace (https://github.com/g0dse11/DetectTrace; pipeline/first-failing-stage diagnosis), Detection-Replay-Lab (https://github.com/carterlasalle/Detection-Replay-Lab; offline replay/evaluation), rsigma (https://github.com/timescale/rsigma), Hayabusa/Sigma ecosystem, OTel/Vector/Fluent Bit, Chaos Mesh/Jepsen/Toxiproxy, and hash-chain/tamper-evident logging. Those projects were inspected at the documentation/repository level in prior research, not executed; this Phase 5.0 design does not re-verify their current features/versions and records them as prior-art context rather than fresh 2026-12-15 measurements. That review explicitly rejected absolute originality claims and characterized differentiation as **composition/workflow**, not new algorithms. This Phase 5.0 design builds on the repository’s documented position: AEGISRANGE’s defensible contribution is the tight binding of immutable exact-byte evidence, deterministic seed/versioned fault experiments, canonical provenance manifests, independent recomputation, and precise first-divergence reporting in one local synchronous Rust tool. It is not “the first” fault injector, replay tool, provenance system or JSON transformer.

## 7. Synthesis: what to reuse and what to reject

**Reuse conceptually:**
- control/baseline + declared experiment steps + measurable properties (chaos engineering);
- seed + code/contract version + input hash for reproducibility (FoundationDB/TigerBeetle/Antithesis);
- explicit target scope, bounded actions, cleanup/incomplete reporting (Pumba/FIS);
- JSON Pointer syntax and ordered strict preconditions (RFC 6901/6902), without patch permissiveness or byte-loss;
- ordered pipeline mutate/drop semantics and loss awareness (OTel Collector), without treating it as fault injection;
- schema vocabularies/field-change examples (OCSF/ECS/Sigma), without conflating schema validity with evidence integrity;
- plan vs execution attestations and materials/products hashing (in-toto/PROV), without PKI/transparency overclaims;
- property/state-machine testing with pinned counterexamples (QuickCheck/Hypothesis/proptest).

**Reject / defer:**
- cloud/privileged/live fault injection, container/kernel/network chaos, async/distributed simulation;
- embedded jq/scripts/regex predicates/arbitrary expressions;
- SQLite schema changes now; persistent catalog Option C deferred;
- detection/Sigma execution and diagnosis (Phase 6+);
- signatures/MAC/transparency logs (future explicit trust work; AUDIT3-009 remains);
- raw byte/UTF-8/line-ending corruption primitives, merge/split, normalized stages (future explicit contracts).

## 8. Research gaps and honesty limits

- No full code review of external projects, no benchmarking/comparison execution of them, no comprehensive GitHub/market search, no patent/legal originality analysis; external facts rely on primary docs/releases observed on 2026-12-15 and may change.
- No evidence of an exact existing tool implementing AEGISRANGE’s combination was established; absence of found prior art is not proof of uniqueness.
- No new performance claims are derived from this research; Phase 5 benchmarks are future measured work.
