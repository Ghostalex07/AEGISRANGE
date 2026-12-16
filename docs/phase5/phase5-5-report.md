# Phase 5.5 — Independent Experiment Verification

**Status:** Phase 5.5 implemented independent read-only `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`, strict bounded manifest parsing, independent identity/hash recomputation, streaming output/framing/JSON verification, optional read-only SQLite provenance/binding and deterministic reexecution comparison (2026-12-16). **`experiment compare`/first-divergence (Phase 5.6) and Phase 5.7 hardening/benchmarks/closure remain unimplemented.** No SQLite schema/migration, Cargo dependency, Rust/MSRV or `unsafe` changes.

**Baseline:** `main` at `43558499d75abba005ecf6009c5dc267d2dbdfa4` (Phase 5.4; 331 tests; CI run `49758799451` success). Phase 5.5 adds 14 tests (345 total; see §11).

## 1. Initial and final repository state

- Initial: `main`, clean tree, synchronized with `origin/main`, HEAD `43558499d75abba005ecf6009c5dc267d2dbdfa4`, Phase 5.4 CI success.
- Final: same branch and linear history. Phase 5.5 is delivered as a scoped commit on `main` and pushed to `origin/main`; exact commit SHA/CI run are recorded in the delivery summary; tree clean after delivery.
- Existing Phase 0–5.4 tests, golden vectors, manifests/reports and hash domains preserved. No `Cargo.toml`/`Cargo.lock`, dependency/MSRV, `unsafe`, `aegis.store/v1` schema/storage or Phase 1–4.1 contract changes.

## 2. Scope and non-goals

**Implemented:**
- `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>] [--format text|json]` (`--output` required; positional manifest; optional read-only store/format).
- Independent strict bounded parser/canonical serializer/diagnostic for `aegis.experiment.manifest.v1`.
- Independent recomputation of definition hash/experiment ID, canonical manifest body hash/run ID, step/order/hash-chain/count invariants and limits.
- Streaming output verification (regular file, size/hash/framing LF/CRLF/NONE/empty lines/strict JSON object record validity, actual counts/hash).
- Optional read-only SQLite evidence verification/binding and deterministic reexecution byte comparison with first-differing offset/bytes.
- Deterministic structured text/JSON reports with explicit scope (`self_contained` vs `store_verified`), verification flags, actual output status/counts/hash, issues and limitations.
- Comprehensive API/golden/failure-injection/read-only/CLI tests and independent static audit.

**Explicit non-goals / not implemented:**
- No `experiment compare`, first-divergence attribution/report or provenance diff alignment (Phase 5.6).
- No mutation/repair/migration/publication by `verify`; no original dataset path reads.
- No signatures/authenticity/transparency claims; unkeyed BLAKE3 remains consistency/integrity only; no Phase 5.7 benchmarks/hardening closure or Phase 6 diagnosis/Sigma.

## 3. CLI, library API and reports

- CLI `ExperimentCommand::Verify { manifest, --output, --store?, --format? }`; missing required args exit 2; no transformed stdout; reports written through controlled stdout policy (BrokenPipe-on-success retains exit; other stdout errors exit 3).
- `src/experiment_verify.rs` public API: `verify_experiment(manifest_path, output_path, store_path: Option<&Path>) -> Result<ExperimentVerifyReport, ExperimentVerifyError>`, `ExperimentVerifyReport`, `VerifyIssue`, `ExperimentVerifyError` with `code()`, `exit_code()`, `to_report(store_requested)`.
- Exit mapping: success verified 0; verification mismatch/invalid output 30 (`EXPERIMENT_VERIFICATION_FAILED`); manifest parser/structural/embedded-definition invalid 29 (`EXPERIMENT_MANIFEST_INVALID`); manifest/output access, path conflicts and verify I/O 3; inherited evidence/store errors 12/13/14/15/21/22/23/3; usage 2.
- Report fields: `verified`, `status`, `scope`, `canonical_format`, declared definition/experiment/manifest/run/ingestion identity, state/level/source fields, declared and actual output hash/byte/record/empty-line counts, `output_status` (`valid`/`modified`/`truncated`/`extended`/`invalid`/`missing`/`not_regular`/`inaccessible`), first output difference offset/expected/actual byte, `steps_consistent`, `steps_verified`, `source_evidence_verified`, `reexecution_verified`, `output_verified`, `issues`, `limitations`. Text rendering is deterministic and data-minimized (no definition title/literals/raw record dumps).

## 4. Strict manifest parser and structural validation

