#!/usr/bin/env python3
"""Reproducible Phase 6.1 capture comparison release benchmark.

Generates deterministic synthetic two-stage datasets outside the repository,
seals bounded capture bundles with the built example helper, and measures the
release CLI `capture compare` and `capture validate` windows with
`/usr/bin/time -f '%e %U %S %M'`.

Usage from the repository root:
    cargo build --release --locked
    cargo build --release --locked --example capture_bundle_seal
    python3 scripts/benchmark_phase6.py --output docs/phase6/benchmark-results.json
"""

from __future__ import annotations

import argparse
import datetime as _datetime
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

DEFAULT_BINARY = Path("target/release/aegis")
DEFAULT_SEAL = Path("target/release/examples/capture_bundle_seal")
DEFAULT_OUTPUT = Path("docs/phase6/benchmark-results.json")
OPS = ("capture validate", "capture compare")


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def command_version(command: list[str]) -> str | None:
    try:
        result = subprocess.run(command, check=True, capture_output=True, text=True)
        return result.stdout.strip()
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
        raise RuntimeError("/usr/bin/time is required for max RSS measurement")
    fd, time_name = tempfile.mkstemp(prefix="aegis-p6-time-", text=True)
    os.close(fd)
    time_path = Path(time_name)
    try:
        full = [
            "/usr/bin/time",
            "-f",
            "%e %U %S %M",
            "-o",
            str(time_path),
            *command,
        ]
        started = time.perf_counter()
        result = subprocess.run(full, capture_output=True, check=False, timeout=timeout)
        elapsed = round(time.perf_counter() - started, 6)
        raw = time_path.read_text(encoding="utf-8").strip().split()
        if len(raw) != 4:
            raise RuntimeError(f"unexpected /usr/bin/time output: {raw!r}")
        if result.returncode != 0:
            raise RuntimeError(
                f"command failed ({result.returncode}): {' '.join(command)}\n"
                f"stderr: {result.stderr.decode('utf-8', 'replace')[:1000]}"
            )
        return {
            "wall_s": elapsed,
            "time_utility_wall_s": float(raw[0]),
            "user_s": float(raw[1]),
            "sys_s": float(raw[2]),
            "maxrss_kb": int(raw[3]),
            "exit_code": result.returncode,
            "output_bytes": len(result.stdout),
            "output_sha256": hashlib.sha256(result.stdout).hexdigest(),
        }
    finally:
        try:
            time_path.unlink()
        except FileNotFoundError:
            pass


def summarize(samples: list[dict]) -> dict:
    summary = {}
    for key in (
        "wall_s",
        "time_utility_wall_s",
        "user_s",
        "sys_s",
        "maxrss_kb",
        "output_bytes",
    ):
        values = [sample[key] for sample in samples]
        summary[key] = {
            "median": statistics.median(values),
            "min": min(values),
            "max": max(values),
            "spread": max(values) - min(values),
        }
    return summary


