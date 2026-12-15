# Phase 3.2 — Source Identity Design

## 1. Problem and threat model

AUDIT3-008: a dataset could change in its unprocessed suffix while preserving total size and the processed prefix. Resuming then combined old prefix records with new suffix records and `verify` reported `intact`.

Threat model: local operator, trusted binary/root/store paths, untrusted dataset content and runnable CLI paths. We assume file reads and Linux descriptor metadata are not maliciously virtualised by the kernel; BLAKE3 is collision resistant. An attacker with full database write access can rewrite hashes/data consistently (AUDIT3-009, separate limitation).

## 2. Source identity contract

| Concept | Mechanism | Proof of content? |
|---|---|---|
| Logical path identity | Canonical relative `dataset_path`; unique per store | No (operator-chosen name) |
| Physical file identity | Descriptor `dev`/`ino`/size/mtime/ctime observed during a run | No (auxiliary early mutation signal) |
| Content identity | `full_source_hash = BLAKE3("aegis.raw.source.v1\0" \|\| exact source bytes)` stored in `source_identities` | Yes (under BLAKE3 collision resistance) |
| Configuration identity | `config_fingerprint` (limits/contracts) → deterministic `ingestion_id` | No (configuration binding) |
| Snapshot consistency | No snapshot; best-effort detection with early metadata checks and final full-hash comparison | Not an immutable snapshot |

Contract answers:

1. **What identifies a dataset version?** `source_contract="aegis.source.v1"` plus `full_source_hash` and byte size. Physical inode is not persisted.
2. **When is it established?** Before the first ingestion row is created: the entire source is streamed once, hashed with the source domain, and size/metadata before/after hash are compared.
3. **How checked before resume?** After stored evidence/checkpoint verification, the entire source is streamed once: `prefix_hash` and `full_source_hash` must both match stored values; metadata before/after scan must be stable; size must equal stored size.
4. **How are modifications during ingestion detected?** Each batch compares descriptor metadata before commit (early failure/rollback of current batch); at EOF the incremental source hash of processed bytes must equal stored `full_source_hash` before `complete` is written.
5. **What happens when source changes?** `RESUME_SOURCE_CHANGED` (exit 16) or a source/verification I/O error (exit 3); ingestion stays `in_progress`, no `complete`, existing hashes/evidence preserved.
6. **Can source be atomically replaced while active?** Yes at filesystem level, but the open descriptor still references old content; if content differs from stored hash at resume/completion it fails. Replacement with identical content is equivalent by content identity.
7. **Interrupted process?** Committed batches and checkpoint survive; uncommitted transaction rolls back. Resume re-verifies evidence and source identity.
8. **Resume after reboot?** Yes if the path resolves to the same content hash; inode/mtime changes alone do not invalidate; different content is rejected. Legacy v1 partial ingestions without stored source identity are rejected (`SOURCE_IDENTITY_UNAVAILABLE`, exit 16).
9. **Source cannot be verified?** Explicit error: open/read error exit 3 (`OPEN_IO_ERROR`/`STORE_IO_ERROR`), size/prefix/full-hash mismatch exit 16; no partial success.
10. **Can one ingestion combine versions?** No silent completion: success requires processed bytes hash = stored full-source hash; resume requires current full source hash = stored hash and prefix match. A concurrent modification may fail explicitly and leave the last committed prefix; resuming against changed content is rejected until original content is restored or store is abandoned.

## 3. Data flow

```mermaid
flowchart LR
    A[Source path] --> B[DatasetRoot::open_file]
    B --> C[Hash full source v1]
    C --> D[Store ingestion + checkpoint + source_identities]
    D --> E[Batch frames]
    E --> F{Metadata stable?}
    F -- no --> X[RESUME_SOURCE_CHANGED, rollback batch]
    F -- yes --> G[Commit evidence + prefix checkpoint + SourceHasher]
    G --> H{EOF?}
    H -- no --> E
    H -- yes --> I{processed hash == stored full hash?}
    I -- no --> X
    I -- yes --> J[Mark complete + verify]
```