- Bounded regular-file read: metadata `is_file` check, size ≤ `MAX_EXPERIMENT_MANIFEST_BYTES` = 262,144, opened-file regular check, `Read::take(limit+1)`; missing/non-regular/permission errors exit 3; oversize exit 29 quickly.
- Syntax/format: strict `parse_json_value` rejects UTF-8 errors, BOM, duplicate keys at any depth, malformed/trailing input and JSON depth >127; root must be object; full manifest must contain exact 23 expected fields with no unknown/missing field.
- Exact field types: required strings, nullable strings only for `source_contract`/`full_source_hash`, exact non-negative integer counts/step indexes (no floats/negatives; `-0` integer policy handled through JsonNumber), step array ≤64 entries each exact 9 fields.
- Contract/semantic structure: `manifest_contract=aegis.experiment.manifest.v1`, `transform_contract=aegis.transform.v1`, `canonical_json_contract=aegis.canonical-json.v1`, `status=complete`, ingestion state `complete`/`in_progress_at_eof`, modern requires `source_contract=aegis.source.v1` + valid `full_source_hash`, legacy requires both null, hash/ID shape checks.
- Embedded `definition` must be valid `aegis.experiment/v0.2` through shared `parse_experiment_definition` after canonicalization; malformed/oversize/depth/unknown embedded definitions exit 29.
- Independent verifier serializer recomputes canonical full bytes from parsed values; `canonical_format=true` only when file bytes equal canonical; semantic pretty/reordered manifests are accepted with `canonical_format=false` per Phase 5 contract.

## 5. Cryptographic and identity verification

- Independent verifier canonicalizes embedded definition and recomputes `definition_hash` (domain `aegis.experiment.definition-hash.v1\0`) and `experiment_id` (domain + length-prefixed hash string).
- Recomputes canonical body bytes (21 fields excluding `manifest_hash`/`run_id`) via verifier-specific serializer and recomputes `manifest_hash` (`aegis.experiment.manifest-hash.v1\0`) and `run_id` (`aegis.experiment.run-id.v1\0` + u64be(length) + hash string), comparing declared values.
- Cross-field checks: manifest ingestion ID matches embedded definition source; transform contract matches definition; modern input evidence hash must equal full source hash; output empty-line count must equal input invariant; manifest/step output counts bounded by definition output limits; step count/indexes/IDs/ops match embedded transformations; step before/after hash chain links sequentially and final after hash/counts match manifest output fields.
- Does not accept declared hashes merely because they are mutually coherent: actual output is hashed/counted from disk; embedded definition and body are serialized independently; with `--store` input/output/steps are recomputed from verified evidence and real input bytes.
- Golden vector in `tests/experiment_verify.rs` pins an independently derived manifest/output pair (definition hash `blake3:a047...`, manifest hash `blake3:cdb67f...`, run ID `run_f93f...`, output hash `blake3:c46716...`) and verifies success without trusting generator self-consistency.

## 6. Output streaming verification

- Output is opened read-only as a regular file after metadata/opened-metadata checks (missing/dangling symlink/access exit 3; directory/FIFO/device/special `not_regular` exit 3 before blocking); symlinks to regular files are allowed read-only; manifest==output/hardlink/store/sidecar aliases rejected with `OUTPUT_CONFLICT` exit 3 before reading.
- Streaming scanner uses bounded buffers and never loads full output; computes actual `aegis.experiment.stream.v1` hash, byte count, record count and empty-line count; bounds reading relative to declared/min(limit)+1 so oversized/extended files fail without unbounded work; enforces `max_output_record_bytes` per payload.
- Framing rules verified: LF/CRLF terminators, empty lines counted separately, final NONE record allowed, raw CR not followed by LF rejected, incomplete final CRLF rejected, record payload must be valid strict JSON with any root value (object/array/string/number/boolean/null) using the shared ingest-compatible unique-key/UTF-8/no-BOM/depth JSON validator rather than Phase 5 definition exact-number bounds (schema-invalid derived values and pass-through large/serde_json-representable numbers are allowed; duplicate keys/depth/UTF-8/BOM/syntax invalid rejected), empty stream legal. On invalid framing/JSON the scanner stops at the offending byte; for extended/oversized files actual counters/hash describe only the bounded scanned prefix (failure still reported with size mismatch).
- Output comparison distinguishes `valid`, `modified`, `truncated`, `extended`, `invalid`, `missing`, `not_regular`, `inaccessible`; missing/mismatch/counter errors are collected into deterministic issue codes (`OUTPUT_SIZE_MISMATCH`, `OUTPUT_HASH_MISMATCH`, `OUTPUT_RECORD_COUNT_MISMATCH`, `OUTPUT_EMPTY_LINE_COUNT_MISMATCH`, `OUTPUT_RECORD_JSON_INVALID`, `OUTPUT_FRAMING_INVALID`, `OUTPUT_RECORD_TOO_LARGE`).
- With `--store`, a second streaming comparison feeds recomputed expected bytes into a writer that compares them byte-for-byte against the actual output file and reports the first 0-based differing offset with expected/actual bytes (or missing/added byte); mismatch emits `OUTPUT_MISMATCH` exit 30 the manifest/output/store are never modified.

