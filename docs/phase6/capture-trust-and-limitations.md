# Phase 6.1 — Capture Comparison Trust Model and Limitations

This document states what the `aegis capture` pilot guarantees and what it deliberately does not prove. It inherits ADR-0023's local evidence threat model; Phase 6.1 adds no signing, key management, network, daemon or schema migration.

## What is verified

- The bundle is parsed strictly with bounded nonblocking regular-file reads; duplicate keys, unknown/missing fields, malformed pointers/links/contracts, size/depth excess and incorrect `bundle_id` are rejected.
- Both referenced stores are opened read-only and verified by the existing Phase 4/5 evidence checks: schema/DDL, orphan tables, metadata/config/ingestion identity, checkpoints, stored frame hashes, source identity/full-source hash for modern evidence, semantic payload validation, framing and source reconstruction checks. Partial/failed evidence is rejected with inherited codes.
- Explicit link record references are range-checked and one-to-one record mappings are enforced. Duplicate-key link groups remain visible as `ambiguous`; there is no content/hash/position/timestamp-based fallback pairing.
- Semantic relationships are evaluated by a closed endpoint vocabulary with exact integer/timestamp/UTF-8 rules; no scripts, regex evaluator, SQL, file/network/process access or arbitrary transformations execute.
- Reports are recomputed from evidence and bundle each run. Inputs are not modified. No report is persisted or trusted as input.
- Clean closed SQLite stores are read through an SQLite immutable read-only URI snapshot resolved from the canonical store path, so report/validate invocations do not create or update `-wal`/`-shm` sidecars. Any existing `-wal`/`-shm`/journal sidecar (or a sidecar metadata error other than `NotFound`) is refused fail-closed (exit 3) before SQLite opens; active/uncheckpointed stores must be closed/checkpointed first.

## What is not proven

| Claim | Phase 6.1 reality |
|---|---|
| **Authenticity / source identity** | **Not provided.** Unkeyed BLAKE3 hashes and bundle IDs detect accidental corruption or edits relative to a trusted recomputation, not a coherent attacker who rewrites stores, bundle and report. No signatures, MACs, external anchoring or trusted capture agents exist. |
| **Link identity proof** | Link keys are operator/harness-declared correspondence claims. A malicious collector or operator can forge keys, reuse a key or lie about stage order. AEGIS checks key syntax/duplicates/conflicts but cannot independently prove the same logical event produced both records. |
| **Pipeline causality** | Two endpoint captures show only the **first observed boundary** (`stage_a_to_stage_b`). AEGIS does not see internal transformations, sequence, component execution, clock behavior or intent and never attributes a captured difference to a named unseen normalizer or proves causality. Even a `rename` satisfied expectation is not proof the declared pipeline component performed it. |
| **Information loss** | A removed field/truncation/type change is an observed endpoint difference, not proof of loss of security meaning. A declared removal/truncation/secret drop can be intentionally expected. No `loss`, `malicious`, `tamper` or `incorrect` verdict is emitted from bytes alone. |
| **Tamper/malicious-pipeline detection** | A compromised collector/stage can forge capture evidence and correspondence and is outside the unkeyed local integrity model. Evidence can be missing before the first capture or between captures; no snapshot claim covers unobserved stages. |
| **Detection correctness** | Phase 6.1 contains no Sigma parsing/translation/execution, SIEM engine or detection impact analysis. It never claims a rule match/no-match, false negative, false positive, detection regression or PASS/FAIL verdict. |
| **Authenticated provenance/signing** | Not implemented. Adding keys/signing/transparency would require a separate threat decision and ADR; it is not justified by the pilot's local consistency goals. |
| **Legacy upgrade** | Migrated legacy evidence remains `legacy_migrated_internal_only` with null source contract/full source hash. AEGIS reports that level and never upgrades it; it is weaker than modern source verification. |
| **Raw/malformed stage bytes** | Stage evidence must satisfy existing strict JSONL ingestion/evidence contracts. Malformed/non-JSON/raw-byte external stage captures and arbitrary binary logs require a future raw-capture contract and are not silently handled. |
| **Canonical/JSON semantics** | Structural comparison uses the Phase 5 exact JSON model (`aegis.canonical-json.v1`), including its documented finite binary64 non-integer policy. Object key order/whitespace/timestamp spelling can be representation-only; semantic equivalence outside the declared contract is `undeclared_change`/conservative. Numeric/edge values outside the exact model are reported `unsupported`, not guessed. |
| **Empty lines as events** | Empty-line framing slots are counted/compared per stage but are not records and are never assigned identity. |
| **Complete report detail** | Detail vectors and pointer display are bounded (500 record details, 500 findings, 512-byte pointer display) and marked truncated; aggregate counts remain complete. Reports do not include raw sensitive values. |
| **Network/cloud/UI/daemon** | None. Commands are local synchronous stdin/stdout-free CLI operations (stdout report; stderr errors) with no external service or live collection. |

## Resource model and attacker surface

- Bundle max 16 MiB; links max 100,000; rules max 256; report ≤4 MiB; details capped; JSON depth ≤127. These are hard enforced bounds documented in the bundle format. Evidence record/stream limits are inherited from ingestion/Phase 4/5.
- Memory retains the bounded bundle/link metadata and at most one/two linked record payloads during lookup; record lookups are indexed by `(ingestion_id, record_index)` after full verification. Time is linear in evidence verification plus links × rules plus structural fields; there is no O(n²) content matching.
- No untrusted value is executed or used as a path. Paths come only from bundle `store_path` and are resolved relative to the bundle; symlinks to regular files are allowed for read-only compatibility, hardlink/symlink aliases between the two stages and bundle/store/sidecar aliases are rejected. Operator-trusted parent directories and TOCTOU between metadata checks and opens remain inherited limits.
- Temporary files are not used by `capture validate/compare` report generation (no report publication/temp spool). Captured evidence and SQLite stores may themselves be sensitive; reports avoid raw values and absolute paths, but operational metadata (stage IDs, ingestion IDs, hashes, counts, pointers) remains.
- Malicious capture data can still produce large JSON nodes/strings within inherited evidence limits; bounded caps and strict exact JSON parsing reject over-limit or unsupported values without panic.

## Operational guidance

- Treat bundle files, store paths and ingestion IDs as trusted operator configuration; protect store/bundle directories with filesystem permissions.
- Use closed/quiescent evidence stores: capture validation/comparison refuses stores with existing WAL/SHM/journal sidecars and does not migrate/checkpoint them.
- Use explicit link keys from a controlled capture harness or pipeline instrumentation. If reliable tokens cannot be propagated, expect only equality/unlinked/aggregate observations—do not invent content matching.
- Review declared contracts with the same care as code: a contract can legitimately declare a lossy removal, so `declared_and_satisfied` means “consistent with the declaration”, not “safe”.
- For stronger authenticity claims, a separate future ADR is required for signing/trust anchors/key management; Phase 6.1 deliberately leaves this unresolved rather than overclaiming.
