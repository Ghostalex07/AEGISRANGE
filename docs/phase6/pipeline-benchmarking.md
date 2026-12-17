# Phase 6.2 — Multi-Stage Pipeline Benchmark Methodology and Results

**Status:** Local release benchmark recorded 2026-12-17. Raw results: [pipeline-benchmark-results.json](pipeline-benchmark-results.json). Reproducible runner: [`scripts/benchmark_phase6_pipeline.py`](../../scripts/benchmark_phase6_pipeline.py); v2 bundle seal example: [`examples/capture_pipeline_bundle_seal.rs`](../../examples/capture_pipeline_bundle_seal.rs). These are local observations, not production stress guarantees or internal profiler measurements.

## 1. Method

```bash
cargo build --release --locked
cargo build --release --locked --example capture_pipeline_bundle_seal
python3 scripts/benchmark_phase6_pipeline.py --output docs/phase6/pipeline-benchmark-results.json
```

- Synthetic JSONL datasets (3–8 stages, 100–10,000 records/stage) are generated deterministically **outside the repository**, ingested into temporary SQLite stores, and sealed into v2 bundles by the release example. Setup/ingestion/sealing/cleanup are excluded from measured windows.
- Each workload measures two separate release CLI invocations with `/usr/bin/time -f '%e %U %S %M'`, **3 repetitions**, reporting median/min/max/spread and raw samples: `capture validate` covers strict bundle/path parsing, read-only evidence verification and link validation; `capture diagnose` covers all of that plus boundary contract evaluation, correspondence/restoration graph analysis and report construction. `derived_diagnosis_overhead_s_median` is `diagnose - validate` median (not an internal profiler split).
- Output determinism is checked by byte-comparing stdout SHA-256 across repetitions. Environment, Rust/Cargo versions, binary SHA-256 and git state are recorded in the JSON. No CPU pinning, cache control or warmup was used.
- **Limitation:** internal phases (bundle parse vs SQLite open/verification, correspondence indexing vs semantic evaluation vs report serialization) are not individually instrumented; the validate/diagnose difference is the practical separation provided by existing public operations. A final rerun after code/audit stabilization pins the final release binary hash.

## 2. Environment

Linux 6.8.0-155-generic x86_64 (glibc 2.39), AMD Ryzen 5 PRO 5675U with Radeon Graphics, 12 visible CPUs, 31,617,712 KiB total memory; `rustc 1.91.1`, `cargo 1.91.1`. Binary SHA-256 and exact timestamp are in the raw JSON (`git_dirty` was true during benchmark because Phase 6.2 changes were uncommitted; `binary_sha256` pins the measured build).

## 3. Workloads and measured medians

| Workload | Stages | Records/stage | Links | Rules | Validate median | Diagnose median | Derived diagnose overhead | Diagnose median RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| small_three_stage | 3 | 100 | 200 | 12 | 0.00 s | 0.01 s | 0.01 s | 9,296 KiB |
| medium_three_stage | 3 | 2,000 | 4,000 | 12 | 0.05 s | 0.22 s | 0.17 s | 14,392 KiB |
| large_three_stage | 3 | 10,000 | 20,000 | 12 | 0.34 s | 0.83 s | 0.49 s | 40,672 KiB |
| high_unmatched_ratio | 3 | 2,000 | 200 | 12 | 0.02 s | 0.11 s | 0.09 s | 11,648 KiB |
| high_ambiguity_ratio | 3 | 2,000 | 4,000 (all ambiguous) | 12 | 0.04 s | 0.15 s | 0.11 s | 14,380 KiB |
| many_semantic_rules | 3 | 1,000 | 2,000 | 160 | 0.22 s | 1.06 s | 0.84 s | 15,232 KiB |
| four_stage_pipeline | 4 | 1,000 | 3,000 | 17 | 0.03 s | 0.10 s | 0.07 s | 12,756 KiB |
| eight_stage_pipeline | 8 | 1,000 | 7,000 | 37 | 0.07 s | 0.23 s | 0.16 s | 19,536 KiB |

All 3-repetition outputs were deterministic (`deterministic_output=true` for validate and diagnose on every workload). The exact run recorded `binary_sha256=ecd3309ece56c5fa13d9423c9f849033dbded46fd4f53c4b7efcd792ad5f1a90`, helper `seal_helper_sha256=b8d02e94f5101eb84eaf449c6c7cf8b2eb4cb94396eb973e5d8fa627d4877cc3`, and timestamp `2026-12-17T11:19:11Z`; the raw JSON is authoritative for this final audited build.

## 4. Observations and bottlenecks

- Runtime increases with records × boundaries and semantic rule count; the 10,000-record three-stage workload (20,000 links, 2 boundaries × 12 rules total) completes diagnosis in ~0.83 s median on this laptop.
- Many declarations (2 boundaries × 80 rules = 160 rules total over 1,000 records) is ~1.06 s median, showing contract evaluation dominates over pure 2,000-link unchanged comparison (~0.12 s medium workload), as expected.
- High ambiguity (2,000 links/boundary all ambiguous) is similar to medium three-stage (~0.09 s) because ambiguous links are skipped for contract/diff evaluation and lineage; report details remain bounded.
- Eight stages × 1,000 records (7,000 links) is ~0.23 s median and ~19.1 MiB median RSS (19,536 KiB); memory remains bounded by process/SQLite baseline, per-record metadata and bounded report details rather than total payload bytes. Validate RSS sometimes exceeds diagnose RSS due to independent process/allocator measurements and no warmup; raw samples are preserved.
- No quadratic path was observed within declared caps; restoration traversal is visit-capped, and coverage is computed once per boundary. No premature parallelism/caching was added.

## 5. Not claimed

No production throughput/SLO guarantee, no CPU-pinned statistical significance, no internal phase microbenchmark split, no dense/malformed/oversized stress claim beyond limit tests, and no comparison across machines. Setup/ingestion/sealing time is outside the measured window.
