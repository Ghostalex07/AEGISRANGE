# AUDIT4 — Independent Phase 4 Security & Correctness Audit

**Repository:** https://github.com/Ghostalex07/AEGISRANGE
**Audit date:** 2026-12-15
**Audit target:** `main` at `481806544df2d3ce0137ca4a31ef50a2a5d4b8d0` (Phase 4 P4-0..P4-8)
**Nature:** read-only independent adversarial audit. No production source, tests, Cargo files, schema, CLI, docs or ADR status were modified. This report is the only file created.

---

## A. Executive summary

**Verdict: PASS WITH CONDITIONS.** Phase 4's core byte-exact reconstruction, canonical manifest derivation, semantic replay, publication sequence and output comparison are sound within their documented local threat model. No CRITICAL or HIGH defect was found. Three CONFIRMED MEDIUM issues should be fixed before Phase 4 is extended or `verify-replay` is relied upon as a complete store-integrity verdict:

1. **AUDIT4-001 (MEDIUM):** Phase 4 read commands ignore store-wide orphan rows. A store with an orphan `records` row is rejected by `store verify` (exit 14, `ORPHAN_RECORDS`), yet `store reconstruct` (0), `store replay` (0) and `store verify-replay` (0, `verified: true`) accept it, contradicting the Phase 4 contracts that classify orphan rows as invalid/inconsistent evidence.
2. **AUDIT4-002 (MEDIUM):** Phase 4 read commands do not validate ingestion metadata (`dataset_path` canonical form, recomputed `config_fingerprint` from stored limits, recomputed `ingestion_id`). A store whose `dataset_path` is changed to `../outside/data.jsonl` is rejected by `store verify` (`INGESTION_DATASET_PATH_INVALID`, `INGESTION_ID_MISMATCH`, exit 14), yet reconstruct/replay/verify-replay all accept it.
3. **AUDIT4-003 (MEDIUM):** `verify-replay` reads the entire untrusted manifest into memory with `std::fs::read` and the parser materializes all keys/string values before rejecting unknown fields; there is no manifest size ceiling. A 33 MiB manifest caused 70,016 KiB maximum RSS (roughly 2.1× file size) versus a ~6.5–7 MiB baseline; a much larger file can exhaust memory.

Additional LOW/INFO findings cover permissive schema-object validation, documentation/AGENTS inconsistencies, and benchmark reproducibility. Accepted limitations (AUDIT3-009 unkeyed BLAKE3 authenticity, operator-trusted parent directories/TOCTOU, manifest-last rather than two-file atomicity, non-rollbackable stdout, no detection/fault-injection execution, no external audit) remain valid and are not reported as new vulnerabilities.

**Safe to extend?** Yes with conditions: fix AUDIT4-001/002/003 and add the missing regression tests first. The core exact-byte and manifest/hash design does not need a redesign.

---

## B. Repository baseline

- **Branch:** `main`, linear history; no working-tree modifications at audit start.
- **HEAD:** `481806544df2d3ce0137ca4a31ef50a2a5d4b8d0` — `feat(phase4): complete hardening benchmarks and Phase 4 documentation`.
- **Phase history verified:** `df86e04` P4-0, `9fe453c` P4-1, `df44474` P4-2, `93447a6` P4-3, `0e78d0b` P4-4, `5291f9d` P4-5, `b860aa9` P4-6, `66c9df8` P4-7, `4818065` P4-8.
- **CI:** GitHub Actions run `49559565121` for HEAD reported `conclusion: success`, `status: completed` (format, Clippy, tests, release build).
- **Baseline validation executed independently (all exit 0):**
  - `cargo fmt --all -- --check`
  - `cargo clippy --locked --all-targets --all-features -- -D warnings`
  - `cargo test --locked` — **236 tests passed**:
    - library unit: 63 (`src/lib.rs`)
    - `cli_ingest` 11, `cli_reconstruct` 6, `cli_replay` 9, `cli_store` 10, `cli_validate` 20, `cli_verify_replay` 9
    - `hashing_api` 8, `ingest_api` 22, `phase4_hardening` 4, `reconstruct_api` 4, `replay_api` 5, `replay_manifest` 10, `store_api` 23, `validation_api` 32
  - `cargo build --release --locked`
  - `git diff --check`
- **Toolchain:** `rustc 1.91.1 (ed61e7d7e 2025-11-07)`, `cargo 1.91.1 (ea2d97820 2025-10-10)`, Linux x86_64.
- **No changes verified relative to baseline `6e50822`:** `Cargo.toml`/`Cargo.lock` unchanged; `src/store.rs` Phase 4 diff is only the read-only connection helper (no DDL/schema change); `#![forbid(unsafe_code)]` present in `src/lib.rs` and `src/main.rs`; no `unsafe` blocks found in `src/`.

---

## C. Audit methodology

- Read `AGENTS.md`, `README.md`, `README.es.md`, `docs/README.md`, all `docs/phase4/` documents, ADR-0021, `docs/phase4/p4-8-report.md`, and the prior Phase 3/3.2.1 independent audit reports/resolution sections (`docs/audits/PHASE3-INDEPENDENT-AUDIT.md`, `docs/audits/PHASE32-INDEPENDENT-AUDIT.md`, especially accepted AUDIT3-008/009).
- Inspected actual source paths: `src/reconstruct.rs`, `src/replay.rs`, `src/replay_manifest.rs`, `src/publication.rs`, relevant `src/store.rs`, `src/hashing.rs`, `src/cli.rs`, `src/validation.rs`, and Phase 4/3.2 tests.
- Ran the baseline build/test gates above and verified Git history/CI/unchanged Cargo files.
- Executed controlled experiments using disposable stores/manifests under `/tmp/opencode/audit4` (never modifying tracked fixtures or stores):
  - byte-exact reconstruction/replay and verify-replay for empty, LF/CRLF/NONE, mixed and legacy cases;
  - output file first-byte, last-byte, truncated, extended and empty variants;
  - hardlink/existing-target/store-link publication refusal and unchanged hashes;
  - SQLite tampering: orphan row insertion with `PRAGMA foreign_keys=OFF`, ingestion `dataset_path` tamper, extra table/view/trigger creation;
  - malformed manifest execution including a 33 MiB string manifest and 32 MiB whitespace manifest under `/usr/bin/time -f '%e %M'`;
  - 400-iteration bounded black-box manifest mutation experiment against the release binary.
