# Phase 5.4 — Experiment Execution, Manifests and Manifest-Last Publication

**Status:** Phase 5.4 implemented read-only evidence integration, `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>`, canonical `aegis.experiment.manifest.v1` generation and experiment-specific manifest-last publication (2026-12-16). **Independent `experiment verify`/`compare` (Phases 5.5–5.6) and Phase 5.7 hardening/benchmarks/closure remain unimplemented.** No SQLite schema/migration, Cargo dependency, Rust/MSRV or `unsafe` changes.

**Baseline:** `main` at `2be4c6fe6bf96451b4bf07505b71cc2290689aaa` (Phase 5.3; 313 tests; CI run `49617387801` success). Phase 5.4 adds 18 tests (331 total; see §10).

## 1. Initial and final repository state

- Initial: `main`, clean tree, synchronized with `origin/main`, HEAD `2be4c6fe6bf96451b4bf07505b71cc2290689aaa`, Phase 5.3 CI success.
- Final: same branch and linear history. Phase 5.4 changes are delivered as a scoped commit on `main`, pushed to `origin/main`; exact commit SHA/CI run are recorded in the delivery summary and the working tree is clean after delivery.
- Existing Phase 0–5.3 tests, golden vectors and reports preserved. No `Cargo.toml`/`Cargo.lock` change, no dependency/MSRV change, no `unsafe`, no SQLite schema/storage/write change, and existing hash domains/`aegis.store/v1` unchanged.

## 2. Scope and non-goals

**Implemented in scope:**
- `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST> [--format text|json]` (explicit `--store` flag, positional experiment definition, no transformed stdout mode).
- Read-only SQLite evidence verification/eligibility and streaming verified frames into the Phase 5.3 pipeline.
- Canonical `aegis.experiment.manifest.v1` body/full serialization with embedded canonical definition, 9-field ordered steps, manifest hash (`aegis.experiment.manifest-hash.v1\0`) and run ID (`aegis.experiment.run-id.v1\0`).
- Exclusive `0600` hidden temp siblings (output/manifest), no-replace manifest-last publication, target/symlink/alias protections and exit 31 incomplete-publication cleanup/reporting.
- Deterministic text/JSON run reports, comprehensive unit/integration/CLI/golden/failure-injection tests, documentation updates and independent static audit.

**Explicit non-goals / not implemented:**
- No independent `experiment verify` or `experiment compare` CLI/parser/recomputation (Phases 5.5–5.6; exit constants 29/30 reserved).
- No SQLite writes/migrations/tables, no mutation or repair of original evidence, no original dataset path access, no resumable runs, no stdout transformed output.
- No Phase 5.7 benchmarks/property-fuzzing/closure or Phase 6 diagnosis/Sigma/detection execution.

## 3. Architecture and modules

