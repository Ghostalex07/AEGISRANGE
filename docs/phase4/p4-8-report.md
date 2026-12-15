# P4-8 — Hardening, Benchmarks and Phase 4 Closure Report

**Status:** P4-8 completed (historical snapshot). Hardening tests, real local benchmark measurements, documentation status updates and final validation completed. No schema/dependency/unsafe changes; Phase 5 features were not started. **Post-audit update:** Phase 4.1 remediation reports (P4.1.1–P4.1.3) fixed AUDIT4-001..006; see §5 below and [p4-1-1-report.md](p4-1-1-report.md), [p4-1-2-report.md](p4-1-2-report.md), [p4-1-3-report.md](p4-1-3-report.md). Current suite: 243 tests.

## 1. Hardening and remaining test coverage

- Extended `src/publication.rs` unit tests (8 total in that module) with `output_build_failure_before_publish_cleans_temps_and_sibling_temp_is_same_parent`, covering output build failure before publication (no final targets/temp residue, exit 3) and verifying temp files are created in the target parent directory.
- Added `tests/phase4_hardening.rs` (4 integration tests):
  1. `schema_rejects_invalid_terminators_and_lengths_and_frames_reject_invalid_metadata`: existing SQLite CHECK constraints reject invalid record/empty-line terminators and payload length inconsistencies; direct frame corruptions (duplicate frame offsets, non-sequential record indices) reject with `EVIDENCE_METADATA_INCONSISTENT` and no output.
  2. `legacy_corruption_and_invalid_frames_are_rejected_during_reconstruction`: migrated legacy evidence with corrupted payload, altered metadata or a missing checkpoint rejects as 13/14/15 without output (legacy is never treated as trusted).
  3. `malformed_huge_manifest_and_locale_timezone_independent_replay`: a ~2 MiB malformed manifest is rejected as `REPLAY_MANIFEST_INVALID` (exit 24) without temporary files; replay output and canonical manifest bytes are identical across different working directories, output/manifest paths, `TZ=Pacific/Kiritimati`, `LC_ALL=C`/`LANG=C`; `verify-replay --output` succeeds and leaves store/manifest/output bytes unchanged.
  4. `replay_manifest_matches_reconstruct_and_legacy_is_not_upgraded`: reconstruction and replay outputs/hashes/counts match byte-for-byte; migrated legacy complete replay remains `legacy_migrated_internal_only` with null `source_contract`/`full_source_hash`.
- Existing full suite: **236 tests** total after P4-8 (231 at P4-7 + 1 publication unit + 4 hardening integration). All 170 pre-Phase-4 tests remain present and passing. Groups: library unit 63, CLI ingest 11, CLI reconstruct 6, CLI replay 9, CLI store 10, CLI validate 20, CLI verify-replay 9, hashing API 8, ingest API 22, phase4 hardening 4, reconstruct API 4, replay API 5, replay manifest 10, store API 23, validation API 32.
- Existing publication failure-injection tests cover output builder failure, manifest staging failure before publish, manifest publish race/failure after output publish (exit 26 and cleanup), cleanup-failure uncommitted output path reporting, simulated interruption between output/manifest renames, output publish race, physical target collisions and temp cleanup.

## 2. Local benchmark methodology and environment

- **Date:** 2026-12-15.
- **Host/kernel:** `Linux 6.8.0-155-generic x86_64`.
- **CPU:** `AMD Ryzen 5 PRO 5675U with Radeon Graphics` (12 online CPUs, 6 cores/socket, 2 threads/core).
- **Toolchain/binary:** `rustc 1.91.1 (ed61e7d7e 2025-11-07)`; release binary built with `cargo build --release --locked` (`target/release/aegis`). Production code was unchanged from P4-7 during measurement; P4-8 changed only tests/docs.
- **Work area:** datasets/stores under `/tmp/opencode/aegis-bench`, generated with Python. Each operation was a separate process invocation measured with `/usr/bin/time -f '%e %M'` for wall-clock seconds and maximum resident set size (RSS KB), plus Python `perf_counter` wall timing. These are single-run local measurements, not a statistical benchmark; timings vary with host load/filesystem cache.
- **Workflows measured:**
  - `aegis store init <store>`
  - `aegis ingest --root <root> --store <store> --format json data.jsonl`
  - `aegis store replay <store> <ingestion_id> --output <out> --manifest <manifest>` (includes semantic revalidation, output+manifest build/sync/publish)
  - `aegis store reconstruct <store> <ingestion_id> --output <out>`
  - `aegis store verify-replay <store> <manifest> --output <out> --format json`