Resume flow:

```mermaid
sequenceDiagram
    participant CLI
    participant Store
    participant DB
    participant Source
    CLI->>Store: ingest(resume path)
    Store->>DB: verify existing evidence/checkpoint/source identity
    alt corrupt or inconsistent
        Store-->>CLI: error 13/15, no writes
    end
    Store->>Source: stream full source + prefix
    alt prefix or full hash/size mismatch
        Store-->>CLI: RESUME_SOURCE_CHANGED (16), no writes
    end
    Store->>DB: commit remaining batches atomically
    Store->>Source: check metadata before each commit
    Store->>Store: final processed hash == stored full hash
    Store-->>CLI: complete
```

## 4. Alternatives evaluation

| Criterion | A full hash | B full hash + metadata | C snapshot copy | D FS snapshot | E hybrid |
|---|---|---|---|---|---|
| Detects same-size suffix before resume | Yes | Yes | Yes (snapshot source) | Yes | Yes |
| Prevents complete mix under concurrent write | Final hash failure | Final hash failure + early batch failure | Strong isolation | Strong isolation | Strongest |
| Memory | Bounded stream | Bounded stream | Bounded copy | Bounded | Bounded |
| Disk | None | None | +1× source | FS dependent | +1× |
| Performance | +1 read hash | +1 read hash | +1 read+write | Fast/FS | More |
| Complexity | Low | Low | Medium/high lifecycle | High/privileged | High |
| Reboot recovery | Full hash check | Full hash check | Needs snapshot persistence | FS dependent | Yes |
| Portability | Portable | Linux metadata extra; content portable | Portable | Low | Low |
| Verdict | insufficient early | **selected** | future option | not justified | overkill |

## 5. Storage migration

> **Updated in Phase 3.2.1 (ADR-0020):** migration is now explicit only via `store migrate` / `Store::migrate`; `open`/`init`/`verify`/`inspect` never write migration tables and return `STORE_MIGRATION_REQUIRED` (exit 21) for legacy stores. The steps below describe the migration transaction executed by `Store::migrate`. See `docs/phase3-2-1/migration-contract.md`.

Additive migration transaction (`migrate_source_identity_schema`, previously invoked implicitly in Phase 3.2):

1. If `schema_meta` is missing or incompatible, no tables are created (malformed foreign databases are left untouched and rejected by `load_meta`).
2. Validate core schema structure before writing.
3. In one transaction (`unchecked_transaction`): create `source_identities` and `legacy_source_ingestions`; insert every existing `ingestions.ingestion_id` into `legacy_source_ingestions`.
4. If only one of the two tables exists, return `STORE_CORRUPT` (fail closed, evidence untouched).
5. A failed migration (e.g. read-only store) rolls back both tables; retrying after permissions are fixed succeeds and preserves evidence.

Old complete ingestions remain verifiable as legacy evidence (`verify` intact) but have no full-source identity claim. Old in-progress ingestions are not resumable without identity.

## 6. Adjustments to existing behavior

- New ingestions hash the source twice: one identity pass before persisting anything, one processing pass. Memory remains O(buffer + record); no schema change to core evidence tables; no new dependencies; MSRV unchanged; synchronous; no unsafe.
- Existing canonical paths, deterministic `ingestion_id`, limits, evidence framing and hashes remain unchanged.
- `source_identities`/`legacy_source_ingestions` are validated in `validate_schema_structure` (columns/PK, FK to ingestions, CHECK on size ≥ 0).
- `verify` recomputes the source-domain hash for complete ingestions and validates source identity metadata.
- Hashing domain is versioned (`aegis.raw.source.v1`), so future changes require a new source contract version.

## 7. Remaining limitations

Not an atomic snapshot; no file lock/lease; concurrent writers can force explicit failures (not silent completion). No protection against a BLAKE3 collision or full DB rewrite. Metadata timestamps can be coarse or restored; final full hash is the content guarantee. Performance is not benchmarked; initial ingestion now performs two full passes over the source.
