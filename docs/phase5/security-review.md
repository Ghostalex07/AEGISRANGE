# Phase 5 — Security Review and Threat Model (Design)

**Status:** Phase 5.0.1 design decisions closed; Phase 5.1 implements the experiment-definition contract/validator ([phase5-1-report.md](phase5-1-report.md)); **Phase 5.2 implements internal engine/writer infrastructure only** ([phase5-2-report.md](phase5-2-report.md)). The nine operation semantics, `experiment run` CLI, manifests, publication, verification and comparison remain unimplemented. This is a design/implementation threat analysis, not an external audit or claim of security certification. Accepted Phase 3/4 limitations remain.

## 1. Assets and trust boundaries

| Asset/boundary | Trust |
|---|---|
| `aegis` source/binary/toolchain and versioned contracts | Trusted |
| `--store` path and its parent directory, explicit output/manifest parent directories | Operator-trusted; malicious concurrent parent actors/TOCTOU remain outside model (Phase 4.1 residual) |
| Original SQLite evidence (`aegis.store/v1`) | Must remain immutable; integrity checked read-only; not trusted blindly (hashes/checkpoints/schema/orphans/metadata verified) |
| Experiment definition file | Untrusted input: strict bounded parser/schema; no code/expressions/paths |
| Run manifest file and external output passed to verify | Untrusted input: strict bounded parse; regular-file checks; recomputed, never trusted |
| Derived output/spool files | Sensitive derived plaintext; never evidence; operator controls local filesystem permissions |

## 2. Threats and mitigations

| Threat | Mitigation |
|---|---|
| Original evidence mutation by experiment run/verify/compare | `SQLITE_OPEN_READ_ONLY` + read snapshot; no writes/DDL/migration; tests compare store bytes before/after; publication writes only new files. |
| Arbitrary code execution / injection through experiment | Declarative JSON operations only; no jq/shell/template/eval/regex/script; JSON Pointer grammar and strict literals; no network or process spawning. |
| Memory/CPU exhaustion from definition/manifest/input | Hard definition cap 64 KiB, manifest cap 256 KiB, bounded regular-file reads, JSON depth ≤127, max 64 transforms, selector/pointer/string bounds, explicit output limits before/after duplicate amplification, streaming/spooling. Oversized/malformed return 27/29 without large allocation. |
| Path traversal / malicious paths in definitions | Definition contains only `ingestion_id`, no filesystem paths/URLs; store/CLI paths are operator arguments; publication targets validated new/exclusive/no-replace; verify inputs require regular files; no original dataset reads. |
| Overwriting/symlink attacks on output/manifest | Reuse exclusive create-new hidden sibling temp (`OpenOptions::create_new`), new leaf cannot be pre-existing symlink; `RENAME_NOREPLACE`; existing targets/symlinks/directories refused; manifest-last cleanup; no force overwrite. Read-only inputs may follow symlinks per trusted-parent policy and are never mutated. |
| Partial/false committed experiment artifacts | Both temp files built/verified/synced before publish; output then manifest commit marker; manifest failure after output attempts output cleanup and exits 31 reporting uncommitted output if cleanup fails; crash between renames leaves output no manifest (uncommitted); no two-file atomicity claim. |
| Output/stream corruption not detected | Per-step and final derived-stream hashes + counts; verify recomputes definition/evidence/transforms/hashes/IDs; optional output streaming byte comparison reports first differing 0-based offset; manifest/domain separation avoids mixing with raw evidence hashes. |
| Manifest tampering / legacy upgrade | Strict schema/unknown-field rejection; recomputed definition hash/experiment ID/manifest hash/run ID; verification in fixed order; legacy remains `legacy_migrated_internal_only` with null source fields, never upgraded; mismatches exit 30. |
| Silent target failures / partial mutation | Missing fields/records/type conflicts/order violations abort with 28; atomic run output only after complete build; no skip-on-missing; no partial published manifest. |
| Source evidence corruption/tampering | Reuse Phase 4 shared read-only schema/DDL, orphan, ingestion metadata, frame/offset/hash/checkpoint/source checks before emitting; errors 13/14/15/21/22/23 with no output. |
| Data leakage to logs/reports | Reports contain bounded metadata/hashes/counts and first-difference samples only; no raw full-record dumps by default; literal replacement values in definitions may be sensitive (operator-controlled file); spool/output contain derived plaintext and require OS permissions/disk encryption. |
| Authenticity/forgery | No MAC/signature/key management; unkeyed BLAKE3 and canonical manifests are integrity/consistency mechanisms, not proof of authorship. An attacker with coherent write access to store + definitions/manifests can forge a consistent experiment (AUDIT3-009). Local manifests are not third-party transparency. |
| Determinism leaks (locale/TZ/host/rand/time) | Fixed canonical JSON/coding, BLAKE3-derived selector ranks, no clocks/paths/hostnames/env in IDs/bytes; verification recomputes; tests vary TZ/locale/CWD/path names. |
| Sensitive residual temp/spool files after crash | Temps/spools created exclusively hidden with cleanup on normal paths; crashes can leave plaintext residue; documented operator cleanup; no guarantee of secure erase; spools not commit markers. |
| Dependency/supply chain | No new production dependency proposed; reuse existing Rust 1.91.1 stack/no unsafe; P5.7 may evaluate dev-only property testing but product contract must not depend on it. |

