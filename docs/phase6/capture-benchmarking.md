# Phase 6.1 — Reproducible Capture Comparison Benchmarks

## Commands

```bash
cargo build --release --locked
cargo build --release --locked --example capture_bundle_seal
python3 scripts/benchmark_phase6.py --output docs/phase6/benchmark-results.json
```

`/usr/bin/time` is required. The runner refuses an existing `--work-dir` and otherwise creates/removes its own unique temporary directory outside the repository. Default repetitions are 3; override with `--reps N`. Raw machine-readable results are in [benchmark-results.json](benchmark-results.json).

## Environment and method

- **Date UTC:** 2026-12-17T09:55:53Z; **git HEAD at run:** `73f01e2b88693072fee9568a8be6080c0c373a2a` with the uncommitted Phase 6.1 implementation (`git_dirty: true`). `binary_sha256: 3af2d52a6674b8f2a984cf02df97616e35732f957ffffad009c147e1ec345f07` and `seal_helper_sha256: f7dd0d9538696b0ce8a5e717ba150a2350cdd9c38d50b8c773ed93a13e115ee3` pin the measured release build; docs-only commits after the run do not change that binary.
- **Platform:** Linux 6.8.0-155-generic x86_64 (glibc 2.39), AMD Ryzen 5 PRO 5675U with Radeon Graphics (12 CPUs reported), 31,617,712 KiB RAM; `rustc 1.91.1 (ed61e7d7e 2025-11-07)`, `cargo 1.91.1 (ea2d97820 2025-10-10)`; release profile.
- **Measured window:** one `/usr/bin/time -f '%e %U %S %M'` invocation per operation (`capture validate` and `capture compare`) with stdout captured to measure report bytes and SHA-256. Dataset generation, store init/ingest, bundle sealing and temp cleanup are **excluded**.
- **Repetitions:** 3; medians/min/max/report are recorded; all repeated reports had one unique SHA-256 (`deterministic_output: true`).
- **Workloads:** deterministic synthetic two-stage JSONL with explicit one-to-one links; base contract has 7 relations (`preserve`, `rename`, `remove`, `add`, `type_convert`, `timestamp_normalize`, `truncate`); the many-declarations workload adds 64 `preserve` fields (71 rules). Data is generated outside the repository and removed after the run.

## Results (median wall time; median peak RSS; report JSON bytes)

| Workload | Stage records each | Links | Rules | Bundle bytes | Compare median | Min–max | Compare RSS | Report bytes | Linked pairs/s median | Validate median / RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `small_two_stage` | 100 | 100 | 7 | 6,541 | 0.0075 s | 0.0074–0.0076 | 8,320 KiB | 241,268 | 13,364 | 0.0053 s / 7,808 KiB |
| `medium_two_stage` | 2,000 | 2,000 | 7 | 123,541 | 0.0538 s | 0.0533–0.0541 | 10,668 KiB | 519,288 | 37,170 | 0.0220 s / 9,488 KiB |
| `large_two_stage` | 10,000 | 10,000 | 7 | 627,541 | 0.2678 s | 0.2664–0.2688 | 24,060 KiB | 519,300 | 37,346 | 0.1004 s / 23,964 KiB |
| `high_unmatched_ratio` | 2,000 | 100 | 7 | 6,541 | 0.0255 s | 0.0253–0.0257 | 10,240 KiB | 492,879 | 3,917 *(of 100 linked; ~157k records/s including unlinked verification)* | 0.0179 s / 9,216 KiB |
| `large_link_table` | 25,000 | 25,000 | 7 | 1,617,541 | 0.6707 s | 0.6691–0.6736 | 49,920 KiB | 519,304 | 37,274 | 0.2497 s / 50,176 KiB |
| `many_semantic_declarations` | 1,000 | 1,000 | 71 | 64,361 | 0.1872 s | 0.1818–0.1880 | 12,800 KiB | 522,790 | 5,343 | 0.0690 s / 11,648 KiB |

Stage input sizes: small 9,560 B; medium 203,560 B; large 1,035,560 B; high-unmatched 203,560 B; large-link 2,655,560 B; many-declarations 1,167,560 B per stage. Full samples, SHA-256 hashes, environment and workload metadata are in [benchmark-results.json](benchmark-results.json).

## Observations

- Clean closed SQLite stores are read through immutable read-only mode; benchmark directory snapshots confirmed no `-wal`/`-shm` sidecars created.
- Compare time scales roughly with verified evidence + explicit links + rule evaluations + indexed structural coverage; 25k links with 7 rules runs in 0.67 s on this laptop. The 71-rule workload is slower per link because every rule is evaluated on every unambiguous pair.
- Report size is dominated by the bounded detail vectors (500 findings + 500 record details) and is capped at 4 MiB; aggregate counts are unaffected by truncation. Small/medium/large report sizes are nearly constant once the cap fills.
- Peak RSS grows with link/record metadata (about 50 MiB for 25k explicit links with one record payload held at a time), consistent with O(links + rules) metadata—not full-stream buffering.

## Limitations

Single local machine; no CPU pinning, filesystem cache control or warmup; `/usr/bin/time` wall resolution is coarse (Python `perf_counter` wall is also reported per sample); RSS includes process startup/SQLite library overhead; synthetic JSON small fields do not represent maximum 1 MiB records or 100,000-link worst cases. Observations are local measurements, not production stress guarantees or SLOs.
