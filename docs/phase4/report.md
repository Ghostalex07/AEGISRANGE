# Phase 4 — Deterministic Replay & Evidence Reconstruction (Phase 4.1 Refined Design)

**Status:** **Implemented** (P4-0 through P4-8, plus Phase 4.1 audit remediation P4.1.1–P4.1.4; independent re-audit recorded in [phase4-1-independent-reaudit.md](../audits/phase4-1-independent-reaudit.md)). ADR-0021 is **Accepted**. Implementation summary, hardening, actual benchmark measurements, audit remediation reports and validation status are recorded in [p4-8-report.md](p4-8-report.md), [p4-1-1-report.md](p4-1-1-report.md), [p4-1-2-report.md](p4-1-2-report.md), [p4-1-3-report.md](p4-1-3-report.md) and [p4-1-4-report.md](p4-1-4-report.md). Historical design sections below are preserved; they describe the approved contract rather than the earlier pre-implementation baseline.

**Date:** 2026-12-15

**Repository baseline:** Phase 4 started from `main` at `6e50822feaae9149c71ed8efda5cdd2df9e51d2b` with 170 existing tests; Phase 4 adds additive modules/commands/tests without SQLite schema, dependency or unsafe-code changes.

## 1. Objective and terminology

Phase 4 answers: can AEGISRANGE reconstruct the exact original telemetry byte stream from persistent evidence and replay it deterministically while proving correspondence to stored evidence?

Terminology fixed in this refinement:

- **Reconstruction:** physical recovery of the original byte stream from stored evidence, no semantic JSON parsing/transformation.
- **Phase 4 replay (exact-byte replay):** deterministic ordered traversal of original stored records with semantic revalidation via `interpret_payload`, producing the **exact original byte stream** and a provenance manifest. It does not execute detection rules or transformations.
- **Future semantic replay:** executing reconstructed/parsed events through a processing pipeline or detection engine (Phases 5–7, out of scope).
- **Future transformed replay:** controlled event modification/fault injection (Phase 5+, out of scope).

No generic replay engine abstraction/framework is introduced in Phase 4.

## 2. Baseline verified

- Rust 1.91.1, edition 2024, synchronous, `#![forbid(unsafe_code)]`, bundled SQLite (`rusqlite 0.44.0`), BLAKE3 (`blake3 1.8.9`).
- Store schema `aegis.store/v1`, existing hash domains (`aegis.raw.payload.v1`, `aegis.raw.evidence.v1`, `aegis.raw.prefix.v1`, `aegis.raw.source.v1`, `aegis.config.v1`, `aegis.ingestion.v1`), `SOURCE_CONTRACT="aegis.source.v1"`, `HASH_CONTRACT="aegis.raw.v1"`, explicit legacy migration (`store migrate`, exit 21), 170 tests passing.
- Known limits stay: unkeyed BLAKE3 integrity/consistency ≠ authenticity (AUDIT3-009); legacy complete evidence has no source identity proof; no OS snapshot/lock; no signatures/MAC.

## 3. Main architectural decision

Three read-only operations under `store`:

1. **`store reconstruct <STORE> <INGESTION_ID> [--output FILE]`** — exact physical bytes to stdout or a new no-overwrite output file; no manifest; semantic JSON validation not performed.
2. **`store replay <STORE> <INGESTION_ID> [--output FILE] [--manifest FILE]`** — exact-byte replay after semantic revalidation; raw bytes stdout or output file; optional canonical manifest file as commit marker; no detection execution.
3. **`store verify-replay <STORE> <MANIFEST> [--output FILE] [--format text|json]`** — independent manifest/evidence/output verification.

No SQLite schema changes, no persistent replay history, no replay resume. Replay is stateless apart from optional manifest file; read-only SQLite snapshot; atomic single-file output; **manifest-last commit marker** for combined output+manifest (not true two-file atomicity).

## 4. Phase 4.1 resolutions

### 4.1 Canonical manifest serialization and hashing