## 3. Fault-model boundaries (no overclaiming)

- Phase 5 modifies **derived telemetry only**, offline, synchronously, locally. It does not intercept real collectors, test live network/kernel/disk faults, or prove a production pipeline is safe.
- Derived output intentionally may violate AEGIS schemas/contracts (e.g., missing required field or changed `schema_version`). It must never be confused with original evidence or automatically ingested/trusted as an event.
- The engine does not execute detection rules or Sigma; a successful run says nothing about detection accuracy. Phase 6 diagnosis is out of scope.
- Absence of mutation of store is verified by tests/invariants in implementation; this design document itself makes no dynamic test claim beyond the verified Phase 4 baseline.

## 4. Residual risks and accepted limitations

1. AUDIT3-009: unkeyed hashes do not stop consistent full rewrite by a database/file writer.
2. Operator-trusted parent directories and concurrent filesystem actor TOCTOU remain outside model; not hardened against malicious local root/kernel.
3. No signatures, external anchoring, transparency logs or timestamping; provenance is local and tamper-evident only relative to recomputation, not third-party verifiable authenticity.
4. No two-file atomicity; crash/kill between output and manifest renames leaves uncommitted output/temp/spool residue.
5. No resumable experiments; rerun from scratch with fresh targets.
6. No external audit, fuzzing campaign, coverage percentage, formal proof or dependency CVE scan is claimed. P5.7 proposes bounded adversarial/property tests but not certification.
7. Manifest/output size caps and streaming limits are design choices; exact limits may be adjusted only with contract/document updates and tests.

## 5. Required security acceptance gates for implementation phases

- Strict unknown-field/duplicate-key/BOM/UTF-8/depth/size rejection for definitions and manifests; oversized/non-regular inputs rejected before blocking/allocation.
- No original evidence mutation on any command path, including migrated legacy, read-only stores, failures and concurrent writer snapshots.
- Publication failure injection (before publish, manifest publish failure with cleanup success/failure, crash-between-renames simulation, output collision/symlink) verified with no overwrite/false manifest.
- Verify/compare read-only and deterministic on tampered manifest/output/store; fixed mismatch/error order tested.
- No `unsafe`, no production dependency, no schema migration; full existing test suite intact.

## 5.1 Phase 5.2 implementation notes

- `DerivedWriter` prechecks record payload length, record count and total byte count (including terminators, excluding payload terminator from `max_output_record_bytes`) with checked arithmetic before writing the offending frame; limits failure writes no bytes for that frame. A write/limit/framing error poisons the writer so subsequent writes/finish fail closed (`TRANSFORM_WRITER_STATE` rather than success).
- Internal engine preflights final output limits over the spool before writing to the output writer, so engine-level limit failures produce no output bytes; writer errors propagate with `OUTPUT_IO_ERROR`/exit 3 and `write_error_kind` (BrokenPipe) preserved.
- Internal spool files are exclusive create-new hidden files in an explicitly supplied operator-trusted directory (0600 mode on Unix), removed best-effort on drop; plaintext derived data may remain after crash/interruption and no secure-erase guarantee is claimed. Spool file names are not part of deterministic output/identity.
- The engine is internal only in Phase 5.2 (not a public CLI/operation surface); module tests use a test-only canonicalization/failure operation that is not exposed as a v1 operation and does not implement any of the nine mutation semantics. Input frames preserve record/empty-line distinction and validate order/line/record index/NONE-final invariants.
- Output limits are preflighted on cumulative stream stats; `max_output_bytes` includes payload and terminator bytes, `max_output_records` counts record frames only, `max_output_record_bytes` counts payload bytes excluding terminator. Spool I/O errors map to exit 3 `TRANSFORM_SPOOL_IO_ERROR`; transformation/frame/limit errors use additive exit 28 `TRANSFORMATION_FAILED`.

## 6. Phase 5.1 implementation notes (closed design)

- `serde_json` default number parsing converts integer overflow beyond `u64`/`i64` to `f64`; enabling `arbitrary_precision` globally would change shared Phase 1–4 parsing behavior. The approved implementation uses a scoped bounded strict JSON parser with exact integer representation and explicit finite binary64 non-integer policy (no new dependency/Cargo feature) and rejects unsupported/out-of-range numbers with deterministic categories.
- Input bounds: regular-file checks + `Read::take(MAX+1)`, hard 65,536-byte definition cap, depth 127, max 64 transformations, bounded string/pointer/schema constraints; parser never treats untrusted input beyond depth/size limits. Duplicate keys are detected after unescaping at every level; unknown fields rejected at every schema object.
- `experiment validate` is pure: no SQLite open/write, no file creation, no transformation execution. Only reads the specified definition file and writes a bounded text/JSON report to stdout (errors categories deterministic; exit 27 for invalid definition, 3 for file/read errors). Reports omit title, description, source ingestion ID, transformation values and pointers; validation messages do not echo experiment values.
- Golden canonical bytes and hash/ID vectors are generated by an independent derivation reference and pinned in tests; implementation does not compute expected values using the function under test.
