# AEGISRANGE — Phase 3.2 Report: Source Identity & Immutability + GitHub Professionalization

**Date:** 2026-12-15
**Scope:** Resolve AUDIT3-008 with a precise source identity contract, keep AUDIT3-009 documented separately, professionalize the public repository. Phase 4 not started.

> **Update Phase 3.2.1:** verification/migration findings AUDIT32-001…005 from `docs/audits/PHASE32-INDEPENDENT-AUDIT.md` are addressed in `docs/phase3-2-1/report.md`: EOF full-source hash check for all EOF-covering states, orphan checks in all child tables, explicit `store migrate` (`STORE_MIGRATION_REQUIRED`, exit 21; verify/inspect never migrate), and corrected legacy-marker trust wording. Total tests: 170.

## 1. Overall status

**PASS.** Source identity and resume immutability implemented and tested; 165 tests pass; documentation and GitHub presentation updated; repository public with CI and metadata.

## 2. AUDIT3-008 resolution

**Final status: FIXED** for new and migrated stores (legacy in-progress ingestions explicitly non-resumable).

- Before: same-size change in unprocessed suffix after interruption was silently accepted on resume, mixing versions; `verify` returned `intact`.
- Now: `full_source_hash = BLAKE3("aegis.raw.source.v1\0" || file bytes)` stored in `source_identities` before ingestion; resume streams the whole source and checks prefix hash + full hash; ingestion checks metadata before batch commit and verifies the processed-byte hash equals the stored full hash before marking complete; `verify` recomputes source hash for complete evidence.
- Guarantees: no silent complete ingestion combining different source versions; failure is explicit (exit 16 source changed / 13 corrupt / 15 checkpoint invalid) and preserves evidence/checkpoint/hashes.
- Limitations: not an OS snapshot/lease; no guarantee against BLAKE3 collisions or an attacker rewriting all hashes (AUDIT3-009); extra full read pass O(size); legacy v1 partial ingestions cannot be resumed.

See `source-identity-design.md`, `security-review.md`, ADR-0019.

## 3. Technical implementation

- `src/hashing.rs`: `SOURCE_CONTRACT = "aegis.source.v1"`, `SourceHasher`, `source_hash` with domain `aegis.raw.source.v1\0`.
- `src/store.rs`:
  - Additive tables `source_identities` and `legacy_source_ingestions`; schema validation covers both (columns, PK, FK, CHECK).
  - Transactional idempotent migration: **Phase 3.2.1 update — explicit only via `Store::migrate` / `store migrate`; `open`/`init`/`verify`/`inspect` no longer auto-migrate and return `STORE_MIGRATION_REQUIRED` (exit 21)**. Migration creates both tables and records existing ingestion IDs as legacy; partial migration fails closed; malformed foreign databases are not modified.
  - `hash_new_source` streams full source before initial transaction (bounded 8 KiB buffer) and verifies metadata before/after; new ingestion inserts source identity row atomically with ingestion/checkpoint.
  - `IngestState.source_hasher` updated over every processed byte; `process_batch` checks descriptor metadata before commit and compares processed source hash at EOF before marking complete.
  - Resume validates stored evidence/checkpoint (Phase 3.1) and source identity row (legacy partial → `SOURCE_IDENTITY_UNAVAILABLE` 16), streams full source checking prefix and full hash, then seeks and continues.
  - `verify` validates source identity contract/size/hash format, detects missing source identity for non-legacy ingestion, and recomputes source-domain hash for complete ingestions (`SOURCE_IDENTITY_HASH_MISMATCH` corrupt 13).
- `src/cli.rs`: no command surface change; existing ingest/store verify expose new errors.
- Tests: 11 new tests (see test matrix).
- Migrations: additive v1-compatible tables; old evidence preserved; old complete entries legacy-verifiable; old in-progress entries blocked from resume.
- Dependencies: none changed (`Cargo.toml`/`Cargo.lock` unchanged; 120 packages, 84 normal Linux tree entries).

## 4. Adversarial testing

