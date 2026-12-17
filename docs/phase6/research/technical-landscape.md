# Phase 6.0 — Technical Landscape

**Status:** Research and design note (2026-12-17). External URLs were accessed on 2026-12-17 unless otherwise noted. This note separates verified standards/documentation facts, inferences from them, and implications for AEGIS. It does not modify the Phase 5 contracts.

## 1. The object being diagnosed

A telemetry record has several layers that pipeline tools often conflate:

| Layer | Example | What can be proven from saved bytes |
|---|---|---|
| Exact bytes/frame | UTF-8 payload, LF/CRLF/NONE terminator, empty-line slot | Byte equality, length, hash, framing, reconstruction; no meaning beyond the bytes |
| JSON representation | Key order, whitespace, number lexeme, duplicate key | Strict JSON parse/canonicalization under a declared policy; duplicate keys/depth/limits can be rejected |
| Structured value | Object members, arrays, types, null | Structural/value difference at a JSON Pointer; semantic equivalence only under a declared relation |
| Domain meaning | `process.command_line`, event time, user/host identity | A declared schema/convention plus a contract; bytes alone cannot decide whether a rename preserves intent |
| Event identity across captures | Which stage-1 record corresponds to which stage-0 record | Only explicit, bounded linkage metadata; content equality is not a reliable identity mechanism |
| Detection outcome | Rule match/no-match, correlation, alert | A pinned backend's observed result on a pinned input; not an intrinsic property of telemetry bytes |

AEGIS Phase 5 already implements exact-byte preservation and strict JSONL framing, including LF/CRLF/NONE and empty-line slots ([`src/jsonl.rs`](../../../src/jsonl.rs), [`src/store.rs`](../../../src/store.rs)); strict depth/duplicate-key/limit handling and bounded canonical JSON (`aegis.canonical-json.v1`; [`src/experiment_contract.rs`](../../../src/experiment_contract.rs), [`src/validation.rs`](../../../src/validation.rs)); and streaming record/field diffs with conservative attribution ([`src/experiment_compare.rs`](../../../src/experiment_compare.rs)). Those are reusable foundations, not a complete multi-stage diagnosis model.

## 2. Representation, identity and time

### JSON Pointer and JSON Schema

