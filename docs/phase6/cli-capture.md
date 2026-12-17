# Phase 6.1 — CLI Usage Guide: `aegis capture`

Phase 6.1 adds two read-only, local, synchronous commands. They never write to SQLite stores, never overwrite bundle/input files, never migrate evidence and require no network connection.

## Command summary

```text
aegis capture validate <BUNDLE> [--format text|json]
aegis capture compare  <BUNDLE> [--format text|json]
```

- `validate` strictly parses the capture bundle/contract, resolves both stage stores relative to the bundle directory, verifies both referenced ingestions through the existing read-only evidence checks, validates explicit link record ranges and prints a deterministic validation summary. It does not compare records or emit findings. Stores with existing WAL/SHM/journal sidecars are refused so clean evidence is read immutably without sidecar mutation.
- `compare` performs the same mandatory validation then compares every explicit link, evaluates the closed contract, classifies records and prints a deterministic report. Differences are an observation, not a failure: successful comparison exits 0.
- `--format json` emits one compact deterministic JSON object plus newline. `--format text` emits a stable human-readable rendering of the same information; control characters in text fields are escaped/truncated.
- Neither command writes a report file or persists conclusions; the report is recomputed on each run and is not trusted as future evidence.

## End-to-end example

```bash
# 1. Capture two stage exports and ingest each with existing AEGIS commands.
aegis store init /tmp/capture-demo/collector.db
aegis ingest --root /tmp/capture-demo/collector --store /tmp/capture-demo/collector.db \
  --format json data.jsonl

aegis store init /tmp/capture-demo/normalizer.db
aegis ingest --root /tmp/capture-demo/normalizer --store /tmp/capture-demo/normalizer.db \
  --format json data.jsonl

# Use the returned ingestion IDs in bundle.json (store paths are relative to bundle.json):
cat > /tmp/capture-demo/bundle-body.json <<'JSON'
{
  "bundle_contract": "aegis.capture.bundle/v1",
  "stage_a": {
    "stage_id": "collector",
    "store_path": "collector.db",
    "ingestion_id": "ing_<stage_a_ingestion_id>"
  },
  "stage_b": {
    "stage_id": "normalizer",
    "store_path": "normalizer.db",
    "ingestion_id": "ing_<stage_b_ingestion_id>"
  },
  "links": [
    {"key": "event-0", "stage_a_record": 0, "stage_b_record": 0}
  ],
  "contract": {
    "contract_version": "aegis.capture.contract/v1",
    "rules": [
      {"id": "preserve-id", "op": "preserve", "pointer": "/id"},
      {"id": "rename-old", "op": "rename", "from": "/old", "to": "/new"}
    ]
  }
}
JSON

# 2. Seal the derived bundle identity (or compute bundle_id per the format document).
cargo run --release --locked --example capture_bundle_seal -- \
  /tmp/capture-demo/bundle-body.json /tmp/capture-demo/bundle.json

# 3. Read-only validate then compare.
aegis capture validate /tmp/capture-demo/bundle.json --format json
aegis capture compare /tmp/capture-demo/bundle.json --format text
aegis capture compare /tmp/capture-demo/bundle.json --format json
```

The bundle file must be named/created by the operator; the helper example is a convenience for sealing/test/benchmarking, not a new production subcommand or a contract beyond the documented hash formula. The capture stores must be closed/static evidence artifacts.

## Exit codes and failure behaviour

Existing codes are unchanged. Phase 6.1 adds:

| Exit | Error code | Meaning |
|---:|---|---|
| 0 | — | Validation valid / comparison completed (differences still exit 0). |
| 2 | CLI usage | Missing/unknown arguments (clap usage errors). |
| 3 | `CAPTURE_IO_ERROR`, `CAPTURE_PATH_CONFLICT`, or inherited store/path I/O | Missing/inaccessible/non-regular bundle or store path, FIFO/device/directory rejected before blocking, bundle/store/sidecar path alias conflict, existing SQLite WAL/SHM/journal sidecar refusal, output write failure. |
| 32 | `CAPTURE_BUNDLE_INVALID` | Invalid JSON/UTF-8/BOM, duplicate JSON key, wrong root/type/version, missing/unknown field, oversized/deep bundle, malformed contract/link/key/pointer, bundle ID mismatch, conflicting/duplicate record links, or out-of-range record reference. |
| 33 | `CAPTURE_COMPARISON_FAILED` | Non-inherited comparison/report failure (for example report size cap exceeded or internal evidence inconsistency). |
| 12/13/14/15/21/22/23 | inherited Phase 3/4 codes | Store incompatible/corrupt/metadata/checkpoint/migration-required/ingestion-not-found/not-complete evidence rejection. |

Validation/comparison failures write `error[<CODE>]: <sanitized message>` to stderr and nothing to stdout. Success writes the deterministic report to stdout. A broken pipe on successful stdout handling follows the existing CLI convention; other stdout write failures exit 3.

## What the report contains

The JSON report has `report_contract: "aegis.capture.report/v1"` and includes:

- `status: "compared"`, `bundle_id`, `bundle_hash`, `contract_version`;
- `stage_a`/`stage_b` evidence summaries (stage ID, ingestion ID, verification level/state, source contract/full source hash when present, input evidence hash, total bytes, record count, empty-line count) — no paths;
- `counts` (link declarations, unique keys, unambiguous/ambiguous links, per-stage record classification counts);
- `byte_comparison` (payload byte identity/difference totals, terminator changes, structural equality/difference totals, representation-only pair count, empty-line count equality);
- `contract_statuses` counts by status;
- optional `earliest_observed_boundary` with the smallest stage-A differing linked pair;
- bounded `findings` (rule evaluation/undeclared change detail: status, reason, rule ID, operation, RFC 6901 pointers, type/length summaries; no raw values);
- bounded `record_details` (classification, linked/unlinked indices and line numbers, equality flags, payload hashes/lengths, terminators, counts);
- `findings_truncated`/`record_details_truncated` flags when the 500-entry detail caps were reached; aggregate counts remain complete;
- fixed `limitations`.

Text output renders the same fields with escaped control characters; it never includes raw payload values. Validation JSON uses `report_contract: "aegis.capture.validation-report/v1"` with `status: "valid"` and the same evidence summaries/limits.

## Examples of interpretation

- `matched_expected_change` means all observed structural differences were covered by satisfied declared expectations; it does **not** prove which internal component performed them.
- `matched_unexpected_change` includes `undeclared_change` and `declared_but_violated` findings. It is a conservative observation for investigation, not proof of malice or vulnerability.
- `matched_representation_only` means JSON structure matched after stable-key comparison but payload bytes or terminator differed; it is not information loss.
- `matched_unknown`/`unsupported` mean contract applicability or pointer evaluation was not determinable; they are never silently converted to expected or unchanged.
- `ambiguous` records come from duplicate-key link groups; no comparison or contract result is claimed for those pairs.
- `unlinked_stage_a`/`unlinked_stage_b` are records without explicit links; identical content never causes automatic matching.