- **Exactness checks:** replay output, reconstruct output and original dataset compared with `cmp`; `verify-replay --output` returned exit 0 and JSON `verified: true`; no temporary files remained after successful runs.
- **Workloads:** empty file; 1 record; 1000 records (`{"a":1,"b":2}\n` style); 100000 records; one near-1 MiB max record (~1,048,568 bytes with framing); CRLF-heavy mixed records/empty lines (666 records, 334 empty lines); and a 1000-record legacy store (modern store created then explicit `store migrate` after dropping source identity tables) marked `legacy_migrated_internal_only`.
- Raw result capture from the benchmark run: `/tmp/opencode/aegis-bench/results.json` (temporary local file, not committed).

### Measured results

Wall seconds / max RSS KB (single run):

| Workload | Input bytes | Records / empty lines | Ingest | Replay + manifest | Reconstruct | Verify-replay |
|---|---:|---:|---:|---:|---:|---:|
| empty | 0 | 0 / 0 | 0.0164s / 7040 | 0.0119s / 6528 | 0.0077s / 6656 | 0.0043s / 6528 |
| 1 record | 8 | 1 / 0 | 0.0172s / 6912 | 0.0129s / 6528 | 0.0085s / 6528 | 0.0050s / 6656 |
| 1000 records | 18,890 | 1000 / 0 | 0.0462s / 7296 | 0.0174s / 6784 | 0.0137s / 6912 | 0.0104s / 7040 |
| 100000 records | 2,088,890 | 100000 / 0 | 2.7865s / 8960 | 0.6613s / 8448 | 0.6362s / 8448 | 0.7733s / 8704 |
| max record ~1 MiB | 1,048,568 | 1 / 0 | 0.0268s / 12032 | 0.0237s / 13704 | 0.0176s / 12800 | 0.0220s / 13752 |
| CRLF-heavy 1000 | 7,922 | 666 / 334 | 0.0363s / 7296 | 0.0164s / 6912 | 0.0142s / 7040 | 0.0101s / 6784 |
| legacy 1000 (migrate 0.0103s / 6656 KB) | 10,890 | 1000 / 0 | n/a (migrated) | 0.0171s / 6784 | 0.0135s / 7040 | 0.0103s / 6912 |

### Manifest values observed

All datasets use dataset path `data.jsonl` with the default ingestion config, so the deterministic `ingestion_id` is `ing_a63bf18ff579ffc1dc33baadd144c330`; manifest values differ with byte/record counts and hashes.

| Workload | Verification level / state | `manifest_hash` | `replay_id` |
|---|---|---|
| empty | `modern_source_verified` / `complete` | `blake3:96817620763d8c354855cbe62b43758e2a0c1da0c303ba002cbe44f455957b83` | `rep_4209333ec0bc82b014f0a865cf179a68` |
| 1 record | `modern_source_verified` / `complete` | `blake3:6b6ebb462a571ae0ee393ed514367e61c704d7a7f9333f30aca55a92c03861c2` | `rep_42853b55fbe5ac8251269bbbfee112d1` |
| 1000 records | `modern_source_verified` / `complete` | `blake3:744a022b4ac0894a6624241b9f9fbd1339e390740cc9f3acd53282b19ac7fd05` | `rep_e490759ae2879125a5c4f94bf9273259` |
| 100000 records | `modern_source_verified` / `complete` | `blake3:cdc3e57a332a9e9480f0c216fd0198e62b298c80eed0812420b8c88bdb6abc5a` | `rep_3228b4ce63b8b9a4619821a10f7d2b7b` |
| max record ~1 MiB | `modern_source_verified` / `complete` | `blake3:a8cc0d76003a4961b2a3cd6ca927a65d0923badf45e5bfd2789fc73d84eb674c` | `rep_d8f016210b6c410acf98f13f1eb875cc` |
| CRLF-heavy 1000 | `modern_source_verified` / `complete` | `blake3:a62cbc2c5ed46cdcab8878cf177fc84570648942919203ef6a80dd85343f2334` | `rep_5924a0de8d27c37e4ff036c8eec1f513` |
| legacy 1000 | `legacy_migrated_internal_only` / `complete` (null source fields) | `blake3:e2d2e4bc36a19f7f9c796eefae46021429de065b6f3e3f84147ef9d2c610d383` | `rep_37056c324c905659599d508e08d9f620` |

Output source-domain hashes for the workloads: empty `blake3:9bc5786756ebf2a62f79ce7da1962407bc446f45826f5a9ce6decbc6508b2bcb`; 1 record `blake3:96811d9e03f823224452e2c98df66fbb94f7fb352e1d860969651751106f4594`; 1000 records `blake3:77cdf286484f2e44929f16d0ed9f2d15863f753a8299c4a4a53d2d0938ec4918`; 100000 records `blake3:25754f7d5c0d3ecc98671ad97efb19bf5a2bee83446cfe1416af0148fb941807`; max record `blake3:af43c8c0c7e8fbcd51194197fa429c54aee7b866b2016cdbb42ec998c904844d`; CRLF-heavy `blake3:bfad67247d1e56d0ac00a54322c388cb2d8bbe8269f1a4676820acef54aa8c66`; legacy `blake3:e7fbf1ced3021b93a4e7d763bd3485fab495487b07843ee5d41dee7736583b53`.

