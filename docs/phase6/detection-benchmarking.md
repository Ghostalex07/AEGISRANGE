# Phase 6.3 — Detection Impact Benchmarking

**Status:** Measured local observations (2026-12-18). Not a production throughput or SLO guarantee. Raw results: [`detection-benchmark-results.json`](detection-benchmark-results.json).

## 1. Method

- Runner: [`scripts/benchmark_phase6_3.py`](../../scripts/benchmark_phase6_3.py).
- Real backend required: Zircolite v4.11.0 standalone Linux x64 (path supplied with `--backend`); no fake backend in benchmark results. Archive SHA-256 verified before use (`461ff87d...`; backend executable BLAKE3 hash recorded in raw JSON).
- Synthetic JSONL stages and five native Sigma rules generated deterministically outside the repository in a temporary working directory; setup/ingestion/sealing/cleanup excluded from measured windows.
- Per workload and operation: **3 repetitions**, `/usr/bin/time -f '%e %U %S %M'`, median/min/max/spread recorded, plus deterministic comparison output check. Real backend timings are noisy across repetitions; raw samples and spreads are in the JSON.
- Operations:
  - `validate`: `aegis detection validate <experiment> --format json` (strict contract/pipeline/ruleset validation; no backend execution).
  - `run_total`: sum of the per-stage `aegis detection run ...` calls using the real Zircolite backend; `stage_runs` contains per-stage measurements.
  - `compare`: `aegis detection compare <experiment> --outcome ... --format json` (re-verifies bindings/projections and re-runs Phase 6.2 diagnosis read-only).
- Environment recorded in raw JSON: Linux x86_64, AMD Ryzen 5 PRO 5675U (12 visible CPUs), ~31.6 GiB RAM, rustc/cargo 1.91.1; release binary and backend executable hashes pin the measured build; bench run on uncommitted Phase 6.3 tree (`git_dirty: true`, head `8af99a7...`). No CPU pinning/cache control/warmup; RSS is process peak for each invocation; backend subprocess is included in `run` measurements.

## 2. Workloads and medians

| Workload | Stages / records per stage / rules | validate wall s / RSS KiB | run_total wall s / RSS KiB | compare wall s / RSS KiB |
|---|---:|---:|---:|---:|
| small_three_stage | 3 / 20 / 5 | 0.00 / 8,448 | 2.59 / 69,392 | 0.01 / 8,320 |
| medium_three_stage | 3 / 200 / 5 | 0.01 / 8,576 | 3.72 / 69,552 | 0.05 / 9,600 |
| larger_three_stage | 3 / 1,000 / 5 | 0.03 / 11,008 | 3.42 / 69,624 | 0.21 / 11,800 |
| many_rules_three_stage | 3 / 200 / 40 | 0.01 / 8,576 | 3.43 / 69,376 | 0.05 / 9,472 |
| four_stage | 4 / 200 / 5 | 0.01 / 8,832 | 4.46 / 69,512 | 0.07 / 9,856 |

Binary SHA-256: `aef07ab81cfe4420b61e8faf38352dec76fe64e2550d73cf85b39c50879b6535`; Zircolite executable BLAKE3: `a3fcac6849f4a54a3a74c0ac33a6bf050d4b61de687ef775195510167336b768`; generated UTC `2026-12-18T10:44:42Z`.

## 3. Observations and bottlenecks

- The external Zircolite backend dominates `run_total` (~2.59–4.46 s total for 3–4 stages, including Python startup and per-scan setup; peak child-process RSS ~69 MiB). AEGISRANGE's own validation/compare overhead is small by comparison (~0.00–0.03 s validate and 0.01–0.21 s compare depending on record count).
- Larger rule set (40 rules) increased backend time modestly in this fixture; larger record count (1,000 records/stage) increased compare to ~0.21 s and validate to ~0.03 s.
- Per-stage execution invokes Zircolite separately; no cross-stage daemon/caching is introduced. Optimizing AEGISRANGE's own parsing/comparison would not materially change total runtime while Zircolite startup dominates.
- No unsupported-failure speed extrapolation, production scale, network sandbox or multi-worker throughput claim is made. Results are local observations on the pinned version/fixture only.

## 4. Limitations

Single local environment; no CPU pinning/cache control/warmup; setup/ingestion/bundle/experiment sealing excluded; backend subprocess timing variation is real; raw samples must be consulted; release binary hash pins measured uncommitted tree; no benchmark of partial/error paths; no formal statistical significance claim.