- Checked available fuzzing/security tools: `cargo-fuzz`, `afl-fuzz`, `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy` are not installed; `cargo fuzz` is not a valid Cargo command.
- **Limitations:** no external penetration test, no OS/kernel fault injection, no coverage-guided fuzzing, no dependency CVE scan (tools unavailable), and no crash/signal/OOM stress beyond the bounded 33 MiB experiment. Findings are based on code review plus reproduced disposable-store/CLI behavior.

---

## D. Findings

### AUDIT4-001 — Phase 4 read commands accept stores with orphan evidence rows

- **ID:** AUDIT4-001
- **Severity:** MEDIUM
- **Confidence:** CONFIRMED
- **Affected component:** `src/reconstruct.rs::scan_evidence_connection` (line 398; called by `verify_evidence_connection`/`reconstruct`/`replay`), `src/replay.rs::verify_replay_manifest_detailed` (line 491), `src/store.rs::open_read_only_connection` (line 1063)/`load_meta` schema validation; existing orphan checks in `src/store.rs` (`verify_orphans`, around lines 2070–2120). Documentation: `docs/phase4/reconstruction-contract.md` §5 ("orphan rows/unsupported contracts" under invalid/inconsistent), `docs/phase4/replay-contract.md` §7 (same), `docs/phase4/test-matrix.md` P4-DB-001..010, `docs/phase4/security-review.md` line 20.
- **Expected contract:** Invalid/inconsistent evidence, including orphan rows in child tables, must be rejected (13/14/15) before output/manifest/verification success; store-wide inconsistency detected by `store verify` should not be reported as verified by `verify-replay`.
- **Actual implementation:** `scan_evidence_connection` queries `ingestions`, `source_identities`, `legacy_source_ingestions`, `checkpoints` and the `records`/`empty_lines` rows for the selected `ingestion_id` only. It never checks orphan rows across the five child tables. `open_read_only_connection` runs schema/migration validation only.
- **Evidence / reproduction:**
  1. Create/ingest a valid store copy (`/tmp/opencode/audit4/orphan.db`) with an orphan `records` row (`PRAGMA foreign_keys=OFF; INSERT INTO records(... ingestion_id='ing_orphan', ...)`).
  2. `aegis store verify orphan.db --format json` → exit **14**, issue `ORPHAN_RECORDS` ("1 records row(s) reference missing ingestion 'ing_orphan'").
  3. `aegis store reconstruct orphan.db ing_a63bf18ff579ffc1dc33baadd144c330` → exit **0**, exact bytes emitted.
  4. `aegis store replay orphan.db <ID> --output ro.jsonl --manifest rman.json` → exit **0**, both files published.
  5. `aegis store verify-replay orphan.db man.json --output out.jsonl --format json` → exit **0**, `"status":"verified","verified":true`.
- **Impact:** `verify-replay` can certify `verified: true` on a database that `store verify` flags `metadata_inconsistent`; Phase 4 rejects a narrower slice than its documented "invalid/inconsistent evidence" contract. It does not alter or misreport bytes for the selected ingestion, but weakens store-integrity assurance and consistency between commands.
- **Recommended remediation:** Before phase scan/replay/verify, run read-only orphan queries for all five child tables (`records`, `empty_lines`, `checkpoints`, `source_identities`, `legacy_source_ingestions`), using `NOT EXISTS` independent of `PRAGMA foreign_keys`, and fail with `EVIDENCE_METADATA_INCONSISTENT` (14) or the documented code. Reuse the existing `verify_orphans` SQL/logic without writing/repairing. Add regression tests for `reconstruct`, `replay` and `verify-replay --output` with each orphan table. Also reconcile `docs/phase4/storage-and-migration.md` ("no orphan-check extension") with the reconstruction/replay contracts and matrix.

### AUDIT4-002 — Phase 4 read commands skip ingestion metadata validation

