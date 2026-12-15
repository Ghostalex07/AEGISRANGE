# Phase 4 — Architecture (Phase 4.1 Refinement)

**Status:** implemented in Phase 4 (P4-0..P4-8); see [p4-8-report.md](p4-8-report.md). This document preserves the refined Phase 4.1 design: canonical manifest serialization, manifest-last publication protocol, explicit verification levels and fixed terminology.

## 1. Design principles and terminology

- Reuse existing evidence model, hash domains, validation boundary (`interpret_payload`/`ValidDocument`) and CLI write/exit policies.
- Keep replay deterministic, local, synchronous, read-only toward SQLite and streaming/bounded in memory.
- No SQLite tables or migrations in Phase 4; no changes to existing `aegis.raw.*`/evidence hash contracts.
- **Reconstruction:** physical original byte stream recovery from stored evidence; no semantic JSON parsing.
- **Phase 4 replay (exact-byte replay):** deterministic ordered traversal of original records with semantic revalidation via `interpret_payload`, emitting exact original bytes and a provenance manifest; does **not** execute detection rules.
- **Future semantic replay:** processing parsed events through a pipeline/detection engine (Phases 5–7, out of scope).
- **Future transformed replay:** fault injection/event modification (Phase 5+, out of scope).
- Fail closed and do not overclaim atomicity/authenticity: verify evidence before emitting; single-file atomic publish; manifest-last commit marker for output+manifest with explicit incomplete-publication outcome.

## 2. Component diagram

```mermaid
flowchart LR
    CLI[aegis CLI<br/>store reconstruct|replay|verify-replay]
    SNAP[SQLite read-only snapshot<br/>Store::open_read_only]
    FR[EvidenceFrameReader<br/>ordered records + empty_lines merge]
    REC[Reconstruction engine<br/>frame invariants + bytes + hashes]
    RPL[Exact-byte replay engine<br/>interpret_payload revalidation]
    CAN[Canonical manifest codec<br/>canonical JSON + manifest_hash + replay_id]
    PUB[Publication manager<br/>temp files + no-replace rename + manifest-last commit marker]
    VER[Replay verifier<br/>manifest + optional output compare]
    CLI --> SNAP --> FR
    FR --> REC --> PUB
    FR --> RPL --> CAN --> PUB
    CLI --> VER --> SNAP
    CLI --> VER --> CAN
```

## 3. Modules and responsibilities (implemented)

| Module (implemented) | Responsibility |
|---|---|
| `src/store.rs` (extend) | Read-only connection/snapshot (`SQLITE_OPEN_READ_ONLY`, no WAL/DDL writes), ingestion lookup, ordered frame iterators over `records`/`empty_lines`, reuse `VerifyReport`/issues. No schema change. |
| `src/reconstruct.rs` (new) | Eligibility/verification levels, frame invariant validation, streaming reconstruction, per-frame hash rechecks, prefix/source hash accumulation, first-mismatch errors. |
| `src/replay.rs` (new) | Replay contract/config constants, `ReplayRecord`/`ReplaySource`, semantic revalidation via `interpret_payload`, exact-byte replay, manifest body construction, deterministic field derivation. |
| `src/replay_manifest.rs` (new, or section of `replay.rs`) | Canonical JSON encoder/parser, strict schema/field validation, canonical body bytes, `manifest_hash`/`replay_id` derivation, semantic vs canonical-byte validation. |
| `src/publication.rs` (new) | Exclusive create-new temp files, no-replace publication, sync semantics, path collision/store/source identity checks, manifest-last commit-marker protocol and exit-26 incomplete-publication reporting. |
| `src/hashing.rs` (extend) | New versioned replay domains only; existing Phase 3 domains/values unchanged. |
| `src/cli.rs` (extend) | Three store commands, raw-byte stdout policy, publication outcomes/exit codes, structured verify-replay outputs. |

No generic plugin framework; future phases can consume the small `ReplaySource` iterator.

## 4. Evidence snapshot and frame access

Read commands use `open_read_only_connection` in `src/store.rs` (`SQLITE_OPEN_READ_ONLY`, `busy_timeout`, `foreign_keys=ON` for read validation; never `journal_mode=WAL`/DDL); Phase 4.1 also runs shared orphan/metadata/exact-schema validation through this read-only connection. Legacy/unmigrated stores still return `STORE_MIGRATION_REQUIRED` (21) without writes; explicit `store migrate` unchanged.

