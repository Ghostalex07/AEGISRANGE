# Phase 6.3 — Detection Outcome Manifest

**Status:** Implemented (2026-12-18). Contract: `aegis.detection.outcome/v1`. One manifest is produced per verified stage execution by `aegis detection run`.

## 1. Canonical location and identity

The manifest is a bounded canonical external artifact (maximum 8 MiB) written via an exclusive temporary sibling and no-replace publication; existing targets are refused, never overwritten. It contains no filesystem paths, timestamps, hostnames, raw event payloads or secrets.

- Canonical body excludes `outcome_id`.
- `outcome_hash = BLAKE3("aegis.detection.outcome-hash.v1\0" || canonical_body)`.
- `outcome_id = "out_<32 hex>"` derived with domain `aegis.detection.outcome-id.v1\0`.
- Stored as canonical JSON (`aegis.canonical-json.v1`) ending in LF.

## 2. Fields

| Field | Meaning |
|---|---|
| `outcome_contract` | `aegis.detection.outcome/v1`. |
| `outcome_id` | Deterministic manifest identity derived from the canonical body. |
| `status` | `complete` only when execution succeeded, backend scan status is `complete`, all file statuses are complete and summed rule errors are zero; otherwise `partial`. Failures/invalid output produce no manifest. |
| `backend_name`, `backend_version`, `backend_config_hash`, `backend_executable_hash` | Backend identity and hashes; executable hash is BLAKE3 with domain `aegis.detection.backend-executable.v1` over the operator-supplied executable bytes, not a signature. |
| `backend_scan_status`, `backend_exit_code` | Raw backend performance status (`complete`/`partial`/`failed`/`interrupted`) and exit code. Exit 0 with partial status is preserved honestly, never normalized to complete. |
| `experiment_id`, `experiment_hash`, `pipeline_bundle_id`, `pipeline_bundle_hash`, `ruleset_hash` | Binding to validated experiment, pipeline and ruleset identities. |
| `stage_id` | Executed pipeline stage identifier. |
| `ingestion_id`, `input_evidence_hash`, `verification_level` | Verified existing capture evidence identity and level; legacy evidence is never upgraded. |
| `input_projection_hash`, `input_projection_bytes` | `blake3:` hash of the exact bytes fed to the backend and byte count. Projection emits each non-empty stage record as exact payload + `LF` in record order and omits empty-line frames (which are counted and independently verified); record indices map 1:1 to stage record indices. |
| `record_count`, `empty_line_count` | Verified stage capture counts. |
| `backend_reported_events` | Backend-reported event count when available (optional, may be unavailable). |
| `matched_rule_count`, `total_matches`, `rule_error_count` | Aggregate backend outcomes; zero matches and partial/error counts remain distinct. |
| `rules` | Sorted array of `{rule_id, match_count, matched_record_indices}`; rule IDs must be non-empty, unique and sorted; `matched_record_indices` are 0-based stage record indices (`row_id - 1`), uniquely sorted and within verified record count; match counts must agree with arrays. |
| `diagnostics` | Bounded, safe diagnostic codes only; no paths, stderr bodies or raw event fields. |
| `limitations` | Fixed non-claims. |

## 3. Backend translation and sensitive output

The Zircolite JSON output contains full matching events. The adapter extracts **only** rule IDs, match counts and 0-based record indices; it discards `matches` event fields, SQL text, file names, titles/descriptions and paths. Rule identity is an opaque external identifier; AEGISRANGE does not validate arbitrary Sigma rule correctness.

Output is rejected with `DETECTION_OUTCOME_INVALID` (exit **36**) for malformed JSON, invalid schema, empty/duplicate/unsorted rule IDs, duplicate/out-of-range/unsorted row indices, count mismatch, missing/duplicate/unknown fields, oversized output or inconsistent binding. Backend execution/timeout/output-size/version failures exit **35** (`DETECTION_EXECUTION_FAILED`); IO/path conflicts exit **3**.

## 4. Projection and empty-line semantics

The adapter does not alter stored evidence. For execution, it streams verified capture frames read-only, hashes the projected input and writes it to a private temp file:

- non-empty record → exact payload bytes + LF;
- empty-line frame → omitted from the backend input, counted and checked against verified summary;
- original terminator/framing bytes remain in the immutable capture evidence and are not modified.

This projection is recorded explicitly via `input_projection_hash`, `input_projection_bytes`, `record_count` and `empty_line_count`; it is not claimed to be identical to raw capture file bytes when empty-line frames or CRLF/NONE terminators exist. Stage record index mapping is preserved because every non-empty record maps to one backend row in order, with zero empty lines in the projected file.

## 5. Complete vs partial

- **Zero matches, complete:** status `complete`, `total_matches: 0`, `matched_rule_count: 0`, `rules: []`. Zircolite omits zero-match rules from detections, so only matched rules appear in `rules`; this is distinct from partial/failed execution.
- **Partial/backend rule errors:** status `partial` with safe diagnostic `backend_partial_or_rule_errors` (and `backend_file_status_partial` when the top-level scan is complete but a per-file status is partial); manifest may be recorded, but `detection compare` rejects it (exit 36) because incomplete outcomes cannot be treated as a complete observation.
- **Failed execution/invalid output:** no manifest published; typed error exit 35/36.
- **Unsupported rule:** represented only through backend-reported rule errors/partial status; no fabricated rule identity or silent skip.

## 6. CLI

`aegis detection run <EXPERIMENT> --stage <STAGE> --outcome <FILE> --backend <PATH> [--format text|json]` writes one outcome manifest and prints the same report; backend execution is explicit and never occurs during validation or comparison.
