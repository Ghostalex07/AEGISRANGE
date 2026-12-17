# Phase 6.0 — Problem Definition: Detection Pipeline Diagnosis

**Status:** Research and design only (2026-12-17). This document defines the problem; it does not add a Phase 6 feature, schema, contract or CLI. External sources were accessed on 2026-12-17. Repository claims link to the inspected source at Phase 5.7 HEAD `88666040884621f835486cab09d5aaa18d56b516`.

## 1. What is actually broken today

A security event rarely reaches a detection engine as the bytes emitted by its source. Between the operating-system or application source and the detection engine there are collectors, parsers/normalizers, field mappers, enrichers, queues, routers, indexers and rule evaluators. At each boundary an event can acquire, lose or change:

- a field name, nesting level, type, nullability or value;
- a timestamp's precision, timezone, offset or representation (for example milliseconds versus nanoseconds or `Z` versus `+00:00`);
- record count and order through sampling, filtering, deduplication, queue retry, expiry, correlation or enrichment fan-out;
- process, user, host or network context because a normalizer, parser or enricher did not understand the input;
- an event-correlation token, or the ability to tell two identical-looking events apart;
- schema or rule applicability because a logsource, dataset name or field convention changed.

These are not all the same kind of problem. A declared normalizer is expected to rename `CommandLine` to `process.command_line`, convert a timestamp and drop a secret. An incomplete parser may silently omit unparsed fields (Fluent Bit's parser documents that it keeps only parsed fields by default unless `reserve_data`/`preserve_key` are enabled — [Parser filter documentation](https://docs.fluentbit.io/manual/data-pipeline/filters/parser)). A log pipeline can also be misconfigured, an enrichment lookup can return a stale value, a schema change can be incompatible with a consumer, or an attacker can alter data before capture. Those are different causes and require different evidence. Bytes alone do not distinguish an intentional normalization from an accidental omission or malicious tampering.

The operational tools reviewed for this research have strong capabilities, but they solve adjacent problems: collectors transform and route live telemetry (for example [OpenTelemetry Collector processors](https://opentelemetry.io/docs/collector/components/processor/), [Fluent Bit filters](https://docs.fluentbit.io/manual/data-pipeline/filters), [Vector transforms](https://vector.dev/transforms/), [Logstash filter plugins](https://www.elastic.co/docs/reference/logstash/plugins/filter-plugins)); detection platforms run and test rules inside their own stack (for example [Elastic Security rules](https://www.elastic.co/docs/solutions/security/detect-and-alert/choose-the-right-rule-type), [Wazuh data analysis](https://documentation.wazuh.com/current/user-manual/data-analysis/index.html)); and data-quality and lineage systems validate or trace datasets (for example [Great Expectations](https://docs.greatexpectations.io/docs/core/introduction/gx_overview), [OpenLineage](https://openlineage.io/docs/spec/object-model)). None of these, in the documentation reviewed, provides a local, deterministic, evidence-preserving method to compare the exact representation of the same captured telemetry at multiple pipeline boundaries against declared expectations and then relate those observations to a detection backend's outcomes.

## 2. The gap AEGIS could address

The precise problem is:

> Given two or more immutable captures of the same telemetry passing through different declared pipeline stages, under an explicit and bounded statement of how records are expected to correspond and what those stages are allowed to change, produce a reproducible, conservative report of (a) exact evidence binding, (b) record and field-level semantic changes, (c) the earliest captured boundary where an observable difference appears, (d) whether each difference is declared by the contract or is undeclared/ambiguous, and — only with a pinned external detection backend and its verified result binding — (e) whether detection matches observed on the same evidence changed, without claiming authenticity, causality or detection correctness that the evidence cannot establish.

This is a diagnosis-support problem, not a request for another SIEM. It has four difficult parts, in order of importance:

1. **Evidence and correspondence.** The captures must be preserved exactly as evidence (bytes, framing, source hashes), and records must be linked across captures without assuming that a record's content is a unique identifier. CloudEvents, for example, requires a producer to make `source` + `id` unique but treats `id` as an opaque value that a duplicate resend may reuse ([CloudEvents spec](https://github.com/cloudevents/spec/blob/main/cloudevents/spec.md)). A pipeline that changes fields, drops or duplicates records can break or forge any token unless the correspondence method is explicit and bounded.
2. **Declared expectations versus observations.** A change is "expected" only relative to an explicit contract. Re-stating every arbitrary normalizer as an executable rule language would turn AEGIS into another transformation engine with a script attack surface. The useful unit is a small, closed, declarative vocabulary of permitted relations and expectations, with unsupported or ambiguous changes marked as such rather than guessed.
3. **Semantic comparison.** Byte inequality is not semantic inequality: JSON object key order, insignificant whitespace and equivalent RFC 3339 timestamp spellings can differ while representing the same value; a truncated string or lost field can be a real information change; an added default field may be harmless or may alter wildcard/keyword matching. The report must state what was compared and what equivalence assumption was declared.
4. **Detection impact.** A detection rule's result is produced by a specific backend, version, translation pipeline and rule bundle. Parsing a rule, validating it, translating it, executing it and comparing results are five different operations. A rule that fails to match an after-stage capture may be a genuine detection regression on that fixture, a rule that never matched the baseline (so not a regression), an unknown because backend outcomes were not recomputed, or a false-negative risk that needs ground truth; these must not be conflated.

## 3. What counts as success

A successful capability would let a detection engineer or pipeline maintainer answer, on a laptop and from saved artifacts:

- Did each stage capture remain intact, and what exact ingestion/evidence does the report rely on?
- Which record pairs are supported by explicit correspondence metadata, and which are unmatched or ambiguous?
- What changed in a record or JSON field: presence, name, type, value, timestamp representation/instant, truncation, duplication or order?
- Was that change permitted by the declared stage contract, explicitly disallowed, or outside the vocabulary (`unknown`)?
- At which **first captured boundary** did the change become observable, and did it persist, revert or remain ambiguous later?
- If a pinned external detection backend was run, did its observed matches change between baseline and stage captures under identical rule/config identities — and can we explain the limits of that comparison without calling it a verdict?

Failure criteria matter just as much: confidently linking unrelated events from equal payloads, calling every rename "information loss", attributing a cross-stage difference to a named transformation without observing that transformation, treating a translated Sigma query as executed, or presenting an unkeyed hash as proof of authenticity are all failures of the problem definition.

## 4. Relationship to Phase 5

Phase 5 already supplies most of the evidence substrate and a deliberately narrower diagnosis primitive:

- Ingestion preserves strict JSONL evidence, framing and content hashes; `aegis.store/v1` stores raw records, empty-line slots, checkpoints and source identity; read-only `ReplaySource` exposes verified frames ([`src/store.rs`](../../../src/store.rs), [`src/replay.rs`](../../../src/replay.rs), [`src/jsonl.rs`](../../../src/jsonl.rs)).
- Reconstruction/replay and independent `verify-replay` bind exact bytes and a canonical manifest; modern versus migrated-legacy verification levels are explicit ([`src/reconstruct.rs`](../../../src/reconstruct.rs), [`src/replay_manifest.rs`](../../../src/replay_manifest.rs)).
- `aegis.experiment/v0.2` defines a bounded transformation pipeline with nine deterministic JSON/record operations; `aegis.experiment.manifest.v1` binds input evidence, step summaries and output bytes; `verify` recomputes; `compare` reports byte/framing/provenance/field differences and conservative attribution ([`src/experiment_contract.rs`](../../../src/experiment_contract.rs), [`src/transform.rs`](../../../src/transform.rs), [`src/experiment_manifest.rs`](../../../src/experiment_manifest.rs), [`src/experiment_verify.rs`](../../../src/experiment_verify.rs), [`src/experiment_compare.rs`](../../../src/experiment_compare.rs)).
- Crucially, Phase 5 stages are **not** implemented external pipeline stages. It applies one ordered AEGIS-owned transformation pipeline to one verified ingestion. Its compare command has a trace of the transforms AEGIS itself applied; it does not align independent captures from real collectors or prove what a real pipeline did ([Phase 5 transformation model](../../phase5/transformation-model.md), [comparison model](../../phase5/comparison-model.md)).
- The Phase 5 threat model explicitly limits unkeyed BLAKE3 to consistency/integrity rather than authenticity, accepts an operator-trusted parent directory model, and documents plaintext temporary/spool residue (ADR-0023; [Phase 5.7 report](../../phase5/phase5-7-report.md)). Phase 6 must not silently strengthen those claims.

The gap is therefore not evidence storage or a new transformation operation. It is a conservative **cross-capture semantic diagnosis layer** over existing evidence, with a narrow detection-outcome integration boundary.

## 5. Explicit non-problems and non-goals

- This is not a request to build a general log parser, a SIEM, alert triage, a dashboard, a rule marketplace, a cloud service or a distributed live collector.
- It is not a claim that every pipeline change is a security incident, or that a byte difference proves information loss, incorrectness or tampering.
- It is not a request to reimplement Sigma, pySigma, a SIEM query engine or a vendor backend. Detection execution is an external dependency with its own semantics; at most AEGIS can validate bindings, compare pinned outcomes and report uncertainty.
- It does not add SQLite migrations merely to store stage metadata; capture descriptions and reports can be versioned external artifacts until evidence proves a durable catalog is necessary.
- It does not add signing, key management or external transparency logs. Those are separate trust decisions with a higher operational cost; the current threat model first needs a concrete requirement that unkeyed evidence cannot meet.

## 6. Open questions carried into the architecture options

1. Should the first implementation require explicit per-record capture links (opaque tokens/lineage metadata supplied by the capture harness), or also support declared order-only coupling for controlled test harnesses? Any fallback must refuse attribution after possible inserts/drops/reorders instead of guessing.
2. How small can the declarative expectation vocabulary be while still demonstrating value for rename, removal, type change, timestamp normalization, truncation, duplication, drop and reorder?
3. Can stage captures be represented as existing `aegis.store/v1` ingestions plus an external bundle manifest without a schema migration, and what exact binding prevents mixing a manifest with a different store/ingestion?
4. Which detection backend can be run locally and pinned for a later phase without turning AEGIS into a Sigma wrapper or requiring a cloud SIEM? If none is suitable for a first slice, detection impact must remain an explicit interface design and acceptance gate, not an implemented feature.
5. What counts as "first divergence" when a later stage reverts a change? The report must state both first observed change and final equality, as Phase 5 already does for reverted transformations.