def records(count: int, stage: str, extra_fields: int = 0) -> list[str]:
    lines = []
    for index in range(count):
        if stage == "a":
            value = {
                "id": index,
                "old": f"v{index}",
                "secret": f"r{index}",
                "n": index,
                "ts": "2026-01-01T02:00:00.123+02:00",
                "msg": "héllo",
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
        for field_index in range(extra_fields):
            value[f"f{field_index}"] = f"value-{field_index}"
        lines.append(json.dumps(value, ensure_ascii=False, separators=(",", ":")))
    return lines


def base_rules(extra_fields: int = 0) -> list[dict]:
    rules = [
        {"id": "preserve-id", "op": "preserve", "pointer": "/id"},
        {"id": "rename-old", "op": "rename", "from": "/old", "to": "/new"},
        {"id": "remove-secret", "op": "remove", "pointer": "/secret"},
        {"id": "add-normalized", "op": "add", "pointer": "/normalized", "value": True},
        {
            "id": "convert-n",
            "op": "type_convert",
            "pointer": "/n",
            "conversion": "integer_to_string",
        },
        {"id": "normalize-ts", "op": "timestamp_normalize", "pointer": "/ts"},
        {"id": "truncate-msg", "op": "truncate", "pointer": "/msg", "max_bytes": 3},
    ]
    for index in range(extra_fields):
        rules.append(
            {
                "id": f"preserve-extra-{index}",
                "op": "preserve",
                "pointer": f"/f{index}",
            }
        )
    return rules


def create_store(
    root: Path, store_path: Path, name: str, lines: list[str]
) -> tuple[str, int]:
    dataset_root = root / name
    dataset_root.mkdir(parents=True, exist_ok=True)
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
    payload = json.loads(result.stdout)
    return payload["ingestion_id"], data_path.stat().st_size


def make_workload(work_dir: Path, name: str, options: dict) -> dict:
    case_dir = work_dir / name
    case_dir.mkdir(parents=True, exist_ok=False)
    roots = case_dir / "datasets"
    roots.mkdir()
    count = options["count"]
    linked = options["linked"]
    extra_fields = options.get("extra_fields", 0)
    stage_a_lines = records(count, "a", extra_fields)
    stage_b_lines = records(count, "b", extra_fields)
    store_a = case_dir / "stage-a.db"
    store_b = case_dir / "stage-b.db"
    ing_a, bytes_a = create_store(roots, store_a, "a", stage_a_lines)
    ing_b, bytes_b = create_store(roots, store_b, "b", stage_b_lines)
    links = [
        {"key": f"key-{index}", "stage_a_record": index, "stage_b_record": index}
        for index in range(linked)
    ]
    rules = base_rules(extra_fields)
    body = {
        "bundle_contract": "aegis.capture.bundle/v1",
        "bundle_id": "bnd_00000000000000000000000000000000",
        "stage_a": {
            "stage_id": "collector",
            "store_path": store_a.name,
            "ingestion_id": ing_a,
        },
        "stage_b": {
            "stage_id": "normalizer",
            "store_path": store_b.name,
            "ingestion_id": ing_b,
        },
        "links": links,
        "contract": {"contract_version": "aegis.capture.contract/v1", "rules": rules},
    }
    body_path = case_dir / "bundle-body.json"
    body_path.write_text(json.dumps(body), encoding="utf-8")
    bundle_path = case_dir / "bundle.json"
    subprocess.run(
        [str(SEAL_BINARY.resolve()), str(body_path), str(bundle_path)],
        check=True,
        capture_output=True,
    )
    return {
        "name": name,
        "description": options["description"],
        "stage_a_records": count,
        "stage_b_records": count,
        "linked_pairs": linked,
        "unlinked_stage_a": count - linked,
        "unlinked_stage_b": count - linked,
        "rule_count": len(rules),
        "extra_fields": extra_fields,
        "stage_a_input_bytes": bytes_a,
        "stage_b_input_bytes": bytes_b,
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
            args = [
                str(BINARY.resolve()),
                "capture",
                operation.split()[1],
                bundle_path,
                "--format",
                "json",
            ]
            samples.append(run_timed(args))
        summary = summarize(samples)
        summary["linked_pairs_per_s_median"] = (
            round(workload["linked_pairs"] / summary["wall_s"]["median"], 3)
            if operation == "capture compare" and summary["wall_s"]["median"] > 0
            else None
        )
        summary["deterministic_output"] = (
            len({s["output_sha256"] for s in samples}) == 1
        )
        summary["repetitions"] = reps
        summary["samples"] = samples
        operations[operation] = summary
    workload["operations"] = operations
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
        print(f"missing bundle seal helper: {SEAL_BINARY}", file=sys.stderr)
        return 1
    if args.work_dir is not None and args.work_dir.exists():
        print("refusing existing --work-dir path", file=sys.stderr)
        return 2
    if args.work_dir is not None:
        work_dir = args.work_dir
        work_dir.mkdir(parents=True)
        owns_work_dir = True
    else:
        work_dir = Path(tempfile.mkdtemp(prefix="aegis-phase6-bench-"))
        owns_work_dir = True
    try:
        specs = [
            (
                "small_two_stage",
                {
                    "count": 100,
                    "linked": 100,
                    "description": "100 linked records, 7 contract rules",
                },
            ),
            (
                "medium_two_stage",
                {
                    "count": 2000,
                    "linked": 2000,
                    "description": "2,000 linked records, 7 contract rules",
                },
            ),
            (
                "large_two_stage",
                {
                    "count": 10000,
                    "linked": 10000,
                    "description": "10,000 linked records, 7 contract rules",
                },
            ),
            (
                "high_unmatched_ratio",
                {
                    "count": 2000,
                    "linked": 100,
                    "description": "2,000 records per stage with only 100 explicit links",
                },
            ),
            (
                "large_link_table",
                {
                    "count": 25000,
                    "linked": 25000,
                    "description": "25,000 explicit one-to-one links within documented limits",
                },
            ),
            (
                "many_semantic_declarations",
                {
                    "count": 1000,
                    "linked": 1000,
                    "extra_fields": 64,
                    "description": "1,000 records with 64 extra preserved fields and 71 declarations",
                },
            ),
        ]
        workloads = []
        for name, options in specs:
            workload = make_workload(work_dir, name, options)
            workloads.append(measure_workload(workload, args.reps))
        head, dirty = git_state()
        results = {
            "schema": "aegis.phase6.capture-benchmark.v1",
            "date_utc": __import__("datetime")
            .datetime.now(__import__("datetime").timezone.utc)
            .strftime("%Y-%m-%dT%H:%M:%SZ"),
            "method": {
                "binary": "target/release/aegis",
                "seal_helper": "target/release/examples/capture_bundle_seal",
                "repetitions": args.reps,
                "timer": "/usr/bin/time -f '%e %U %S %M'",
                "measured_window": "single `aegis capture validate`/`compare` invocation; setup/ingestion/bundle sealing excluded",
                "data": "synthetic deterministic JSONL generated outside the repository and removed after the run",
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
                "cargo build --release --locked --example capture_bundle_seal",
                "python3 scripts/benchmark_phase6.py --output docs/phase6/benchmark-results.json",
            ],
            "workloads": workloads,
            "limitations": [
                "single local machine, no CPU pinning or cache control/warmup",
                "setup, CLI ingestion, bundle sealing and temp cleanup excluded",
                "peak RSS includes process startup and SQLite library overhead",
                "git_dirty reflects the working tree at benchmark time; binary_sha256 pins the measured build",
                "local observations only, not production stress guarantees",
            ],
        }
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {args.output} ({len(workloads)} workloads, {args.reps} reps)")
        return 0
    finally:
        if owns_work_dir:
            shutil.rmtree(work_dir, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
