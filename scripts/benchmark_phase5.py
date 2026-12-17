#!/usr/bin/env python3
"""Reproducible Phase 5 release benchmark runner.

Tooling only: generated datasets, stores and artifacts live in a temporary
working directory outside the repository. Measured invocations use release
binaries and `/usr/bin/time -f '%e %U %S %M'`; setup/ingestion and reference
artifact creation are outside the measured windows.

Usage (from the repository root):
    cargo build --release --locked
    cargo build --release --locked --example bench_phase5_engine
    python3 scripts/benchmark_phase5.py --output docs/phase5/benchmark-results.json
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
DEFAULT_ENGINE = Path("target/release/examples/bench_phase5_engine")
DEFAULT_OUTPUT = Path("docs/phase5/benchmark-results.json")

LIMITS_JSON = (
    '{"max_output_bytes":268435456,"max_output_records":100000,'
    '"max_output_record_bytes":1048576}'
)
MAX_RECORD_TARGET = 1_048_576


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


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


def command_version(command: list[str]) -> str | None:
    try:
        result = subprocess.run(
            command, check=True, capture_output=True, text=True
        )
        return result.stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def git_head() -> str | None:
    try:
        result = subprocess.run(
            ["git", "rev-parse", "HEAD"], check=True, capture_output=True, text=True
        )
        return result.stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def time_command(
    binary: Path, args: list[str], *, timeout: float = 300.0
) -> tuple[dict, subprocess.CompletedProcess]:
    if not Path("/usr/bin/time").exists():
        raise RuntimeError("/usr/bin/time is required for max RSS measurement")
    fd, time_name = tempfile.mkstemp(prefix="aegis-time-", text=True)
    os.close(fd)
    time_path = Path(time_name)
    try:
        command = [
            "/usr/bin/time",
            "-f",
            "%e %U %S %M",
            "-o",
            str(time_path),
            str(binary),
            *args,
        ]
        started = time.perf_counter()
        result = subprocess.run(
            command, capture_output=True, check=False, timeout=timeout
        )
        elapsed = time.perf_counter() - started
        raw = time_path.read_text(encoding="utf-8").strip().split()
        if len(raw) != 4:
            raise RuntimeError(f"unexpected /usr/bin/time output: {raw!r}")
        reported_wall, user, system, maxrss = raw
        measurement = {
            "wall_s": round(elapsed, 6),
            "time_utility_wall_s": float(reported_wall),
            "user_s": float(user),
            "sys_s": float(system),
            "maxrss_kb": int(maxrss),
            "exit_code": result.returncode,
        }
        return measurement, result
    finally:
        try:
            time_path.unlink()
        except FileNotFoundError:
            pass


def expect_success(
    binary: Path, args: list[str], label: str
) -> tuple[dict, subprocess.CompletedProcess]:
    measurement, result = time_command(binary, args)
    if result.returncode != 0:
        raise RuntimeError(
            f"{label} failed with exit {result.returncode}: "
            f"stdout={result.stdout.decode(errors='replace')!r} "
            f"stderr={result.stderr.decode(errors='replace')!r}"
        )
    return measurement, result


def summarize(values: list[float]) -> dict:
    ordered = sorted(values)
    return {
        "median": round(float(statistics.median(ordered)), 6),
        "min": round(float(ordered[0]), 6),
        "max": round(float(ordered[-1]), 6),
        "spread": round(float(ordered[-1] - ordered[0]), 6),
        "repetitions": len(ordered),
    }


def summarize_measurements(repetitions: list[dict]) -> dict:
    keys = [
        "wall_s",
        "time_utility_wall_s",
        "user_s",
        "sys_s",
        "maxrss_kb",
        "engine_wall_s",
        "records_per_s",
    ]
    summary = {}
    for key in keys:
        values = [float(rep[key]) for rep in repetitions if key in rep]
        if values:
            summary[key] = summarize(values)
    return summary


def payload(index: int) -> bytes:
    return (
        f'{{"id":{index},"text":"abcdef","ts":"2024-01-01T00:00:00Z","value":{index}}}'
    ).encode()


def max_record_payload() -> bytes:
    prefix = b'{"a":"x","pad":"'
    suffix = b'"}'
    return prefix + b"a" * (MAX_RECORD_TARGET - len(prefix) - len(suffix)) + suffix


def scenario_definition(ingestion_id: str, scenario: str, title: str) -> str:
    transformations = {
        "baseline": "[]",
        "mixed_framing": "[]",
        "empty_lines": "[]",
        "multi": '[{"id":"T-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/value","value":"masked"},'
        '{"id":"T-2","op":"add_field","selector":{"kind":"all"},"pointer":"/extra","value":true},'
        '{"id":"T-3","op":"shift_timestamp","selector":{"kind":"all"},"pointer":"/ts","delta_ms":1000},'
        '{"id":"T-4","op":"truncate_string","selector":{"kind":"all"},"pointer":"/text","max_bytes":3},'
        '{"id":"T-5","op":"rename_field","selector":{"kind":"all"},"from":"/text","to":"/txt"}]',
        "cardinality": '[{"id":"C-1","op":"duplicate_record","selector":{"kind":"indices","indices":[0,1]}},'
        '{"id":"C-2","op":"drop_record","selector":{"kind":"indices","indices":[0,2,4]}},'
        '{"id":"C-3","op":"reorder_records","order":[1,0]}]',
        "max_record": '[{"id":"M-1","op":"replace_value","selector":{"kind":"all"},"pointer":"/a","value":"y"}]',
    }[scenario]
    return (
        '{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1",'
        f'"title":"{title}","seed":42,"source":{{"ingestion_id":"{ingestion_id}"}},'
        f"\"limits\":{LIMITS_JSON},\"transformations\":{transformations}}}"
    )


def make_dataset(kind: str, count: int) -> bytes:
    if kind == "records":
        return b"".join(payload(index) + b"\n" for index in range(count))
    if kind == "mixed_framing":
        parts: list[bytes] = []
        for index in range(count):
            if index % 7 == 0:
                parts.append(b"\r\n" if (index // 7) % 2 == 0 else b"\n")
            if index == count - 1:
                terminator = b""
            else:
                terminator = b"\n" if index % 2 == 0 else b"\r\n"
            parts.append(payload(index) + terminator)
        return b"".join(parts)
    if kind == "empty_lines":
        return b"".join(b"\n" if index % 2 == 0 else b"\r\n" for index in range(count))
    if kind == "max_record":
        return max_record_payload() + b"\n" if count else b""
    raise ValueError(f"unknown dataset kind: {kind}")


WORKLOADS = [
    {
        "name": "small_baseline_100",
        "kind": "records",
        "count": 100,
        "scenario": "baseline",
        "description": "100 LF records; zero transformations",
    },
    {
        "name": "medium_multi_2000",
        "kind": "records",
        "count": 2000,
        "scenario": "multi",
        "description": "2000 LF records; 5 sequential field transformations",
    },
    {
        "name": "large_multi_10000",
        "kind": "records",
        "count": 10000,
        "scenario": "multi",
        "description": "10000 LF records; 5 sequential field transformations",
    },
    {
        "name": "mixed_framing_1000",
        "kind": "mixed_framing",
        "count": 1000,
        "scenario": "mixed_framing",
        "description": "1000 records alternating LF/CRLF with empty lines; final NONE; zero transformations",
    },
    {
        "name": "empty_line_heavy_20000",
        "kind": "empty_lines",
        "count": 20000,
        "scenario": "empty_lines",
        "description": "20000 empty lines alternating LF/CRLF; zero records; zero transformations",
    },
    {
        "name": "max_record_1MiB",
        "kind": "max_record",
        "count": 1,
        "scenario": "max_record",
        "description": "one 1,048,576-byte JSON payload (maximum output record limit) + LF",
    },
    {
        "name": "cardinality_2000",
        "kind": "records",
        "count": 2000,
        "scenario": "cardinality",
        "description": "2000 LF records; duplicate 2, drop 3, reorder first two slots",
    },
]

ENGINE_WORKLOADS = [
    {"name": "baseline_2000", "scenario": "baseline", "count": 2000},
    {"name": "multi_2000", "scenario": "multi", "count": 2000},
    {"name": "multi_10000", "scenario": "multi", "count": 10000},
    {"name": "cardinality_2000", "scenario": "cardinality", "count": 2000},
    {"name": "mixed_framing_1000", "scenario": "mixed_framing", "count": 1000},
    {"name": "empty_lines_20000", "scenario": "empty_lines", "count": 20000},
    {"name": "max_record_1MiB", "scenario": "max_record", "count": 1},
]


def definition_workloads() -> list[dict]:
    minimal = (
        '{"limits":{"max_output_bytes":0,"max_output_record_bytes":1,"max_output_records":0},'
        '"schema_version":"aegis.experiment/v0.2","seed":0,'
        '"source":{"ingestion_id":"ing_fedcba9876543210fedcba9876543210"},'
        '"title":"Minimal baseline","transform_contract":"aegis.transform.v1","transformations":[]}'
    )
    transformations = ",".join(
        '{"id":"T-%03d","op":"replace_value","selector":{"kind":"all"},'
        '"pointer":"/value","value":"x"}' % index
        for index in range(64)
    )
    complex_64 = (
        '{"schema_version":"aegis.experiment/v0.2","transform_contract":"aegis.transform.v1",'
        '"title":"Maximum transformation list benchmark","seed":42,'
        '"source":{"ingestion_id":"ing_0123456789abcdef0123456789abcdef"},'
        f'"limits":{LIMITS_JSON},"transformations":[{transformations}]}}'
    )
    return [
        {
            "name": "minimal_definition",
            "description": "minimal canonical-style v0.2 definition (zero transformations)",
            "bytes": minimal.encode(),
        },
        {
            "name": "complex_64_transformations",
            "description": "maximum 64 transformations definition",
            "bytes": complex_64.encode(),
        },
    ]


def run_definition_benchmarks(binary: Path, work_dir: Path, reps: int) -> list[dict]:
    definition_dir = work_dir / "definitions"
    definition_dir.mkdir(parents=True, exist_ok=True)
    results = []
    for spec in definition_workloads():
        path = definition_dir / f"{spec['name']}.json"
        path.write_bytes(spec["bytes"])
        repetitions = []
        for _ in range(reps):
            measurement, result = expect_success(
                binary,
                ["experiment", "validate", str(path), "--format", "json"],
                f"definition validation {spec['name']}",
            )
            report = json.loads(result.stdout)
            if report.get("status") not in ("valid", "ok", None):
                # Accept the existing validate JSON report shape; verify exit 0 and no error field.
                if report.get("error") is not None:
                    raise RuntimeError(f"definition validation report failed: {report!r}")
            measurement["input_bytes"] = len(spec["bytes"])
            measurement["bytes_per_s"] = round(
                len(spec["bytes"]) / max(measurement["wall_s"], 1e-9), 3
            )
            repetitions.append(measurement)
        results.append(
            {
                "name": spec["name"],
                "description": spec["description"],
                "input_bytes": len(spec["bytes"]),
                "dataset_sha256": sha256_bytes(spec["bytes"]),
                "repetitions": repetitions,
                "summary": summarize_measurements(repetitions),
            }
        )
    return results


def run_engine_benchmarks(
    binary: Path, work_dir: Path, reps: int
) -> list[dict]:
    engine_dir = work_dir / "engine"
    engine_dir.mkdir(parents=True, exist_ok=True)
    results = []
    for spec in ENGINE_WORKLOADS:
        repetitions = []
        for rep in range(reps):
            out_path = engine_dir / f"{spec['name']}-{rep}.jsonl"
            if out_path.exists():
                out_path.unlink()
            measurement, result = expect_success(
                binary,
                [spec["scenario"], str(spec["count"]), str(out_path)],
                f"engine {spec['name']}",
            )
            payload_json = json.loads(result.stdout.decode("utf-8"))
            output_size = out_path.stat().st_size if out_path.exists() else 0
            if output_size != payload_json["output_file_bytes"]:
                raise RuntimeError(f"engine output size mismatch for {spec['name']}")
            engine_wall = float(payload_json["engine_wall_s"])
            input_records = int(payload_json["input_record_count"])
            output_records = int(payload_json["output_record_count"])
            input_bytes = int(payload_json["input_byte_count"])
            output_bytes = int(payload_json["output_byte_count"])
            measurement.update(
                {
                    "engine_wall_s": engine_wall,
                    "process_wall_s": measurement["wall_s"],
                    "input_byte_count": input_bytes,
                    "input_record_count": input_records,
                    "input_empty_line_count": int(
                        payload_json["input_empty_line_count"]
                    ),
                    "output_byte_count": output_bytes,
                    "output_record_count": output_records,
                    "output_empty_line_count": int(
                        payload_json["output_empty_line_count"]
                    ),
                    "output_stream_hash": payload_json["output_stream_hash"],
                    "input_records_per_s": round(
                        input_records / max(engine_wall, 1e-9), 3
                    ),
                    "output_records_per_s": round(
                        output_records / max(engine_wall, 1e-9), 3
                    ),
                    "input_mib_per_s": round(
                        input_bytes / (1024 * 1024) / max(engine_wall, 1e-9), 3
                    ),
                    "output_mib_per_s": round(
                        output_bytes / (1024 * 1024) / max(engine_wall, 1e-9), 3
                    ),
                    "records_per_s": round(
                        max(input_records, output_records) / max(engine_wall, 1e-9),
                        3,
                    ),
                }
            )
            repetitions.append(measurement)
            if out_path.exists():
                out_path.unlink()
        results.append(
            {
                "name": spec["name"],
                "scenario": spec["scenario"],
                "count": spec["count"],
                "repetitions": repetitions,
                "summary": summarize_measurements(repetitions),
                "rates_summary": {
                    key: summarize(
                        [float(rep[key]) for rep in repetitions]
                    )
                    for key in [
                        "input_records_per_s",
                        "output_records_per_s",
                        "input_mib_per_s",
                        "output_mib_per_s",
                    ]
                },
            }
        )
    return results


def run_cli_workload(binary: Path, work_dir: Path, spec: dict, reps: int) -> dict:
    name = spec["name"]
    data = make_dataset(spec["kind"], spec["count"])
    workload_dir = work_dir / "cli" / name
    workload_dir.mkdir(parents=True, exist_ok=True)
    root = workload_dir / "root"
    root.mkdir(parents=True, exist_ok=True)
    dataset = root / "data.jsonl"
    dataset.write_bytes(data)
    store = workload_dir / "store.db"
    expect_success(binary, ["store", "init", str(store)], f"{name}: setup store init")
    _, ingest_result = expect_success(
        binary,
        [
            "ingest",
            "--root",
            str(root),
            "--store",
            str(store),
            "--format",
            "json",
            "data.jsonl",
        ],
        f"{name}: setup ingest",
    )
    ingest_json = json.loads(ingest_result.stdout)
    ingestion_id = ingest_json["ingestion_id"]
    definition_path = workload_dir / "definition.json"
    definition_path.write_text(
        scenario_definition(ingestion_id, spec["scenario"], f"Benchmark {name}"),
        encoding="utf-8",
    )

    # Unmeasured setup: create reference artifacts and confirm the gate is valid.
    ref_output = workload_dir / "ref-output.jsonl"
    ref_manifest = workload_dir / "ref-manifest.json"
    expect_success(
        binary,
        [
            "experiment",
            "run",
            str(definition_path),
            "--store",
            str(store),
            "--output",
            str(ref_output),
            "--manifest",
            str(ref_manifest),
            "--format",
            "json",
        ],
        f"{name}: setup reference run",
    )
    manifest_bytes = ref_manifest.read_bytes()
    manifest = json.loads(manifest_bytes)
    ref_output_bytes = len(ref_output.read_bytes())
    if ref_output_bytes != manifest["output_byte_count"]:
        raise RuntimeError(f"{name}: reference output bytes differ from manifest")
    _, setup_verify = expect_success(
        binary,
        [
            "experiment",
            "verify",
            str(ref_manifest),
            "--output",
            str(ref_output),
            "--store",
            str(store),
            "--format",
            "json",
        ],
        f"{name}: setup reference verify",
    )
    if not json.loads(setup_verify.stdout).get("verified"):
        raise RuntimeError(f"{name}: setup reference verification failed")

    counts = {
        "input_bytes": len(data),
        "input_record_count": int(manifest["input_record_count"]),
        "input_empty_line_count": int(manifest["input_empty_line_count"]),
        "output_bytes": ref_output_bytes,
        "output_record_count": int(manifest["output_record_count"]),
        "output_empty_line_count": int(manifest["output_empty_line_count"]),
    }

    def enrich(measurement: dict, *, basis: str) -> dict:
        wall = max(float(measurement["wall_s"]), 1e-9)
        measurement = dict(measurement)
        measurement.update(counts)
        if basis == "run":
            records = counts["input_record_count"]
            bytes_value = counts["input_bytes"]
        else:
            records = counts["output_record_count"]
            bytes_value = counts["output_bytes"]
        measurement["records_per_s"] = round(records / wall, 3)
        measurement["mib_per_s"] = round(
            bytes_value / (1024 * 1024) / wall, 3
        )
        return measurement

    operations: dict[str, dict] = {}
    run_reps = []
    for rep in range(reps):
        run_dir = workload_dir / f"run-{rep}"
        run_dir.mkdir(parents=True, exist_ok=True)
        out = run_dir / "output.jsonl"
        manifest_out = run_dir / "manifest.json"
        measurement, result = expect_success(
            binary,
            [
                "experiment",
                "run",
                str(definition_path),
                "--store",
                str(store),
                "--output",
                str(out),
                "--manifest",
                str(manifest_out),
                "--format",
                "json",
            ],
            f"{name}: experiment run rep {rep}",
        )
        report = json.loads(result.stdout)
        if report.get("status") != "complete":
            raise RuntimeError(f"{name}: unexpected run report status: {report!r}")
        if report.get("output_stream_hash") != manifest["output_stream_hash"]:
            raise RuntimeError(f"{name}: run output hash mismatch")
        run_reps.append(enrich(measurement, basis="run"))
    operations["experiment_run"] = {
        "repetitions": run_reps,
        "summary": summarize_measurements(run_reps),
        "rates_summary": {
            key: summarize([float(rep[key]) for rep in run_reps])
            for key in ["records_per_s", "mib_per_s"]
        },
    }

    verify_self_reps = []
    verify_store_reps = []
    compare_reps = []
    for rep in range(reps):
        measurement, result = expect_success(
            binary,
            [
                "experiment",
                "verify",
                str(ref_manifest),
                "--output",
                str(ref_output),
                "--format",
                "json",
            ],
            f"{name}: verify self-contained rep {rep}",
        )
        report = json.loads(result.stdout)
        if not report.get("verified") or report.get("scope") != "self_contained":
            raise RuntimeError(f"{name}: self-contained verify failed: {report!r}")
        verify_self_reps.append(enrich(measurement, basis="output"))

        measurement, result = expect_success(
            binary,
            [
                "experiment",
                "verify",
                str(ref_manifest),
                "--output",
                str(ref_output),
                "--store",
                str(store),
                "--format",
                "json",
            ],
            f"{name}: verify store rep {rep}",
        )
        report = json.loads(result.stdout)
        if not report.get("verified") or report.get("scope") != "store_verified":
            raise RuntimeError(f"{name}: store verify failed: {report!r}")
        verify_store_reps.append(enrich(measurement, basis="output"))

        measurement, result = expect_success(
            binary,
            [
                "experiment",
                "compare",
                str(store),
                str(ref_manifest),
                "--format",
                "json",
            ],
            f"{name}: compare rep {rep}",
        )
        report = json.loads(result.stdout)
        if report.get("status") != "compared" or not report.get("verified"):
            raise RuntimeError(f"{name}: compare failed: {report!r}")
        compare_reps.append(enrich(measurement, basis="output"))

    for operation_name, repetitions in [
        ("verify_self_contained", verify_self_reps),
        ("verify_with_store", verify_store_reps),
        ("experiment_compare", compare_reps),
    ]:
        operations[operation_name] = {
            "repetitions": repetitions,
            "summary": summarize_measurements(repetitions),
            "rates_summary": {
                key: summarize([float(rep[key]) for rep in repetitions])
                for key in ["records_per_s", "mib_per_s"]
            },
        }

    return {
        "name": name,
        "description": spec["description"],
        "scenario": spec["scenario"],
        "count": spec["count"],
        "input_bytes": len(data),
        "dataset_sha256": sha256_bytes(data),
        "ingestion_id": ingestion_id,
        "manifest_bytes": len(manifest_bytes),
        "manifest": {
            "status": manifest["status"],
            "input_byte_count": manifest["input_byte_count"],
            "input_record_count": manifest["input_record_count"],
            "input_empty_line_count": manifest["input_empty_line_count"],
            "output_byte_count": manifest["output_byte_count"],
            "output_record_count": manifest["output_record_count"],
            "output_empty_line_count": manifest["output_empty_line_count"],
            "output_stream_hash": manifest["output_stream_hash"],
            "manifest_hash": manifest["manifest_hash"],
            "run_id": manifest["run_id"],
            "verification_level": manifest["verification_level"],
        },
        "operations": operations,
        "counts": counts,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=DEFAULT_BINARY)
    parser.add_argument("--engine-binary", type=Path, default=DEFAULT_ENGINE)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--work-dir", type=Path, default=None)
    parser.add_argument(
        "--keep",
        action="store_true",
        help="keep generated datasets and stores in the work directory",
    )
    args = parser.parse_args(argv)
    if args.reps < 1:
        print("error: --reps must be >= 1", file=sys.stderr)
        return 2

    binary = args.binary.resolve()
    engine_binary = args.engine_binary.resolve()
    if not binary.is_file():
        print(
            f"error: release binary not found at {binary}; run "
            "`cargo build --release --locked` first",
            file=sys.stderr,
        )
        return 2
    if not engine_binary.is_file():
        print(
            f"error: release engine benchmark example not found at {engine_binary}; "
            "run `cargo build --release --locked --example bench_phase5_engine` first",
            file=sys.stderr,
        )
        return 2

    if args.work_dir is None:
        parent = Path("/tmp/opencode")
        if parent.is_dir():
            work_dir = Path(tempfile.mkdtemp(prefix="aegis-bench5-", dir=parent))
        else:
            work_dir = Path(tempfile.mkdtemp(prefix="aegis-bench5-"))
    else:
        work_dir = args.work_dir.resolve()
        if work_dir.exists():
            print(
                f"error: refusing to reuse existing --work-dir {work_dir}; choose a new path",
                file=sys.stderr,
            )
            return 2
        work_dir.mkdir(parents=True)

    try:
        results = {
            "schema": "aegis.phase5.benchmark.v1",
            "date_utc": _datetime.datetime.now(_datetime.timezone.utc).isoformat(),
            "method": (
                "release-mode local benchmark; each measured invocation runs via "
                "/usr/bin/time -f '%e %U %S %M'; setup/ingestion/reference artifact "
                "creation are outside measured windows; reported summary is "
                "median/min/max/spread across repetitions"
            ),
            "environment": {
                "platform": platform.platform(),
                "kernel": platform.release(),
                "architecture": platform.machine(),
                "cpu_model": cpu_model(),
                "cpu_count_affinity": len(os.sched_getaffinity(0))
                if hasattr(os, "sched_getaffinity")
                else os.cpu_count(),
                "memory_total_kb": memory_total_kb(),
                "rustc": command_version(["rustc", "--version"]),
                "cargo": command_version(["cargo", "--version"]),
                "git_head": git_head(),
                "build_configuration": "release, --locked",
                "binary": str(args.binary),
                "binary_sha256": sha256_file(binary),
                "engine_binary": str(args.engine_binary),
                "engine_binary_sha256": sha256_file(engine_binary),
                "repetitions_per_measurement": args.reps,
            },
            "commands": {
                "build": "cargo build --release --locked && cargo build --release --locked --example bench_phase5_engine",
                "runner": "python3 scripts/benchmark_phase5.py --output docs/phase5/benchmark-results.json",
                "definition_validation": "aegis experiment validate <DEFINITION.json> --format json",
                "engine": "target/release/examples/bench_phase5_engine <scenario> <count> <output-file>",
                "experiment_run": "aegis experiment run <DEFINITION.json> --store <STORE> --output <OUTPUT> --manifest <MANIFEST> --format json",
                "verify_self_contained": "aegis experiment verify <MANIFEST> --output <OUTPUT> --format json",
                "verify_with_store": "aegis experiment verify <MANIFEST> --output <OUTPUT> --store <STORE> --format json",
                "experiment_compare": "aegis experiment compare <STORE> <MANIFEST> --format json",
            },
            "workloads": {
                "definition_validation": definition_workloads_to_metadata(),
                "transformation_engine": ENGINE_WORKLOADS,
                "cli_workflows": [
                    {
                        "name": spec["name"],
                        "description": spec["description"],
                        "scenario": spec["scenario"],
                        "kind": spec["kind"],
                        "count": spec["count"],
                    }
                    for spec in WORKLOADS
                ],
            },
            "definition_validation": [],
            "transformation_engine": [],
            "cli_workflows": [],
            "limitations": [
                "Single local environment; measurements are observations, not statistical significance claims.",
                "Process max RSS includes Rust process startup and benchmark input preparation; temporary spool disk usage is transient, cleaned on completion, and not directly instrumented.",
                "No filesystem cache control, CPU pinning or warmup iterations are enforced; median/min/max/spread across repetitions reveal obvious noise only.",
                "Comparison memory is bounded by input/output record metadata and compact empty-line runs; pathological inputs near documented limits may stress memory more than these workloads.",
            ],
        }
        print("running definition validation benchmarks...", file=sys.stderr)
        results["definition_validation"] = run_definition_benchmarks(
            binary, work_dir, args.reps
        )
        print("running transformation engine benchmarks...", file=sys.stderr)
        results["transformation_engine"] = run_engine_benchmarks(
            engine_binary, work_dir, args.reps
        )
        for spec in WORKLOADS:
            print(f"running CLI workflow {spec['name']}...", file=sys.stderr)
            results["cli_workflows"].append(
                run_cli_workload(binary, work_dir, spec, args.reps)
            )
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {args.output}", file=sys.stderr)
        return 0
    finally:
        if args.keep:
            print(f"kept work directory: {work_dir}", file=sys.stderr)
        else:
            shutil.rmtree(work_dir, ignore_errors=True)


def definition_workloads_to_metadata() -> list[dict]:
    return [
        {
            "name": spec["name"],
            "description": spec["description"],
            "input_bytes": len(spec["bytes"]),
        }
        for spec in definition_workloads()
    ]


if __name__ == "__main__":
    raise SystemExit(main())
