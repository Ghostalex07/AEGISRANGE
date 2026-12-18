# Phase 6.3 — Detection Backend Trust Model and Limitations

**Status:** Implementation threat/trust statement (2026-12-18). Complements `pipeline-trust-and-limitations.md`; does not weaken Phase 5/6.1/6.2 limits.

## 1. Trust boundaries

- **Operator-trusted local executable:** The Zircolite binary/directory is selected explicitly by the operator via `--backend <PATH>`. The experiment contract cannot choose an executable, shell command, arguments, environment or plugin. The adapter resolves and checks the executable as a regular file, runs it with a structured process API (no shell string), a controlled environment (`PATH=/usr/bin:/bin`, private `HOME`/`TMPDIR`, `TZ=UTC`, `LANG=LC_ALL=C`, `PYTHONHASHSEED=0`) and a private working directory.
- **Backend code is assumed trusted local software.** AEGISRANGE verifies the exact `--version` line/token and records the BLAKE3 domain-separated executable hash (`aegis.detection.backend-executable.v1`); these are not signatures and do not prove trustworthiness. The executable is re-hashed after execution to detect changes during the run (TOCTOU outside that check remains accepted under the local trusted-operator model). A malicious/wrong backend can return fabricated results or perform network/OS actions not stopped by AEGISRANGE; the adapter does not claim sandboxing or network isolation of the backend process.
- **Backend is pinned by exact version line/token `v4.11.0`** before scan; substring/banner variants are rejected. Outcome publication rejects targets aliasing any stage store/SQLite sidecar or the experiment, pipeline bundle, ruleset or backend path. The standalone Zircolite distribution includes a Python runtime and must remain extracted as a directory; AEGISRANGE does not download it or any dependency at runtime. Pinned asset archive SHA-256 observed for the evaluated Linux x64 release is documented in the backend evaluation; no executable is vendored in this repository or required by CI tests.
- **Operator-trusted local filesystem parent** remains as in Phase 5/6.1/6.2. Existing path/regular-file/no-sidecar/alias protections are reused for evidence and artifacts; output is published with exclusive temporary/no-replace conventions reflecting existing repository conventions. Existing output targets are refused, never overwritten.

## 2. Isolation and resource limits

- Verified stores are opened read-only via the existing sidecar-free capture path; the original evidence, pipeline bundle and ruleset are never modified.
- The backend receives a private projected JSONL input file: exact non-empty record payloads + LF in record order; empty-line frames are omitted, counted and verified against the stage summary. `input_projection_hash` records those exact bytes; this is distinct from raw capture bytes when framing/empty lines differ.
- Temporary directory/files live outside the repository under a private temp root and are cleaned best-effort; crash residue may remain plaintext. The backend's own working files (including `zircolite.log`) are inside the private workdir; `--nolog` is **not** used because in Zircolite v4.11.0 it also suppresses detection output.
- Bounded parsing/limits: experiment 64 KiB, ruleset 1 MiB, input projection 256 MiB, detection output 16 MiB, performance JSON 4 MiB, backend stdout/stderr 1 MiB, max 1024 rules, max 10,000 matches, 500 comparison change entries, comparison report 4 MiB, timeout 120 s (library default; CLI uses default), checked arithmetic, strict JSON/depth/duplicate/unknown-field rejection.
- Backend exit code and Zircolite `--performance-json` top-level `status` are both checked: exit 0 with `partial`/`failed`/`interrupted` is not treated as complete. Any rule errors/non-complete file statuses yield outcome `partial`; `detection compare` rejects partial outcomes.

## 3. Output and privacy

- Zircolite detection JSON contains full raw matched events. The adapter extracts only rule ID, match count and 0-based stage record index (`row_id - 1`); all event values, SQL strings, rule titles/descriptions/file paths and backend paths are discarded.
- Outcome manifests contain no raw event values, filesystem paths, hostnames, timestamps or backend stdout/stderr content; only safe bounded diagnostic codes/counts/identities/hashes/indices.
- Rule IDs must be non-empty, unique and deterministic; duplicate/unsorted IDs, duplicate/out-of-range indices, count mismatches, missing/unknown fields, malformed JSON or oversized outputs fail closed. A malformed Sigma rule lacking `id` was observed to execute in Zircolite with an empty ID; the adapter rejects such output rather than fabricating identity.
- Unkeyed BLAKE3 hashes (and release archive SHA-256 checksums used only to verify the external distribution) provide consistency/integrity, not authenticity, signatures or external anchoring.

## 4. What a comparison does and does not prove

- It proves only that, for the verified captures, pinned backend executable/version/config and exact ruleset bytes, the backend's observable match outcome list changed (or did not change) across supplied stages.
- Telemetry observation codes are conservative associations from the Phase 6.2 diagnosis. They do **not** prove causation, that a security incident was missed, that a rule is correct/incorrect, or that an event was maliciously tampered with.
- A lost match can correspond to record disappearance, explicit duplication/ambiguity, an unexpected field/value/type change, an unlinked matched record, or a backend rule/configuration difference. A gained match is not necessarily a false positive. Rule correctness, false-positive/false-negative rates and security impact require independent ground truth and rule/attack coverage not established here.
- Rule support/conversion semantics belong to Zircolite/pySigma and may change across versions; only the exact pinned backend/config is in scope. Correlation rules or rule outputs whose schema differs from tested shape are not claimed supported; failures fail closed rather than invent results.
- Re-running the same stage with the same pinned backend/inputs produced byte-identical outcome manifests for the tested fixture; this is not a universal determinism guarantee for arbitrary Sigma correlation/time-window/parallel/backend settings.

## 5. Non-goals

No SIEM, native detection engine, Sigma parser/translator implementation, general rule language, network service, cloud/paid API, live collection, UI, SQLite execution history/migration, automatic root-cause/remediation, arbitrary scripts or plugin framework. No external penetration test, formal verification or certification is claimed.
