# ADR-0019 — Source Identity and Resume Immutability (Phase 3.2)

> **Update (Phase 3.2.1, ADR-0020):** legacy classification is explicitly unauthenticated compatibility metadata, not an authenticated trust anchor (AUDIT3-009). Legacy migration is now explicit via `store migrate`; `verify`/`inspect`/`open`/`init` never migrate implicitly and return `STORE_MIGRATION_REQUIRED` (21) for legacy stores. EOF-covering non-complete evidence is checked against `full_source_hash`; orphan checks cover all five child tables. See `docs/phase3-2-1/` and ADR-0020.

- **Date:** 2026-12-15
- **Status:** accepted (updated by Phase 3.2.1 / ADR-0020)
- **Resolves:** AUDIT3-008 for new and migrated stores (legacy in-progress ingestions are explicitly non-resumable).
- **Related:** ADR-0017, ADR-0018, `docs/phase3-2/source-identity-design.md`, `docs/phase3-2/security-review.md`.

## Context

AUDIT3-008 showed that a dataset modified in its unprocessed suffix while keeping the same total size and already-processed prefix could be resumed and silently combined with earlier records from a different source version. AEGISRANGE needs a source identity contract that prevents silent cross-version completion while staying local-first, synchronous, bounded-memory and dependency-light.

## Decision

Implement a hybrid **full-content hash + descriptor metadata early check + migration-safe storage**, without copying datasets or relying on filesystem snapshots.

### Content identity

Define a new versioned domain in `src/hashing.rs`:

```text
full_source_hash = BLAKE3-256("aegis.raw.source.v1\0" || exact file bytes)
source_contract  = "aegis.source.v1"
```

The hash is streamed in bounded chunks (8 KiB stack buffer) over the entire source before an ingestion is created. A separate incremental `SourceHasher` is updated with every payload/terminator byte actually processed. A successful ingestion is marked `complete` only if the processed byte stream hashes to the stored `full_source_hash`. Before any resume, AEGISRANGE streams the entire current source and requires both the checkpoint prefix hash and `full_source_hash` to match.

### Physical metadata is not identity

While hashing a new source, verifying a resume, and committing each batch, the implementation compares `size`, `dev`, `ino`, `mtime` and `ctime` (nanoseconds included) of the open descriptor to detect ordinary concurrent mutation early and avoid committing a mixed batch. These fields are **not** persisted as identity and are **not** proof of content: atomic replacement with identical content is allowed, and metadata-preserving modifications are still caught by the full content hash at completion/resume.

### Storage and migration

Add two additive tables without changing the existing core `aegis.store/v1` evidence tables:

- `source_identities(ingestion_id PK/FK, source_contract, full_source_hash, source_size >= 0)`
- `legacy_source_ingestions(ingestion_id PK/FK)`

`Store::open` / `Store::init` / `open_connection` run an idempotent transactional migration when both source tables are absent: create both and record all existing ingestion IDs in `legacy_source_ingestions`. If only one table exists, opening fails closed as `STORE_CORRUPT`. Existing evidence is never deleted or rewritten. Legacy ingestions remain verifiable internally, but an `in_progress` legacy ingestion has no stored full-source identity and **cannot be resumed** (`SOURCE_IDENTITY_UNAVAILABLE`, exit 16); this avoids pretending an old partial ingestion has version proof. New ingestions always insert a `source_identities` row in the initial ingestion transaction.

### Verification

`store verify` validates source identity contract/size/hash format; for `complete` ingestions it recomputes the source-domain hash over reconstructed evidence frames and requires it to equal `full_source_hash` (`SOURCE_IDENTITY_HASH_MISMATCH`, exit 13). Non-legacy ingestions without a source identity row produce `SOURCE_IDENTITY_MISSING`. Tampered source identity metadata produces `SOURCE_IDENTITY_*` issues without repair.

## Alternatives considered

| Option | Guarantee | Cost / reason not selected |
|---|---|---|
| A. Full source hash only | Detects changed suffix on resume and final mismatch | Alone, a concurrent change after hashing and before/during processing could persist mixed partial batches before EOF; metadata early check reduces that window; final hash still prevents complete mix |
| B. Full hash + descriptor metadata checks | Same content guarantee; early failure on ordinary concurrent mutation; no extra disk | Selected. Metadata is auxiliary, never sole proof |
| C. Private snapshot/copy | Strongest read stability against concurrent writers | Doubles disk usage, requires snapshot lifecycle/cleanup and storage format changes; not the smallest robust design for local-first lab |
| D. Filesystem snapshots (LVM/btrfs/ZFS) | Atomic snapshot where available | Not portable across Linux setups, requires privileges/filesystem support and external management |
| E. Hybrid full hash + snapshot or lease | Stronger concurrency isolation | More complexity than needed for current threat model; proposed as future work if adversarial concurrent writers become in-scope |

## Guarantees

- An ingestion cannot become `complete` unless the source-domain hash of all processed bytes equals the `full_source_hash` stored at start (BLAKE3 collision resistance assumption).
- Resume requires the entire source content hash and stored prefix hash to match; same-size suffix mutation, truncation, extension, atomic replacement with different content, symlink replacement and hardlink-mediated mutation are rejected before new writes.
- A source mutation during ingestion causes an explicit `RESUME_SOURCE_CHANGED` (exit 16) and never a complete ingestion; normal metadata changes are detected early before the current batch commits.
- A failed resume/verification preserves existing evidence, checkpoint and hashes.
- Old stores migrate additively without losing evidence; legacy in-progress rows cannot be silently resumed without identity.

## Limitations

- This is **not** an immutable snapshot: the file can still be modified while open; the guarantee is detection/no silent completion, not prevention of concurrent change.
- An adversarial writer that can manipulate reads and produce a BLAKE3 collision is out of scope; an operator with full database write access can still rewrite all hashes/data (AUDIT3-009). No keyed MAC/signature.
- Initial ingestions now read the source twice (identity hash + processing), O(size) extra time with O(1) extra memory; no performance claim beyond bounded memory.
- Filesystems with coarse timestamp resolution rely on the full hash final comparison for correctness of content identity; metadata is early detection only.
- Legacy in-progress ingestions without stored source identity require starting a new store/ingestion; completed legacy evidence remains inspectable/verifiable as before.
- No OS-level file lock, lease or snapshot. Concurrent-write behavior is fail-closed at verification/completion, not prevention.

## Testing strategy

Deterministic unit/API/CLI tests cover same-size prefix/suffix edits, truncation/extension, atomic rename, symlink/hardlink, deletion, permission failures, modification detected during source scanning, modification between batches via the deterministic after-commit hook, interrupted resume/recovery, legacy migration, failed/partial migration and migration retry. Details in `docs/phase3-2/test-matrix.md`.
