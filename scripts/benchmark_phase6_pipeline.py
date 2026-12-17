#!/usr/bin/env python3
"""Reproducible Phase 6.2 multi-stage pipeline diagnosis release benchmark.

Generates deterministic linear pipelines (3-8 stages) outside the repository,
seals v2 bundles with the release example, and measures release CLI
`capture validate` and `capture diagnose` with `/usr/bin/time -f '%e %U %S %M'`.
Validate covers bundle parsing, read-only evidence verification and link
validation. Diagnose additionally performs semantic evaluation, correspondence
graph/restoration analysis and report construction; the measured difference is
reported as a derived end-to-end diagnosis overhead, not an internal profiler.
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
DEFAULT_SEAL = Path("target/release/examples/capture_pipeline_bundle_seal")
DEFAULT_OUTPUT = Path("docs/phase6/pipeline-benchmark-results.json")
OPS = ("capture validate", "capture diagnose")


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def command_version(command: list[str]) -> str | None:
    try:
        return subprocess.run(
            command, check=True, capture_output=True, text=True
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def git_state() -> tuple[str | None, bool | None]:
    try:
        head = subprocess.run(
            ["git", "rev-parse", "HEAD"], check=True, capture_output=True, text=True
        ).stdout.strip()
        status = subprocess.run(
            ["git", "status", "--porcelain"], check=True, capture_output=True, text=True
        ).stdout
        return head, bool(status.strip())
    except (OSError, subprocess.CalledProcessError):
        return None, None


def cpu_model() -> str:
    try:
        for line in Path("/proc/cpuinfo").read_text(encoding="utf-8").splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or "unknown"


def memory_total_kb() -> int | None:
    try:
        for line in Path("/proc/meminfo").read_text(encoding="utf-8").splitlines():
            if line.startswith("MemTotal:"):
                return int(line.split()[1])
    except (OSError, ValueError, IndexError):
        pass
    return None


def run_timed(command: list[str], timeout: float = 300.0) -> dict:
    if not Path("/usr/bin/time").exists():
        raise RuntimeError("/usr/bin/time is required")
    fd, time_name = tempfile.mkstemp(prefix="aegis-p62-time-", text=True)
    os.close(fd)
    time_path = Path(time_name)
    try:
        full = ["/usr/bin/time", "-f", "%e %U %S %M", "-o", str(time_path), *command]
        started = datetime.datetime.now(datetime.timezone.utc)
        result = subprocess.run(full, check=False, capture_output=True, timeout=timeout)
        elapsed = (
            datetime.datetime.now(datetime.timezone.utc) - started
        ).total_seconds()
        if result.returncode != 0:
            raise RuntimeError(
                f"command failed ({result.returncode}): {command!r}: "
                f"{result.stderr.decode('utf-8', 'replace')[:500]}"
            )
        fields = time_path.read_text(encoding="utf-8").strip().split()
        if len(fields) != 4:
            raise RuntimeError(f"unexpected /usr/bin/time output: {fields!r}")
        wall, user, system, rss = (
            float(fields[0]),
            float(fields[1]),
            float(fields[2]),
            int(fields[3]),
        )
        return {
            "exit_code": result.returncode,
            "wall_s": wall,
            "user_s": user,
            "system_s": system,
            "max_rss_kb": rss,
            "wall_external_s": round(elapsed, 6),
            "stdout_bytes": len(result.stdout),
            "stdout_sha256": hashlib.sha256(result.stdout).hexdigest(),
        }
    finally:
        time_path.unlink(missing_ok=True)


def summarize(samples: list[dict]) -> dict:
    summary = {}
    for field in ("wall_s", "user_s", "system_s", "max_rss_kb", "wall_external_s"):
        values = [sample[field] for sample in samples]
        median = statistics.median(values)
        summary[field] = {
            "median": median,
            "min": min(values),
            "max": max(values),
            "spread": max(values) - min(values),
        }
    return summary


def make_record(
    stage_index: int, total_stages: int, index: int, extra_fields: int
) -> dict:
    if stage_index == 0:
        value = {
            "id": index,
            "old": f"v{index}",
            "secret": f"s{index}",
            "n": index,
            "ts": "2026-01-01T02:00:00.123+02:00",
            "msg": "héllo",
        }
    elif total_stages == 3 and stage_index == 1:
        value = {
            "id": index,
            "new": f"v{index}",
            "normalized": True,
            "n": str(index),
            "ts": "2026-01-01T00:00:00.123Z",
            "msg": "hé",
        }
    else:
        value = {
            "id": index,
            "new": f"v{index}",
            "normalized": True,
            "n": str(index),
            "ts": "2026-01-01T00:00:00.123Z",
            "msg": "hé",
        }
    for field in range(extra_fields):
        value[f"f{field}"] = f"value-{field}"
    return value


def boundary_rules(
    boundary_index: int, extra_fields: int, many_rules: int | None
) -> list[dict]:
    if many_rules is not None:
        rules = [{"id": "preserve-id", "op": "preserve", "pointer": "/id"}]
        for index in range(many_rules - 1):
            rules.append(
                {
                    "id": f"preserve-f{index}",
                    "op": "preserve",
                    "pointer": f"/f{index % extra_fields if extra_fields else 0}",
                }
            )
        return rules
    if boundary_index == 0:
        rules = [
            {"id": "preserve-id", "op": "preserve", "pointer": "/id"},
            {"id": "rename-old", "op": "rename", "from": "/old", "to": "/new"},
            {"id": "remove-secret", "op": "remove", "pointer": "/secret"},
            {
                "id": "add-normalized",
                "op": "add",
                "pointer": "/normalized",
                "value": True,
            },
            {
                "id": "convert-n",
                "op": "type_convert",
                "pointer": "/n",
                "conversion": "integer_to_string",
            },
            {"id": "normalize-ts", "op": "timestamp_normalize", "pointer": "/ts"},
            {"id": "truncate-msg", "op": "truncate", "pointer": "/msg", "max_bytes": 3},
        ]
    else:
        rules = [
            {"id": "preserve-id", "op": "preserve", "pointer": "/id"},
            {"id": "preserve-new", "op": "preserve", "pointer": "/new"},
            {"id": "preserve-n", "op": "preserve", "pointer": "/n"},
            {"id": "preserve-ts", "op": "preserve", "pointer": "/ts"},
            {"id": "preserve-msg", "op": "preserve", "pointer": "/msg"},
        ]
    for index in range(extra_fields):
        rules.append(
            {"id": f"preserve-f{index}", "op": "preserve", "pointer": f"/f{index}"}
        )
    return rules


def create_store(
    root: Path, store_path: Path, name: str, lines: list[str]
) -> tuple[str, int]:
    dataset_root = root / name
    dataset_root.mkdir(parents=True, exist_ok=False)
    data_path = dataset_root / "data.jsonl"
    data_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    subprocess.run(
        [str(BINARY.resolve()), "store", "init", str(store_path)],
        check=True,
        capture_output=True,
    )
    result = subprocess.run(
        [
            str(BINARY.resolve()),
            "ingest",
            "--root",
            str(dataset_root),
            "--store",
            str(store_path),
            "--format",
            "json",
            "data.jsonl",
        ],
        check=True,
        capture_output=True,
        text=True,
    )
    return json.loads(result.stdout)["ingestion_id"], data_path.stat().st_size


def make_links(count: int, boundary_index: int, mode: str) -> list[dict]:
    if mode == "all":
        return [
            {
                "key": f"k{boundary_index}-{index}",
                "from_record": index,
                "to_record": index,
            }
            for index in range(count)
        ]
    if mode == "few":
        linked = min(100, count)
        return [
            {
                "key": f"k{boundary_index}-{index}",
                "from_record": index,
                "to_record": index,
            }
            for index in range(linked)
        ]
    if mode == "ambiguous_pairs":
        links = []
        pair_count = count // 2
        for pair in range(pair_count):
            key = f"amb{boundary_index}-{pair}"
            for offset in (0, 1):
                source = pair * 2 + offset
                target = pair * 2 + offset
                links.append({"key": key, "from_record": source, "to_record": target})
        return links
    raise ValueError(mode)


def make_workload(work_dir: Path, name: str, options: dict) -> dict:
    case_dir = work_dir / name
    case_dir.mkdir(parents=True, exist_ok=False)
    roots = case_dir / "datasets"
    roots.mkdir()
    count = options["count"]
    stage_count = options["stages"]
    extra_fields = options.get("extra_fields", 0)
    link_mode = options.get("links", "all")
    many_rules = options.get("many_rules")
    stages = []
    stage_input_bytes = []
    for stage_index in range(stage_count):
        lines = [
            json.dumps(
                make_record(stage_index, stage_count, index, extra_fields),
                ensure_ascii=False,
                separators=(",", ":"),
            )
            for index in range(count)
        ]
        store_name = f"stage-{stage_index}.db"
        ingestion_id, input_bytes = create_store(
            roots, case_dir / store_name, f"s{stage_index}", lines
        )
        stage_input_bytes.append(input_bytes)
        stages.append(
            {
                "stage_id": f"stage{stage_index}",
                "store_path": store_name,
                "ingestion_id": ingestion_id,
            }
        )
    boundaries = []
    total_links = 0
    total_rules = 0
    for boundary_index in range(stage_count - 1):
        links = make_links(count, boundary_index, link_mode)
        total_links += len(links)
        rules = boundary_rules(boundary_index, extra_fields, many_rules)
        total_rules += len(rules)
        boundaries.append(
            {
                "boundary_id": f"s{boundary_index}-to-s{boundary_index + 1}",
                "from_stage": f"stage{boundary_index}",
                "to_stage": f"stage{boundary_index + 1}",
                "links": links,
                "contract": {
                    "contract_version": "aegis.capture.contract/v1",
                    "rules": rules,
                },
            }
        )
    body = {
        "bundle_contract": "aegis.capture.bundle/v2",
        "bundle_id": "bnd_00000000000000000000000000000000",
        "pipeline_id": name.replace("_", "-"),
        "stages": stages,
        "boundaries": boundaries,
    }
    body_path = case_dir / "bundle-body.json"
    body_path.write_text(json.dumps(body, separators=(",", ":")), encoding="utf-8")
    bundle_path = case_dir / "bundle.json"
    subprocess.run(
        [str(SEAL_BINARY.resolve()), str(body_path), str(bundle_path)],
        check=True,
        capture_output=True,
    )
    return {
        "name": name,
        "description": options["description"],
        "stage_count": stage_count,
        "records_per_stage": count,
        "link_mode": link_mode,
        "link_declarations": total_links,
        "rule_count": total_rules,
        "extra_fields": extra_fields,
        "stage_input_bytes": stage_input_bytes,
        "bundle_bytes": bundle_path.stat().st_size,
        "bundle_sha256": sha256_file(bundle_path),
        "bundle_path": str(bundle_path),
    }


def measure_workload(workload: dict, reps: int) -> dict:
    bundle_path = workload.pop("bundle_path")
    operations = {}
    for operation in OPS:
        samples = []
        for _ in range(reps):
            samples.append(
                run_timed(
                    [
                        str(BINARY.resolve()),
                        "capture",
                        operation.split()[1],
                        bundle_path,
                        "--format",
                        "json",
                    ]
                )
            )
        summary = summarize(samples)
        summary["deterministic_output"] = (
            len({s["stdout_sha256"] for s in samples}) == 1
        )
        summary["repetitions"] = reps
        summary["samples"] = samples
        operations[operation] = summary
    validate_wall = operations["capture validate"]["wall_s"]["median"]
    diagnose_wall = operations["capture diagnose"]["wall_s"]["median"]
    workload["operations"] = operations
    workload["derived_diagnosis_overhead_s_median"] = round(
        max(diagnose_wall - validate_wall, 0.0), 6
    )
    return workload


def main(argv: list[str] | None = None) -> int:
    global BINARY, SEAL_BINARY
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=DEFAULT_BINARY)
    parser.add_argument("--seal-binary", type=Path, default=DEFAULT_SEAL)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--work-dir", type=Path, default=None)
    args = parser.parse_args(argv)
    if args.reps < 1:
        print("--reps must be >= 1", file=sys.stderr)
        return 2
    BINARY = args.binary
    SEAL_BINARY = args.seal_binary
    if not BINARY.is_file():
        print(f"missing release binary: {BINARY}", file=sys.stderr)
        return 1
    if not SEAL_BINARY.is_file():
        print(f"missing seal helper: {SEAL_BINARY}", file=sys.stderr)
        return 1
    if args.work_dir is not None and args.work_dir.exists():
        print("refusing existing --work-dir path", file=sys.stderr)
        return 2
    if args.work_dir is not None:
        work_dir = args.work_dir
        work_dir.mkdir(parents=True)
    else:
        work_dir = Path(tempfile.mkdtemp(prefix="aegis-phase6-2-bench-"))
    try:
        specs = [
            (
                "small_three_stage",
                {
                    "stages": 3,
                    "count": 100,
                    "description": "3 stages, 100 linked records/stage",
                },
            ),
            (
                "medium_three_stage",
                {
                    "stages": 3,
                    "count": 2000,
                    "description": "3 stages, 2,000 linked records/stage",
                },
            ),
            (
                "large_three_stage",
                {
                    "stages": 3,
                    "count": 10000,
                    "description": "3 stages, 10,000 linked records/stage",
                },
            ),
            (
                "high_unmatched_ratio",
                {
                    "stages": 3,
                    "count": 2000,
                    "links": "few",
                    "description": "3 stages, 2,000 records/stage with only 100 links/boundary",
                },
            ),
            (
                "high_ambiguity_ratio",
                {
                    "stages": 3,
                    "count": 2000,
                    "links": "ambiguous_pairs",
                    "description": "3 stages, 2,000 records/stage, all 2,000 links/boundary ambiguous by duplicate key",
                },
            ),
            (
                "many_semantic_rules",
                {
                    "stages": 3,
                    "count": 1000,
                    "extra_fields": 79,
                    "many_rules": 80,
                    "description": "3 stages, 1,000 records/stage, 79 extra fields and 160 preserve rules total (80 per boundary)",
                },
            ),
            (
                "four_stage_pipeline",
                {
                    "stages": 4,
                    "count": 1000,
                    "description": "4 stages, 1,000 linked records/stage",
                },
            ),
            (
                "eight_stage_pipeline",
                {
                    "stages": 8,
                    "count": 1000,
                    "description": "8 stages, 1,000 linked records/stage",
                },
            ),
        ]
        workloads = []
        for name, options in specs:
            workload = make_workload(work_dir, name, options)
            workloads.append(measure_workload(workload, args.reps))
        head, dirty = git_state()
        results = {
            "schema": "aegis.phase6.pipeline-benchmark.v1",
            "date_utc": datetime.datetime.now(datetime.timezone.utc).strftime(
                "%Y-%m-%dT%H:%M:%SZ"
            ),
            "method": {
                "binary": "target/release/aegis",
                "seal_helper": "target/release/examples/capture_pipeline_bundle_seal",
                "repetitions": args.reps,
                "timer": "/usr/bin/time -f '%e %U %S %M'",
                "measured_window": "single release CLI `capture validate` or `capture diagnose` invocation; dataset/ingestion/bundle sealing excluded",
                "phase_interpretation": "validate = strict bundle/path parse + read-only store verification + link validation; diagnose additionally = semantic rules, correspondence/restoration graph, detail/report construction; difference is derived end-to-end overhead, not internal profiling",
                "data": "synthetic deterministic JSONL outside repository, removed after run",
                "warmup": "none",
                "pin_cpu": False,
            },
            "environment": {
                "platform": platform.platform(),
                "os": platform.system(),
                "machine": platform.machine(),
                "cpu_model": cpu_model(),
                "cpu_count": os.cpu_count(),
                "memory_total_kb": memory_total_kb(),
                "rustc": command_version(["rustc", "--version"]),
                "cargo": command_version(["cargo", "--version"]),
                "binary_sha256": sha256_file(BINARY),
                "seal_helper_sha256": sha256_file(SEAL_BINARY),
                "git_head": head,
                "git_dirty": dirty,
            },
            "commands": [
                "cargo build --release --locked",
                "cargo build --release --locked --example capture_pipeline_bundle_seal",
                "python3 scripts/benchmark_phase6_pipeline.py --output docs/phase6/pipeline-benchmark-results.json",
            ],
            "workloads": workloads,
            "limitations": [
                "single local machine, no CPU pinning/cache control/warmup",
                "setup, ingestion, sealing, cleanup excluded; RSS includes process startup/SQLite overhead",
                "internal phase breakdown not instrumented: validate/diagnose split and derived difference only",
                "git_dirty at benchmark time; binary_sha256 pins measured build",
                "local observations only, not production stress guarantees",
            ],
        }
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {args.output} ({len(workloads)} workloads, {args.reps} reps)")
        return 0
    finally:
        shutil.rmtree(work_dir, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