- **ID:** AUDIT4-002
- **Severity:** MEDIUM
- **Confidence:** CONFIRMED
- **Affected component:** `src/reconstruct.rs::load_ingestion` (line 234) and `scan_evidence_connection` (line 398); `src/replay.rs::verify_replay_manifest_detailed`; `src/store.rs::open_read_only_connection`/`load_meta`; compare existing `Store::verify_ingestion` checks at `src/store.rs:2119-2188` (`INGESTION_DATASET_PATH_INVALID`, `INGESTION_CONFIG_FINGERPRINT_MISMATCH`, `INGESTION_ID_MISMATCH`). Docs: Phase 4 "invalid/inconsistent metadata" rejection matrix (`docs/phase4/reconstruction-contract.md` §5, `replay-contract.md` §7), AGENTS.md Phase 3.1 invariants ("verify recalculates config_fingerprint/ingestion_id, validates canonical dataset_path").
- **Expected contract:** Inconsistent ingestion metadata is invalid store evidence and should be rejected before successful reconstruction/replay/verification; Phase 4 should not trust stored ingestion metadata that contradicts its own limits/path/identity.
- **Actual implementation:** `scan_evidence_connection` reads only `ingestion_id`, `dataset_path`, `config_fingerprint`, `initial_source_size`, `status`, `complete`, `failure_*`; it checks `checkpoint.config_fingerprint == ingestion.config_fingerprint` and source identity size/contract/hash, but never recomputes `config_fingerprint` from `max_file_bytes`/`max_record_bytes`/`max_records`, never validates canonical `dataset_path`, and never recomputes `ingestion_id(dataset_path, config_fingerprint)`. `ingestion_id` is used as the query key.
- **Evidence / reproduction:**
  1. Copy valid store (`/tmp/opencode/audit4/metadata.db`) and run `UPDATE ingestions SET dataset_path='../outside/data.jsonl' WHERE ingestion_id='ing_a63bf18ff579ffc1dc33baadd144c330';`.
  2. `aegis store verify metadata.db --format json` → exit **14**, status `metadata_inconsistent`, issues `INGESTION_DATASET_PATH_INVALID` and `INGESTION_ID_MISMATCH`.
  3. `aegis store reconstruct metadata.db <ID>` → exit **0**, exact bytes.
  4. `aegis store replay metadata.db <ID> --output mo.jsonl --manifest mman.json` → exit **0**.
  5. `aegis store verify-replay metadata.db man.json --output out.jsonl --format json` → exit **0**, `status: verified`.
- **Impact:** A tampered/inconsistent ingestion record (path, limits/config fingerprint, or derived ID) is accepted by Phase 4 read paths and can be attested in a replay manifest/verify report; provenance identity binding is weaker than Phase 3 verification and documented Phase 4 eligibility expectations. Byte selection itself remains limited to the selected `ingestion_id`.
- **Recommended remediation:** At the start of read-only reconstruction/replay/verify (after opening the snapshot, before emitting/validating output), validate loaded ingestion metadata: canonical `dataset_path`; non-negative stored limits and `config_fingerprint(&stored_limits) == ingestion.config_fingerprint`; `hashing::ingestion_id(&dataset_path, &config_fingerprint) == ingestion.ingestion_id`; map failures to `EvidenceMetadata` (14). Reuse/mirror existing `verify_ingestion` metadata checks read-only. Add tamper tests for `dataset_path`, each `max_*` limit/config fingerprint, and ingestion ID, including verify-replay.

### AUDIT4-003 — Unbounded manifest read and allocation in `verify-replay`

- **ID:** AUDIT4-003
- **Severity:** MEDIUM
- **Confidence:** CONFIRMED
- **Affected component:** `src/cli.rs::run_verify_replay_command` line 808 (`let manifest_bytes = match std::fs::read(manifest)`), `src/replay_manifest.rs::parse_strict_object` / `FlatParser::parse_object` (lines 549–604) / `parse_manifest_with_derived_checks` (line 659). Related docs: `docs/phase4/security-review.md` trust table declares manifest file untrusted input; `docs/phase4/report.md` §6 claims "strict manifest size/schema"; `docs/phase4/p4-8-report.md` claims resource bounds coverage.
- **Expected contract:** Untrusted manifest input should be bounded in size/allocations before parsing; fixed v1 manifest has 16 known keys and fixed field formats (canonical manifests are ~1 KiB or smaller), so an adversarial huge file should be rejected without loading/allocating unbounded memory.
- **Actual implementation:** CLI calls `std::fs::read(manifest)` with no file-size/read-limit check, loading the entire file into a `Vec<u8>`. `parse_manifest_with_derived_checks` validates UTF-8 on the whole buffer, then `parse_object` parses and allocates keys/string values for the entire JSON object before checking `FULL_KEYS` size/unknown fields (`parse_object` parses all fields into `BTreeMap<String, ParsedValue>`, including arbitrary huge unknown string values). No manifest size constant/cap exists.
- **Evidence / reproduction (bounded experiment):**
  - `huge_manifest.json` = `{"x":"` + 33,554,432 × `A` + `"}` (33 MiB). `aegis store verify-replay store.db huge_manifest.json --format json` exited **24** (`manifest_invalid`) in 0.10 s with `/usr/bin/time -f '%e %M'` max RSS **70,016 KiB**.
  - `huge_ws.json` = 32 MiB of whitespace → exit **24**, wall 0.03 s, max RSS **36,992 KiB**.
  - Normal Phase 4 commands in the local benchmark baseline were ~6.5–7 MiB RSS for small workloads. Growth is linear in manifest size, approximately 2× for a large string value; larger inputs can exhaust RAM/OOM the verifier.
- **Impact:** Denial of service/resource exhaustion when verifying an untrusted or accidentally huge manifest; contradicts documented bounded/strict manifest handling. Local CLI nature limits severity compared with a network service, hence MEDIUM.
- **Recommended remediation:** Define and document a hard v1 manifest byte limit (canonical full manifests need only ~1 KiB; a conservative cap such as 64 KiB or 1 MiB is ample). In the CLI, inspect file metadata (reject non-regular/huge? at least reject size > cap) and read with `Read::take(limit + 1)` to detect oversized files even if metadata lies; alternatively expose a bounded `parse_manifest_bytes` API using a limited reader. Reject oversized input with `REPLAY_MANIFEST_INVALID`/24 (or documented resource-limit code) without allocating proportional memory. Avoid parsing arbitrary unknown values before field-set enforcement where feasible. Add tests at/just-over limit and for huge unknown-string/whitespace manifests; correct p4-8 resource-bounds claims if needed.

### AUDIT4-004 — Schema validation accepts extra tables/views/triggers and only substring-checks DDL

