# AEGISRANGE — Independent Phase 3.2 Security & Integrity Audit

**Date:** 2026-12-15

**Auditor role:** independent senior Rust security / storage-integrity / software-verification reviewer (not the Phase 3.2 implementer)

**Target commit:** `a769620efb1776fc350f82220f1376b4f2c4e708`

**Repository:** https://github.com/Ghostalex07/AEGISRANGE
**Audit type:** read-only/adversarial review. Only this report was added to the repository; no source, tests, manifests, schema, CI or existing documentation were modified, staged or committed.

---

## A. Executive summary

**Overall verdict: PASS WITH CONDITIONS.**

The core AUDIT3-008 guarantee is substantially implemented and holds under the declared threat model:

- New and migrated ingestions store a full-source BLAKE3 identity (`aegis.source.v1`) in SQLite.
- Resume streams the complete source and verifies both prefix and full-source hashes before writing.
- Batch metadata checks detect ordinary concurrent mutation early; EOF processing verifies that processed bytes hash to the stored source hash before `complete`.
- Empirical checks with same-size prefix/suffix edits, truncation/extension, replacement, hardlinks, symlinks, deletion, permission failure, deterministic concurrent mutation and verification-time mutation were rejected without false completion.
- Migration is additive and transactional; completed legacy evidence remains readable/verifiable, legacy partial ingestions are explicitly non-resumable, partial migration fails closed, and failed migration rolls back and can be retried.

However, the audit found **two MEDIUM verification/cross-table defects** introduced by the Phase 3.2 tables/state model, plus low-severity operational/documentation issues:

1. **AUDIT32-001 (MEDIUM):** `store verify` reports `intact` for an `in_progress` ingestion whose checkpoint is at EOF while its stored `full_source_hash` disagrees with the reconstructed complete evidence. Full-source hash comparison is gated only on `state == Complete`; the explicit Phase 3.1 recoverable state `in_progress` at EOF bypasses it. Resume later rejects the store with exit 16, but verification itself is a false `intact`.
2. **AUDIT32-002 (MEDIUM):** `verify_orphans` covers only `records`, `empty_lines` and `checkpoints`; orphan rows in the new `source_identities` and `legacy_source_ingestions` tables are silently ignored and `verify` returns `intact`.
3. **AUDIT32-003 (LOW):** `store verify` and `store inspect` on a legacy store implicitly run schema migration (`ensure_source_identity_schema`), writing two tables and legacy rows during a verification operation. On a read-only legacy store, `store verify` fails with `STORE_WRITE_ERROR` (exit 3) instead of verifying.
4. **AUDIT32-004 (LOW, documentation/claim):** adding an ID to `legacy_source_ingestions` and deleting its `source_identities` row downgrades a new ingestion to legacy and passes `verify`. This is consistent with the broader unkeyed-BLAKE3 database-write limitation (AUDIT3-009), but the Phase 3.2 security review statement that “only IDs recorded during migration are accepted as legacy” is stronger than what an unauthenticated SQLite table can enforce.
5. **AUDIT32-005 (INFO):** test-suite gaps around the exact branches above (final source-hash mismatch path independent of metadata checks; new-table orphans; in-progress-at-EOF source hash; read-only legacy verification).

No **CRITICAL** or **HIGH** finding was confirmed. Existing tests (165) and independent CLI/SQLite experiments confirm that the original attack (same-size suffix modification during an interrupted ingestion) no longer produces a successful mixed-version completion.

---

## B. Scope and audited commit

### Repository state at audit start

```text
branch: main
HEAD:   a769620efb1776fc350f82220f1376b4f2c4e708
remote: origin git@github.com:Ghostalex07/AEGISRANGE.git
status: clean working tree (## main...origin/main)
```

- Local HEAD equals `git ls-remote origin refs/heads/main` (`a769620efb1776fc350f82220f1376b4f2c4e708`).
- Repository is public, default branch `main`.
- CI run `49507246517` for this exact SHA, event `push`, workflow `CI`, status `completed`, conclusion `success` (verified via `gh run view`).

### Files inspected