[RFC 6901](https://www.rfc-editor.org/rfc/rfc6901) defines a simple path syntax (`~0`/`~1` escaping) for locating a value in a JSON document; Phase 5 uses it for field targeting and diff reporting. JSON Schema 2020-12 is a vocabulary for validation, annotation and structural constraints; the validation specification distinguishes assertions from annotations (for example, `format` is an annotation unless a vocabulary/implementation treats it as an assertion; [JSON Schema validation](https://json-schema.org/draft/2020-12/json-schema-validation)). Neither RFC 6901 nor JSON Schema says whether changing `/a/b` to `/a/c` is an expected rename, whether dropping `/a/b` loses security-relevant information, or whether an after-stage document still represents the same event. Those are contract and correspondence questions.

Consequences for AEGIS:

- JSON Pointer is the right location vocabulary for field-level observations; it is not an identity or provenance vocabulary.
- JSON Schema can describe allowed shapes per stage, but compatibility of shape is weaker than semantic preservation. Confluent Schema Registry's compatibility modes are a useful precedent: `BACKWARD`, `FORWARD`, `FULL` and transitive variants test reader/writer compatibility against one or more schema versions, with `BACKWARD` as default ([Schema evolution and compatibility](https://docs.confluent.io/platform/current/schema-registry/fundamentals/schema-evolution.html)). They answer a schema-evolution question, not "does rule R still match the same semantic event?" and not "which captured field changed?".
- Phase 5's canonical JSON number policy uses exact integer handling and finite binary64 for non-integers rather than silently coercing all numbers through floating point ([`src/experiment_contract.rs`](../../../src/experiment_contract.rs)). Any stage comparison must state whether it compares canonical values or a declared domain equivalence; otherwise `1` versus `1.0` or timestamp precision changes produce misleading classifications.

### Timestamps

[RFC 3339](https://www.rfc-editor.org/rfc/rfc3339) specifies Internet date/time syntax with offsets and optional fractional seconds. Equivalent instants can have different textual offsets or fractional precision, and time-zone/local-offset mistakes change meaning without changing shape. Phase 5's `shift_timestamp` deliberately accepts a narrower strict uppercase `T`/`Z` RFC 3339 subset and preserves fractional width, failing on precision loss ([`src/transform.rs`](../../../src/transform.rs)); Phase 5.7's comparison classifier accepts numeric offsets for classification but reports conservatively ([phase 5.7 report](../../phase5/phase5-7-report.md)). This is an example of the distinction AEGIS must preserve:

- **Representation change:** `2026-01-01T00:00:00Z` and `2026-01-01T00:00:00.000Z` may denote the same instant but differ in fractional width and lexical form.
- **Semantic time change:** instant differs, timezone interpretation is wrong, offset is lost, precision is truncated, or the value is no longer valid RFC 3339.
- A contract may declare normalization to UTC or precision reduction as expected; without that declaration the report should state the observed difference and the declared assumption, not call it equal or lost.

### Event identity and CloudEvents

CloudEvents 1.0 requires `source` + `id` to be unique for each distinct event, says a duplicate resend may reuse the same `id`, and explicitly treats `id` as opaque; it does not standardize cross-stage lineage or content identity ([CloudEvents spec](https://github.com/cloudevents/spec/blob/main/cloudevents/spec.md)). This is a strong warning against deriving cross-capture correspondence from payload equalities or content hashes. It is also a useful precedent for declaring a correlation key's scope and producer obligations.

Implication: AEGIS should permit a capture harness or a tested pipeline to supply an **opaque linkage token** as a claimed correlation key, and must treat collisions, missing tokens and transformations that remove/tokenize fields as uncertainty. A linkage token establishes *correspondence under the declared capture protocol*, not authenticity of the record or proof that the source really produced it. If no explicit link exists, only aggregate/schema-level observations or declared order-only assertions with strict invariants should be allowed; content-based fuzzy matching is not reliable after drop/duplicate/reorder.

### Semantic conventions

OpenTelemetry Semantic Conventions define common semantic attributes and meanings across telemetry and are generated/maintained as a separate standard with evolving versions ([semantic-conventions repository](https://github.com/open-telemetry/semantic-conventions)). They are valuable vocabulary for field names and meanings (`service.name`, `process.*`, `network.*`, etc.), but are not a universal event schema and do not capture all security products or vendor extensions. Elastic Common Schema (ECS) plays a similar role in the Elastic ecosystem ([ECS repository](https://github.com/elastic/ecs)); Wazuh has its own Wazuh Common Schema for decoded fields ([Wazuh decoders documentation](https://documentation.wazuh.com/current/user-manual/data-analysis/decoders.html)). This plurality is itself part of the problem: a rule's field expectations are relative to a logsource, schema and backend, not a single cross-vendor ontology.

## 3. Pipeline, lineage and reproducibility patterns

### Observability processor model

OpenTelemetry Collector processors are ordered in a pipeline; the `transform` processor uses OTTL statements to add/update/rename/delete attributes and parse/redact/normalize values, the `filter` processor drops telemetry matching conditions, and `redaction` deletes attributes outside an allowlist ([Collector transforming telemetry](https://opentelemetry.io/docs/collector/transforming-telemetry/), [handling sensitive data](https://opentelemetry.io/docs/security/handling-sensitive-data/)). Fluent Bit distinguishes filters and per-input/output processors; its `modify` filter applies rules in order, its `parser` filter has explicit keep-original switches, and `record_modifier` can append fields or exclude keys ([Fluent Bit manuals](https://docs.fluentbit.io/manual/data-pipeline/processors)). Vector's remap transform runs a VRL program per event and can emit multiple events; route/filter transforms split or discard streams ([Vector remap](https://vector.dev/docs/reference/configuration/transforms/remap), [VRL](https://vector.dev/docs/reference/vrl)). Logstash's `mutate` filter documents a fixed internal execution order for mutations and notes that renaming multiple fields is not order-guaranteed ([mutate filter](https://www.elastic.co/docs/reference/logstash/plugins/plugins-filters-mutate)); its `date` filter defaults to millisecond precision unless `precision => "ns"` is set ([date filter](https://www.elastic.co/docs/reference/logstash/plugins/plugins-filters-date)).

These are real transformation semantics that can create exactly the changes AEGIS wants to diagnose. The tools expose configuration and runtime metrics, and some expose test harnesses or audit/debug output, but the reviewed documentation does not describe an immutable per-event, cross-tool stage-capture manifest that can later be independently verified and semantically compared against a closed contract.

### Dataset/job lineage

OpenLineage models runs, jobs, datasets, inputs/outputs and extensible facets, including schema, data-quality and column-lineage facets; its unit of lineage is generally dataset/job/run metadata rather than per-record field transformations ([OpenLineage object model](https://openlineage.io/docs/spec/object-model)). Great Expectations expresses verifiable expectations over batches and reports validation results; it can test transformed data and integrates with pipelines, but its documented abstraction is batch-level data quality, not cross-pipeline record correspondence or detection-backend result deltas ([GX overview](https://docs.greatexpectations.io/docs/core/introduction/gx_overview)).

Implication: AEGIS should borrow the discipline of explicit declarations, documened run identity and validation results, but not pretend dataset-level lineage is event-level attribution. Event-level semantic diff and record linkage are the differentiated layer; dataset lineage is useful context metadata only.

### Deterministic replay and simulation

Deterministic replay projects such as rr record and replay process execution for debugging ([rr README](https://github.com/rr-debugger/rr)), and deterministic simulation projects already surveyed in Phase 5 research pin seeds, schedules and code versions to reproduce behavior ([Phase 5 research](../../phase5/research.md), [FoundationDB simulation](https://apple.github.io/foundationdb/testing.html)). They establish the value of reproducibility, but they replay a process or simulated system, not two independently captured telemetry representations. AEGIS Phase 5 already applies deterministic re-execution to its own manifest-bound transformation pipeline; Phase 6 needs to preserve that determinism while acknowledging that external pipeline transformations between captures are not re-executed and are observed only through captures.

## 4. Detection-rule ecosystem semantics

Sigma is a YAML detection-rule format with logsource, detection selections and condition expressions; the specification is versioned (observed 2.1.0, release date 2025-08-02) and includes rule, correlation and filter specifications plus modifier/taxonomy appendices ([Sigma specification](https://sigmahq.io/sigma-specification/), [spec repository](https://github.com/SigmaHQ/sigma-specification)). SigmaHQ rules use the Detection Rule License; pySigma and sigma-cli are tooling libraries under LGPL-2.1 and are maintained separately ([Sigma reference](https://sigmahq.io/docs/basics/rules.html), [pySigma](https://github.com/SigmaHQ/pySigma), [sigma-cli](https://github.com/SigmaHQ/sigma-cli)).

The ecosystem separation is crucial:

- **Parse:** read rule text into a structured object; syntax and schema checks.
- **Validate:** check allowed fields, logsource semantics, modifiers, correlations or backend constraints. Validation is not a guarantee that a backend query is semantically equivalent.
- **Translate:** pySigma backends convert a rule into a target query language or saved-search format ([Sigma backends](https://sigmahq.io/docs/digging-deeper/backends.html), [sigma-cli conversion](https://github.com/SigmaHQ/sigma-cli)). Translation output is not an execution result.
- **Execute:** a detection engine or SIEM evaluates the translated or native rule against actual telemetry; results depend on backend version, index mappings, query semantics, time windows, field normalization and event correlation. Hayabusa and Chainsaw illustrate local Sigma-based evaluation for Windows forensic artifacts, not a generic multi-backend detector ([Hayabusa](https://github.com/Yamato-Security/hayabusa), [Chainsaw](https://github.com/WithSecureLabs/chainsaw)). Wazuh's logtest API can return decoded output and rule matches with trace levels inside its own engine ([Wazuh engine](https://github.com/wazuh/wazuh/blob/main/docs/ref/modules/engine/README.md), [logtest](https://wazuh.github.io/wazuh-indexer-plugins/ref/modules/content-manager/rule-testing.html)). Elastic Security and Splunk document their own rule types, schemas and validation workflows ([Elastic rule types](https://www.elastic.co/docs/solutions/security/detect-and-alert/choose-the-right-rule-type), [Splunk CIM](https://help.splunk.com/en/data-management/common-information-model)).
- **Compare:** only after pinned executions against the same input bindings can one compare observed match outcomes. AEGIS can own conservative comparison logic; it should not claim to be the detection engine without a separate decision.

## 5. Evidence, integrity and auditability

Existing evidence systems separate content preservation from trust:

- Phase 5 uses BLAKE3 content hashes and canonical manifests for tamper-evident consistency, not signatures or authenticity; ADR-0023 records unkeyed hashes, operator-trusted parent directories, TOCTOU and plaintext temporary files as limits ([ADR-0023](../../decisions/0023-experiment-provenance-verification-and-comparison.md)).
- in-toto attests software-supply-chain steps using layouts and signed link metadata; Sigstore provides signing/verification infrastructure for software artifacts ([in-toto](https://github.com/in-toto/in-toto), [Sigstore](https://github.com/sigstore/sigstore)). These are useful patterns for future trusted capture attestations, but require key/identity/trust-root decisions and do not by themselves solve telemetry semantic comparison.
- Certificate Transparency-style append-only logs and transparency-service designs address public verifiability of log inclusion; they are heavyweight relative to a local lab and require external trust infrastructure. They are not justified for the first slice unless the threat model specifically requires detecting a fully compromised local operator.

Implication: Phase 6 should first make the **evidence binding and uncertainty model** rigorous with unkeyed hashes and external manifests, as Phase 5 does. Signing/key management should be a separate future decision motivated by a concrete adversary that can rewrite all local artifacts.

## 6. Landscape conclusions and constraints for AEGIS

1. **There is a real gap at the intersection** of exact cross-stage capture preservation, explicit record correspondence, closed-vocabulary semantic contracts, first-observed divergence, and optional detection-backend outcome comparison. Adjacent tools are strong individually, but the reviewed capabilities do not combine these into a local reproducible diagnosis artifact.
2. **The gap is narrow and partly organizational.** It depends on capturing stage exports and knowing/declaratively linking records; AEGIS cannot discover an unobserved stage or prove causality from two snapshots. The first implementation must make this dependency explicit rather than build instrumentation into every collector.
3. **Existing Phase 5 contracts are reusable for capture evidence, framing, canonical typing and deterministic reexecution.** The missing layer is a sidecar capture/correspondence/contract model and cross-capture semantic comparison; no SQLite schema change is required to test the hypothesis.
4. **Sigma execution must remain external** if attempted. The safe integration point is a pinned backend-result artifact plus conservative outcome comparison, not a from-scratch rule engine or static field-dependency claim presented as proof.
5. **The laptop constraint is feasible for the narrow layer.** Existing Phase 5 release measurements show streaming bounded memory for 2,000–10,000-record multi-step runs and 1 MiB-record workloads ([Phase 5 benchmark results](../../phase5/benchmark-results.json)). Cross-stage comparison adds O(captures × records) capture metadata, not a distributed service; local SQLite stores and sidecar manifests remain within laptop storage/CPU if limits and streaming comparisons are preserved.