- **ID:** AUDIT4-004
- **Severity:** LOW
- **Confidence:** CONFIRMED
- **Affected component:** `src/store.rs::validate_schema_structure` (line 1100) used by `load_meta`/`open_read_only_connection` and existing `Store::open`/`verify`.
- **Expected contract:** SQLite schema contract `aegis.store/v1` defines the expected schema; unexpected schema objects/triggers/views are suspicious for an evidence store.
- **Actual implementation:** Validation checks expected tables/columns/primary keys/FKs/index existence and normalized SQL contains selected required CHECK substrings. It does not reject extra tables, views or triggers, does not require absence of triggers, and does not compare complete table DDL (extra/omitted constraints could be hidden or expected substrings could appear in comments/extra clauses).
- **Evidence / reproduction:** On a copy of a valid store, execute `CREATE TABLE extra_table(x INTEGER); CREATE VIEW extra_view AS SELECT * FROM ingestions; CREATE TRIGGER trg_records AFTER INSERT ON records BEGIN UPDATE records SET payload_hash=payload_hash WHERE 0; END;`. `aegis store verify schema_extra.db --format json` → exit **0**, status `intact`; `aegis store reconstruct schema_extra.db <ID>` → exit **0**. (Read-only Phase 4 operations do not execute triggers.)
- **Impact:** Phase 4 read-only behavior is not directly corrupted, and a malicious DB writer can already rewrite data coherently (AUDIT3-009), so severity is LOW. However malformed DDL/extra triggers are outside the nominal schema contract and could affect later writes on a reused database; comment/substring spoofing weakens structural validation.
- **Recommended remediation:** Reject unexpected schema objects (allow only SQLite-internal objects explicitly needed, e.g. autoindexes/`sqlite_sequence` if applicable; disallow user triggers/views/extra tables), or compare normalized canonical DDL exactly against expected definitions. Add tests for extra tables/views/triggers and malformed/spoofed CHECK constraints.

### AUDIT4-005 — Documentation and AGENTS inconsistencies / overstated wording

- **ID:** AUDIT4-005
- **Severity:** LOW
- **Confidence:** CONFIRMED
- **Affected component:** docs only (not modified by audit):
  - `docs/phase4/storage-and-migration.md` §1 says "No ... orphan-check extension in Phase 4", while `docs/phase4/reconstruction-contract.md` §5, `replay-contract.md` §7, `security-review.md` line 20 and `test-matrix.md` P4-DB require orphan rows to be rejected; implementation follows neither consistently (see AUDIT4-001).
  - `docs/phase4/reconstruction-contract.md` §7 still says temp files use "exclusive/no-follow semantics", while `src/publication.rs:144` uses `OpenOptions::new().write(true).create_new(true)` (`O_CREAT|O_EXCL` on a new hidden sibling; no explicit `O_NOFOLLOW`). `security-review.md`/`p4-8-report.md` clarify this, but the normative reconstruction contract still overstates the flag semantics.
  - `README.md`/`README.es.md` Phase 4 security bullet says "Existing files and symlinks are never overwritten or followed"; this is true for publication destinations, but `verify-replay --manifest/--output` and store open inputs follow symlinks when reading (read-only). Scope the statement to publication targets.
  - `AGENTS.md` is stale for Phase 4: it still says "Current expected branch is `main` with no commits yet", lists commands/documentation only through Phase 3.2.1, omits `reconstruct`/`replay`/`verify-replay` modules/exit codes, and says not to add replay without a new ADR/phase authorization even though ADR-0021 is Accepted and Phase 4 is implemented.
  - `docs/phase4/p4-8-report.md` §4 claims P0/P1 matrix coverage including "resource bounds" and test coverage of orphan rows; the orphan behavior (AUDIT4-001) and unbounded manifest (AUDIT4-003) are not covered as claimed. Also `docs/phase4/report.md` §6 risk table mentions "strict manifest size" which is not implemented.
- **Impact:** Operators/auditors/future agents receive contradictory or overstated guarantees; documentation quality/claim accuracy issue. No direct runtime exploit.
- **Recommended remediation:** Reconcile docs with the chosen behavior after fixing AUDIT4-001/002/003; update `AGENTS.md` for Phase 4 modules/commands/exit codes/test counts and current Git guidance; qualify no-follow wording as `O_CREAT|O_EXCL` new leaf without explicit `O_NOFOLLOW`; scope symlink-following statement to publication targets; update p4-8 matrix/claims after adding tests.

### AUDIT4-006 — Benchmark raw results and generator/script are not committed

- **ID:** AUDIT4-006
- **Severity:** INFO
- **Confidence:** CONFIRMED
- **Affected component:** `docs/phase4/p4-8-report.md` §2 (raw result capture `/tmp/opencode/aegis-bench/results.json`, temporary local file not committed). No benchmark script/generator is in the repository.
- **Evidence:** Report documents environment, workloads, workflows and measured numbers/hashes, but exact dataset generation commands/scripts and raw results are outside the repository; a reader cannot rerun the exact benchmark without recreating them.
- **Impact:** Reproducibility/verification convenience, not a security/correctness defect. Numbers appear plausible and consistent with the local environment/release binary, and the report explicitly labels them single-run local measurements.
- **Recommended remediation:** Commit a small benchmark generator/runner script (or documented exact shell/Python commands) under a non-production tooling path and optionally a results JSON artifact in future; no production dependency needed.

---

## E. Reconstruction audit (Area A)

Reviewed `src/reconstruct.rs` (`load_ingestion`, `load_source_identity`, `is_legacy_ingestion`, `load_checkpoint`, `scan_evidence_connection`, `verify_evidence_connection`, `emit_verified_connection`, `reconstruct_connection`) and `src/jsonl.rs` terminator semantics.

