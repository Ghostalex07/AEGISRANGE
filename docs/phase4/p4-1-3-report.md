# P4.1.3 — Documentation Consistency and Reproducible Benchmarks Report

**Status:** completed. Addresses AUDIT4-005 (documentation/AGENTS inconsistencies and overstated claims) and AUDIT4-006 (uncommitted benchmark generator/raw results).

## 1. Documentation/claim corrections (AUDIT4-005)

- `docs/phase4/storage-and-migration.md`: reconciled orphan/schema/metadata validation wording with actual Phase 4.1 behavior (shared read-only validation of five orphan tables, ingestion metadata and exact schema objects/DDL; no schema change/migration); corrected `open_read_only_connection` naming; qualified create-new sibling temp semantics; documented manifest size cap/regular-file inputs; corrected publish sequencing.
- `docs/phase4/reconstruction-contract.md`, `architecture.md`, `report.md`: qualified temp creation as `OpenOptions::create_new` (`O_CREAT|O_EXCL` at a new hidden leaf; no explicit `O_NOFOLLOW`, new leaf cannot be a pre-existing symlink), distinguished publication targets (never overwritten/followed) from read-only inputs (may follow symlinks where applicable and never mutated), and reflected strict manifest bound/schema validation.
- `docs/phase4/replay-contract.md`, `implementation-plan.md`, `research.md`, `fixtures/phase4/README.md`: removed stale "implementation deferred"/"proposed"/"golden vectors absent" wording; linked actual implementation, benchmark tooling/results and re-audit state.
- `docs/phase4/security-review.md`: updated status/scope, manifest regular-file/size bound and non-regular input handling, accurate stdout+manifest exit behavior (broken pipe 26; non-pipe I/O 3), and resource-bounds wording.
- `README.md` / `README.es.md`: updated status and test count/breakdown to 243 with Phase 4.1 hardening suites, linked remediation reports and reproducible benchmarks, completed Spanish current-status table parity (Phase 4 complete, 5+ not started, 243 tests), and scoped the publication symlink/overwrite statement to publication targets while noting read-only inputs may follow symlinks and are never mutated.
- `AGENTS.md`: refreshed stack/commands/conventions for Phase 4/4.1 modules, commands, docs, exit codes 22–26, hash domains, bounded manifest/schema validation, publication protocol, test/report references, and accurate linear `main` history guidance; retained no-commit-unless-asked rule and prohibited unapproved detection/fault/derived/history features.
- `docs/phase4/test-matrix.md`, `p4-8-report.md`, `docs/README.md`, `docs/decisions/0021-reconstruction-and-deterministic-replay.md`: updated status/coverage claims to 243 tests with P4.1 orphan/metadata/schema/manifest hardening suites, added Phase 4.1 remediation addendum to historical P4-8 report (preserving its original measurements/report), added docs index entries and ADR evidence references.
- Original `docs/audits/phase4-independent-audit.md` findings remain preserved; resolution statuses are recorded in the Phase 4.1 remediation/re-audit reports.

## 2. Reproducible benchmark tooling/results (AUDIT4-006)

- Added `scripts/benchmark_phase4.py` (Python standard library only; no production dependency): deterministically generates seven workloads in a temporary work directory, runs the release binary via `/usr/bin/time -f '%e %U %S %M'` for each operation, verifies replay/reconstruct bytes byte-for-byte and canonical manifest format, runs `verify-replay --output` asserting `verified:true`, and writes JSON with environment metadata, binary SHA-256, workloads, measurements, manifest hashes/IDs/counts.
- Ran the committed tool against the release binary built from the current code and committed raw results at `docs/phase4/benchmark-results.json`.
- **Environment recorded in results:** Linux 6.8.0-155-generic x86_64 (glibc 2.39), `AMD Ryzen 5 PRO 5675U with Radeon Graphics`, 12 online CPUs in affinity, `rustc 1.91.1 (ed61e7d7e 2025-11-07)`, release binary `target/release/aegis` SHA-256 `607e9159ae399db978f99e697652ddb599ad7d0b03d41ad7ab6c6ae3178e052b`, git HEAD at regeneration `cd4ed3381e8768806636a0430d0ad51c0665d411` (production code unchanged from P4.1.2 `80a922f`; P4.1.3/4.1.4 changes are tests/tooling/docs only). Raw results were regenerated with the committed script version during P4.1.4 so every measurement object contains both `wall_s` (perf_counter) and `time_utility_wall_s` plus `/usr/bin/time` user/sys/maxrss.
- **Reproduce:** `cargo build --release --locked && python3 scripts/benchmark_phase4.py --output docs/phase4/benchmark-results.json` (requires `/usr/bin/time`; datasets/stores are temporary and not committed).
- Measurements are single-run local observations; wall times use Python `perf_counter` around the single child process plus raw `/usr/bin/time` output in JSON, RSS is max resident KB reported by `/usr/bin/time`.

### Measured results (current committed script/raw results, single run)

| Workload | Input bytes | Records / empty | Ingest s / KB | Replay+manifest s / KB | Reconstruct s / KB | Verify-replay s / KB |
|---|---:|---:|---:|---:|---:|---:|
| empty | 0 | 0 / 0 | 0.0174 / 6784 | 0.0152 / 6912 | 0.0100 / 6528 | 0.0050 / 6912 |
| one_record | 8 | 1 / 0 | 0.0147 / 7168 | 0.0126 / 6784 | 0.0087 / 6784 | 0.0053 / 6656 |
| 1000_records | 15,890 | 1000 / 0 | 0.0423 / 7296 | 0.0173 / 7168 | 0.0132 / 7040 | 0.0109 / 6912 |
| 100000_records | 1,788,890 | 100000 / 0 | 2.6654 / 8960 | 0.6261 / 8704 | 0.5888 / 8832 | 0.7714 / 8576 |
| max_record_1MiB | 1,048,001 | 1 / 0 | 0.0285 / 12160 | 0.0238 / 12768 | 0.0194 / 12672 | 0.0211 / 12928 |
| crlf_heavy_1000 | 7,922 | 666 / 334 | 0.0374 / 7424 | 0.0164 / 6912 | 0.0128 / 7040 | 0.0092 / 6912 |
| legacy_1000 | 15,890 | 1000 / 0 | 0.0433 / 7552 | migrate 0.00 / 6784; replay 0.0199 / 6912 | 0.0141 / 6912 | 0.0108 / 6912 |

Manifest hashes/IDs and source/output hashes for each workload, plus all raw fields (`wall_s`, `/usr/bin/time` wall/user/sys/maxrss), are recorded in `docs/phase4/benchmark-results.json`. Example deterministic values: empty manifest `blake3:96817620763d8c354855cbe62b43758e2a0c1da0c303ba002cbe44f455957b83` / `rep_4209333ec0bc82b014f0a865cf179a68`; legacy manifest `blake3:702a263f144c0e596037e071f66390a3730427e81aaa68c041b77d1afe3fe6ee` / `rep_a0b8e8130de2e55ecb56cdc3279bc06c` with `legacy_migrated_internal_only` and null source fields.

## 3. Validation

- `cargo fmt --all -- --check`
- `cargo clippy --locked --all-targets --all-features -- -D warnings`
- `cargo test --locked` (243 tests)
- `cargo build --release --locked`
- `git diff --check`

No production code, SQLite schema/migration, dependencies or unsafe code changed in P4.1.3; historical P4-8 measurements remain preserved in `p4-8-report.md`.