- Governance/config: `AGENTS.md`, `README.md`, `README.es.md`, `SECURITY.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `.gitattributes`, `.gitignore`, `.github/workflows/ci.yml`, `.github/ISSUE_TEMPLATE/*`, `.github/pull_request_template.md`, `Cargo.toml`, `Cargo.lock`.
- Source: `src/lib.rs`, `src/main.rs`, `src/hashing.rs`, `src/store.rs`, `src/jsonl.rs`, `src/ingest.rs`, `src/safe_path.rs`, `src/validation.rs`, `src/event.rs`, `src/experiment.rs`, `src/cli.rs`.
- Tests: all files under `tests/` plus `#[cfg(test)]` modules in source; focused review of Phase 3.2 additions in `tests/hashing_api.rs`, `tests/store_api.rs`, `tests/cli_store.rs`, and `src/store.rs` tests.
- Documentation: `docs/phase3/*`, `docs/phase3-1/*`, `docs/phase3-2/*`, `docs/audits/PHASE3-INDEPENDENT-AUDIT.md`, `docs/decisions/0017*`, `0018*`, `0019*`, `docs/README.md`, research/architecture documents relevant to source identity and hashing.

### Tools and methodology

- Static inspection of the actual implementation and transaction boundaries, not just reports.
- Existing tests executed unmodified with locked dependencies.
- Independent temporary Python/sqlite3/CLI scripts under `/tmp/opencode/audit32/` against release binary `target/release/aegis` and temporary SQLite copies outside the repository.
- No files in the repository were modified, staged, committed or pushed; only this report was created.

---

## C. Architecture and trust boundaries

**Trusted:** binary/source, explicit operator `--root` directory, explicit `--store` path, OS/kernel file semantics and BLAKE3 collision resistance.

**Untrusted:** dataset paths relative to root, JSONL bytes, malformed/corrupted stores, non-privileged concurrent writers modifying the source file.

**Out of declared threat model:** malicious kernel/filesystem, root-level manipulation of timestamps/metadata and database, BLAKE3 collision, malicious rewrite of all database hashes/data (AUDIT3-009), OS snapshot/immutability enforcement.

Phase 3.2 adds:

- `src/hashing.rs`: `SourceHasher` / `source_hash` with domain `"aegis.raw.source.v1\0"` and `SOURCE_CONTRACT = "aegis.source.v1"`.
- `src/store.rs`: `source_identities(ingestion_id, source_contract, full_source_hash, source_size)`, `legacy_source_ingestions(ingestion_id)`, transactional migration, full-source identity verification, metadata early check, EOF hash check, schema validation updates.
- `src/cli.rs`: no new flags; uses existing `Store` validation and reports new errors/exits.

---

## D. AUDIT3-008 verification

### D.1 Source identity creation

Verified in `src/store.rs`:

- `hash_new_source` seeks to 0, captures `SourceMetadata` before/after, streams the full file through `scan_source_identity` in an 8 KiB stack buffer into `SourceHasher`, requires exact `initial_source_size` bytes, rejects metadata/size changes, then seeks back to 0.
- `ingest_file_inner` new-ingestion branch inserts `ingestions`, initial `checkpoints` and `source_identities` in one `rusqlite` transaction before processing records; commit is required before processing continues.
- `source_contract` and `full_source_hash` are separate from `config_fingerprint` and `ingestion_id`; configuration and source content are not conflated.
- `Store::verify` (for `Complete`) reconstructs a `SourceHasher` over `records` + `empty_lines` bytes and compares it to `full_source_hash`.

Residual observations:

- Identity hash pass + processing pass are two reads of the source, not a snapshot (documented).
- The full-source hash has no separate length prefix, but it hashes the exact entire byte stream with a dedicated domain; file boundaries are implicit and unambiguous for a file version. This is not a defect.
- Metadata checks depend on kernel-visible timestamps; they are explicitly auxiliary, not proof of content.

### D.2 Resume verification

`verify_source_identity` scans the entire source and checks:

1. metadata stable before/after scan;
2. exact expected size;
3. checkpoint prefix hash;
4. stored full-source hash;
5. then seeks to `next_offset`. Stored evidence/checkpoint verification runs earlier via `verify_ingestion`.

Status by scenario (code inspection + existing tests + independent experiments):

| Scenario | Result |
|---|---|
| Same-size suffix mutation before resume | Rejected exit 16, no writes (`RESUME_SOURCE_CHANGED`) |
| Same-size prefix mutation | Rejected; source prefix/hash mismatch |
| Mutation + restoration before resume | If restored identical content → allowed safely; if different content → rejected |
| Truncation / extension | Rejected via size/hash/prefix |
| Atomic rename/replacement different same-size content | Rejected via full/prefix hash; identical content is same content identity |
| Hardlink modification | Rejected via full/prefix hash |
| Symlink replacement | Rejected at path layer (`SYMLINK_REJECTED`, exit 3) |
| Deletion / permission denial | Explicit path/open error exit 3; no store mutation |
| Modification during source verification | Metadata before/after and hash comparison reject; unit test exercises `check_source_scan` with mutating reader |
| Modification after full verification before resumed write | Any modified bytes read later make final processed hash differ from stored full hash; completion refused. Normal metadata change is caught before batch commit |
| Modification between batches | Existing deterministic hook + `read_buffer_bytes=1` test detects and rolls back current batch; no complete |
| Modification during final batch / before complete | Metadata check before commit and final source-hash check before `complete` reject normal mutation; transaction rollback prevents final commit |
| Legacy v1 in-progress ingestion | Rejected for resume (`SOURCE_IDENTITY_UNAVAILABLE`, 16) |
| Legacy v1 complete ingestion | Remains internally verifiable, but cannot retroactively prove source identity (documented limitation) |

### D.3 Security conclusion for AUDIT3-008

**Original attack scenario: prevented** for new and migrated stores within the declared threat model. A successful `complete` requires the source-domain hash of all processed bytes to equal the stored full-source hash; resume additionally requires the current source's full hash and prefix hash to match before any write. No false completion via same-size suffix modification was reproduced.

Caveat: this is detection/no-silent-mixing, not an immutable OS snapshot or prevention of concurrent mutation. A privileged writer that can manipulate metadata and source reads, or a BLAKE3 collision, is outside the guarantee.

---

## E. Concurrent writer and TOCTOU analysis

What the implementation provides:

- **Detection:** full source hash before start, full source hash scan before resume, final processed-byte hash at EOF, metadata before/after scan and before each batch commit.
- **No silent completion on mixed bytes:** a complete ingestion's evidence hash covers all bytes actually processed, and must equal the stored original full-source hash. Mixed processing causes explicit `RESUME_SOURCE_CHANGED` before `complete`.
- **No prevention / no lock / no snapshot:** the file descriptor does not freeze content; there is no `flock`, lease or copy-on-write snapshot. A concurrent writer can cause repeated failures or leave earlier committed batches in `in_progress`.

TOCTOU classified by actor:

1. **Normal writer changing size/content/mtime/ctime:** detected early before batch commit or by final/resume hash; explicit failure, evidence preserved, no false completion.
2. **Atomic path replacement:** the already-open descriptor continues to reference the old inode; processed evidence is old content if the descriptor remains stable. New path content is detected on resume. No mixed completion. Replacement with identical content is accepted by content identity.
3. **Writer restoring mtime/ctime or kernel with coarse metadata:** metadata check may be bypassed; final processed full hash still prevents `complete` if mixed bytes were read. A batch committed before later mutation detection can leave mixed partial evidence in `in_progress`; resume against changed content is rejected; resume against restored original content checks prefix hash/full hash and either continues safely or rejects mixed prefix. Not a silent completed mix.
4. **Mutation after all bytes were read but before final commit:** evidence is a complete single version; a source disk change after read does not invalidate the evidence content hash. This is content-identity completion, not a claim that the path still holds that content at the instant of commit.
5. **Process with SQLite write privileges:** can rewrite evidence/hashes/source identity consistently; this is AUDIT3-009 and cannot be detected without keyed authentication/external anchor.

Verdict: no **false completion** with mixed source versions was found under the declared threat model; concurrent mutation is detected, not prevented. This limitation is documented in README, SECURITY, ADR-0019 and Phase 3.2 security review.

---

## F. SQLite migration audit

### Code verified

- `SOURCE_IDENTITY_DDL` creates `source_identities` and `legacy_source_ingestions` with PK/FK `ON DELETE CASCADE` and `CHECK(source_size >= 0)`.
- New databases include both tables in `SCHEMA_DDL`.
- `ensure_source_identity_schema`:
  - checks `schema_meta` exists and has exact current schema/hash contracts;
  - validates core schema (`validate_schema_structure(conn, false)`) before writing;
  - if both source tables exist → no-op;
  - if neither exists → `conn.unchecked_transaction()`, creates both tables and inserts all existing ingestion IDs into `legacy_source_ingestions`, commits;
  - if exactly one exists → `STORE_CORRUPT` fail closed.
- Malformed non-AEGIS databases are not modified because header/core validation happens before DDL.
- `validate_schema_structure(conn, true)` validates new tables' columns, PK, FK and `CHECK` fragment.

### Experiment results

| Check | Result |
|---|---|
| Existing complete evidence after migration | Preserved (test `legacy_store_migrates_evidence_and_blocks_resume_without_source_identity`, records intact) |
| Legacy in-progress resume | Refused `SOURCE_IDENTITY_UNAVAILABLE` exit 16; state remains `in_progress` with 1 record |
| Failed migration on read-only store | Transaction rolled back, no source tables created, records intact; retry after chmod succeeds (test) |
| Partial migration state | Fail closed `STORE_CORRUPT`, evidence intact (test) |
| Foreign keys enabled per app connection | `apply_pragmas` runs on open/init/open_connection; orphan insertion requires external FK-off manipulation (confirmed tables can be bypassed externally) |
| Malformed `schema_meta`/core schema | Rejected, no tables created |
| Unexpected extra tables | Accepted (not treated as corruption) |
| Orphans in new tables | **Not detected by verify** (AUDIT32-002) |
| Verify on legacy store | **Implicitly migrates/writes** on normal verify; fails on read-only legacy store (AUDIT32-003) |

Conclusion: migration is additive, preserves evidence, rolls back on failure and is retryable. Two verification/consistency defects remain: orphan checks do not cover the new tables, and read-only verification of legacy stores is not supported because opening performs migration writes.

---

## G. Hashing and evidence integrity audit

- **Payload/evidence/prefix/source domains:** checked constants and encodings; domains are distinct (`aegis.raw.payload.v1`, `aegis.raw.evidence.v1`, `aegis.raw.prefix.v1`, `aegis.raw.source.v1`, `aegis.config.v1`, `aegis.ingestion.v1`); u64 big-endian lengths for payload and length-prefixed strings; terminator codes `NONE=0/LF=1/CRLF=2`; hex format `blake3:` + 64 lowercase hex.
- **Exact bytes / reconstruction:** verified by existing tests and prior audit experiments; source hash reconstruction uses exact payload + terminator bytes including empty lines, LF/CRLF/NONE. No JSON reserialization.
- **Full source hash validation:** malformed `full_source_hash` yields `SOURCE_IDENTITY_HASH_INVALID` (corrupt 13); contract/size mismatches yield metadata issues; missing source identity on non-legacy ingestion yields `SOURCE_IDENTITY_MISSING` (14). Deletion-only downgrade is detected (E2b).
- **Complete evidence mismatch:** tampering full source hash or evidence yields `SOURCE_IDENTITY_HASH_MISMATCH` or record-hash issues (E4; tests).
- **Gap found:** for `in_progress` at EOF, full-source hash is not compared to reconstructed evidence; `verify` returns intact with a mismatched full hash (AUDIT32-001, E3). Resume later rejects with exit 16, so no completion occurs, but verification is incorrect for that valid recoverable state. The same structural gate also skips source-hash comparison for any non-Complete state, including a `failed` ingestion whose persisted evidence may cover the full source.
- **Orphan table gap:** orphan rows in `source_identities`/`legacy_source_ingestions` are ignored by `verify` (AUDIT32-002, E1).
- **AUDIT3-009:** README/SECURITY/ADR-0019 state unkeyed BLAKE3 does not authenticate authorship and a full database rewrite can pass verification. No broad overstatement found; one narrow legacy-marker claim in `security-review.md` is stronger than implementable without authentication (AUDIT32-004, E2) and is consistent with the accepted AUDIT3-009 limitation.

---

## H. CLI and error-handling audit

- Verified exit-code documentation against implementation: 0 success; 2 usage; 3 path/IO/`STORE_DATASET_CONFLICT`; 4 limits/config; 5–8 validation; 9 duplicate; 10 depth; 11 record interpretation; 12 incompatible; 13 corrupt; 14 metadata/state/orphan; 15 checkpoint; 16 source changed/unavailable; 17 config mismatch; 18 already complete; 19 previously failed; 20 store write.
- `store verify` emits structured JSON/text for incompatible/corrupt/storage errors; `SOURCE_IDENTITY_UNAVAILABLE` maps to exit 16 in ingest; `STORE_WRITE_ERROR` exit 20 for read-only DB writes.
- No false success was observed in independent tests: source mutation, deleted source, symlink source, permission failure, identity corruption and migration failure all return non-zero.
- Read-only legacy store verification fails with exit 3 `STORE_WRITE_ERROR` because of implicit migration (AUDIT32-003); documented migration behavior should distinguish explicit migrate vs verify.

---

## I. Existing test quality assessment

**Existing suite:** 165 passing (43 lib unit, 11 cli_ingest, 9 cli_store, 20 cli_validate, 8 hashing_api, 22 ingest_api, 20 store_api, 32 validation_api). No existing test was modified.

Strengths:

- Phase 3.2 tests use temporary stores/datasets, deterministic hooks/readers, no sleeps, and assert state preservation, exit codes and no silent repair.
- Migration tests cover complete legacy preservation, legacy in-progress refusal, partial migration fail-closed and read-only failed-migration retry.
- Source identity tampering tests cover hash, contract, size and missing row.
- CLI tests cover same-size suffix mutation, atomic rename, hardlink, deletion, symlink and permission denial.

Gaps / weaknesses:

1. **Final EOF source-hash guard lacks an independent test:** the deterministic concurrent-ingestion test passes because metadata changes are detected before batch commit; it does not prove the final `source_hasher.finalize() != full_source_hash` branch by bypassing metadata checks (would require metadata-restored/privileged simulation or an injected metadata-probe seam).
2. **New source tables absent from orphan tests:** `verify_detects_orphan_records_empty_lines_and_checkpoints` checks only the original three tables; no test for orphans in `source_identities`/`legacy_source_ingestions` (this gap hid AUDIT32-002).
3. **In-progress-at-EOF source hash mismatch untested:** the recoverable EOF state test uses matching source identity; no test mutates `full_source_hash` in that state (this hid AUDIT32-001).
4. **Read-only legacy verification untested:** tests cover failed migration on a read-only store, but not the user-facing behavior of `store verify` on a legacy read-only store (implicit DDL failure).
5. **Legacy downgrade by adding legacy row untested:** deletion of source identity is tested; adding a legacy row + deleting identity is not (accepted under AUDIT3-009, but documentation claim should be tested/adjusted).
6. **Migration fixture simulated by dropping new tables** rather than creating an old-generation database from a historical fixture; core tables are identical so the simulation is reasonable, but a fixed legacy fixture would be stronger.

Recommended missing tests are listed in section N and each finding.

---

## J. CI and documentation review

### CI (` .github/workflows/ci.yml`)

- Triggers: `push` to `main`, `pull_request`, `workflow_dispatch`.
- Permissions: `contents: read` only.
- Rust toolchain: `dtolnay/rust-toolchain@1.91.1` with `rustfmt`, `clippy`.
- Steps: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets --all-features -- -D warnings`; `cargo test --locked`; `cargo build --release --locked`.
- Uses `actions/checkout@v4` and third-party action by tag (not SHA-pinned; supply-chain hardening recommendation only).
- Verified GitHub Actions run `49507246517` on target SHA: completed/success, branch main, event push.
- No security scanners in CI (`cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`), consistent with SECURITY.md disclosure that they are unavailable/not run.

### Documentation review

- `README.md` and `README.es.md`: accurate feature/status/limitations; do not claim production readiness, signing/authenticity, immutable snapshots, coverage percentage or release artifacts; badges point to real repository/workflow/license URLs.
- `SECURITY.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `docs/README.md`, ADR-0019, Phase 3.2 report/design/test-matrix: generally accurate and clearly distinguish guarantees from limitations.
- Historical audit findings are preserved; Phase 3.2 resolution sections are appended.
- One inaccurate/overstated sentence: `docs/phase3-2/security-review.md` says “Legacy marker table prevents a new ingestion from silently downgrading by deleting its source identity row: only IDs recorded during migration are accepted as legacy.” Deletion alone is detected, but an unauthenticated DB writer can insert a legacy ID and delete the identity row (E2). This is within AUDIT3-009 but should be worded as tamper-evidence/consistency under non-adversarial DB integrity, not prevention against a database-writing attacker.
- AUDIT32-003 (implicit migration during verify) is not clearly called out in user-facing docs.

---

## K. Findings table

| ID | Severity | Status | Title | Files/functions | Short evidence |
|---|---|---|---|---|---|
| AUDIT32-001 | MEDIUM | CONFIRMED | `verify` skips full-source hash comparison for `in_progress` evidence at EOF (and non-Complete states) | `src/store.rs` `verify_ingestion` lines ~2553-2562 | E3: `in_progress`, checkpoint EOF, bad `full_source_hash` → `verify` exit 0 `intact`; resume later fails 16 |
| AUDIT32-002 | MEDIUM | CONFIRMED | Orphan verification misses new `source_identities` and `legacy_source_ingestions` tables | `src/store.rs` `verify_orphans` lines ~2056-2095 | E1: orphan rows in both new tables ignored; `verify` exit 0 `intact` |
| AUDIT32-003 | LOW | CONFIRMED | `store verify`/`inspect` implicitly migrate legacy stores and fail on read-only legacy stores | `src/store.rs` `ensure_source_identity_schema` ~933-990; `Store::open`/`open_connection` | E6: verify adds tables/legacy row; E7: read-only legacy verify exit 3 `STORE_WRITE_ERROR` |
| AUDIT32-004 | LOW | CONFIRMED | Legacy-marker claim overstates resistance to database downgrade | `docs/phase3-2/security-review.md:33`; `src/store.rs` legacy check ~1385-1395 | E2: add legacy row + delete source identity → `verify` exit 0 `intact` |
| AUDIT32-005 | INFO | CONFIRMED | Missing regression coverage for exact branches above | tests listed in section I | Code/test inspection; no tests for E1/E2/E3/E6/E7/final hash branch |

### AUDIT32-001 — Full-source hash check skipped for EOF-reachable non-Complete states

- **Severity:** MEDIUM.
- **Affected:** `src/store.rs`, `verify_ingestion`, lines ~2553-2562 (`if state == IngestionState::Complete && identity.full_source_hash != source_hasher.finalize()`).
- **Preconditions:** ingestion in `in_progress` with checkpoint at `next_offset == initial_source_size` (documented legitimate recoverable EOF state), and tampered `source_identities.full_source_hash` or inconsistent full evidence/source identity.
- **Reproduction:** create `/tmp` store with one complete ingestion (`{"a":1}\n`); Rust CLI ingest; SQLite:
  `UPDATE ingestions SET status='in_progress', complete=0, failure_code=NULL, failure_message=NULL;`
  `UPDATE source_identities SET full_source_hash='blake3:000…';`
  run `aegis store verify --format json`.
- **Expected:** non-intact (`SOURCE_IDENTITY_HASH_MISMATCH`, corrupt 13) because reconstructed evidence hashes to the original source but stored source identity does not.
- **Actual:** exit 0 `{"status":"intact",...}`. Resume afterwards rejects with exit 16 `RESUME_SOURCE_CHANGED`.
- **Technical explanation:** full source hash is compared only when `state == Complete`. However `in_progress` at EOF has complete reconstructed evidence and is explicitly accepted as recoverable; the same applies to a failed ingestion whose persisted frames cover the entire source. The hash comparison condition should be based on evidence coverage (for example `checkpoint.next_offset == initial_source_size`/complete frame reconstruction), not solely status.
- **Impact:** false integrity result for a valid recoverable state; an inconsistent source identity is hidden until a resume attempt. No complete mixed ingestion is produced (resume rejects), so not HIGH.
- **Recommended resolution:** compare `source_hasher.finalize()` to `full_source_hash` whenever the persisted frame sequence covers the full source (`expected_offset == initial_source_size`), or at minimum for both `Complete` and `InProgress` when checkpoint offset equals initial size; emit `SOURCE_IDENTITY_HASH_MISMATCH` corrupt 13. Add regression test E3 and corresponding CLI test.
- **Regression test proposal:** set complete store to `in_progress` at EOF, mutate `full_source_hash`, assert verify returns corrupt 13 with `SOURCE_IDENTITY_HASH_MISMATCH`; also verify matching hash remains intact and resume can complete.

### AUDIT32-002 — Orphan rows in new source identity tables ignored

- **Severity:** MEDIUM (same class as prior orphan-evidence finding; impact limited to extra hidden metadata/possible future ingestion conflict).
- **Affected:** `src/store.rs`, `verify_orphans` ~2056-2095 (hard-coded three tables) and new tables `source_identities`, `legacy_source_ingestions`.
- **Preconditions:** SQLite modified with `PRAGMA foreign_keys=OFF` or corrupted/imported database containing rows whose `ingestion_id` does not exist in `ingestions`.
- **Reproduction:** on a normal temp store, with `PRAGMA foreign_keys=OFF` insert `source_identities('ing_orphan_src',...)` and `legacy_source_ingestions('ing_orphan_legacy')`; run `store verify --format json`.
- **Expected:** `metadata_inconsistent` (exit 14) reporting orphan source/legacy rows.
- **Actual:** exit 0 `{"status":"intact","ingestions_checked":1,"records_checked":2,"issues":[]}`.
- **Technical explanation:** Phase 3.2 extended schema validation (`validate_schema_structure` includes the two new tables) but did not extend `verify_orphans`; `verify` only checks tables present in the hard-coded array. Existing FK pragmas cannot detect pre-existing orphan rows from another connection with FKs disabled.
- **Impact:** verification omits inconsistency in new relational tables; orphan `legacy_source_ingestions`/`source_identities` rows can be hidden and could poison future ingestion IDs (e.g., future legacy conflict or insert conflict). No evidence bytes are fabricated or repaired.
- **Recommended resolution:** add `("source_identities","ORPHAN_SOURCE_IDENTITIES")` and `("legacy_source_ingestions","ORPHAN_LEGACY_INGESTIONS")` to `verify_orphans` (or run `PRAGMA foreign_key_check`), emit metadata_inconsistent 14; update tests and docs/issue code lists.
- **Regression test proposal:** insert one orphan in each new table with FK off; assert verify exit 14 and both issue codes; assert intact baseline unaffected.

### AUDIT32-003 — Verification implicitly migrates legacy stores and fails read-only

- **Severity:** LOW (operational/side-effect and read-only verification limitation).
- **Affected:** `src/store.rs` `ensure_source_identity_schema` ~933-990 called from `Store::open` and `open_connection`, used by `Store::verify`/`inspect`; `src/cli.rs` verify/inspect.
- **Preconditions:** a legacy store (source identity tables absent) opened by new binary; optional read-only file permissions.
- **Reproduction E6:** create new store + ingestion; drop `source_identities` and `legacy_source_ingestions`; run `aegis store verify s.db --format json`. E7: same then `chmod 444 s.db`; run verify.
- **Expected:** verification is read-only (no schema/data mutation) or clearly separated migration command; read-only legacy store remains verifiable.
- **Actual E6:** verify exit 0 and creates both tables + 1 legacy row in the database. E7: verify exit 3 storage_access_error `{code: "STORE_WRITE_ERROR", message: "cannot create source identity schema during migration: attempt to write a readonly database"}`; cannot verify legacy read-only evidence.
- **Technical explanation:** `Store::open` and `open_connection` always invoke `ensure_source_identity_schema`; migration is required before schema validation/read queries. No read-only legacy path exists.
- **Impact:** `store verify`/`inspect` are not filesystem-read-only on legacy stores; archived read-only legacy stores cannot be verified without making them writable. Evidence bytes are not altered/lost.
- **Recommended resolution:** separate explicit migration entry point (e.g. `store init`/`store migrate`) from read-only open; for verify/inspect on legacy stores either verify legacy tables read-only with a `legacy` status/notice or require explicit migration and document it. If auto-migration is kept, document the side effect and provide a read-only fallback.
- **Regression test proposal:** verify legacy store read-only succeeds/serves documented behavior; writable verify either does not modify or reports migration required; failed migration still preserves evidence.

### AUDIT32-004 — Unauthenticated legacy downgrade and overstated documentation claim

- **Severity:** LOW (documentation/claim; same root trust limitation as AUDIT3-009).
- **Affected:** `docs/phase3-2/security-review.md:33`, `docs/phase3-2/report.md` migration claims, `src/store.rs` `is_legacy_ingestion` ~1385-1395.
- **Preconditions:** SQLite write access (`foreign_keys` not an obstacle; both IDs valid).
- **Reproduction E2:** for a new complete ingestion, insert its `ingestion_id` into `legacy_source_ingestions` and delete its `source_identities` row; run `store verify`.
- **Expected per docs:** downgrade should be prevented or statement qualified to unauthenticated consistency only.
- **Actual:** verify exit 0 `intact`. (Deleting source identity alone without adding legacy row, E2b, does produce `SOURCE_IDENTITY_MISSING` 14.)
- **Technical explanation:** legacy markers are ordinary unauthenticated SQLite rows. Without a secret key/signature, a DB writer can insert a legacy ID and remove the source identity row. This is within AUDIT3-009; it does not create a new attacker capability over consistent DB rewrite, but contradicts the absolute wording “only IDs recorded during migration are accepted as legacy”.
- **Impact:** documentation overconfidence; a database-writing adversary can suppress source identity enforcement for a specific ingestion. No effect on the documented read-only/accidental-corruption threat model.
- **Recommended resolution:** qualify the security review statement (legacy marker detects accidental deletion/downgrade only; not tamper-proof against DB writer; AUDIT3-009). Optionally derive legacy status from immutable migration metadata/manifest or protect with keyed MAC in future. Do not present marker as security boundary without authentication.
- **Regression test proposal:** document/test both E2b (deletion → 14) and E2 (insert legacy row → accepted under AUDIT3-009 limitation) so behavior is explicit.

### AUDIT32-005 — Test gaps (INFO)

- **Affected:** `src/store.rs` tests, `tests/store_api.rs`, `tests/cli_store.rs`.
- **Evidence:** 165 tests pass; however:
  - concurrent-ingestion test asserts metadata early detection path, not final EOF `source_hasher != full_source_hash` path;
  - no test for orphan rows in new source tables (E1);
  - no test for in-progress-at-EOF source hash mismatch (E3);
  - no test for read-only legacy `store verify` (E6/E7);
  - no test for legacy-row insertion downgrade (E2).
- **Impact:** gaps allowed AUDIT32-001/002/003/004 to remain undetected. Recommended tests listed under each finding plus a test with a saved old-schema SQLite fixture.

---

## L. Detailed reproduction evidence

All temporary work was in `/tmp/opencode/audit32/`; no repository database was used.

### L.1 Validation commands actually executed

```text
$ cargo fmt --all -- --check
(no output; pass)

$ cargo clippy --locked --all-targets --all-features -- -D warnings
(no warnings/errors; pass)

$ cargo test --locked
43 passed lib; 11 cli_ingest; 9 cli_store; 20 cli_validate;
8 hashing_api; 22 ingest_api; 20 store_api; 32 validation_api;
0 failed; 0 ignored; 0 doc-tests

$ cargo build --release --locked
(Finished release profile; pass)

$ git diff --check
(diffstat only, patch not produced: all tracked files unmodified; pass)
```

Security tools: `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy` absent (`command -v` empty); not executed.

### L.2 E1 — orphan new tables

```text
baseline store: 1 ingestion, 2 records, source_identities row 1
PRAGMA foreign_keys=OFF;
INSERT INTO source_identities('ing_orphan_src', ...);
INSERT INTO legacy_source_ingestions('ing_orphan_legacy');
aegis store verify --format json
=> exit 0; {"status":"intact","ingestions_checked":1,"records_checked":2,"issues":[]}
```

### L.3 E2 / E2b — legacy downgrade

```text
E2: INSERT legacy_source_ingestions(existing_id);
    DELETE FROM source_identities WHERE ingestion_id=existing_id;
    verify => exit 0 intact, issues []
E2b: DELETE FROM source_identities WHERE ingestion_id=existing_id; (without legacy insert)
    verify => exit 14 metadata_inconsistent
            issue SOURCE_IDENTITY_MISSING
```

### L.4 E3 — in_progress at EOF + bad full hash

```text
UPDATE ingestions SET status='in_progress', complete=0, failure_code=NULL, failure_message=NULL;
UPDATE source_identities SET full_source_hash='blake3:<64 zeros>';
aegis store verify --format json
=> exit 0 {"status":"intact",...,"records_checked":2,"issues":[]}
aegis ingest --root ... --store ... --format json data.jsonl
=> exit 16 RESUME_SOURCE_CHANGED: source content no longer matches the stored full source hash
```

### L.5 E4 — malformed source hash

```text
UPDATE source_identities SET full_source_hash='not-a-hash';
verify => exit 13 corrupt; issues:
  SOURCE_IDENTITY_HASH_INVALID
  SOURCE_IDENTITY_HASH_MISMATCH
```

### L.6 E5 — legacy complete migration

```text
drop source_identities/legacy_source_ingestions; verify
=> exit 0 intact; tables added; legacy row recorded; records preserved
```

### L.7 E6 / E7 — verify migrates legacy and fails read-only

```text
E6 writable legacy: verify exit 0 intact; sqlite_master shows both new tables;
   legacy_source_ingestions count = 1
E7 read-only legacy (chmod 444): verify exit 3
   {"status":"storage_access_error","issues":[{"code":"STORE_WRITE_ERROR",
    "message":"cannot create source identity schema during migration: attempt to write a readonly database"}]}
```

### L.8 CI verification

```text
gh run view 49507246517 --json headSha,status,conclusion,workflowName,event,headBranch
=> headSha a769620efb1776fc350f82220f1376b4f2c4e708
   status completed, conclusion success, workflow CI, event push, branch main
```

---

## M. Accepted limitations

1. **AUDIT3-009 / unkeyed hashes:** BLAKE3 without a secret provides consistency/corruption detection, not authenticity. An attacker with SQLite write can rewrite evidence, checkpoints, source identity hashes, or legacy markers consistently; E2 and AUDIT3-009 are manifestations. README/SECURITY/ADR-0019 document this broad limitation; AUDIT32-004 only asks to tighten one overstrong sentence.
2. **Not an OS snapshot/lease:** concurrent writes can cause explicit failure or partial `in_progress` state; no file lock/atomic snapshot prevents mutation. Successful completion's evidence bytes hash to the stored single source version; no silent complete mix was observed. Privileged metadata manipulation and BLAKE3 collisions are outside the guarantee.
3. **Legacy complete evidence:** migrated complete v1 ingestions have no stored source identity and can only be verified internally; historical mixed evidence produced before Phase 3.2 cannot be retroactively proven single-version. Documented in Phase 3.2 docs.
4. **Legacy in-progress non-resumable:** intentional fail-closed; user must start new store/ingestion to obtain source identity.
5. **Extra full read pass:** initial ingestion now hashes whole source plus processes it; bounded 8 KiB memory; performance not benchmarked.
6. **Tooling gaps:** no fuzzing/proptest/benchmarks, no cargo-audit/cargo-deny/gitleaks/trivy execution, CI actions pinned by tags not commit SHAs, verify/inspect SQLite opened read-write (plus implicit legacy migration finding).
7. **Linux-specific metadata:** `MetadataExt` is used directly; project documents Linux-first, not cross-platform guarantee.

---

## N. Recommended remediation order

1. **Fix AUDIT32-001 (before Phase 4 verification reliance):** compare `full_source_hash` against reconstructed evidence whenever persisted frames cover the full source (`expected_end == initial_source_size`, including recoverable `in_progress` at EOF and suitable `failed` states); add E3 regression tests (API + CLI).
2. **Fix AUDIT32-002:** extend `verify_orphans` to `source_identities` and `legacy_source_ingestions` (or use `PRAGMA foreign_key_check`), report structured issues, add regression tests.
3. **Fix AUDIT32-003 / decide policy:** separate explicit migration from read-only verify/inspect; either provide read-only legacy verification or clearly require/document migration and test read-only legacy behavior.
4. **Tighten AUDIT32-004 wording** (and optionally test E2 as accepted limitation); clarify legacy markers are unauthenticated consistency markers under AUDIT3-009.
5. **Add AUDIT32-005 tests:** final EOF source-hash guard independent of metadata, saved legacy DB fixture, read-only legacy verify, new-table orphans, in_progress EOF mismatch.
6. **Future hardening:** keyed MAC/signature/external anchor for authenticity and adversarial DB writers; optional snapshot/lease if prevention of concurrent mutation is required; read-only SQLite open for verify/inspect generally; pin GitHub Actions by commit SHA; add security tooling in CI when available.

---

## O. Final verdict

**PASS WITH CONDITIONS.**

Core Phase 3.2 integrity guarantees for AUDIT3-008 hold within the declared local threat model: new/migrated ingestions cannot silently complete with a mix of source versions, resume verifies the full source content hash before writes, and migration preserves evidence safely. No CRITICAL/HIGH finding invalidates the AUDIT3-008 fix.

Conditions:

- Correct `store verify` so complete reconstructed evidence is checked against `full_source_hash` in recoverable `in_progress`-at-EOF (and other EOF-covering) states (**AUDIT32-001**).
- Extend orphan verification to the new source identity tables (**AUDIT32-002**).
- Clarify/handle implicit migration during verify/inspect on legacy/read-only stores (**AUDIT32-003**) and qualify the legacy-marker wording (**AUDIT32-004**).
- Add the corresponding regression tests (**AUDIT32-005**).

Explicit answers to the required questions:

1. **Can a new or migrated ingestion silently combine different source versions?** No under the declared threat model (BLAKE3 collision resistance, non-malicious kernel). Mixed processing causes explicit failure before `complete`; legacy in-progress ingestions are refused. Legacy complete evidence from before Phase 3.2 cannot be retroactively proven.
2. **Can a concurrent writer cause false completion?** No false completion with mixed bytes was reproduced. Normal concurrent mutation fails explicitly; privileged/metadata-restored mutation may leave mixed partial `in_progress` batches but final hash rejects `complete` and resume rejects changed/mismatched prefixes. Not prevention/snapshot; failures are explicit.
3. **Can migration corrupt or lose existing evidence?** No evidence loss/corruption was observed; additive transaction, fail-closed partial state, rollback on read-only failure and successful retry preserve records. Read-only legacy verification fails without mutation.
4. **Can a corrupted source identity be accepted?** Malformed/contract/size/missing/deleted-only identity is rejected (13/14); complete evidence hash mismatch is rejected (13). However `in_progress` at EOF with doomed `full_source_hash` is reported `intact` by `verify` due AUDIT32-001 (resume rejects it), and legacy-row downgrade E2 can suppress it under DB write access (AUDIT32-004/AUDIT3-009).
5. **Does verification correctly validate reconstructed evidence?** Yes for hashes/framing/offsets/source hash of `Complete` ingestions; no for full-source hash comparison in EOF-covering non-`Complete` states (AUDIT32-001) and orphan relations in new tables (AUDIT32-002).
6. **Are legacy partial ingestions safely handled?** Yes: refused with `SOURCE_IDENTITY_UNAVAILABLE` (16), state/evidence preserved; verified by existing test and code.
7. **Are documentation security claims accurate?** Mostly yes; guarantees vs limitations are well distinguished, except the legacy-marker overstatement (AUDIT32-004) and implicit migration/read-only verify side effect not clearly surfaced (AUDIT32-003).
8. **Is the implementation ready to serve as the foundation for Phase 4?** Yes as a foundation for designing Phase 4, conditional on fixing AUDIT32-001 and AUDIT32-002 and clarifying AUDIT32-003/004; these are localized verification/migration issues, not a failure of the core AUDIT3-008 source-identity design. Phase 4 itself was not started.

---

## P. Phase 4 readiness assessment

**Ready to begin Phase 4 design planning: conditionally yes.** The evidence/checkpoint/hash/source-identity substrate is coherent, bounded, synchronous and well-tested. Before Phase 4 relies on `store verify` as its integrity gate, the two MEDIUM findings (AUDIT32-001, AUDIT32-002) should be fixed with regressions, and the LOW migration/read-only/documentation findings should be resolved or explicitly accepted. Strict concurrent-writer prevention and cryptographic authenticity remain future work (snapshot/lease, MAC/signature/external anchor), not prerequisites for a local-first Phase 4 replay design under the current threat model.

**No production code, test, manifest, schema, CI or prior documentation was modified; the only added file is this audit report.**

---

## Q. Remediation Phase 3.2.1 (2026-12-15)

The original audit findings above and their evidence are preserved unchanged. Phase 3.2.1 addressed them as follows:

| Finding | Phase 3.2.1 status | Change and regression evidence |
|---|---|---|
| AUDIT32-001 | **FIXED** | `verify_ingestion` now compares `full_source_hash` with reconstructed source-domain hashes whenever reconstructed payload+terminator bytes equal `initial_source_size`, regardless of `status` (complete, EOF-reachable in-progress, EOF-covering failed). Mismatch → corrupt 13 `SOURCE_IDENTITY_HASH_MISMATCH`; genuinely incomplete checkpoints remain valid. Tests: `verify_checks_full_source_hash_for_eof_covering_non_complete_states`, `final_source_hash_guard_blocks_complete_without_metadata_change`; existing recoverable-in-progress and complete-hash tests remain green. |
| AUDIT32-002 | **FIXED** | `verify_orphans` checks all five child tables: records, empty_lines, checkpoints, source_identities (`ORPHAN_SOURCE_IDENTITIES`), legacy_source_ingestions (`ORPHAN_LEGACY_INGESTIONS`), with foreign-key enforcement independent queries; metadata_inconsistent 14; rows preserved. Test: `verify_detects_orphan_source_identity_and_legacy_tables` (source-only, legacy-only, both); existing evidence orphan test preserved. |
| AUDIT32-003 | **FIXED (explicit migration contract)** | `Store::open`/`init`/`open_connection`, `store verify` and `store inspect` no longer auto-migrate legacy stores; they return `STORE_MIGRATION_REQUIRED` (new exit code **21**; verify status `migration_required`) without writing. New explicit `aegis store migrate <STORE>` / `Store::migrate` performs additive transactional migration, validates core schema first, is idempotent, fails closed on partial state, rolls back on read-only/error and preserves evidence. Tests: updated legacy migration/in-progress/partial/retry tests plus `cli_legacy_store_requires_explicit_migration_even_read_only` (verify/init inspect migration-required on chmod 444, migrate read-only 20 rollback, explicit migrate then verify/inspect intact, 2 records preserved). Documented in `docs/phase3-2-1/migration-contract.md` and ADR-0020. |
| AUDIT32-004 | **DOCUMENTATION/TRUST MODEL CORRECTED; residual accepted limitation** | Legacy markers are documented as unauthenticated compatibility metadata, not a trust anchor; deleting source identity alone yields `SOURCE_IDENTITY_MISSING` (14), while adding a legacy row + deleting source identity is accepted as legacy under the existing unauthenticated database-writer limitation AUDIT3-009. No MAC/signature added. Test: `legacy_marker_tampering_is_detected_or_limited_consistently`. Updated Phase 3.2 security review wording, Phase 3.2.1 security review, SECURITY.md, ADR-0019/0020. |
| AUDIT32-005 | **ADDRESSED** | 5 new deterministic regression tests added (final EOF hash guard, EOF source-hash states, new-table orphans, read-only legacy migration CLI, legacy-marker behavior); previous 165 tests preserved (updated migration expectations for explicit contract, no assertions weakened). Total **170 tests**. |

**Validation executed for Phase 3.2.1:** `cargo fmt --all -- --check` OK; `cargo clippy --locked --all-targets --all-features -- -D warnings` OK; `cargo test --locked` **170 passed, 0 failed** (44 lib unit, 11 cli_ingest, 10 cli_store, 20 cli_validate, 8 hashing_api, 22 ingest_api, 23 store_api, 32 validation_api); `cargo build --release --locked` OK; `git diff --check` OK; documentation links checked; `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy` not installed and not executed.

**Resulting Phase 3.2.1 implementation commit:** `d8f9cbbc7faa63cc7df456624c2307a8aeb462f4` — `fix(phase3.2.1): harden verification and legacy migration`, pushed to public `main` (https://github.com/Ghostalex07/AEGISRANGE/commit/d8f9cbbc7faa63cc7df456624c2307a8aeb462f4); no force-push, Phase 4 not started. Detailed report: `docs/phase3-2-1/report.md`; ADR-0020.