- `src/experiment_manifest.rs` (new): `EXPERIMENT_MANIFEST_CONTRACT="aegis.experiment.manifest.v1"`, `MAX_EXPERIMENT_MANIFEST_BYTES=262_144`, `ExperimentManifestBody` (21 fields), `ExperimentManifestStep` (9 fields), `ExperimentManifest` (adds `manifest_hash`/`run_id`; 23 fields), canonical serializer with lexicographic UTF-8 key ordering, embedded canonical definition (via `canonicalize_json_value`), explicit nullable legacy fields, u64 decimal counts, `replay_manifest::push_json_string` escaping, size cap, `ExperimentManifestError` (`EXPERIMENT_MANIFEST_ENCODING_ERROR`, exit 3) and internal tests including oversized-manifest rejection.
- `src/experiment.rs`: existing Phase 1 `EXP-*` DTOs preserved; added public `ExperimentRunError` (typed mapping for definition/evidence/transform/manifest/publication), `ExperimentRunReport`, `ExperimentExecution`, `execute_experiment_definition_to_writer(store_path, definition, spool_dir, output)` and `run_experiment(definition_path, store_path, output_path, manifest_path)`. `TransformError` is boxed in `ExperimentRunError` to keep error size bounded.
- `src/replay.rs`: preserved `ReplaySource::open`; added crate-private `ReplaySource::open_with_summary` returning the read-only snapshot iterator plus `EvidenceSummary` and reconstructed `aegis.raw.source.v1` input hash after full Phase 4 verification.
- `src/hashing.rs`: additive `experiment_manifest_hash(canonical_body_bytes)` (domain `aegis.experiment.manifest-hash.v1\0`) and `experiment_run_id(manifest_hash)` (domain `aegis.experiment.run-id.v1\0` + `u64be(len(hash_string))` + hash string -> `run_` + first 32 hex). Existing domains unchanged.
- `src/validation.rs`: additive `EXIT_EXPERIMENT_MANIFEST_INVALID=29`, `EXIT_EXPERIMENT_VERIFICATION_FAILED=30`, `EXIT_EXPERIMENT_PUBLICATION_INCOMPLETE=31`; existing exits 0/2–28 unchanged.
- `src/publication.rs`: preserved Phase 4 `AtomicNewFile`/`build_and_publish_replay_pair` behavior; added `ExperimentPublicationError`, `ExperimentAtomicNewFile` (`create_pair`, `0600` exclusive hidden temp siblings, `writer`, sync/prepare, no-replace publish, parent sync, Drop cleanup) and `publish_experiment_pair`/private hook variant. Conflicts are rejected against existing targets/symlinks and aliases with output, manifest, store and definition paths.
- `src/lib.rs`: exports `experiment_manifest`.
- `src/cli.rs`: `ExperimentCommand::Run` with positional `EXPERIMENT`, required `--store`, `--output`, `--manifest`, optional `--format text|json`; `run_experiment_run_command`, deterministic text/JSON report renderer; existing `experiment validate` unchanged.

## 4. Evidence snapshot, eligibility and immutability

- Definition is validated from a bounded regular file first (`validate_experiment_file`, exit 27/3) before opening store/work.
- `ReplaySource::open_with_summary` opens SQLite with `open_read_only_connection` (`SQLITE_OPEN_READ_ONLY`, busy timeout, `foreign_keys=ON`, exact schema/DDL/allowlist/migration checks), starts a deferred read snapshot, and calls existing `verify_evidence_connection` with semantic payload validation; it rolls back on verification error and never writes/migrates/repairs. `execute_experiment_definition_to_writer` verifies pipeline initial byte/record/empty counts against the evidence summary and preserves empty-line count invariant.
- Eligibility matches Phase 4: modern `complete` and EOF-covering `in_progress_at_eof` -> `modern_source_verified` with non-null source contract/full hash; explicitly migrated legacy `complete` -> `legacy_migrated_internal_only` with null source contract/full hash (never upgraded); legacy in-progress, partial/failed, corrupt/metadata/checkpoint failures, missing ingestion and unmigrated legacy fail closed with existing codes 23/23/13/14/15/22/21 and publish no targets.
- Original evidence and dataset files are never mutated/read; tests compare store bytes before/after and run successfully with a read-only store file. Input is reconstructed only from verified SQLite frames; `input_evidence_hash` is the existing `aegis.raw.source.v1` hash over reconstructed input bytes.

## 5. Run pipeline, manifest fill and CLI/report

- `execute_experiment_definition_to_writer` streams `ReplaySource` frames (`InputFrame::from_replay_record`) into `transform::execute_experiment_definition`, independently hashes the verified payload+terminator stream and checks it equals `pipeline.initial.stream_hash`, then fills manifest body: contracts, definition hash/ID, embedded definition, ingestion ID/state, verification level, source contract/full hash, input evidence hash/byte/record/empty counts, output stream hash/byte/record/empty counts, ordered step summaries (index, transform ID, op, affected count, before/after stream hashes, cumulative output counts) and `status="complete"`.
- `run_experiment` validates the definition, opens the read-only snapshot/verifies evidence eligibility before creating any target temp, then creates exclusive output/manifest temps in their parents, streams transformed bytes into the output temp via the pipeline (spool directory = output parent), writes canonical manifest bytes to the manifest temp, syncs both and publishes output then manifest no-replace. Any pre-publish failure drops/removes unpublished temps and leaves targets untouched.
- CLI requires explicit `--store`, `--output`, `--manifest`; missing/unknown flags use usage exit 2 with no stdout. Errors go to stderr as controlled typed code/message with stdout empty. Successful `--format text` is deterministic line-oriented status/identity/count/hash report; `--format json` is one deterministic line. Reports omit definition title, pointer/value/title payloads and transformed data; only bounded metadata/hashes/counts are shown. `store replay` stdout behavior is unchanged.