**Verified correct by inspection and tests/experiments:**
- Ordered streaming merge of `records` and `empty_lines` by `payload_start` and secondary keys; duplicate equal offsets rejected; gaps/overlaps/reordering detected through exact `payload_start == expected_offset`.
- Per-record invariants: non-empty payload, `BLOB` length equals `payload_len`, `payload_end == payload_start + payload_len`, terminator `LF`/`CRLF`/`NONE`, terminator length, `next_offset == payload_end + terminator_len`, `validation_status == valid`, sequential `record_index`, sequential `line_number`, and `NONE` only final (any frame after `NONE` rejected).
- Empty-line invariants: only `LF`/`CRLF`, length matches, `next_offset`, line continuity; empty datasets and empty-lines-only handled (framing fixtures + tests).
- Two-pass design: `verify_evidence_connection` recomputes per-frame `payload_hash`/`record_hash`, checkpoint prefix hash, last-record hash, modern source-domain hash against `full_source_hash`; only after successful verification does `emit_verified_connection` write bytes, recomputing emitted byte count/hash and flushing; failure before emission yields no output.
- Checkpoint offset/line/record/empty counts, schema/hash/config contracts validated; modern complete vs `in_progress_at_eof` eligibility; modern partial/failed rejected 23; migrated legacy complete allowed only as `legacy_migrated_internal_only` with null source fields; legacy partial/failed/unmigrated rejected (23/21); missing ID 22; corruption 13/14/15.
- Integer arithmetic uses nonnegative `i64`→`u64` checks, checked/saturating bounds where values originate from SQLite (max `i64` values sum within `u64`; overflows produce explicit errors).
- Tests `tests/reconstruct_api.rs` and `tests/phase4_hardening.rs` cover LF/CRLF/NONE/empty lines/empty file/Unicode, modern EOF in-progress, partial/failed, migrated/legacy partial, corruption before output; all pass.

**Gaps/findings:** AUDIT4-001 (orphan rows ignored) and AUDIT4-002 (ingestion metadata not validated) apply to reconstruction. No byte-order/framing/overflow bug found.

---

## F. Manifest audit (Area B)

Reviewed `src/replay_manifest.rs` and `src/hashing.rs`.

