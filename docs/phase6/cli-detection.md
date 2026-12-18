# Phase 6.3 — Detection CLI Guide

**Status:** Implemented (2026-12-18). Commands are read-only except explicit `detection run`, which writes one new outcome manifest. No command modifies evidence stores, pipeline bundles or rulesets.

## 1. Commands

### Validate an experiment (never executes the backend)

```bash
aegis detection validate experiment.json [--format text|json]
```

Validates strict experiment JSON, recomputes experiment identity, validates the referenced v2 pipeline bundle/read-only evidence and ruleset hash, and prints the experiment binding and stage list. It does not accept `--backend` and never invokes or probes a backend executable. Invalid experiment → exit 34; inherited evidence/path errors retain existing codes.

### Run one stage (explicit backend execution)

```bash
aegis detection run experiment.json \
  --stage <STAGE_ID> \
  --outcome outcome.json \
  --backend /path/to/Zircolite \
  [--format text|json]
```

- `--backend` is an operator-supplied trusted local executable path, never read from the experiment file.
- Validates the experiment, verifies the stage capture read-only, projects each non-empty record as payload+LF (empty-line frames omitted/counted), invokes Zircolite v4.11.0 with structured arguments, no shell, clean controlled environment, private temporary working directory, timeout (120 s default in library; CLI uses default), strict output bounds, and validates the backend results.
- Writes a new canonical outcome manifest only on complete/partial result; refuses existing targets and path conflicts; no raw events/paths in output.
- Failures: backend version/execution/timeout/output limit → exit 35; invalid backend output/rule identity/row mapping → exit 36; invalid experiment → exit 34; path conflicts/IO → exit 3.

### Compare outcomes and correlate with Phase 6.2 diagnosis

```bash
aegis detection compare experiment.json \
  --outcome raw=outcomes/raw.json \
  --outcome collector=outcomes/collector.json \
  --outcome indexer=outcomes/indexer.json \
  [--format text|json]
```

- Read-only: validates the experiment, reads every supplied outcome file bounded/strictly, requires exactly one outcome for every pipeline stage (missing/extra/duplicate stage → exit 36; malformed `STAGE=FILE` → usage 2), verifies experiment/pipeline/ruleset/backend/config/stage/evidence bindings, recomputes each stage input projection binding, requires every outcome to be `complete`, and re-runs Phase 6.2 diagnosis read-only from the experiment's pipeline bundle.
- Produces deterministic `aegis.detection.comparison-report/v1` JSON/text: stages summary, change aggregates, bounded per-boundary/rule changes with telemetry observation codes, Phase 6.2 earliest/first boundary context and limitations. Output never claims causality or a security incident.
- Invalid outcome/binding/incomplete outcome → exit 36; experiment invalid → 34; inherited evidence errors preserve existing codes.

## 2. Determinism and output

- Text and JSON render the same underlying report data; JSON is deterministic key ordering; repeated equal inputs give byte-identical report output.
- No wall-clock timestamps, absolute paths, hostnames, temporary paths or random identifiers appear in manifests/reports.
- Comparison details are capped (500 rule-boundary changes; 4 MiB report); aggregate counts remain complete with truncation flags.
- Backend timing data from Zircolite is consumed only for status/error-count validation, never hashed into outcomes.

## 3. Exit codes

Existing 0/2–33 remain unchanged; additive:

| Code | Meaning |
|---:|---|
| 34 | `DETECTION_EXPERIMENT_INVALID` |
| 35 | `DETECTION_EXECUTION_FAILED` |
| 36 | `DETECTION_OUTCOME_INVALID` |
| 3 | IO/path conflict (including existing output target) |
| inherited 12/13/14/15/21/22/23 | Evidence/store verification failures |
| 2 | CLI usage error |

## 4. Example

```bash
cargo run --locked -- detection validate /tmp/opencode/phase63-real-e2e/experiment.json --format json
cargo run --locked -- detection run /tmp/opencode/phase63-real-e2e/experiment.json \
  --stage raw --backend /tmp/opencode/phase63-zircolite/extracted/Zircolite-4.11.0-linux-x64/Zircolite \
  --outcome /tmp/opencode/phase63-real-e2e/outcomes/raw.json --format json
cargo run --locked -- detection compare /tmp/opencode/phase63-real-e2e/experiment.json \
  --outcome raw=/tmp/opencode/phase63-real-e2e/outcomes/raw.json \
  --outcome collector=/tmp/opencode/phase63-real-e2e/outcomes/collector.json \
  --outcome indexer=/tmp/opencode/phase63-real-e2e/outcomes/indexer.json --format json
```
