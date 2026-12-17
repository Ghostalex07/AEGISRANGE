# Phase 6.2 — CLI: Capture Validate, Compare and Diagnose

**Status:** Implemented Phase 6.2 (2026-12-17). Source: [`src/cli.rs`](../../src/cli.rs), [`src/capture_pipeline.rs`](../../src/capture_pipeline.rs), [`src/validation.rs`](../../src/validation.rs).

## Commands

```text
aegis capture validate <BUNDLE> [--format text|json]
aegis capture compare <BUNDLE> [--format text|json]      # Phase 6.1 two-stage v1 contract
aegis capture diagnose <BUNDLE> [--format text|json]     # Phase 6.2 linear multi-stage v2 contract
```

- **`validate`** reads the bundle strictly (bounded regular file, no BOM/duplicate/unknown fields/depth limit), auto-detects `aegis.capture.bundle/v1` or `/v2`, verifies every referenced store read-only with the immutable/no-sidecar SQLite path, validates paths/aliases/record indices/links/contracts, and prints `aegis.capture.validation-report/v1` or `/v2`. No semantic diagnosis is performed.
- **`compare`** remains the v1 two-stage command and report (`aegis.capture.report/v1`). It is unchanged and rejects v2 bundle contracts as invalid (exit 32). Use `diagnose` for v2.
- **`diagnose`** accepts v2 only, verifies all stages and links, performs boundary semantic/byte evaluation, explicit-chain restoration analysis and deterministic report construction (`aegis.capture.diagnosis-report/v1`). It is read-only and never writes stores, bundles, reports or SQLite sidecars.

Formats: `--format json` emits one deterministic compact JSON object plus newline; `--format text` emits a deterministic line-oriented rendering of the same underlying fields. Reports contain no raw payload values, absolute paths, timestamps, hostnames or random IDs.

## Exit codes

Existing codes 0, 2–31 are unchanged. Capture-specific additive codes:

| Code | Meaning |
|---:|---|
| 0 | Validation success or diagnosis completed (observed differences are not errors). |
| 2 | CLI usage / argument parse error. |
| 3 | I/O, missing/unreadable/non-regular path, path conflict, store/bundle/sidecar alias, or store-sidecar refusal. |
| 12/13/14/15/21/22/23 | Inherited incompatible/corrupt/inconsistent evidence or eligibility errors from read-only verification. |
| 32 | `CAPTURE_BUNDLE_INVALID` — invalid JSON/schema/contract/graph/composition/correspondence/limits/wrong contract for command. |
| 33 | `CAPTURE_COMPARISON_FAILED` — comparison/diagnosis execution or report-size failure (including rendered report >4 MiB). |

Errors go to stderr with sanitized `error[CODE]: ...` messages; no partial report is printed on render failure. Successful stdout follows the project BrokenPipe/stdout-write conventions.

## Examples

```bash
# Validate a three-to-sixteen-stage linear v2 bundle (auto-detect v1 too)
cargo run --locked -- capture validate /tmp/pipeline.json --format json

# Diagnose a four-stage linear pipeline
cargo run --locked -- capture diagnose /tmp/pipeline.json --format json

# Legacy two-stage v1 compare remains available
cargo run --locked -- capture compare /tmp/two-stage.json --format text
```

`--work-dir`-style options do not exist here: bundles reference stores explicitly, and no output file is written. To preserve a report, the operator redirects stdout; AEGIS never overwrites caller paths.

## Compatibility and limits

- v1 bundles/behavior/golden vectors/reports remain tested.
- v2 supports strict linear pipelines of 3..=16 stages only (no DAG/branching/cycles), explicit link rules, closed v1 contracts per boundary, total rules ≤256, total links ≤100,000, bundle ≤16 MiB, report ≤4 MiB, 500 findings/record details/restoration details.
- Malformed/non-JSON payloads inside otherwise valid evidence are reported `unsupported` rather than semantically compared; captured output outside strict JSON/JSONL ingestion remains out of scope.
