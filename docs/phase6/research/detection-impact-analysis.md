# Phase 6.0 — Detection Impact Analysis (Direction B)

**Status:** Research and design assessment only (2026-12-17). This document evaluates whether AEGIS should analyze how telemetry changes affect detection outcomes. It does not implement rule parsing, translation, execution or a detection engine. External sources were accessed on 2026-12-17.

## 1. Why telemetry changes can change detection outcomes

Detection rules match fields, values, types, event types, sequences and time windows. The same rule bundle can produce different observed matches when any of the following change before or inside the detection backend:

- a field a rule selects is renamed or removed by a normalizer (e.g., vendor field to ECS/WCS/semantic-convention field);
- a type changes (number vs string) or a value's representation changes (case, whitespace, escaped path, CIDR/IP textual form) such that backend comparison semantics differ;
- a timestamp instant, timezone, precision or truncation changes, altering time-range queries or correlation windows;
- a record is dropped, duplicated or reordered, changing single-event matches, thresholds, sequence matching or correlation;
- a field is added or wildcard/keyword matching broadens or changes evaluation;
- a logsource/dataset/category changes and the rule is no longer applicable or the backend's field mapping changes;
- normalization or enrichment drops process/network/user context needed by a rule, or supplies stale/wrong enrichment;
- a rule is translated differently due to backend, pipeline, plugin or rule-bundle version changes.

A detection outcome delta is therefore valuable evidence, but it is **not** the same as finding a root cause. A single captured field change and a match change are correlated observations on the same evidence; other unobserved changes may have occurred between stages.

## 2. Separate the five operations

The Sigma ecosystem makes clear that these are distinct capabilities; AEGIS must not blur them.