## 6. Manifest canonicalization, domains and golden vectors

- Full manifest serializes exactly 23 keys in lexicographic order; body excludes `manifest_hash`/`run_id` (21 keys). Embedded `definition` retains its canonical `aegis.experiment/v0.2` object ordering; arrays (steps) preserve order; explicit nulls for legacy `source_contract`/`full_source_hash`; no trailing newline/BOM; UTF-8; no paths/timestamps/host/user data.
- Hash pipeline order is acyclic: definition canonical bytes/hash/ID -> evidence verification/input hash -> pipeline/steps/output hash/counts -> body canonical bytes -> `manifest_hash = BLAKE3("aegis.experiment.manifest-hash.v1\0" || body_bytes)` -> `run_id = "run_" + first 32 hex(BLAKE3("aegis.experiment.run-id.v1\0" || u64be(len(manifest_hash_string)) || manifest_hash_string))` -> full sorted manifest.
- Golden vectors in `tests/experiment_manifest.rs` were independently derived with a standalone Python BLAKE3 reference (verified against existing repository golden vectors/domain hashes and cross-checked against the official crate for the multi-chunk manifest body):
  - Definition hash `blake3:31926029541ee28ebf731fcbf4e412bbfe9313f1b7292901b3b8990122eec523`, experiment ID `exp_dbc62d0e21b1db659e708e5a935574de`.
  - Canonical body bytes (1233 bytes) hash `blake3:ceb062431e32f6ba0bdbf01849cf9b6f781fade9255e120598e89099777c7162`; run ID `run_e2cd8dcff68d56a90a5e2d93a4785c9f`; full manifest 1371 bytes pinned verbatim in the test.
- Oversized manifest bodies beyond 262,144 bytes fail `EXPERIMENT_MANIFEST_ENCODING_ERROR` (exit 3) before publication.

## 7. Manifest-last publication, permissions and exit 31

- `ExperimentAtomicNewFile::create_pair` validates target parents, distinct output/manifest, non-alias with store/definition, absent targets/symlinks, then creates exclusive `create_new` hidden sibling temps (`.filename.aegis-tmp`/retry suffix), mode `0600` on Unix. Final published artifacts retain restrictive `0600` permissions.
- Both temps are written and synced (`sync_all`/close) before publication. Output is published via `renameat_with(RENAME_NOREPLACE)`, output parent synced, then manifest published no-replace and manifest parent synced. Manifest publication failure (including injected hook failure) or output parent-sync failure after output publish attempts removal of only the just-published output and returns `EXPERIMENT_PUBLICATION_INCOMPLETE` exit 31; if cleanup fails, the message includes the exact uncommitted output path. Manifest-parent sync failure after manifest publish returns exit 31 durable-commit-incomplete without deleting output. No two-file atomicity or secure-erase claim; crash between renames leaves identifiable uncommitted output and temp/spool residue.
- Unit tests cover hook-injected manifest failure cleanup success/failure, crash between renames, restrictive temp permissions, manifest-last ordering, existing foreign output/manifest preservation and store/definition/target alias conflicts.

## 8. Limits, error mapping and security