Interpretation: memory stayed bounded by roughly the binary/runtime baseline plus one largest record (max record workload ~13.4–13.8 MB RSS vs ~6.5–8.9 MB for small/100k-record workloads); 100k records processed in well under a second for replay/reconstruct/verify in this environment. No claim of universal throughput is made from these single local runs.

## 3. Documentation updates

- `README.md` / `README.es.md`: Phase 4 implemented status, 236 tests, Phase 4 capabilities/examples/exit codes 22–26/modules/docs/roadmap/security limitations and implementation parity (English/Spanish).
- `docs/README.md`: Phase 4 implemented section, p4-0…p4-8 report links and ADR-0021 accepted status.
- `docs/phase4/{report,architecture,reconstruction-contract,replay-contract,storage-and-migration,security-review,test-matrix,implementation-plan,research}.md`: status updated to implemented/P4-8 closure with links to actual reports/benchmarks; normative contracts and historical design content preserved. `security-review.md` clarifies that temp files use exclusive create-new sibling creation without explicit `O_NOFOLLOW` flag (new leaf cannot be a pre-existing symlink), avoiding overclaim; no-follow final target checks and no-replace rename behavior are documented accurately.
- `docs/decisions/0021-reconstruction-and-deterministic-replay.md`: status updated to Accepted after implementation/review gates, with implementation evidence, additive exit 26, actual benchmark reference, and unchanged authenticity/atomicity limitations.
- Historical p4-0…p4-7 reports remain unchanged.

## 4. Validation and acceptance

- Full gates run: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets --all-features -- -D warnings`; `cargo test --locked` (236 tests); `cargo build --release --locked`; `git diff --check`.
- No SQLite schema/migration changes; no dependencies added; `#![forbid(unsafe_code)]` preserved; existing Phase 3 hash domains/contracts and all 170 pre-Phase-4 tests preserved.
- Phase 4 P0/P1 test matrix cases covered across unit/integration tests, including publication failure injection, legacy/non-upgrade behavior, canonical golden vectors, locale/timezone/path determinism, huge malformed manifest rejection, read-only snapshot/nonmutation, streaming output comparison and resource bounds.
- No external independent audit, fuzzing, formal verification, `cargo-audit`/`cargo-deny`/secret scan or Phase 5 feature is claimed or implemented. Accepted limitations remain: unkeyed BLAKE3 does not provide authenticity/AUDIT3-009; manifest-last is a commit marker not two-file atomicity; stdout cannot be rolled back; legacy evidence is internal-only; concurrent output modification is detected only by later verify-replay.

## 5. Phase 4.1 audit remediation addendum

The historical P4-8 validation above preceded the independent Phase 4 audit (`docs/audits/phase4-independent-audit.md`) and its overstated orphan/resource-bounds coverage claims. Phase 4.1 remediation supersedes those claims:

- **P4.1.1 (AUDIT4-001/002):** `reconstruct`, `replay` and `verify-replay` now enforce shared read-only validation of all five child tables for orphan rows and of ingestion metadata (canonical dataset path, limits/config fingerprint, deterministic ingestion ID), returning `EVIDENCE_METADATA_INCONSISTENT` (14) with no output; `tests/phase4_1_integrity.rs` (4 tests) covers API/CLI behavior including migrated legacy non-upgrade. No schema migration.
- **P4.1.2 (AUDIT4-003/004):** parsed/CLI manifest input is hard-capped at `MAX_MANIFEST_BYTES` = 65,536 bytes with bounded regular-file reads; `verify-replay --output` requires a regular file; `validate_schema_structure` enforces exact tables/indexes/autoindexes and normalized DDL equality, rejecting extra objects/altered DDL; `tests/phase4_1_hardening.rs` (3 tests) covers bounds, whitespace, non-regular paths and schema tampering.
- **P4.1.3 (AUDIT4-005/006):** documentation/AGENTS consistency corrected (orphan validation, create-new temp semantics, read-only symlink scope, test counts/claims) and reproducible benchmark runner `scripts/benchmark_phase4.py` plus raw JSON results `docs/phase4/benchmark-results.json` committed with actual measurements in [p4-1-3-report.md](p4-1-3-report.md). Historical P4-8 benchmark numbers above remain single-run local historical measurements and were not rewritten.
- **Current validation after remediation:** 243 tests locally (63 library unit, 11 CLI ingest, 6 CLI reconstruct, 9 CLI replay, 10 CLI store, 20 CLI validate, 9 CLI verify-replay, 8 hashing API, 22 ingest API, 4 Phase 4 hardening, 4 Phase 4.1 integrity, 3 Phase 4.1 hardening, 4 reconstruct API, 5 replay API, 10 replay manifest, 23 store API, 32 validation API), with fmt/clippy/release build gates and dedicated audit/re-audit reports. No SQLite schema migration/dependency/unsafe changes.