| Operation | Question answered | Who should own it in a conservative architecture | What it does **not** prove |
|---|---|---|---|
| **Parse** | Is the rule syntactically readable and structurally represented? | Existing Sigma parser/pySigma or the target backend; AEGIS at most verifies an opaque rule bundle identity | Field semantics, translation equivalence or execution. |
| **Validate** | Is the rule structurally/semantically accepted for a logsource/backend? | pySigma/backend/schema-aware validator; AEGIS may bind a validation result to a pinned rule bundle | That a matching event exists or that the validation applies identically across backends. |
| **Translate** | What query/saved search does a backend produce? | pySigma backend or backend-native converter ([Sigma backends](https://sigmahq.io/docs/digging-deeper/backends.html), [Sigma CLI](https://github.com/SigmaHQ/sigma-cli)) | Execution, data availability, index mapping or result equivalence. |
| **Execute** | Which rules match which telemetry on this specific backend/version/config/time window? | The external detection engine/SIEM/backend; AEGIS must not reimplement it in this direction (local examples such as [Hayabusa](https://github.com/Yamato-Security/hayabusa)/[Chainsaw](https://github.com/WithSecureLabs/chainsaw) are artifact-scoped; Wazuh logtest is engine-scoped; Elastic/Splunk are full platforms) | Root cause of the match change, absence of other events, or ground-truth false-negative status. |
| **Compare** | Did observed outcomes change between baseline and after-stage evidence under pinned identities, and where does the telemetry diff coincide? | This is the part AEGIS can legitimately own, consuming verified evidence and traceable backend results | Correctness of the rule, security truth, or a PASS/FAIL diagnosis of the pipeline. |

**Parse + validate + translate** are well covered by existing tooling; implementing them from scratch would duplicate pySigma/backend logic and become a Sigma wrapper. **Execute** is backend-specific; embedding a SIEM execution engine or requiring cloud/vendor infrastructure contradicts the local-first minimal-dependency constraint. Static rule-field matching without execution can at best produce an *advisory dependency hint*: Sigma modifiers, logsource/pipeline transformations, backend mappings, correlations and wildcard/keyword semantics mean the set of fields "referenced" in YAML is not a complete or faithful execution model. It must never be presented as proof that a rule still matches.

## 3. What AEGIS could add without becoming a Sigma wrapper

A narrow, defensible detection-impact layer would be a **consumer and comparator of pinned backend outcomes**, not an executor.

### 3.1 Proposed evidence inputs (design only)

1. **Verified telemetry evidence:** existing capture(s) and stage comparison artifacts from Direction A. No transformation of detection input by AEGIS.
2. **Pinned rule bundle identity:** hash and identifiers for the rules involved, the rule-format/spec version, backend adapter version, processing/translation pipeline configuration and relevant engine version/config. This is metadata sufficient to detect mixing, not a semantic reimplementation.
3. **Backend outcome manifest:** a bounded, versioned external artifact produced by a trusted local workflow/backend run (or by a future explicitly designed adapter). At minimum:
   - input evidence binding (which ingestion/capture hash/stream bytes were evaluated) and evaluation scope (time window, indexes/partitions, config);
   - rule bundle and backend identity hashes;
   - per-rule observed outcome(s): matched/not matched/error/unknown, with bounded references to matching records (not full sensitive payloads);
   - explicit `unknown`/`unsupported`/`tool_error` status and whether the backend was actually executed or the file is merely claimed output.
4. **Optional controlled baseline ground-truth labels** for a benchmark/validation fixture (known positive/negative), clearly separate from production evidence. Labels are test metadata, not proof about arbitrary telemetry.

AEGIS can verify the byte/schema/hash bindings of these inputs and recompute its comparison report. It cannot verify a backend's internal correctness merely from a claimed manifest; if the backend cannot be re-run in a pinned workflow, the report must mark the outcome provenance as supplied/not independently executed.

### 3.2 Comparison semantics

For each rule and comparable scope, report one of:

- `both_match`, `both_no_match`: observed outcome unchanged under pinned binding; this is not a claim of correctness or absence of false negatives.
- `lost_match`: baseline backend observed a match and after-stage backend observed no match on otherwise bound runs. On a labelled known-positive fixture this is an **observed detection regression**; on unlabelled telemetry it is a lost observed match, and possible false-negative risk requiring investigation — not a proven false negative.
- `gained_match`: baseline no match, after-stage match; may be an intended repair, a broadening/possible false positive, or noise; report as observation.
- `indeterminate`/`unknown`: missing backend result, mismatched evidence/config/rule bundle, unimplemented backend semantics, backend error, non-comparable scopes or time windows.

The report can juxtapose the first captured telemetry divergence with outcome changes so an engineer knows where to investigate (for example a field removal observed at stage 2 and a lost match in a rule whose backend query uses that normalized field). It must not say "the normalization broke the rule" unless a controlled experiment pins all other variables and the backend result is recomputed; even then, say "on fixture X with backend Y version Z, the declared change coincides with this outcome change", not universal correctness.

### 3.3 Why this is hard enough to merit its own gate

- **Backend heterogeneity:** Sigma is a portable rule format; translation to SPL/KQL/EQL/ES|QL/LEQL etc. has backend-specific behavior. A single query string does not define behavior across index mappings, nulls, arrays, time zones or correlations ([Sigma spec](https://sigmahq.io/sigma-specification/), [Elastic rule types](https://www.elastic.co/docs/solutions/security/detect-and-alert/choose-the-right-rule-type)).
- **Execution reproducibility:** local Sigma forensic tools are scoped (Hayabusa/Chainsaw on Windows artifacts); a generic local JSONL-to-outcome engine does not exist in the reviewed ecosystem without building/vendor running one. AEGIS should not silently turn into that engine.
- **False-negative claims require ground truth:** an unlabelled capture that does not trigger a rule is usually just a non-matching event. Claiming false-negative risk requires either a known-positive baseline comparison or rule-assurance reasoning beyond AEGIS's evidence model.
- **Correlation and windows:** event ordering, duplicate/drop effects and time precision matter for sequence/correlation rules; backend results must pin scope and window, not just rule text.

## 4. Recommended scope decision

For the first Phase 6 slice, **defer detection execution** and evaluate Direction A's cross-stage semantic integrity first. Design the architecture so a detection layer can be added later via a sidecar outcome manifest and optional adapter, but do not let it block or contaminate the core capture/comparison hypothesis.

A separate **go/no-go gate for Direction B** should require:

1. A concrete local workflow that can actually execute a pinned detection backend on the same JSONL evidence and produce reproducible outcome manifests without mandatory cloud/commercial dependencies (otherwise the feature becomes a file-format-only adapter with weak proof).
2. Agreement that AEGIS consumes/recomputes outcome bindings and compares observed outcomes, rather than owning Sigma parsing/translation/execution.
3. Acceptance tests with labelled fixtures, backend version/config mismatch failures, unknown statuses and explicit prohibition of false-negative/root-cause overclaims.
4. Evidence that users need rule-outcome delta in addition to semantic telemetry change reports; otherwise Direction A alone addresses the core problem with less dependency and ambiguity.

If those conditions cannot be met, keep detection impact as documentation/analysis guidance and do not implement a Sigma integration layer. That is preferable to becoming a Sigma wrapper or an untrustworthy "rule field checker".