- Existing definition caps/transform limits/output limits/JSON depth/checked arithmetic apply; no new dependencies, `unsafe`, network, shell/eval, SQLite writes or schema changes.
- Exit mapping: definition errors 27 (file 3); evidence/store errors 12/13/14/15/21/22/23/3; transformation errors 28 (I/O 3); manifest validation/encoding/size 3; publication conflict/I/O 3; incomplete publication 31; usage 2; success 0. Exit constants 29/30 are reserved for independent verify (Phase 5.5) and not used by run success paths.
- Target conflict checks/sidecar protection include `<store>-wal`, `<store>-shm` and `<store>-journal`; evidence verification completes before target temp creation (no empty temps for ineligible evidence). A non-BrokenPipe stdout failure while writing the optional status report occurs after publication; CLI exits 3 per general stdout policy even though output+manifest are already committed (documented; operators should inspect targets before retrying).
- Target paths may not equal each other, store (including `<store>-wal`/`-shm`/`-journal` sidecars) or definition; existing files/directories/symlinks are refused and never overwritten/followed/deleted. Only the just-published output may be removed during incomplete-publication cleanup. Parent-directory/malicious-concurrent-actor TOCTOU limitations remain documented from Phase 4.
- Spools are written in the output parent using existing exclusive `0600` temp spool files with best-effort cleanup/plaintext crash residue documented. Run reports leave sensitive literal/definition data out.

## 9. Independent review findings and disposition

An independent read-only `security-auditor` subagent reviewed the uncommitted code/tests/docs statically; its shell was denied, so runtime/build gates were executed by the implementation operator. No critical/high findings were reported. Findings and disposition:

1. **Low — manifest types exposed mutable invariants/no body validation.** Corrected: `ExperimentManifest` fields are now private with `body()`, `manifest_hash()` and `run_id()` getters; `ExperimentManifestBody::canonical_bytes()` and `from_body()` validate contracts/status/ingestion state/verification-level source-field combos/hash+ID formats/step count/step shape/embedded definition parse+hash+ID/empty-line invariant before serialization. Inconsistent-body tests added; golden vectors remain unchanged.
2. **Low — evidence streaming errors remapped to `TRANSFORM_SPOOL_IO_ERROR`.** Corrected: added `TransformError::Evidence { code, exit_code, message }`; `ReplaySource` iteration errors preserve original evidence code/exit (12/13/14/15 etc.) through `ExperimentRunError` instead of spool-I/O classification.
3. **Low — input evidence hash not cross-checked against pipeline stream hash.** Corrected: the verified frame adapter incrementally computes the derived stream hash over each payload+terminator and requires it to equal `pipeline.initial.stream_hash` in addition to byte/record/empty counts before manifest creation.
4. **Low — CLI report stdout failure after commit ambiguity.** Documented in report/security notes: publication commits before optional report rendering; non-BrokenPipe stdout failure still returns exit 3 by general CLI policy, with operator guidance to inspect targets before retry. BrokenPipe-on-success remains exit 0.
5. **Low — SQLite sidecar target conflicts and alias fallback.** Corrected: `create_pair` rejects targets equal to `<store>-wal`/`-shm`/`-journal`; `same_target` canonicalization fallback now compares normalized parent variables. Unit coverage extended within existing publication conflict test.
6. **Info — temp/target path TOCTOU and cleanup-by-path.** Accepted/documented residual from Phase 4 operator-trusted-parent model; no new regression; potential descriptor-based hardening remains future work.
7. **Info/Low — test coverage gaps.** Added manifest invalid-body assertions, sidecar conflict assertions and non-empty-step/escaped-Unicode golden vector within existing tests; note that exact 262,144 boundary and CLI integration for all inherited codes remain Phase 5.7 hardening opportunities. Existing tests cover invalid/transform/evidence/publication failures and publication hook failure injection.
8. **Low — docs drift.** Corrected `report.md` decision/CLI status lines, placeholder, byte counts (1233/1371), inherited exit 12, SECURITY.md Phase 5.4 limitations/links, and ordering note; implementation now verifies evidence before creating target temps so no empty temp artifacts are created for ineligible evidence.
9. **Info — manifest cap after serialization.** Current run path is bounded by definition/transform caps and stays well under cap; public oversized bodies are rejected before publication; incremental cap enforcement remains optional future hardening.

## 10. Tests executed and results