## 7. Semantic transformation verification and deterministic reexecution

- Without source evidence, step count/order/transform IDs/ops, selector-derived affected counts and record-cardinality transitions (all/indices/sample/reorder/drop/duplicate rules), per-step empty-line invariance, zero-transform input/output count equality, hash-chain/final output consistency and output limits are verified against embedded definition (`STEP_SELECTOR_MISMATCH`, `STEP_AFFECTED_COUNT_MISMATCH`, `STEP_OUTPUT_MISMATCH`, `STEP_EMPTY_LINE_INVARIANT_MISMATCH`, `ZERO_STEP_COUNT_MISMATCH`); parameters/seed/limits are authenticated through definition hash/ID, but cannot be proven to have produced the output without source input; this limitation is explicit in the report and `steps_verified=false`.
- With `--store`, the verifier opens a read-only snapshot with `ReplaySource::open_with_summary`, rechecks Phase 4 eligibility/binding and streams frames into `transform::execute_experiment_definition` using shared tested Phase 5.3 primitives in an isolated non-publishing pipeline (no `run_experiment`, no target files/manifests; spool files under `std::env::temp_dir()` exclusive 0600 best-effort cleanup, documented plaintext crash residue). It independently hashes the verified input frames and compares with pipeline initial hash/counts.
- Every recomputed step field (index, transform ID, op, affected count, before/after stream hashes, cumulative output bytes/records/empty lines) is compared with manifest steps; final output hash/counts and actual scanned output are compared; mismatches produce `STEP_COUNT_MISMATCH`/`STEP_SUMMARY_MISMATCH`/`OUTPUT_STREAM_HASH_MISMATCH`/`OUTPUT_COUNT_MISMATCH`/`OUTPUT_MISMATCH` exit 30.
- Self-consistent manifests with altered seed/transform parameters are rebuilt in tests to defeat simple hash-consistency checks; with `--store`, deterministic reexecution detects step/output divergence and fails 30. This verifies results against real bytes while reusing primitives rather than reimplementing nine operations.

## 8. Provenance, store and no-store modes

- `scope=self_contained` (no `--store`): verifies manifest parse/canonical form/hash/ID/step selector-count/cardinality/hash-chain consistency plus actual output; explicitly records limitations: source evidence not verified, deterministic reexecution not performed, original input-driven step hashes/source provenance unproven, unkeyed BLAKE3 not authenticity. Returns verified=true only when self-contained checks pass; does not claim original source proof.
- `scope=store_verified` (`--store`): opens SQLite with real `SQLITE_OPEN_READ_ONLY` + deferred snapshot + existing schema/DDL/orphan/metadata/checkpoint/hash/semantic verification; accepts modern complete/EOF as `modern_source_verified`, migrated legacy complete as `legacy_migrated_internal_only` with null source fields and never upgrades; partial/failed/legacy-partial/unmigrated/corrupt/orphan/incompatible/missing/not-found errors preserve codes 23/21/13/14/15/12/22/3. Store bytes are never modified; tests compare bytes before/after.
- Binding checks compare store summary ingestion state/verification level/source contract/full source hash/input counts/input evidence hash against manifest (`INGESTION_STATE_MISMATCH`, `VERIFICATION_LEVEL_MISMATCH`, `SOURCE_CONTRACT_MISMATCH`, `FULL_SOURCE_HASH_MISMATCH`, `INPUT_EVIDENCE_HASH_MISMATCH`, `INPUT_COUNT_MISMATCH`); mismatch fails verification 30 before reexecution. Modern manifest against legacy store and legacy manifest/null fields against modern store fail rather than promoting legacy. Legacy manifests are structurally rejected if combined with `in_progress_at_eof`. `source_evidence_verified` is true only for `modern_source_verified`; legacy reports false plus an explicit internal-only limitation. With `--store`, verification creates a private `0700` per-run system-temp directory (temporary `0600` spool files, best-effort directory cleanup; crash residue may be plaintext) and reports this limitation.
- Store path colliding with manifest/output or SQLite `-wal`/`-shm`/`-journal` sidecars is rejected exit 3; missing/dangling output symlink maps to missing/inaccessible; read-only symlink to regular output is followed without mutation.

