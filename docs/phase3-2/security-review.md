# Phase 3.2 — Security Review

## 1. Scope

Review of source identity, immutability of resumed datasets, migration and new verification paths added in Phase 3.2. Builds on the Phase 3.1 security review and independent audit (`docs/audits/PHASE3-INDEPENDENT-AUDIT.md`).

## 2. AUDIT3-008 resolution

**Final status: FIXED for new and migrated stores (original attack scenario prevented).**

The original attack changed the unprocessed suffix with same size/prefix and resumed, resulting in a completed mixed-version ingestion that `verify` accepted. Now:

- `full_source_hash` (BLAKE3-256 over the exact full source with domain `aegis.raw.source.v1`) is established before any ingestion row is written and persisted in `source_identities`.
- Before resume, the entire source is streamed and both prefix hash and full source hash must match; a same-size suffix change is rejected with `RESUME_SOURCE_CHANGED` (16) before any write.
- During ingestion, metadata changes are detected before each batch commit; the batch transaction rolls back. At EOF the incremental hash of processed bytes must equal the stored full source hash before `complete` is committed.
- `verify` recomputes the source-domain hash over reconstructed complete evidence and compares it to `full_source_hash`; source identity metadata tampering is detected.

Guarantee: an ingestion cannot become `complete` with evidence whose processed bytes hash differs from the stored full-source hash (under BLAKE3 collision resistance). A concurrent writer may cause an explicit failure or leave the last committed prefix, but cannot silently mix versions into a successful complete ingestion.

Conditional aspects and limits:

- Assumes BLAKE3 collision resistance and a non-malicious kernel/filesystem.
- Not an immutable snapshot: no file lock/lease/snapshot copy; concurrent writes can deny progress or force retry. Metadata checks are best-effort early detection; content hash is the guarantee.
- Legacy v1 in-progress ingestions have no full source identity and are refused for resume (`SOURCE_IDENTITY_UNAVAILABLE`, 16); legacy completed evidence remains verifiable internally but does not carry the new source-identity proof.
- A completely restored original source can be resumed; this is safe because content identity matches the stored hash and prefix evidence matches the restored source.

## 3. Migration security

- Additive tables only: existing evidence tables are unchanged.
- Migration runs in one transaction; failed migration on a read-only store creates neither table and preserves evidence; retry after permissions are fixed succeeds.
- Partial migration state (only one table present) fails closed as `STORE_CORRUPT`; no silent recreation/overwrite.
- Migration refuses to create tables in databases whose `schema_meta` is missing/incompatible or whose core schema is malformed; this prevents writing into arbitrary SQLite files.
- **Corrected in Phase 3.2.1:** legacy markers are unauthenticated compatibility metadata, not a cryptographic trust anchor. Deleting a new ingestion's source identity row alone is detected (`SOURCE_IDENTITY_MISSING`, 14); however, a database writer can insert its ID into `legacy_source_ingestions` and delete the identity row, after which verification treats it as legacy. This is within the documented AUDIT3-009 database-write limitation, not authenticated downgrade prevention. See `docs/phase3-2-1/security-review.md`.

## 4. Threats covered

- Same-size suffix mutation before resume.
- Prefix mutation, truncation, extension.
- Atomic rename/replacement with different content.
- Symlink or hardlink substitution (path layer for symlink; full content hash for hardlink/content changes).
- Source deletion/unreadable source/inability to establish identity.
- Concurrent source modification during ingestion/verification (explicit failure, no complete).
- Corrupted/resumed checkpoint/evidence remains rejected from Phase 3.1.
- Tampering with source identity metadata/row.

## 5. Threats not covered

- **AUDIT3-009 (accepted cryptographic limitation):** unkeyed BLAKE3 cannot authenticate authorship; an attacker with full database write can rewrite evidence, checkpoint and source identity hashes consistently. Future MAC/signature/external anchor needed.
- Adversarial kernel/filesystem that fakes reads or metadata, or BLAKE3 collisions.
- True immutable snapshot semantics against a concurrent writer; only detection/no silent completion is guaranteed.
- Confidentiality at rest (SQLite/WAL plaintext), OS-level access control, DoS/disk exhaustion.
- Supply-chain auditing tools (`cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`) are not installed and were not executed.

## 6. Recommendations

No MUST FIX findings for Phase 3.2 scope were found after implementation/tests. Recommended future work: optional `full_source_hash` re-check tooling, snapshot/lease mode if strict concurrent-writer isolation is required, keyed MAC/firma/anchor for authenticity, read-only SQLite open for verify/inspect, and CI security tooling.