- Strict canonical JSON v1: UTF-8/no BOM/no trailing newline/no whitespace; lexicographic key order; fixed complete field set; explicit null optional fields; no duplicate/unknown/missing keys; minimal string escapes with non-ASCII emitted directly; unsigned integers only (no floats/negatives/leading zeros/exponents); no arrays in v1.
- Manifest body excludes `replay_id` and `manifest_hash`; `manifest_hash = blake3:<hex>` over `"aegis.replay.manifest-hash.v1\0" || canonical_body_bytes`; `replay_id = rep_ + first 32 hex of BLAKE3("aegis.replay.id.v1\0" || lenprefixed(manifest_hash_string))`; full manifest serializes body + both fields canonically. No recursion/circularity.
- Existing `input_evidence_hash`/`output_stream_hash` use existing `aegis.raw.source.v1` domain; `replay_config_fingerprint` uses new `aegis.replay.config.v1\0`; manifest-hash/id domains are distinct from manifest/replay contract strings. Existing `aegis.raw.*` domains unchanged.
- Semantic validation vs canonical-byte validation distinguished; equivalent pretty/reordered JSON accepted semantically if canonical body hash/id recompute; producer always emits canonical bytes; unknown/missing/unsupported → 24; valid-structure hash/value mismatch → 25.

### 4.2 Atomic publication protocol

- Ordinary files do not provide portable two-file atomicity. Chosen **Option A manifest-last commit marker** for combined `--output` + `--manifest`: both temp files built/verified/synced before publish; output published no-replace first, then manifest; manifest presence commits replay. Manifest publication failure after output publish → attempt cleanup of just-published output, exit **26 `REPLAY_PUBLICATION_INCOMPLETE`**, explicit uncommitted output report if cleanup fails. Crash between renames leaves output absent manifest = uncommitted.
- stdout pre-verified before first byte; manifest written only after full stdout write/flush; broken pipe/failure with manifest → no manifest, exit 26 (non-pipe I/O 3); stdout cannot rollback.
- Manifest-only mode unsupported; verify-replay never creates manifests. Existing publication targets/symlinks/collisions/store/source paths refused; temp same-parent exclusive create-new (`OpenOptions::create_new`, no explicit `O_NOFOLLOW`; new leaf cannot be pre-existing symlink) + file sync + parent fsync attempt; read-only inputs may follow symlinks and are never mutated; no overwrite/delete of existing files.

### 4.3 Legacy trust and verification levels

- `verification_level` replaces ambiguous `source_identity_status`: `modern_source_verified` (modern source contract/size/full hash recomputed) vs `legacy_migrated_internal_only` (explicitly migrated legacy complete; internal hashes/checkpoint verified; `source_contract=null`, `full_source_hash=null`).
- Eligibility: modern complete/EOF-covering in-progress → all operations; migrated legacy complete → reconstruct/replay/manifest/verify only as legacy, never upgrade; partial/failed/legacy partial/unmigrated/corrupt/inconsistent → rejected (23/21/13/14/15) with no output/manifest. Explicit six-case matrix in `reconstruction-contract.md`/`replay-contract.md`/`security-review.md`.
- Security distinctions explicit: reconstruction correctness vs evidence consistency vs source identity verification vs cryptographic authenticity vs malicious DB writer. Legacy migration never creates modern source proof; AUDIT3-009 unchanged.

### 4.4 Terminology consistency

Recovery/replay/future semantic replay/future transformed replay defined consistently across report, architecture, reconstruction/replay contracts, CLI descriptions and manifest contract; README/README.es get a concise design-status reference (not implementation claim).

## 5. Scope

**In scope (design):** exact reconstruction, exact-byte replay after semantic revalidation, canonical manifest + verification levels, verify-replay with first-mismatch output comparison, canonical serialization/hash derivation, manifest-last publication protocol, read-only snapshot, eligibility/security/resource bounds/tests/benchmark plan.

**Deferred:** fault injection, event transformations, detection-engine/Sigma execution, first-divergence diagnosis, persistent replay history tables, resumable replay, partial/failed reconstruction, REST/UI/cloud/Tokio, signatures/MAC/key management, auditd/eBPF.

