#!/usr/bin/env python3
"""Reproducible Phase 6.3 detection-impact release benchmark.

Builds synthetic 3- and 4-stage linear pipelines outside the repository, seals
capture and detection experiment bundles with the release examples, runs
Zircolite v4.11.0 through `aegis detection run` per stage, and measures
`detection validate`, all-stage execution, and `detection compare` with
`/usr/bin/time -f '%e %U %S %M'`.

Zircolite is an external, operator-supplied pinned backend. This script never
downloads anything and refuses an existing --work-dir.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

DEFAULT_BINARY = Path("target/release/aegis")
DEFAULT_SEAL_PIPELINE = Path("target/release/examples/capture_pipeline_bundle_seal")
DEFAULT_SEAL_EXPERIMENT = Path("target/release/examples/detection_experiment_seal")
DEFAULT_RULES = Path("fixtures/phase6_3/rules.yml")
DEFAULT_OUTPUT = Path("docs/phase6/detection-benchmark-results.json")


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def run_text(command: list[str]) -> str:
    return subprocess.run(
        command, check=True, capture_output=True, text=True, timeout=120
    ).stdout.strip()


def run_timed(command: list[str], cwd: Path, timeout: float = 180.0) -> dict:
    fd, time_name = tempfile.mkstemp(prefix="aegis-p63-time-", text=True)
    os.close(fd)
    time_path = Path(time_name)
    try:
        full = ["/usr/bin/time", "-f", "%e %U %S %M", "-o", str(time_path), *command]
        started = datetime.datetime.now(datetime.timezone.utc)
        result = subprocess.run(
            full, cwd=cwd, check=False, capture_output=True, timeout=timeout
        )
        elapsed = (
            datetime.datetime.now(datetime.timezone.utc) - started
        ).total_seconds()
        if result.returncode != 0:
            raise RuntimeError(
                f"command failed ({result.returncode}): {command!r}: "
                f"{result.stderr.decode('utf-8', 'replace')[:400]}"
            )
        fields = time_path.read_text(encoding="utf-8").strip().split()
        if len(fields) != 4:
            raise RuntimeError(f"unexpected time output: {fields!r}")
        return {
            "exit_code": result.returncode,
            "wall_s": float(fields[0]),
            "user_s": float(fields[1]),
            "system_s": float(fields[2]),
            "max_rss_kb": int(fields[3]),
            "wall_external_s": round(elapsed, 6),
            "stdout_sha256": hashlib.sha256(result.stdout).hexdigest(),
        }
    finally:
        time_path.unlink(missing_ok=True)


def summarize(samples: list[dict]) -> dict:
    out = {}
    for field in ("wall_s", "user_s", "system_s", "max_rss_kb", "wall_external_s"):
        values = [sample[field] for sample in samples]
        out[field] = {
            "median": statistics.median(values),
            "min": min(values),
            "max": max(values),
            "spread": max(values) - min(values),
        }
    return out


def make_events(count: int, stage: str) -> list[str]:
    rows = []
    for index in range(count):
        command = f"evil --run {index}" if index % 10 == 0 else f"benign {index}"
        user = (
            "root"
            if index % 20 == 1
            else ("bob" if index % 20 == 2 else f"user{index}")
        )
        action = "login_failure" if index % 10 == 5 else "process_start"
        row = {
            "Timestamp": f"2026-01-01T00:{index // 60 % 60:02d}:{index % 60:02d}Z",
            "Computer": "host1",
            "Channel": "Security",
            "EventID": 4688,
            "CommandLine": command,
            "action": action,
            "file_path": "/tmp/normal.txt",
        }
        if stage == "raw":
            row["User"] = user
        else:
            row["username"] = user
        if stage == "indexer":
            row["CommandLine"] = "evi" if command.startswith("evil") else command
        rows.append(json.dumps(row, separators=(",", ":")))
    return rows


def make_many_rules(count: int) -> str:
    docs = []
    for index in range(count):
        docs.append(
            f"""title: Synthetic Rule {index}
id: 00000000-0000-0000-0000-{index:012d}
status: experimental
description: Synthetic benchmark rule {index}
author: AEGISRANGE
date: 2026-12-18
logsource:
  product: linux
  category: process_creation
detection:
  selection:
    CommandLine|contains: absent-token-{index}
  condition: selection
falsepositives:
  - None