| Scenario | Expected | Actual |
|---|---|---|
| Same-size suffix mutation before resume | reject 16, no writes | PASS `RESUME_SOURCE_CHANGED` 16 |
| Same-size prefix mutation | reject before writes | PASS |
| Truncation / extension | reject 16 | PASS |
| Atomic rename/replacement (same size, different content) | reject 16 | PASS |
| Symlink replacement | path rejection 3 | PASS `SYMLINK_REJECTED` |
| Hardlink mutation | reject 16 | PASS |
| Modification during ingestion | no complete, rollback current batch, exit 16 | PASS (deterministic after-commit hook) |
| Modification immediately before resume | reject 16 | PASS |
| Modification during source verification | full hash mismatch + metadata check | PASS (mutating reader `check_source_scan`) |
| Interruption and resume | complete without duplicates/omissions | PASS existing deterministic hook test |
| Source deletion | exit 3 `OPEN_IO_ERROR` | PASS |
| Permission change | exit 3 when unreadable | PASS (non-root); skip read assertion if privileged |
| Inability to establish identity | IO/error explicit | PASS (`STORE_IO_ERROR` / size mismatch) |
| Recovery after failed verification | restore original → safe resume complete | PASS |
| Source identity tampering | detect hash/contract/size/missing; no repair | PASS 4 cases |
| Legacy complete migration | preserve evidence, verify intact, new ingest has identity | PASS |
| Legacy partial resume | reject 16 `SOURCE_IDENTITY_UNAVAILABLE`, state preserved | PASS |
| Partial migration state | fail closed corrupt, evidence intact | PASS |
| Failed migration + retry | rollback, no loss, retry succeeds | PASS |
| Source hash domain separation | separate domain, incremental, 1-byte sensitivity | PASS |

Detailed initial conditions and evidence are in `test-matrix.md`.

## 5. Validation

- `cargo fmt --all -- --check`: OK
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: OK
- `cargo test --locked`: **165 passed, 0 failed** (43 unit lib, 11 cli_ingest, 9 cli_store, 20 cli_validate, 8 hashing_api, 22 ingest_api, 20 store_api, 32 validation_api)
- `cargo build --release --locked`: OK; `target/release/aegis` **11,101,720 bytes**, SHA-256 `c731a9c16539236bde396660221c24cd082b26e24ed18b01f3c421bb62b7b06b`
- `git diff --check`: OK
- Documentation links checked: **260 relative links, 0 broken**. Mermaid sources were reviewed manually; `mmdc` is installed but cannot render in this environment because its required Chrome binary is missing (`Could not find Chrome`), so automated Mermaid rendering was not completed. Badges point to real GitHub endpoints/workflow.
- Security tools `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`: not installed, not executed.

## 6. GitHub professionalization

- `README.md` rewritten in English (22 sections, badges, Mermaid architecture/lifecycle/source-resume diagrams, accurate feature/status/limitations, documentation index, contributing/license/attribution); `README.es.md` Spanish equivalent with language links.
- Central English documentation index `docs/README.md` grouping architecture, research, ADRs, ingestion, persistence/integrity, audits, testing, security, roadmap.
- New `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, issue templates, PR template, `.github/workflows/ci.yml`, `.gitattributes`.
- CI runs locked formatting, Clippy with `-D warnings`, tests and release build on push/PR; README CI badge points to real workflow URL.
- Repository metadata: description, topics, default branch; visibility remains public; no fake website/release/coverage.
- Language statistics: Rust is primary implementation language (source tree); Markdown marked documentation via `.gitattributes`; no fake markers.
- Historical Spanish documents and audits preserved; new Phase 3.2 docs and ADR-0019 in English; audit resolution appended separately without rewriting original findings.

## 7. Security and remaining risks

- **AUDIT3-009 (accepted):** unkeyed BLAKE3 cannot authenticate authorship; coordinated DB rewrite can pass verify; future MAC/signature/external anchor.
- **AUDIT3-008:** fixed for new/migrated stores; legacy in-progress non-resumable; no immutable snapshot (detection/no silent completion only); concurrent mutation may cause explicit failure.
- No fuzzing/proptest/benchmarks or dependency audit tools installed; no physical power-loss test; SQLite still opened READ_WRITE for verify/inspect; `store init` does not check read-only writability; no crypto signing.

## 8. GitHub delivery

- Repository: https://github.com/Ghostalex07/AEGISRANGE
- Visibility: public (unchanged)
- Branch: `main`
- Commit SHA and push confirmation: recorded in the final chat report and verified with `git ls-remote origin refs/heads/main`.

## 9. Recommended next step

Review Phase 3.2 source identity contract, migration behavior and documentation. If accepted, proceed to planning **Phase 4** separately (not started). If strict protection against concurrent writers (not just detection) is required, evaluate a snapshot/lease mode and keyed authenticity as future work before relying on evidence for adversarial chain-of-custody.