**Verified correct:**
- Canonical body key order is lexicographic fixed 14 fields via `BTreeMap`; full manifest adds `manifest_hash` and `replay_id` sorted across 16 keys; producer emits no whitespace, no trailing LF, direct UTF-8 non-ASCII, minimal escapes for `"`/`\`/short controls and lowercase `\u00xx` for other U+0000–U+001F; `/` not escaped.
- Strict semantic parser: rejects invalid UTF-8, BOM, malformed JSON, duplicate keys after unescaping (BTreeMap insertion check), unknown/missing fields, wrong types, nested objects/arrays/booleans, negative/plus signs, leading zeros, floats/exponents, overflow >u64; supports valid string escapes including surrogate pairs, rejects lone/invalid surrogates and raw control chars; accepts insignificant whitespace/key reorder for semantic validation and reports `canonical_format` diagnostic only.
- Schema validation enforces exact v1 contracts, `ingestion_id`/`replay_id`/`blake3:<64 lowercase hex>` formats, status `complete`, `ingestion_state` enum, verification-level/source-contract/full-source-hash nullability rules; legacy cannot carry source fields; modern requires `aegis.source.v1` and non-null hash.
- Hash derivation matches docs exactly: `aegis.replay.config.v1\0` + length-prefixed `aegis.replay.v1` + `exact_bytes`; `aegis.replay.manifest-hash.v1\0` + canonical body bytes; `aegis.replay.id.v1\0` + length-prefixed manifest-hash string → `rep_` + first 32 lowercase hex. Goldens in `tests/replay_manifest.rs` generated/pinned; existing Phase 3 hash domains unchanged.
- Semantic parse checks malformed format 24; wrong manifest_hash/replay_id/derived config/output equality 25 (with deferred verification helper preserving store-error ordering); no recursion/circularity.

**Gap/finding:** AUDIT4-003 (unbounded manifest file buffer/parse allocations). No canonicalization/hash/parser correctness defect found; 400 bounded mutation executions produced only expected 24/25 exits and no crashes.

---

## G. Verification audit (Area C)

Reviewed `src/replay.rs::verify_replay_connection`, `compare_manifest`, `OutputComparator`, `verify_replay_manifest_detailed`, and CLI `run_verify_replay_command`.

**Verified correct:**
- `verify-replay` parses/schema-checks provided manifest first (invalid → 24 before store lookup); valid stored manifest hash/replay_id mismatch → 25; opens SQLite read-only snapshot; replays/revalidates store evidence independently; compares all 14 body fields in deterministic order (`verification_level`, source fields, state, counts, input/output hashes, config fingerprint, contracts, ingestion id, status); manifest fields are not trusted merely because format/hash are valid.
- Legacy/modern mismatch reports `VERIFICATION_LEVEL_MISMATCH` 25; legacy never upgraded; corrupt/partial/unmigrated store errors retain 13/14/15/21/23; missing ingestion 22.
- Output comparison is streaming (`BufReader` + 8 KiB buffers), read-only, hashes actual bytes and lengths, handles altered/truncated/extended/empty outputs. Manual CLI experiment confirmed zero-based offsets: first-byte diff offset 0, last-byte diff offset 14 (length 15), trunc-1 offset 14 expected 15/actual 14, extension offset 15 expected 15/actual 16, empty offset 0; empty-replay + 1-byte extension offset 0 expected None/actual 0x58. Structured JSON includes expected/actual lengths/hashes/bytes and issue message contains `OUTPUT_MISMATCH`.
- Verify does not mutate store/manifest/output (tests compare bytes; our runs used read-only connections).
- `OutputComparator` handles partial reads, EOF at exact end, trailing actual bytes in `finish`, and read errors mapped to I/O exit 3.

**Gaps/findings:** AUDIT4-001/002 let verify-replay return success for store-wide orphan/metadata inconsistency; AUDIT4-003 unbounded manifest memory. No false manifest-field acceptance/output-offset bug found.

---

## H. SQLite audit (Area D)

- Read-only Phase 4 connection uses `SQLITE_OPEN_READ_ONLY`, busy timeout 5 s, `PRAGMA foreign_keys=ON`, schema/migration validation via `load_meta`; no DDL/WAL/write pragmas; legacy unmigrated returns 21 without writes. Verified access patterns and tests; `read_snapshot...`/`replay_snapshot...` concurrency tests hold a read snapshot while a separate writer tampers; snapshot continues to see original consistent rows, new snapshot rejects tamper.
- Foreign-key/orphan behavior: normal schema enforces FKs but malicious DB writers can disable FK or insert orphan rows; existing `store verify` catches orphans in five child tables, but Phase 4 commands do not call those checks (AUDIT4-001).
- Malicious metadata: Phase 4 validates selected-frame/hash/checkpoint/source data and frame semantics, but omits ingestion metadata canonical path/config fingerprint/ingestion ID validation (AUDIT4-002).
- Schema validation checks expected columns/PKs/FKs/indexes/selected CHECK substrings; extra tables/views/triggers accepted (AUDIT4-004).
- Coherent rewrite of all evidence/hashes/source identity remains undetectable without authentication, matching accepted AUDIT3-009; not a new finding. No silent evidence skipping/duplicate acceptance/incorrect byte stream was found in frame/hash validation under non-coherent tampering.

---

## I. Filesystem audit (Area E)

Reviewed `src/publication.rs` and CLI output/manifest flows (`run_reconstruct_command`, `run_replay_command`, `run_replay_stdout_with_manifest`).

**Verified correct/secure within operator-trusted-parent model:**
- `AtomicNewFile::create_labeled` checks target absent via `symlink_metadata` (rejects existing files, symlinks, directories, devices/FIFOs/hardlinks as existing paths), validates parent directory, rejects same canonical parent+filename as store, creates hidden sibling temp with `OpenOptions::new().write(true).create_new(true)` (`O_CREAT|O_EXCL`; new leaf cannot be a pre-existing symlink; no explicit `O_NOFOLLOW`), retries collision names without overwriting an orphan temp.
- `prepare()` `sync_all`s and closes temp; `publish()` requires prepared temp and uses `renameat_with(..., RenameFlags::NOREPLACE)` mapping `EEXIST` to `OUTPUT_CONFLICT`; `Drop` removes unpublished temp best-effort.
- Combined protocol `build_and_publish_replay_pair` validates target pair before temps, builds output + canonical manifest temps fully, syncs both, publishes output then manifest; manifest-last commit marker. Output-parent sync failure after publish → cleanup output + exit 26; manifest publish failure after output publish → attempts output cleanup and returns exit 26 with explicit uncommitted path if cleanup fails; manifest-parent sync failure after manifest rename → explicit exit 26 (durable commit not confirmed).
- stdout-only pre-verifies evidence before emission; BrokenPipe exit 0; non-pipe write error exit 3. stdout+manifest validates/creates manifest temp before stdout, publishes manifest only after complete stdout write+flush; BrokenPipe → exit 26 no manifest; non-pipe stdout error → exit 3 no manifest; post-stdout manifest write/sync/publish errors → exit 26 no rollback claim. Manifest-only mode absent; unknown `--manifest-only` usage exit 2; verify-replay never creates manifest.
- Manual checks: existing hard-linked output, store-hardlink target, existing manifest target all exit 3 with `OUTPUT_CONFLICT`; existing files/SQLite store hashes unchanged; no target created; temp cleanup tests cover output/manifest staging failure, races, cleanup failure, interruption between renames and rerun.

**Limitations/gaps:** Parent-directory write/rename trust and path-based TOCTOU against malicious concurrent filesystem actors remain accepted model boundaries (documented); no test injects actual parent-directory fsync failure or manifest-parent-sync failure; no test for target path equal to generated temp sibling name (availability edge). No overwrite/symlink-follow defect found for publication targets. Docs wording findings in AUDIT4-004/005.

---

## J. Resource audit (Area F)

- Ingest limits (`max_file_bytes` default 256 MiB, `max_record_bytes` 1 MiB, `max_records` 100000) remain enforced by existing Phase 2/3 code/tests; Phase 4 revalidates evidence frames streaming with at most a small number of current/next record payloads in memory; `ReplaySource` iterator retains at most one record payload; output comparison streams with 8 KiB buffers.
- Benchmarks in `docs/phase4/p4-8-report.md` show 100,000 records (2.09 MB) replayed in ~0.66 s at ~8.4 MB RSS; near-1 MiB single record ~13.7 MB RSS; legacy/CRLF/empty cases recorded with real environment/results. Single local runs, not statistical claims.
- **Finding:** manifest input has no size cap and allocates roughly 2× source file memory for a huge string/unknown field (AUDIT4-003). 33 MiB experiment measured 70,016 KiB RSS; no uncontrolled resource-exhaustion test was run.
- Parser rejects deep/nested structures before recursion (no recursion), rejects invalid UTF-8/malformed strings, and only accepts flat objects; no panic found in bounded fuzz experiment. Extremely long valid-field values are constrained by fixed schema formats for known fields, but unknown values are parsed before unknown-field rejection (AUDIT4-003).

---

## K. Legacy audit (Area G)

- Explicit migration contract preserved: Phase 4 `open_read_only_connection`/`load_meta` returns `STORE_MIGRATION_REQUIRED` (21) on unmigrated legacy stores without writes/DDL/migration; `store migrate` remains only explicit migration path; no schema changes added. Verified by existing tests and source diff.
- Migrated legacy complete evidence is classified `legacy_migrated_internal_only` with null `source_contract`/`full_source_hash` in reconstruct/replay/manifests/verify reports; internal frame/hash/checkpoint checks run and corrupted legacy evidence rejects (13/14/15) with no output. Legacy partial/in-progress/failed rejected 23. Modern vs legacy manifest upgrade/downgrade rejected 25 `VERIFICATION_LEVEL_MISMATCH`; no silent upgrade path found.
- Findings AUDIT4-001/002 also affect legacy stores for orphan rows/metadata; legacy marker is unauthenticated metadata under AUDIT3-009 (accepted).
- Existing 170 pre-Phase-4 tests remain present/passing; Phase 4 total 236.

---

## L. CLI audit (Area H)

- Command definitions/help verified for `store reconstruct <STORE> <INGESTION_ID> [--output FILE]`, `store replay <STORE> <INGESTION_ID> [--output FILE] [--manifest FILE]`, `store verify-replay <STORE> <MANIFEST> [--output FILE] [--format text|json]`; missing/unknown args produce clap usage exit 2; help includes flags and no manifest-only option.
- Exit codes observed in tests/experiments: 0 success; 3 I/O/path/output conflict/output compare open error; 13 corrupt evidence/payload; 14 metadata inconsistency/partial? (partial 23); 15 checkpoint invalid; 21 migration required; 22 missing ingestion; 23 partial/failed/legacy partial; 24 manifest structural/schema invalid; 25 manifest hash/id/derived field/verification level/output mismatch; 26 incomplete publication. Existing codes 0, 2–21 preserved by unchanged earlier commands/tests.
- Raw bytes isolated on stdout for reconstruct/replay; structured text/JSON reports on stdout for verify-replay including failures, errors not mixed into raw replay output; BrokenPipe preserves verification exit code / exits 0 for raw replay stdout-only, and stdout+manifest BrokenPipe gives 26; `/dev/full` non-pipe gives 3. Broken stderr does not mask exit code (`report_phase4_error` ignores stderr write errors).
- Missing/unreadable manifest in verify-replay exits 3/status `output_io_error`; valid manifest + missing output path exits 3; invalid manifest parsed before store lookup (24) even if store missing.
- **Findings:** manifest read unbounded (AUDIT4-003); metadata/orphan gaps via shared library (001/002). Uniform mapping of any SQLite query error in Phase 4 scan to `EVIDENCE_CORRUPT` 13 (`db_query_error`) was noted during review; no non-corruption SQLite I/O/lock reproduction was completed, so recorded as test observation rather than a confirmed finding.

---

## M. Test coverage gaps (Area I)

Existing tests are substantive: golden canonical vectors; byte-exact fixture comparisons; failure tests assert no output; publication failure injection uses closures/races/cleanup failure/interruption; concurrency snapshot tests; read-only nonmutation byte checks; legacy corruption/upgrade tests; large output diff. Remaining prioritized gaps:

| Priority | Missing test / coverage gap | Related contract/finding |
|---|---|---|
| P0/Medium | Orphan rows (`records`, `empty_lines`, `checkpoints`, `source_identities`, `legacy_source_ingestions`) rejected by reconstruct/replay/verify-replay | AUDIT4-001; P4-DB matrix |
| P0/Medium | Tampered ingestions metadata (canonical `dataset_path`, stored limits→config fingerprint, ingestion_id) rejected by Phase 4 commands | AUDIT4-002 |
| P0/Medium | Manifest byte-size ceiling / huge unknown-string / whitespace manifests bounded memory rejection | AUDIT4-003; P4-PERF/P4-DB |
| P1 | Verify-replay field swap tests with recomputed hashes for `full_source_hash`, `ingestion_state`, `input_evidence_hash` (output hash/config/counts covered) | P4-CAN-012 / compare branches |
| P1 | Publication parent-directory fsync failure and manifest-parent-sync failure exit-26 paths (not fault-injected); manifest temp write via real CLI failure path | P4-PUB protocol |
| P1 | SQLite schema extra table/view/trigger and spoofed CHECK DDL rejection | AUDIT4-004 |
| P1 | Escaped/unicode-duplicate manifest keys (`"\u0062yte_count"` vs `"byte_count"`) and escaped uppercase/lowercase hex equivalence canonical_format diagnostics | Parser hardening |
| P1 | Large output truncation/extension beyond 8 KiB buffer boundary (altered large diff covered) | OutputComparator streaming |
| P2 | Temp-file name collision with final target name; target filename near NAME_MAX; FIFO/socket destinations (existing symlink/dir/existing covered) | Publication edge cases |
| P2 | Fuzz/property harnesses committed/repeatable; platform-neutral CLI error tests (current Unix `/dev/full`/UnixStream tests are Linux-specific by design) | Area J/N |

Test hygiene: tests create temp dirs/files outside repo; deterministic names/no time dependencies; publication tests explicitly inject failures rather than relying on permissions; no test weakening detected. Existing tests cannot detect AUDIT4-001/002 because they do not exercise orphan/metadata-tampered stores through Phase 4 commands; AUDIT4-003 because 2 MiB malformed test only validates rejection, not memory bound.

---

## N. Fuzzing and independent validation (Area J)

- **Tool availability:** `cargo-fuzz` absent (`cargo fuzz` → `error: no such command: fuzz`), `afl-fuzz` absent, `libFuzzer`/clang harness not configured; `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy` absent. No project dependencies/config changed to install tools.
- **Performed experiment (bounded, black-box):** Python `random.Random(20261215)` generated 400 mutated manifest files (byte flips, insertions/deletions, short random byte blobs) from a valid manifest and invoked the release binary `aegis store verify-replay <store> <mutated> --format json` with stdout discarded. Results: 400 iterations, exit **24** = 396, exit **25** = 4, **0** crashes/panics/timeouts, elapsed 0.67 s. This is parser robustness smoke testing only, not coverage-guided fuzzing and does not cover SQLite/reconstruction mutation.
- **Future fuzzing plan:** add cargo-fuzz or external harnesses outside production dependencies targeting (a) `parse_manifest_semantic` / `FlatParser` with arbitrary byte/UTF-8 inputs and property invariants (no panic; valid→canonical round-trip; semantic-accepted ↔ recomputed hashes), (b) reconstruction with generated SQLite rows/constraints and orphan/metadata mutations, (c) publication path/race fault injection; run bounded corpus in CI with resource limits. No fuzzing/crash-free claim beyond the experiment above.

---

## O. Documentation consistency (Area K)

Summary of discrepancies found (details in AUDIT4-005/006):

1. `storage-and-migration.md` "no orphan-check extension" conflicts with Phase 4 contract/matrix orphan rejection; implementation lacks orphan checks.
2. `reconstruction-contract.md` "exclusive/no-follow" vs actual `OpenOptions::create_new` (O_CREAT|O_EXCL, no explicit O_NOFOLLOW); qualify precisely.
3. README/README.es "Existing files and symlinks are never overwritten or followed" should be scoped to publication targets; read-only verify/store inputs can follow symlinks.
4. `AGENTS.md` is stale (no commits yet, Phase 4 commands/modules/docs missing, old replay authorization wording).
5. `p4-8-report.md` resource-bounds/orphan coverage claims exceed tested/implemented behavior; `report.md` claims strict manifest size/schema not implemented.
6. Benchmark reproducibility limited: environment/workflows/numbers/method documented honestly, but raw capture and generator are temporary/uncommitted (INFO).

Otherwise README/README.es Phase 4 features, CLI examples, exit codes 22–26, module table, test-count breakdown (sums to 236), ADR-0021 Accepted status, p4-8 benchmark environment/method/table/hashes and accepted limitations are consistent with actual code/results. Canonical manifest/hash domains/commands documented match source.

---

## P. Remediation roadmap

### P4.1.1 — Critical and high severity
- None found.

### P4.1.2 — Medium severity
1. **AUDIT4-001:** Add read-only orphan-row checks across the five child tables to Phase 4 snapshot validation (or otherwise reconcile contract) and regression tests for reconstruct/replay/verify-replay; ensure `verify-replay` refuses a store `store verify` flags metadata-inconsistent.
2. **AUDIT4-002:** Add read-only ingestion metadata validation (canonical dataset_path, limits→config_fingerprint, ingestion_id derivation) to Phase 4 snapshot validation and tests.
3. **AUDIT4-003:** Add documented bounded manifest read/parse (size cap plus parser allocation bound) and tests for oversized manifests; update resource-bound documentation.

### P4.1.3 — Low severity and missing tests
4. **AUDIT4-004:** Tighten schema-object validation (reject extra tables/views/triggers or exact DDL comparison); add adversarial schema tests.
5. **AUDIT4-005/006:** Correct docs/AGENTS inconsistencies and benchmark reproducibility statement/script.
6. Add coverage gaps from Section M (field-swap recomputed-hash tests, parent-dir fsync failure injection, escaped duplicate keys, large truncation/extension, publication name-collision edges), and consider explicit CLI mapping for SQLite lock/I/O read errors rather than conflating all with `EVIDENCE_CORRUPT`.

### Future work — Accepted limitations and optional hardening
- AUDIT3-009: unkeyed BLAKE3 provides consistency/corruption detection, not authenticity against a coherent DB writer; keyed MAC/signatures/external anchoring deferred.
- Operator-trusted parent directories and concurrent filesystem actor assumptions; path-based publication TOCTOU outside model.
- Manifest-last is not two-file atomicity; crash between renames may leave uncommitted output/temp files; stdout cannot be rolled back; stdout+manifest failure semantics documented.
- No OS snapshot/lease beyond SQLite read snapshot; no resumable replay; no detection engine/Sigma/fault injection in Phase 4.
- No coverage-guided fuzzing, formal verification, external audit, or dependency vulnerability scan performed (tools absent locally).

---

## Q. Final verdict

**PASS WITH CONDITIONS.**

The independent audit did not find any CRITICAL or HIGH vulnerability in byte reconstruction, canonical manifest serialization/hash derivation, semantic replay, manifest-last publication primitives or streaming output comparison. Existing baseline validation, 236 tests, release build and CI all passed, and manual adversarial checks confirmed exact bytes, strict malformed-input handling, output offset reporting, hardlink/symlink/existing-target refusal and no mutation by read-only verification paths.

However, three CONFIRMED MEDIUM conditions prevent an unconditional PASS:
- Phase 4 read/verify commands ignore store-wide orphan rows (AUDIT4-001) and ingestion metadata inconsistencies (AUDIT4-002) that `store verify` correctly flags, so `verify-replay` can say `verified: true` for an internally inconsistent store;
- untrusted manifest input is not size/allocation bounded (AUDIT4-003), allowing resource exhaustion.

These are bounded, localized fixes (read-only validation checks plus a manifest size/read cap and tests) and do not require schema migration, new dependencies, breaking hash/contract changes or a redesign. Once P4.1.2 medium fixes and the P0 missing tests are completed, Phase 4 is suitable as the foundation for later phases; no remediation was implemented during this audit.