level: low
"""
        )
    return "\n---\n".join(docs)


def ingest_stage(
    binary: Path, root: Path, db: Path, name: str, lines: list[str]
) -> tuple[str, int]:
    dataset_root = root / name
    dataset_root.mkdir(parents=True, exist_ok=False)
    data_path = dataset_root / "data.jsonl"
    data_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    subprocess.run(
        [str(binary), "store", "init", str(db)], check=True, capture_output=True, timeout=120
    )
    out = json.loads(
        subprocess.run(
            [
                str(binary),
                "ingest",
                "--root",
                str(dataset_root),
                "--store",
                str(db),
                "--format",
                "json",
                "data.jsonl",
            ],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    )
    return out["ingestion_id"], data_path.stat().st_size


def build_workload(work: Path, name: str, options: dict) -> dict:
    case = work / name
    case.mkdir(parents=True, exist_ok=False)
    datasets = case / "datasets"
    datasets.mkdir()
    stage_count = options["stages"]
    count = options["records"]
    rules_text = options.get("rules_text")
    if rules_text is None:
        rules_text = DEFAULT_RULES.read_text(encoding="utf-8")
    rules_path = case / "rules.yml"
    rules_path.write_text(rules_text, encoding="utf-8")

    stage_names = [f"stage{i}" for i in range(stage_count)]
    stages_json = []
    input_bytes = []
    for index, stage_name in enumerate(stage_names):
        kind = "raw" if index == 0 else ("collector" if index == 1 else "indexer")
        lines = make_events(count, kind)
        db = case / f"{stage_name}.db"
        ingestion_id, size = ingest_stage(BINARY, datasets, db, stage_name, lines)
        input_bytes.append(size)
        stages_json.append(
            {
                "stage_id": stage_name,
                "store_path": db.name,
                "ingestion_id": ingestion_id,
            }
        )

    boundaries = []
    for boundary_index in range(stage_count - 1):
        links = [
            {
                "key": f"k{boundary_index}-{index}",
                "from_record": index,
                "to_record": index,
            }
            for index in range(count)
        ]
        boundaries.append(
            {
                "boundary_id": f"s{boundary_index}-to-s{boundary_index + 1}",
                "from_stage": stage_names[boundary_index],
                "to_stage": stage_names[boundary_index + 1],
                "links": links,
                "contract": {
                    "contract_version": "aegis.capture.contract/v1",
                    "rules": [],
                },
            }
        )
    pipeline_body = {
        "bundle_contract": "aegis.capture.bundle/v2",
        "bundle_id": "bnd_00000000000000000000000000000000",
        "pipeline_id": name.replace("_", "-"),
        "stages": stages_json,
        "boundaries": boundaries,
    }
    pipeline_body_path = case / "pipeline-body.json"
    pipeline_body_path.write_text(
        json.dumps(pipeline_body, separators=(",", ":")), encoding="utf-8"
    )
    pipeline_path = case / "pipeline.json"
    subprocess.run(
        [str(SEAL_PIPELINE), str(pipeline_body_path), str(pipeline_path)],
        check=True,
        capture_output=True,
    )
    validation = json.loads(
        subprocess.run(
            [
                str(BINARY),
                "capture",
                "validate",
                str(pipeline_path),
                "--format",
                "json",
            ],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    )
    rules_hash = run_text([str(SEAL_EXPERIMENT), "ruleset", str(rules_path)])
    experiment_body = {
        "experiment_contract": "aegis.detection.experiment/v1",
        "experiment_id": "det_00000000000000000000000000000000",
        "pipeline_bundle": "pipeline.json",
        "pipeline_bundle_id": validation["bundle_id"],
        "pipeline_bundle_hash": validation["bundle_hash"],
        "ruleset_file": "rules.yml",
        "ruleset_hash": rules_hash,
        "backend_name": "zircolite",
        "backend_version": "4.11.0",
        "backend_config": "zircolite-jsonl-native-sigma-v1",
    }
    experiment_body_path = case / "experiment-body.json"
    experiment_body_path.write_text(
        json.dumps(experiment_body, indent=2), encoding="utf-8"
    )
    experiment_path = case / "experiment.json"
    subprocess.run(
        [
            str(SEAL_EXPERIMENT),
            "experiment",
            str(experiment_body_path),
            str(experiment_path),
        ],
        check=True,
        capture_output=True,
    )
    rule_count = sum(1 for line in rules_text.splitlines() if line.startswith("title:"))
    return {
        "name": name,
        "description": options["description"],
        "stage_count": stage_count,
        "records_per_stage": count,
        "rule_count": rule_count,
        "boundary_count": stage_count - 1,
        "stage_input_bytes": input_bytes,
        "pipeline_bytes": pipeline_path.stat().st_size,
        "experiment_bytes": experiment_path.stat().st_size,
        "pipeline_sha256": sha256_file(pipeline_path),
        "experiment_sha256": sha256_file(experiment_path),
        "ruleset_sha256": sha256_file(rules_path),
        "_case": str(case),
        "_experiment": str(experiment_path),
        "_stages": stage_names,
    }


def measure(workload: dict, reps: int) -> dict:
    case = Path(workload.pop("_case"))
    experiment = workload.pop("_experiment")
    stage_names = workload.pop("_stages")
    validate_samples = []
    compare_samples = []
    run_total_samples = []
    per_stage = {stage: [] for stage in stage_names}
    for rep in range(reps):
        validate_samples.append(
            run_timed(
                [str(BINARY), "detection", "validate", experiment, "--format", "json"],
                case,
            )
        )
        outcomes = []
        stage_samples = []
        for stage in stage_names:
            outcome = case / f"outcome-{rep}-{stage}.json"
            sample = run_timed(
                [
                    str(BINARY),
                    "detection",
                    "run",
                    experiment,
                    "--stage",
                    stage,
                    "--backend",
                    str(BACKEND),
                    "--outcome",
                    str(outcome),
                    "--format",
                    "json",
                ],
                case,
            )
            per_stage[stage].append(sample)
            stage_samples.append(sample)
            outcomes.append((stage, outcome))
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
        command = [str(BINARY), "detection", "compare", experiment, "--format", "json"]
        for stage, outcome in outcomes:
            command += ["--outcome", f"{stage}={outcome}"]
        compare_samples.append(run_timed(command, case))
    operations = {
        "validate": {**summarize(validate_samples), "samples": validate_samples},
        "run_total": {**summarize(run_total_samples), "samples": run_total_samples},
        "compare": {**summarize(compare_samples), "samples": compare_samples},
        "stage_runs": {
            stage: {**summarize(per_stage[stage]), "samples": per_stage[stage]}
            for stage in stage_names
        },
    }
    workload["operations"] = operations
    workload["compare_deterministic"] = (
        len({s["stdout_sha256"] for s in compare_samples}) == 1
    )
    return workload


def main(argv: list[str] | None = None) -> int:
    global BINARY, BACKEND, SEAL_PIPELINE, SEAL_EXPERIMENT
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=DEFAULT_BINARY)
    parser.add_argument("--seal-pipeline", type=Path, default=DEFAULT_SEAL_PIPELINE)
    parser.add_argument("--seal-experiment", type=Path, default=DEFAULT_SEAL_EXPERIMENT)
    parser.add_argument(
        "--backend", type=Path, required=True, help="Pinned Zircolite executable"
    )
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--force", action="store_true", help="overwrite existing output file")
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--work-dir", type=Path, default=None)
    args = parser.parse_args(argv)
    if args.output.exists() and not args.force:
        print("refusing existing --output path (use --force to overwrite)", file=sys.stderr)
        return 2
    if args.reps < 1:
        print("--reps must be >= 1", file=sys.stderr)
        return 2
    BINARY = args.binary.resolve()
    BACKEND = args.backend.resolve()
    SEAL_PIPELINE = args.seal_pipeline.resolve()
    SEAL_EXPERIMENT = args.seal_experiment.resolve()
    for label, path in [
        ("binary", BINARY),
        ("pipeline seal", args.seal_pipeline),
        ("experiment seal", args.seal_experiment),
        ("backend", BACKEND),
        ("rules", DEFAULT_RULES),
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
        work = Path(tempfile.mkdtemp(prefix="aegis-phase6-3-bench-"))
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
                    "rules_text": make_many_rules(40),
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
            workload = build_workload(work, name, options)
            workloads.append(measure(workload, args.reps))
        version = run_text([str(BACKEND), "--version"])
        version_line = next(
            (line.strip() for line in version.splitlines() if "v4.11.0" in line),
            "unknown",
        )
        results = {
            "schema": "aegis.phase6.detection-benchmark.v1",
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
                "repetitions": args.reps,
                "timer": "/usr/bin/time -f '%e %U %S %M'",
                "measured_window": "release CLI detection validate/run/compare processes; dataset generation/ingestion/bundle/experiment sealing excluded; run_total is sum of per-stage run processes in one repetition",
                "phase_interpretation": "run_total includes Zircolite backend execution, detection/performance parsing, input projection hashing and outcome publication; compare includes outcome binding/revalidation, stage input re-hash, Phase 6.2 diagnosis and correlation report; no internal microprofiling.",
                "warmup": "none",
                "pin_cpu": False,
            },
            "environment": {
                "platform": platform.platform(),
                "machine": platform.machine(),
                "cpu_count": os.cpu_count(),
                "rustc": run_text(["rustc", "--version"]),
                "cargo": run_text(["cargo", "--version"]),
                "binary_sha256": sha256_file(BINARY),
                "backend_version_line": version_line,
                "backend_sha256": sha256_file(BACKEND),
                "git_head": run_text(["git", "rev-parse", "HEAD"]),
                "git_dirty": bool(run_text(["git", "status", "--porcelain"])),
            },
            "commands": [
                "cargo build --release --locked --bins --example capture_pipeline_bundle_seal --example detection_experiment_seal",
                "python3 scripts/benchmark_phase6_3.py --backend /path/to/Zircolite --output docs/phase6/detection-benchmark-results.json",
            ],
            "workloads": workloads,
            "limitations": [
                "single local machine, no CPU pinning/cache control/warmup",
                "external Zircolite process startup dominates small workloads",
                "setup/ingestion/bundle sealing and outcome cleanup excluded",
                "validate/run/compare split only; backend execution vs parsing/manifest and comparison vs correlation are not separately instrumented",
                "two-stage pipelines are intentionally not supported by v2 detection experiments (Phase 6.2 minimum is three stages); three-stage means two boundaries and four-stage means three boundaries",
                "local observations only, not production throughput guarantees",
            ],
        }
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {args.output} ({len(workloads)} workloads, {args.reps} reps)")
        return 0
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