## 6. Risks

| Risk | Mitigation |
|---|---|
| Canonicalization ambiguity | Exact §4 rules; golden canonical files/hashes generated in implementation, semantic + canonical validation layers |
| Two-file publication misconception | Manifest-last commit marker + exit 26/cleanup/uncommitted reporting; explicitly no two-file atomicity |
| Legacy trust inflation | Distinct verification_level preserved in manifest; verify rejects cross-level claims; null source fields legacy |
| Corrupt evidence output | Pre-verification pass before first byte; per-frame rechecks; single SQLite read snapshot; no repair |
| Destination overwrite/symlink | Exclusive create-new temp siblings (`OpenOptions::create_new`, `O_CREAT|O_EXCL`; no explicit `O_NOFOLLOW`, new leaf cannot be pre-existing symlink); no-replace rename; existing publication targets/symlink/collision refusal; no force; read-only inputs may follow symlinks and are never mutated |
| Resource exhaustion | Streaming merge, O(largest record + buffers), hard manifest input cap `MAX_MANIFEST_BYTES` = 65,536 bytes with bounded regular-file read, strict schema/parser, no floats/arrays bloat (P4.1.2) |
| Hidden nondeterminism | Deterministic field order/encodings; no timestamps/paths/host/env values |

## 7. Acceptance criteria

1. Modern complete/EOF-in-progress reconstruction bytes match stored frames + source hash/prefix/length; byte-exact cases LF/CRLF/NONE/empty lines/empty file pass; corruption/missing/duplicate/reorder/tamper rejected before successful output.
2. Canonical manifest serializer deterministic; structural golden bytes reviewed/pinned during implementation; same logical manifest → same canonical bytes/hash/replay_id; canonical/semantic validation distinctions and tampering tests pass.
3. Replay semantic revalidation and exact-byte output deterministic across runs/restarts/locale/paths; manifest/replay_id deterministic; verify-replay recomputes from store and reports first differing output byte offset.
4. Legacy complete evidence classified/preserved as `legacy_migrated_internal_only`; verify never upgrades; modern EOF in-progress labeled; partial/failed/legacy partial rejected; corrupted/inconsistent evidence rejected without repair.
5. Publication protocol: output-only/combined/stdout+manifest success and failure matrix matches docs; existing/symlink/directory/collision refused; manifest-last failure yields exit 26/cleanup/report; interrupted publication never leaves success manifest without complete output.
6. No SQLite schema change/migration, no new dependencies, no unsafe, all 170 existing tests preserved; exit codes 0,2–21 unchanged, 22–26 additive.
7. Bounded memory/time; benchmark plan executed/reported with real environment/data during implementation; no fabricated numbers.

## 8. Historical recommendation and implementation closure

**Design recommendation at approval time:** GO WITH CONDITIONS — approve canonical manifest/publication protocol/verification-level contract and implementation plan before coding.

**P4-8 implementation closure:** all planned P4-0..P4-8 work is implemented and validated:
- Exact reconstruction (`store reconstruct`), deterministic exact-byte replay with semantic revalidation and canonical manifest (`store replay`), manifest-last combined publication (exit 26 on incomplete publication), and independent verification (`store verify-replay`, text/JSON, streaming first-difference output comparison).
- Verification levels `modern_source_verified` and `legacy_migrated_internal_only` preserved; legacy evidence is never upgraded; partial/failed/legacy-partial/unmigrated/corrupt cases fail closed without output; all operations read SQLite read-only and never repair evidence.
- Existing 170 tests preserved; final local suite has 243 tests after Phase 4.1 hardening/remediation (236 at P4-8 closure). No SQLite schema/migration, dependency addition or unsafe code. ADR-0021 is Accepted.
- Actual release-binary benchmarks (environment, workloads, timings/RSS, hashes/replay IDs) and accepted limitations (no cryptographic authenticity/AUDIT3-009, manifest-last not two-file atomicity, stdout cannot be rolled back, no fault injection/detection execution, no external audit/fuzzing) are in [p4-8-report.md](p4-8-report.md).
