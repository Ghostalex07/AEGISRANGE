# Trusted versus Isolated Backend Benchmarking

Phase 6.4 measures the security overhead of Bubblewrap isolation against trusted execution using the same pinned Zircolite v4.11.0 executable, release `aegis` binary, synthetic datasets and ruleset on the same host.

## Method

- Runner: `scripts/benchmark_phase6_4.py` (imports shared workload/timing helpers from `scripts/benchmark_phase6_3.py`).
- Raw results: `docs/phase6/isolation-benchmark-results.json`.
- Prerequisites: release build (`cargo build --release --locked --bins --example capture_pipeline_bundle_seal --example detection_experiment_seal`), optional `/usr/bin/bwrap`, `/usr/bin/prlimit`, and an operator-supplied Zircolite v4.11.0 executable.
- Command:

```sh
python3 scripts/benchmark_phase6_4.py \
  --backend /path/to/Zircolite \
  --output docs/phase6/isolation-benchmark-results.json
```

- Workloads: small_three_stage (3 stages, 20 records/stage, 5 rules), medium_three_stage (3, 200, 5), larger_three_stage (3, 1,000, 5), many_rules_three_stage (3, 200, 40 rules), four_stage (4, 200, 5). Each workload runs trusted and isolated modes for 3 repetitions.
- Measured per run: `/usr/bin/time -f '%e %U %S %M'` wall/user/system seconds and peak RSS KiB for each stage run and for comparison; run totals sum per-stage processes; semantic fields are compared across modes and repetitions. Setup/ingestion/sealing is excluded; per-run private workspace creation and cleanup are included in each run wall time; peak transient temp disk was not directly instrumented.
- No CPU pinning/cache control/warmup; single local machine; local observations, not production throughput or latency guarantees. Limits are the documented defaults in both modes; no limit is raised to improve benchmark numbers.

## Reporting

The script records environment (binary SHA-256, backend SHA-256, Rust/cargo, bwrap/prlimit versions, git HEAD/dirty), commands, workload metadata, per-mode medians/min/max/spread, cross-mode semantic equality and overhead deltas. Results and interpretation are referenced in [phase6-6-report.md](phase6-6-report.md).


## Results

Raw results are committed in [isolation-benchmark-results.json](isolation-benchmark-results.json) (`2026-12-18T11:24:47Z`). The run used release binary SHA-256 `4ba0e27f6db75b63490d1882044dd3f04e30e58818624790ed9d1f9ea219f85b`, Zircolite v4.11.0 executable SHA-256 `a3fcac6849f4a54a3a74c0ac33a6bf050d4b61de687ef775195510167336b768`, Bubblewrap 0.9.0 and util-linux 2.39.3. All five workloads reported semantic equality between trusted and isolated modes and deterministic semantic/compare results.

| Workload | Trusted run total wall s / RSS KiB | Isolated run total wall s / RSS KiB | Trusted compare s | Isolated compare s | Wall delta s | Ratio |
|---|---:|---:|---:|---:|---:|---:|
| small_three_stage (3 stages, 20 records, 5 rules) | 2.45 / 69,680 | 2.54 / 18,448 | 0.01 | 0.01 | +0.09 | 1.0367 |
| medium_three_stage (3 stages, 200 records, 5 rules) | 2.40 / 69,736 | 2.60 / 18,816 | 0.04 | 0.04 | +0.20 | 1.0833 |
| larger_three_stage (3 stages, 1,000 records, 5 rules) | 2.54 / 69,964 | 2.78 / 20,004 | 0.16 | 0.16 | +0.24 | 1.0945 |
| many_rules_three_stage (3 stages, 200 records, 40 rules) | 2.40 / 69,820 | 2.95 / 18,612 | 0.03 | 0.04 | +0.55 | 1.2292 |
| four_stage (4 stages, 200 records, 5 rules) | 3.48 / 69,680 | 3.52 / 18,868 | 0.05 | 0.05 | +0.04 | 1.0115 |

External Zircolite startup dominates the measured wall time. Isolation overhead was usually 0.04–0.55 s (about 1.2–22.9%) for these tiny workloads; compare stayed <=0.16 s. Observed outer-process peak RSS was about 18–20 MiB in isolated runs and about 70 MiB in trusted runs, but this is an observation of the measured process entry rather than a separately instrumented process-tree memory claim. No resource limit was raised for benchmarking; the tested profile limits remained at defaults. Raw JSON contains per-repetition samples and all cross-mode equality/determinism fields.
