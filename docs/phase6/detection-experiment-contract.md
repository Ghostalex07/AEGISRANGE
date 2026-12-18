# Phase 6.3 — Detection Experiment Contract

**Status:** Implemented (2026-12-18). Contract: `aegis.detection.experiment/v1`. This is an external, read-only experiment descriptor; it does not modify evidence stores, pipeline bundles, skill checkpoints or SQLite schemas.

## 1. Purpose

A detection experiment binds an existing Phase 6.2 v2 capture pipeline, an exact ruleset file, and a pinned local detection backend adapter configuration. Validation never executes the backend or writes an outcome manifest.

The experiment references artifacts by path relative to the experiment file's parent directory. Absolute paths are not used to select an arbitrary executable; the backend executable is supplied separately by the trusted operator via `--backend`.

## 2. Canonical experiment object

```json
{
  "experiment_contract": "aegis.detection.experiment/v1",
  "experiment_id": "det_<32 lowercase hex>",
  "pipeline_bundle": "pipeline.json",
  "pipeline_bundle_id": "bnd_<32 lowercase hex>",
  "pipeline_bundle_hash": "blake3:<64 lowercase hex>",
  "ruleset_file": "rules.yml",
  "ruleset_hash": "blake3:<64 lowercase hex>",
  "backend_name": "zircolite",
  "backend_version": "4.11.0",
  "backend_config": "zircolite-jsonl-native-sigma-v1"
}
```

Fields are exact: missing, duplicate, unknown, malformed or over-limit fields fail closed. The file is UTF-8 without BOM, strict JSON with duplicate-key rejection and depth limits, and at most 64 KiB.

## 3. Field semantics

| Field | Meaning |
|---|---|
| `experiment_contract` | Exact contract identifier `aegis.detection.experiment/v1`. |
| `experiment_id` | `det_` + 32 lowercase hex characters derived from the canonical body excluding `experiment_id`; compute with `examples/detection_experiment_seal`. |
| `pipeline_bundle` | Relative path to a strictly valid `aegis.capture.bundle/v2` linear pipeline bundle. All stages and boundaries are validated read-only by the existing Phase 6.2 implementation. |
| `pipeline_bundle_id` / `pipeline_bundle_hash` | Must match the validated pipeline bundle's recomputed ID and canonical-body hash. |
| `ruleset_file` | Relative path to one regular native Sigma YAML/JSON rule file (not a directory), at most 1 MiB. Sigma conversion/execution belongs to the pinned backend, not AEGISRANGE. |
| `ruleset_hash` | Exact-byte BLAKE3 hash of the ruleset file using domain `aegis.detection.ruleset.v1\0`. It identifies bytes, not rule semantics or source authenticity. |
| `backend_name` | Only supported name: `zircolite`. |
| `backend_version` | Exact required version string: `4.11.0`; checked against backend `--version` before execution. |
| `backend_config` | Only supported adapter profile: `zircolite-jsonl-native-sigma-v1`; canonical configuration hash uses domain `aegis.detection.backend-config.v1\0`. |

## 4. Identity and hash domains

- Canonical body is `aegis.canonical-json.v1` bytes of the object without `experiment_id`.
- `experiment_hash = BLAKE3("aegis.detection.experiment-hash.v1\0" || canonical_body)` formatted `blake3:<hex>`.
- `experiment_id = "det_" + first 32 hex of BLAKE3("aegis.detection.experiment-id.v1\0" || len-prefixed(experiment_hash))`.
- Distinct domain also exists for backend configuration, ruleset, projected input, outcome hash/ID and backend executable hash. No Phase 5/6.1/6.2 domain is reinterpreted.
- Pinned golden vector in `tests/detection_api.rs`: hash `blake3:1d48e62130c60b55dcff1e59f5507c1bb68835db069bca66d0842fbafd4187e6`, ID `det_d8e812245fe8b7f8a9edf7f48a8c1aea`.

## 5. Validation rules

`aegis detection validate <EXPERIMENT>` and the library loader:

1. bounded nonblocking regular-file read of the experiment descriptor;
2. strict JSON parse and exact field/type validation;
3. recompute `experiment_hash`/`experiment_id` and reject mismatch;
4. resolve and validate the pipeline bundle using `inspect_pipeline_for_detection` (existing evidence verification, graph/correspondence/path checks, no writes);
5. verify `pipeline_bundle_id` and `pipeline_bundle_hash`;
6. read the ruleset as a bounded regular file and verify `ruleset_hash`;
7. check exact supported backend name/version/config fields;
8. report experiment, pipeline, ruleset and stage identities.

Invalid experiment descriptors exit **34** (`DETECTION_EXPERIMENT_INVALID`); inherited evidence/path errors retain their existing codes and exit codes. Validation does not locate, execute or contact any backend.

## 6. What is not in the experiment

- No executable path, shell command, arguments, environment overrides, URLs or network endpoints.
- No arbitrary scripts, expressions, plugin code or rule transformations.
- No raw event payloads or outcome claims.
- No SQLite tables, schema version changes or persistent execution history.

Backend executable selection and execution remain explicit operator actions in `aegis detection run`.
