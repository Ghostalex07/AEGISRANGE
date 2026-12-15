# Phase 3.2.1 — Security Review

## Scope

Fixes for the independent Phase 3.2 audit: EOF full-source verification, orphan detection in new tables, explicit legacy migration, legacy trust-model wording, regression tests. No Phase 4 features or cryptographic authentication added.

## Trust model clarified

AEGISRANGE distinguishes:

1. **Integrity against accidental corruption:** versioned BLAKE3 hashes, exact bytes, checkpoints and source identity detect inconsistent/corrupted stored state; `store verify` never repairs or overwrites.
2. **Detection of inconsistent database state:** metadata, state/checkpoint invariants, orphans in all child tables, and EOF-covering source identity hash checks.
3. **Resistance to malicious modification by a database writer:** **not provided.** Unkeyed BLAKE3, unauthenticated SQLite rows and the `legacy_source_ingestions` marker can all be rewritten or inserted by anyone with SQLite write access. Adding a legacy marker and deleting a source identity row can make a new ingestion be treated as legacy; this is an accepted manifestation of AUDIT3-009, not a new vulnerability.
4. **Cryptographic authenticity/provenance:** **not implemented.** No MAC, signature, key management or external anchor exists; `verify` intact does not prove authorship.

## Phase 3.2.1 guarantees

- `store verify`/`inspect`/`open`/`init` never migrate or write schema on legacy stores; they return `STORE_MIGRATION_REQUIRED` (exit 21) with no writes, including on read-only files.
- `store migrate` is the sole migration writer: validates header/core schema before any DDL, runs additively in one transaction, fails closed on partial state, rolls back on error/read-only, is idempotent, and preserves evidence.
- Full-source hash is compared against reconstructed evidence whenever reconstructed bytes cover `initial_source_size`, including recoverable `in_progress` at EOF and EOF-covering failed ingestions; genuine partial states are not misclassified.
- Orphan detection covers all five child tables (`records`, `empty_lines`, `checkpoints`, `source_identities`, `legacy_source_ingestions`), independent of foreign-key enforcement on other connections; orphan rows are reported, not deleted.
- No silent repair or overwrite of corrupted hashes/evidence; corrupted EOF source identity is `SOURCE_IDENTITY_HASH_MISMATCH` (corrupt 13).

## Remaining limitations / accepted risks

- **AUDIT3-009:** database writer can rewrite all evidence/hashes/source identity/legacy markers consistently; no authenticity.
- **Legacy marker:** unauthenticated compatibility metadata; deletion-only is detected, coordinated legacy-row insertion is not distinguishable without authentication.
- **Source immutability:** content hashing detects mutation; no OS snapshot/lease/file lock; privileged metadata manipulation/collisions out of scope.
- **Legacy complete evidence:** migrated old complete ingestions remain internally verifiable but cannot retroactively prove a single source version; old mixed evidence would remain legacy-integral.
- **Legacy in-progress:** explicitly non-resumable without stored source identity.
- **Verification open mode:** modern `verify`/`inspect` still open SQLite read-write and apply PRAGMAs (though they do not modify evidence rows); legacy verification works read-only without write attempts. A future read-only SQLite open is recommended hardening.
- Security tools (`cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`) not installed; not executed. No fuzzing/formal verification/coverage claim.

## Conclusion

Phase 3.2.1 closes AUDIT32-001 and AUDIT32-002, resolves AUDIT32-003 with explicit migration, and corrects AUDIT32-004's trust-model documentation. Core AUDIT3-008 and prior Phase 3/3.1 integrity guarantees remain valid within the declared threat model.