- **18 new tests (331 total):**
  - `src/publication.rs` +5 unit tests: 0600 temps/manifest-last ordering, injected manifest publish failure cleanup/exit 31, cleanup failure/uncommitted path reporting, foreign/alias conflicts, crash between renames.
  - `src/experiment_manifest.rs` +2 unit tests: oversized manifest rejection and inconsistent-body validation (plus existing canonical body/full test).
  - `src/experiment.rs` +1 unit test: publication-incomplete/exit-31 and conflict error mapping.
  - `tests/experiment_manifest.rs` (2): independently derived golden body/full bytes/hash/run ID for empty-step and non-empty-step/escaped-Unicode definitions; sorted 23 fields/no newline.
  - `tests/experiment_run_api.rs` (4): read-only store/byte identity/direct API/reproducibility/0600 artifacts; modern EOF in-progress and migrated legacy/null levels + legacy EOF rejection; invalid/transform/corrupt/partial/missing failures with no targets/temps; foreign/symlink/alias target protection with store/definition preservation.
  - `tests/cli_experiment_run.rs` (3): help/usage shape; deterministic text/JSON reports, exact output, manifest parsing, read-only rerun, data minimization; error mapping 27/28/22/13/3 with no targets/temps.
- Local gates run: `cargo fmt --all -- --check` passed; `cargo clippy --locked --all-targets --all-features -- -D warnings` passed (no warnings); `cargo test --locked` passed (331 tests, 0 failed); `cargo build --release --locked` passed; `git diff --check` passed.

## 11. Performance and memory

Streaming remains bounded per frame plus O(record_count) reorder offsets/duplicate ordinal metadata and spool disk usage; output+manifest temps are streamed and synced, never accumulated in RAM; manifest bytes are small (bounded to 262,144 bytes). No benchmark numbers are claimed in this phase (Phase 5.7).

## 12. Compatibility and preserved contracts

- All 313 prior tests, golden definition/selector/stream vectors and Phase 4 replay manifest/publication tests preserved.
- Existing `aegis.raw.*`, config/ingestion, replay manifest/ID, experiment definition/ID/select/stream hash domains unchanged; only additive manifest-hash/run-id domains.
- `aegis.store/v1` exact schema/DDL/orphan/verification behavior unchanged; SQLite access in run is read-only.
- Existing CLI `experiment validate` and all store commands unchanged; Phase 4 publication semantics untouched by separate experiment publication helpers.
- No Cargo/dependency/MSRV/`unsafe` changes.

## 13. Documentation

Updated `docs/phase5/{report,execution-architecture,experiment-contract,transformation-model,provenance-and-integrity,security-review,test-matrix,implementation-plan}.md`, ADR-0022/0023 status/evidence notes, `docs/README.md`, `AGENTS.md`, `README.md`, `README.es.md` and added `docs/phase5/phase5-4-report.md`. Corrected CLI shape to explicit `--store` flag per user request and kept legacy `experiment validate` documented.

## 14. Known limitations

- No independent manifest parser/verifier or compare; no semantic pretty-manifest verification/canonical diagnostic until Phase 5.5.
- No two-file atomicity; crash between renames leaves output without manifest/temp residue; spool/temp plaintext residue possible, no secure erase/encryption/keying.
- Operator-trusted parent directories/concurrent actor TOCTOU remain outside model; unkeyed hashes/manifests are consistency/integrity mechanisms, not signatures.
- No resumable runs; no benchmarks/fuzzing/formal verification or Phase 5.7 closure yet.

## 15. Remaining work for Phases 5.5–5.7

- 5.5: strict bounded semantic manifest parser/schema/embedded-definition recomputation; `experiment verify` read-only deterministic re-execution/step/output checks, exit 29/30 and report.
- 5.6: `experiment compare` first-differing byte/record/field/provenance attribution with bounded streaming.
- 5.7: adversarial/property hardening, real benchmarks, docs/ADR closure review and final validation; Phase 6 diagnosis/Sigma remains separately deferred.

## 16. Verdict

**PASS within Phase 5.4 scope.** Read-only stored evidence is verified and streamed through the deterministic transformation pipeline to publish canonical derived output plus golden-vector-validated canonical manifest using restrictive exclusive temps and manifest-last publication/exit 31 semantics, with 331 passing tests and no schema/dependency/unsafe changes. Independent verification/comparison and Phase 5.7 closure remain explicitly unimplemented.