## 9. Security and limitations

- `#![forbid(unsafe_code)]`; no new dependencies/features, network, shell/eval, SQLite writes/migrations, original dataset reads or artifact writes by verify.
- Bounded manifest/output reading, depth/size/record limits, no full-output memory buffering, checked/saturating counters; metadata regular-file checks plus nonblocking Unix open (`O_NONBLOCK|O_CLOEXEC`) and opened-file regular checks reject FIFO/dir/device even across a metadata/open race; path alias/hardlink/sidecar conflicts refused. TOCTOU between checks/open and concurrent writers on operator-trusted paths remains an accepted limitation inherited from Phase 4; output opened once is scanned then rewound for comparison, concurrent mutation remains detectable via mismatch/error but not prevented. Text issue/limitation rendering escapes control characters and truncates to 512 characters to prevent line/report injection from untrusted manifest/token text; JSON uses standard JSON escaping.
- Unkeyed BLAKE3 hashes and canonical manifests provide integrity/consistency, not authenticity/signatures; an attacker who can coherently rewrite manifest+output+store+definition can forge consistency (AUDIT3-009). Reexecution uses shared Phase 5.3 primitives; no independent second operation implementation is claimed. Temporary spool files contain derived plaintext and may remain on crash; no secure erase or two-file/atomic verification claims.
- Unverified with store absent: original source identity/provenance, input-driven before/after step stream hashes and deterministic reexecution (step selector/affected-count/cardinality semantics are checked internally only); explicitly reported. No detection PASS/FAIL or diagnosis.

## 10. Independent review findings and disposition

An independent read-only `security-auditor` subagent reviewed the uncommitted verifier statically; its shell was denied, so runtime/build gates were executed by the implementation operator. Findings and disposition:

1. **High — output scanner rejected documented-valid non-object JSON roots and serde_json-accepted out-of-Phase5-range numbers.** Corrected: output records now use a strict JSON validator compatible with ingest (`parse_unique_json`, explicit UTF-8/no-BOM/depth/duplicate-key checks) for any JSON root value, without imposing definition exact-number bounds on pass-through records. Added tests with array/string/large-integer/null records in store and self-contained modes.
2. **Medium — self-contained mode accepted impossible intermediate step empty-line counts and zero-step count mismatches; limitations understated.** Corrected: verifier enforces per-step empty-line invariance and zero-transformation input/output byte/record equality (`STEP_EMPTY_LINE_INVARIANT_MISMATCH`, `ZERO_STEP_COUNT_MISMATCH`), and limitations now state original input counts/evidence hash, intermediate cumulative byte counts and input-driven step hashes are not independently verified without source evidence. Tamper assertions added; writer invariant checks aligned.
3. **Medium — legacy + `in_progress_at_eof` accepted structurally.** Corrected: verifier parser rejects with exit 29 and manifest writer `validate_body` rejects as invalid; explicit parser test added. Legacy remains complete-only/internal-only.
4. **Low — untrusted strings/pointers echoed unbounded into text reports.** Corrected: CLI text issue/limitation rendering escapes control characters and truncates to 512 chars; JSON escaping unchanged; report strings validated/truncated.
5. **Low — legacy reports claimed `source_evidence_verified=true`.** Corrected: flag is true only for `modern_source_verified`; legacy sets false and adds an explicit internal-only/null-source limitation; legacy test asserts both.
6. **Low — system-temp shared spool directory.** Corrected: verification creates a private `0700` per-run directory under system temp with best-effort `remove_dir_all`, exclusive `0600` spool files, and report limitation documenting plaintext crash residue/TMPDIR trust; no artifact mutation.
7. **Low — actual output fields/prefix and invalid-status precedence.** Corrected: scanner stops hashing/counting at the invalid byte and `invalid` framing/JSON status takes precedence; docs/report document bounded-prefix semantics for extended/oversized files.
8. **Low — stage verification flags ignored `INPUT_STREAM_MISMATCH`.** Corrected: input-stream match is included in `steps_verified`/`reexecution_verified`/`output_verified`.
9. **Low — metadata/open FIFO TOCTOU.** Corrected with nonblocking Unix open + opened-file metadata check; trusted-parent concurrent mutation limitations remain documented.
10. **Low/Info — docs/test-matrix overclaims and text-report gaps.** Corrected: text report now includes declared input/output counts, actual output record/empty counts and expected/actual differing bytes; docs clarify output scanning/reexecution order and bounded large-extended prefix semantics; test-matrix note scoped to actual tests (no dedicated FIFO/large >buffer test; FIFO is guarded by metadata/nonblocking checks and special-device/directory tests cover non-regular rejection). §10 placeholder filled.

