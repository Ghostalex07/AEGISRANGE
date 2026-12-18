#!/usr/bin/env python3
"""Reproducible Phase 6.4 trusted vs bubblewrap-isolated benchmark.

Uses the same synthetic workloads, pinned Zircolite v4.11.0 executable, rules
and release binary as the Phase 6.3 benchmark. Each workload is measured in
both trusted and isolated modes with `/usr/bin/time -f '%e %U %S %M'`, recording
wall/user/system time, peak RSS, per-stage latency and semantic equality.

The backend and isolation utilities are external operator-supplied tools. This
script never downloads anything and refuses an existing --work-dir.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import platform
import shutil
import sys
import tempfile
from pathlib import Path

import benchmark_phase6_3 as base


def load_semantics(path: Path) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"))
    keys = (
        "status",
        "backend_name",
        "backend_version",
        "backend_config_hash",
        "backend_executable_hash",
        "backend_scan_status",
        "backend_exit_code",
        "experiment_id",
        "experiment_hash",
        "pipeline_bundle_id",
        "pipeline_bundle_hash",
        "ruleset_hash",
        "stage_id",
        "ingestion_id",
        "input_evidence_hash",
        "verification_level",
        "input_projection_hash",
        "input_projection_bytes",
        "record_count",
        "empty_line_count",
        "backend_reported_events",
        "matched_rule_count",
        "total_matches",
        "rule_error_count",
        "rules",
    )
    return {key: data[key] for key in keys}


def measure(workload: dict, reps: int) -> dict:
    case = Path(workload.pop("_case"))
    experiment = workload.pop("_experiment")
    stage_names = workload.pop("_stages")
    mode_operations = {}
    semantic_cache = {}
    for mode in ("trusted", "isolated"):
        run_total_samples = []
        compare_samples = []
        per_stage = {stage: [] for stage in stage_names}
        semantic_by_rep = []
        for rep in range(reps):
            outcomes = []
            stage_samples = []
            for stage in stage_names:
                outcome = case / f"{mode}-outcome-{rep}-{stage}.json"
                sample = base.run_timed(
                    [
                        str(base.BINARY),
                        "detection",
                        "run",
                        experiment,
                        "--stage",
                        stage,
                        "--backend",
                        str(base.BACKEND),
                        "--outcome",
                        str(outcome),
                        "--isolation",
                        mode,
                        "--timeout-seconds",
                        "120",
                        "--format",
                        "json",
                    ],
                    case,
                )
                per_stage[stage].append(sample)
                stage_samples.append(sample)
                outcomes.append((stage, outcome))
            semantic_by_rep.append(
                {stage: load_semantics(path) for stage, path in outcomes}
            )
            run_total_samples.append(
                {
                    "exit_code": 0,
                    "wall_s": sum(s["wall_s"] for s in stage_samples),
                    "user_s": sum(s["user_s"] for s in stage_samples),
                    "system_s": sum(s["system_s"] for s in stage_samples),
                    "max_rss_kb": max(s["max_rss_kb"] for s in stage_samples),
                    "wall_external_s": sum(s["wall_external_s"] for s in stage_samples),
                    "stdout_sha256": "",
                }
            )
            command = [
                str(base.BINARY),
                "detection",
                "compare",
                experiment,
                "--format",
                "json",
            ]
            for stage, outcome in outcomes:
                command += ["--outcome", f"{stage}={outcome}"]
            compare_samples.append(base.run_timed(command, case))
        semantic_cache[mode] = semantic_by_rep
        mode_operations[mode] = {
            "run_total": {
                **base.summarize(run_total_samples),
                "samples": run_total_samples,
            },
            "compare": {
                **base.summarize(compare_samples),
                "samples": compare_samples,
            },
            "stage_runs": {
                stage: {
                    **base.summarize(per_stage[stage]),
                    "samples": per_stage[stage],
                }
                for stage in stage_names
            },
            "compare_deterministic": (
                len({s["stdout_sha256"] for s in compare_samples}) == 1
            ),
            "semantic_deterministic": all(
                entry == semantic_by_rep[0] for entry in semantic_by_rep
            ),
        }
    trusted = mode_operations["trusted"]
    isolated = mode_operations["isolated"]
    trusted_wall = trusted["run_total"]["wall_s"]["median"]
    isolated_wall = isolated["run_total"]["wall_s"]["median"]
    trusted_compare = trusted["compare"]["wall_s"]["median"]
    isolated_compare = isolated["compare"]["wall_s"]["median"]
    workload["modes"] = mode_operations
    workload["cross_mode_semantics_equal"] = (
        semantic_cache["trusted"][0] == semantic_cache["isolated"][0]
    )
    workload["isolation_overhead"] = {
        "run_total_wall_delta_s": round(isolated_wall - trusted_wall, 6),
        "run_total_wall_ratio": (
            round(isolated_wall / trusted_wall, 4) if trusted_wall else None
        ),
        "compare_wall_delta_s": round(isolated_compare - trusted_compare, 6),
        "run_total_max_rss_kb_delta": (
            isolated["run_total"]["max_rss_kb"]["median"]
            - trusted["run_total"]["max_rss_kb"]["median"]
        ),
    }
    return workload


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/aegis"))
    parser.add_argument(
        "--seal-pipeline",
        type=Path,
        default=Path("target/release/examples/capture_pipeline_bundle_seal"),
    )
    parser.add_argument(
        "--seal-experiment",
        type=Path,
        default=Path("target/release/examples/detection_experiment_seal"),
    )
    parser.add_argument(
        "--backend", type=Path, required=True, help="Pinned Zircolite executable"
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=Path("docs/phase6/isolation-benchmark-results.json"),
    )
    parser.add_argument(
        "--force", action="store_true", help="overwrite existing output file"
    )
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--work-dir", type=Path, default=None)
    args = parser.parse_args(argv)
    if args.output.exists() and not args.force:
        print(
            "refusing existing --output path (use --force to overwrite)",
            file=sys.stderr,
        )
        return 2
    if args.reps < 1:
        print("--reps must be >= 1", file=sys.stderr)
        return 2
    base.BINARY = args.binary.resolve()
    base.BACKEND = args.backend.resolve()
    base.SEAL_PIPELINE = args.seal_pipeline.resolve()
    base.SEAL_EXPERIMENT = args.seal_experiment.resolve()
    base.DEFAULT_RULES = Path("fixtures/phase6_3/rules.yml").resolve()
    for label, path in [
        ("binary", base.BINARY),
        ("pipeline seal", base.SEAL_PIPELINE),
        ("experiment seal", base.SEAL_EXPERIMENT),
        ("backend", base.BACKEND),
        ("rules", base.DEFAULT_RULES),
    ]:
        if not path.is_file():
            print(f"missing {label}: {path}", file=sys.stderr)
            return 1
    if args.work_dir is not None and args.work_dir.exists():
        print("refusing existing --work-dir path", file=sys.stderr)
        return 2
    if args.work_dir is not None:
        work = args.work_dir
        work.mkdir(parents=True)
    else:
        work = Path(tempfile.mkdtemp(prefix="aegis-phase6-4-bench-"))
    try:
        specs = [
            (
                "small_three_stage",
                {
                    "stages": 3,
                    "records": 20,
                    "description": "3 stages, 20 records/stage, 5 rules",
                },
            ),
            (
                "medium_three_stage",
                {
                    "stages": 3,
                    "records": 200,
                    "description": "3 stages, 200 records/stage, 5 rules",
                },
            ),
            (
                "larger_three_stage",
                {
                    "stages": 3,
                    "records": 1000,
                    "description": "3 stages, 1,000 records/stage, 5 rules",
                },
            ),
            (
                "many_rules_three_stage",
                {
                    "stages": 3,
                    "records": 200,
                    "rules_text": base.make_many_rules(40),
                    "description": "3 stages, 200 records/stage, 40 rules",
                },
            ),
            (
                "four_stage",
                {
                    "stages": 4,
                    "records": 200,
                    "description": "4 stages (3 boundaries), 200 records/stage, 5 rules",
                },
            ),
        ]
        workloads = []
        for name, options in specs:
            workload = base.build_workload(work, name, options)
            workloads.append(measure(workload, args.reps))
        version = base.run_text([str(base.BACKEND), "--version"])
        version_line = next(
            (line.strip() for line in version.splitlines() if "v4.11.0" in line),
            "unknown",
        )
        bwrap_version = base.run_text(["/usr/bin/bwrap", "--version"])
        prlimit_version = base.run_text(["/usr/bin/prlimit", "--version"])
        results = {
            "schema": "aegis.phase6.isolation-benchmark.v1",
            "date_utc": datetime.datetime.now(datetime.timezone.utc).strftime(
                "%Y-%m-%dT%H:%M:%SZ"
            ),
            "method": {
                "binary": "target/release/aegis",
                "seal_helpers": [
                    "target/release/examples/capture_pipeline_bundle_seal",
                    "target/release/examples/detection_experiment_seal",
                ],
                "backend": "Zircolite v4.11.0 (operator-supplied external release)",
                "isolation": "Bubblewrap 0.9.0 + util-linux prlimit 2.39.3 (isolated mode)",
                "repetitions": args.reps,
                "timer": "/usr/bin/time -f '%e %U %S %M'",
                "measured_window": "release CLI detection run (all stages summed per repetition) and detection compare processes; dataset generation/ingestion/sealing excluded; temporary workspace creation and cleanup are included in each run wall time",
                "startup_overhead": "external Zircolite startup and Bubblewrap/prlimit setup are included in run_total; no separate micro-timing",
                "temporary_storage": "private per-run sandbox workspace is removed before the CLI returns; peak temp bytes were not directly instrumented",
                "warmup": "none",
                "pin_cpu": False,
            },
            "environment": {
                "platform": platform.platform(),
                "machine": platform.machine(),
                "cpu_count": os.cpu_count(),
                "rustc": base.run_text(["rustc", "--version"]),
                "cargo": base.run_text(["cargo", "--version"]),
                "binary_sha256": base.sha256_file(base.BINARY),
                "backend_version_line": version_line,
                "backend_sha256": base.sha256_file(base.BACKEND),
                "bwrap_version": bwrap_version,
                "prlimit_version": prlimit_version,
                "git_head": base.run_text(["git", "rev-parse", "HEAD"]),
                "git_dirty": bool(base.run_text(["git", "status", "--porcelain"])),
            },
            "commands": [
                "cargo build --release --locked --bins --example capture_pipeline_bundle_seal --example detection_experiment_seal",
                "python3 scripts/benchmark_phase6_4.py --backend /path/to/Zircolite --output docs/phase6/isolation-benchmark-results.json",
            ],
            "workloads": workloads,
            "limitations": [
                "single local machine, no CPU pinning/cache control/warmup",
                "external Zircolite process startup dominates small workloads",
                "setup/ingestion/bundle sealing and outcome garbage collection excluded; per-run temporary workspace creation/cleanup included in wall time but peak temp disk not measured",
                "isolation overhead is measured as wall/RSS difference between isolated and trusted runs of the same dataset/rules/backend on the same host",
                "intended profile limits were unchanged between modes and benchmark runs; no limit was raised for performance",
                "local observations only, not production throughput or latency guarantees",
            ],
        }
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {args.output} ({len(workloads)} workloads, {args.reps} reps)")
        return 0
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