One SQLite read transaction (`BEGIN DEFERRED`, started by first SELECT) is held across pre-verification and emission/verification passes; SQLite read transactions see a historic snapshot while other connections write (https://www.sqlite.org/lang_transaction.html). No write locks. Two prepared queries ordered by `payload_start` over `records` and `empty_lines` are merged as a streaming iterator; each record BLOB is read one row at a time (O(largest record + fixed buffer) memory), not O(N).

## 5. Reconstruction and exact-byte replay flows

```mermaid
flowchart TD
    A[Lookup ingestion] --> B{Eligibility/verification level}
    B -->|failed/partial/legacy partial| X[Reject NOT_COMPLETE; no output]
    B -->|modern complete/EOF in_progress or migrated legacy complete| C[Pass 1: verify frames, offsets, counts, hashes, checkpoint, source identity/level]
    C -->|issue| X2[Reject 13/14/15; no output]
    C -->|valid| D{Operation}
    D -->|reconstruct| E[Pass 2: emit exact payload + terminator bytes]
    D -->|replay| F[Revalidate each record via interpret_payload]
    F -->|invalid| X4[Reject; no output/manifest]
    F -->|valid| E
    E --> G[Recompute per-frame/prefix/source hashes & byte count]
    G -->|mismatch| X3[Abort; remove temp; no manifest]
    G -->|match| H[Publication protocol]
```

Reconstruction is purely physical. Exact-byte replay adds semantic revalidation and manifest generation; both emit the same bytes for the same accepted ingestion. Replay output for Phase 4 is exact original bytes, not reserialized/parsed JSON.

## 6. Canonical manifest and hashing order

Manifest v1 body (all fields except `manifest_hash` and `replay_id`): `byte_count`, `empty_line_count`, `full_source_hash`, `ingestion_id`, `ingestion_state`, `input_evidence_hash`, `manifest_contract`, `output_stream_hash`, `record_count`, `replay_config_fingerprint`, `replay_contract`, `source_contract`, `status`, `verification_level`. The canonical codec enforces UTF-8 without BOM, no whitespace/newline, lexicographic member order, strict string/integer rules, explicit null optional fields, no duplicate/unknown/missing fields. Derivation is acyclic:

1. `replay_config_fingerprint = BLAKE3("aegis.replay.config.v1\0" || lenprefixed("aegis.replay.v1") || lenprefixed("exact_bytes"))`.
2. Build body from verified evidence/replay; `canonical_body_bytes = canonical_json(body)`.
3. `manifest_hash = "blake3:" + hex(BLAKE3("aegis.replay.manifest-hash.v1\0" || canonical_body_bytes))`.
4. `replay_id = "rep_" + first 32 hex of hex(BLAKE3("aegis.replay.id.v1\0" || lenprefixed(manifest_hash_string)))`.
5. Full manifest = body + `manifest_hash` + `replay_id`, serialized canonically for file output.

`input_evidence_hash`/`output_stream_hash` use existing source domain `"aegis.raw.source.v1\0"`. Exact byte/hash rules are in `replay-contract.md` §3–6. Verification recomputes canonical body/hash/id from parsed JSON; semantic validation accepts equivalent formatting/field order (hashes over canonicalized body), canonical-byte validation is an optional stricter diagnostic/golden check.

## 7. Verification flow

```mermaid
sequenceDiagram
    participant CLI
    participant Manifest
    participant Store
    participant Out as Output file optional
    CLI->>Manifest: parse strict UTF-8 JSON, reject BOM/dup/unknown/missing, schema/contracts
    CLI->>Manifest: rebuild canonical body; recompute manifest_hash + replay_id
    CLI->>Store: read-only snapshot; lookup ingestion; verify eligibility + evidence/level
    Store-->>CLI: frames, counts, hashes, source identity/classification
    CLI->>CLI: recompute all derived manifest fields; compare fixed order
    alt manifest field/hash/level mismatch
        CLI-->>CLI: exit 24 or 25; no output file mutation
    else output file supplied
        CLI->>Out: stream bytes; compare byte-by-byte with replay; report first differing 0-based offset
    end
    CLI-->>CLI: exit 0 only if all checks match
```

Verification never trusts stored hash columns or manifest values alone. Legacy/modern classification must match exactly; `verify-replay` never silently upgrades `legacy_migrated_internal_only` to modern source verification.

## 8. Publication protocol (manifest-last commit marker)

Ordinary filesystems do not provide a portable atomic transaction across two independent files. Phase 4 explicitly chooses **Option A — manifest-last commit marker** for combined `--output FILE --manifest FILE`, and does **not** claim two-file atomicity:

| Mode | Protocol |
|---|---|
| Output only (`--output`) | Validate targets absent/distinct/no symlink/store/source collision. Stream to exclusive create-new sibling temp (`O_CREAT|O_EXCL`; no explicit `O_NOFOLLOW`, new leaf cannot be pre-existing symlink); verify hashes/counts; `sync_all` temp; publish with no-replace rename; attempt parent-dir fsync; success only after publish. |
| Output + manifest | Validate/reconcile both target paths (distinct, absent, no symlink/collision). Build and verify **both** temp files completely (output bytes/hashes, canonical manifest bytes/hashes) before publishing either; sync both temp files. Publish output temp (no-replace), then publish manifest temp (no-replace). **Manifest is commit marker.** If manifest publish fails after output publish: attempt to remove the just-published output (safe only because no-replace proved it absent before we created it); return distinct exit **26** `REPLAY_PUBLICATION_INCOMPLETE`; if removal fails, report the uncommitted output path explicitly (identifiable by absent manifest). A process killed between renames leaves output without manifest = uncommitted; temp files may remain; no false manifest. |
| Manifest only | **Not supported** without replay output: `store replay` always emits replay bytes (stdout or `--output`); `--manifest` is a sidecar/commit marker. |
| stdout only | Complete pre-verification before first byte; stream bounded buffer; diagnostics/errors stderr; BrokenPipe follows existing CLI policy (0) with no manifest. |
| stdout + `--manifest` | Pre-verify before first byte; emit stdout; write/publish manifest **only after stdout write+flush succeeds fully**. If stdout fails/broken pipe, do not write manifest; with `--manifest` requested return `REPLAY_PUBLICATION_INCOMPLETE` (26) (non-pipe stdout error 3); stdout cannot be rolled back. |
| Failure before publication | Remove temp files best-effort; target paths unchanged; return underlying error (no manifest). |
| Failure during output publish | No-replace rename leaves target absent/unchanged; clean temps; error 3. |
| Failure during manifest temp write/verify | Both targets still unpublished; clean temps; error 3/25; no published output. |
| Failure during manifest publish after output publish | Manifest absent; attempt output cleanup; exit 26; explicit uncommitted-output reporting. |
| Directory fsync failure | Report I/O publication error (3); if after output publish in combined mode, treat as incomplete publication (26) with explicit status; never claim durable commit on failed sync. |

All temp files are created exclusively via `OpenOptions::create_new` on hidden sibling names in the target's parent directory (`O_CREAT|O_EXCL` on a new leaf; no explicit `O_NOFOLLOW`, though an exclusive new leaf cannot be a pre-existing symlink; same filesystem for rename); final publication targets must not exist initially and are never followed/overwritten; `--output` and `--manifest` must not be the same path/physical file; neither may resolve to the SQLite store or source dataset. Read-only inputs (`verify-replay` manifest/output, store path) may follow symlinks, require regular files where applicable, and are never mutated. Existing target files are never overwritten or deleted. A temp file can remain only after crash/cleanup failure; documented, not treated as complete output.

## 9. CLI and exit codes

Commands:
- `aegis store reconstruct <STORE> <INGESTION_ID> [--output FILE]` — recovery of exact original byte stream; raw bytes stdout or atomic new file; no manifest.
- `aegis store replay <STORE> <INGESTION_ID> [--output FILE] [--manifest FILE]` — exact-byte replay with semantic revalidation; optional canonical manifest/commit marker; does not execute detection rules.
- `aegis store verify-replay <STORE> <MANIFEST> [--output FILE] [--format text|json]` — independent verification of manifest and optional output file.

Existing codes 0, 2, 3, 12–15, 21 preserved. Additive Phase 4: 22 `INGESTION_NOT_FOUND`, 23 `INGESTION_NOT_COMPLETE`, 24 `REPLAY_MANIFEST_INVALID`, 25 `REPLAY_VERIFICATION_FAILED`, **26 `REPLAY_PUBLICATION_INCOMPLETE`**. Publication protocol/path IO failures use exit 3 unless otherwise specified above.

## 10. Security boundaries

Trusted: binary/source, explicit store/output/manifest paths, OS/kernel, SQLite snapshot semantics, BLAKE3 collision resistance. Untrusted: stored evidence/metadata (detected inconsistencies, not authenticated), manifest content (strictly parsed and independently recomputed), pre-existing output paths/symlinks (never overwritten/followed). Not provided: authenticity against a database writer who rewrites evidence/hashes/manifest coherently (AUDIT3-009), OS immutable snapshot, confidentiality at rest, malicious kernel/filesystem. Legacy evidence remains `legacy_migrated_internal_only`; corrupted/inconsistent evidence is rejected before successful output. See `security-review.md`.