No critical findings remained after corrections; the static review's shell-denial limitation is recorded. Runtime gates were rerun by the operator.

## 11. Tests executed and results

- **14 new tests (345 total):**
  - `tests/experiment_verify.rs` (11): golden manifest+output self-contained verification; store-verified/self-contained/reproducible/read-only byte preservation; CRLF/empty-line/final-NONE framing plus non-object-root/large-integer pass-through records; pretty manifest `canonical_format=false`; modern EOF/legacy/no-upgrade/mismatches/legacy-source-flag-limitation; corrupt/incompatible/orphan/unmigrated/missing/failed-ingestion stores; manifest structural errors (truncated/duplicate/unknown/depth/oversize/types/floats/negatives/invalid embedded definition/legacy combos including legacy+EOF/bad contracts) exit 29; identity/hash/step/counter/intermediate-empty-line/zero-step/output-hash tampering exit 30; seed/parameter tamper with deterministic reexecution; output modified/truncated/extended/invalid JSON/invalid framing/missing/directory/device; path conflicts/symlink/hardlink/SQLite sidecar conflicts.
  - `tests/cli_experiment_verify.rs` (3): help/usage shape; deterministic text/JSON store/self-contained success reports with data minimization and read-only artifact preservation; failure exit/report mapping 29/30/3/13 and deterministic repeats.
- Final local gates passed after audit fixes: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, `cargo test --locked` (345 passed), `cargo build --release --locked`, `git diff --check`.
- Existing 331 tests and historical golden vectors preserved; no schema/Cargo/unsafe changes.

## 12. Performance and memory

Manifest read is capped at 262,144 bytes and parsed depth-bounded. Output verification streams with fixed 16 KiB read buffers and bounded payload accumulation; no full-output buffering. With `--store`, source frames stream through the existing spool-backed engine and expected output bytes stream directly into a comparator; reexecution cost is O(stream + transformations) and uses temporary spool disk proportional to intermediate streams (best-effort cleanup, crash residue possible). No benchmark numbers are claimed (Phase 5.7).

## 13. Compatibility

- All Phase 1–5.4 contracts, golden definition/selector/stream/replay/experiment-manifest vectors, hash domains and `aegis.store/v1` unchanged; no new hash domains added.
- Existing CLI commands/exit codes unchanged; additive verify CLI uses exits 0/2/3/29/30 and inherited 12/13/14/15/21/22/23.
- Existing Phase 5.4 manifest generator remains unchanged; verifier independently parses/canonicalizes but accepts its canonical output and semantic noncanonical equivalents.
- No Cargo/dependency/MSRV/unsafe changes; `#![forbid(unsafe_code)]`.

## 14. Documentation

Created `docs/phase5/phase5-5-report.md`; updated `docs/phase5/{implementation-plan,experiment-contract,provenance-and-integrity,execution-architecture,test-matrix,security-review,report,transformation-model}.md`, ADR-0023 implementation/status notes (still Proposed pending Phase 5.6/5.7 closure), `docs/README.md`, `AGENTS.md`, `SECURITY.md`, `README.md` and `README.es.md`. Corrected verify CLI shape to `<MANIFEST> --output <OUTPUT> [--store <STORE>]`.

## 15. Known limitations and remaining work

- Without `--store`, source evidence, deterministic reexecution and affected step counts cannot be proven; report explicitly marks self-contained scope limitations. An attacker able to rewrite manifest/definition/output consistently can produce a self-consistent self-contained PASS (integrity/consistency only, not authenticity/source proof).
- No comparison/first-divergence (Phase 5.6); no benchmarks/property-fuzzing/closure/ADR acceptance (Phase 5.7); no Phase 6 diagnosis/Sigma.
- Shared transformation primitives are reused for reexecution rather than independently reimplemented; output/source verification remains bounded by operator-trusted filesystem parent/TOCTOU assumptions and temporary spool plaintext crash residue.
- Manifest cap check occurs after parse/serialization bounded by 262 KiB input; public APIs are not a streaming parser for arbitrarily huge manifest bodies.

## 16. Verdict

**PASS within Phase 5.5 scope.** Independent verification reconstructs manifest/definition identity, actual output hash/counts/framing/JSON validity and read-only store provenance/step/output reexecution while preserving all prior contracts and artifact immutability. Self-contained mode is explicit about limitations; store mode recomputes and catches self-consistent seed/parameter tampering. `experiment compare` and Phase 5.7 closure remain unimplemented.
