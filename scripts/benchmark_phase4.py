#!/usr/bin/env python3
"""Reproducible Phase 4 local benchmark runner.

This is a tooling script, not part of the Rust crate. It builds no data files
into the repository: datasets and SQLite stores are created in a temporary
working directory, measured with `/usr/bin/time`, verified byte-for-byte, and
the measured results are written as JSON.

Usage (from the repository root after `cargo build --release --locked`):
    python3 scripts/benchmark_phase4.py --output docs/phase4/benchmark-results.json

Measurements are single-run local observations, not a statistical benchmark.
"""

from __future__ import annotations

import argparse
import datetime as _datetime
import hashlib
import json
import os
import platform
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

DEFAULT_BINARY = Path("target/release/aegis")
DEFAULT_OUTPUT = Path("docs/phase4/benchmark-results.json")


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


def git_head() -> str | None:
    try:
        result = subprocess.run(
            ["git", "rev-parse", "HEAD"],
            check=True,
            capture_output=True,
            text=True,
        )
        return result.stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def rustc_version() -> str:
    try:
        result = subprocess.run(
            ["rustc", "--version"], check=True, capture_output=True, text=True
        )
        return result.stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def make_workloads() -> list[dict]:
    one = b'{"a":1}\n'
    records_1000 = "".join(f'{{"a":{index},"b":2}}\n' for index in range(1000)).encode()
    records_100000 = "".join(
        f'{{"a":{index},"b":2}}\n' for index in range(100000)
    ).encode()

    payload_len = 1_048_000
    prefix = b'{"pad":"'
    suffix = b'"}'
    max_payload = prefix + b"a" * (payload_len - len(prefix) - len(suffix)) + suffix
    assert len(max_payload) == payload_len
    max_record = max_payload + b"\n"

    crlf_parts = []
    for index in range(1000):
        if index % 3 == 0:
            crlf_parts.append(b"\r\n")
        else:
            crlf_parts.append(f'{{"a":{index}}}\r\n'.encode())
    crlf_heavy = b"".join(crlf_parts)

    return [
        {"name": "empty", "data": b"", "legacy": False},
        {"name": "one_record", "data": one, "legacy": False},
        {"name": "1000_records", "data": records_1000, "legacy": False},
        {"name": "100000_records", "data": records_100000, "legacy": False},
        {"name": "max_record_1MiB", "data": max_record, "legacy": False},
        {"name": "crlf_heavy_1000", "data": crlf_heavy, "legacy": False},
        {"name": "legacy_1000", "data": records_1000, "legacy": True},
    ]


def time_command(
    binary: Path, args: list[str], *, timeout: float = 120.0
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


def drop_source_tables_for_legacy(store: Path) -> None:
    connection = sqlite3.connect(store)
    try:
        connection.execute("DROP TABLE source_identities")
        connection.execute("DROP TABLE legacy_source_ingestions")
        connection.commit()
    finally:
        connection.close()


def run_workload(binary: Path, work_dir: Path, spec: dict) -> dict:
    name = spec["name"]
    data: bytes = spec["data"]
    workload_dir = work_dir / name
    root = workload_dir / "root"
    root.mkdir(parents=True, exist_ok=True)
    dataset = root / "data.jsonl"
    dataset.write_bytes(data)
    store = workload_dir / "store.db"

    init_measurement, init_result = expect_success(
        binary, ["store", "init", str(store)], f"{name}: store init"
    )
    if init_result.returncode != 0:
        raise RuntimeError(f"{name}: init failed")

    ingest_measurement, ingest_result = expect_success(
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
        f"{name}: ingest",
    )
    ingest_json = json.loads(ingest_result.stdout)
    ingestion_id = ingest_json["ingestion_id"]

    migrate_measurement = None
    if spec["legacy"]:
        drop_source_tables_for_legacy(store)
        migrate_measurement, _ = expect_success(
            binary, ["store", "migrate", str(store)], f"{name}: migrate"
        )

    replay_out = workload_dir / "replayed.jsonl"
    manifest_path = workload_dir / "manifest.json"
    replay_measurement, replay_result = expect_success(
        binary,
        [
            "store",
            "replay",
            str(store),
            ingestion_id,
            "--output",
            str(replay_out),
            "--manifest",
            str(manifest_path),
        ],
        f"{name}: replay",
    )
    if replay_result.stdout or replay_result.stderr:
        # Successful replay with --output writes no stdout text and no stderr.
        raise RuntimeError(f"{name}: unexpected replay output: {replay_result!r}")
    replayed = replay_out.read_bytes()
    if replayed != data:
        raise RuntimeError(f"{name}: replay bytes differ from input")
    manifest_bytes = manifest_path.read_bytes()
    manifest = json.loads(manifest_bytes)
    if (
        manifest_bytes
        != json.dumps(
            manifest, ensure_ascii=False, separators=(",", ":"), sort_keys=True
        ).encode()
    ):
        # Canonical manifest key order is lexicographic (same as sort_keys=True
        # for the ASCII v1 field names); ensure no trailing whitespace/newline.
        raise RuntimeError(f"{name}: manifest is not canonical sorted JSON")

    reconstruct_out = workload_dir / "reconstructed.jsonl"
    reconstruct_measurement, _ = expect_success(
        binary,
        [
            "store",
            "reconstruct",
            str(store),
            ingestion_id,
            "--output",
            str(reconstruct_out),
        ],
        f"{name}: reconstruct",
    )
    if reconstruct_out.read_bytes() != data:
        raise RuntimeError(f"{name}: reconstruction bytes differ from input")

    verify_measurement, verify_result = expect_success(
        binary,
        [
            "store",
            "verify-replay",
            str(store),
            str(manifest_path),
            "--output",
            str(replay_out),
            "--format",
            "json",
        ],
        f"{name}: verify-replay",
    )
    verified = json.loads(verify_result.stdout)
    if not verified.get("verified") or verified.get("status") != "verified":
        raise RuntimeError(f"{name}: verification failed: {verified!r}")

    binary_workload_dir = workload_dir
    return {
        "name": name,
        "input_bytes": len(data),
        "dataset_sha256": hashlib.sha256(data).hexdigest(),
        "ingestion_id": ingestion_id,
        "measurements": {
            "init": init_measurement,
            "ingest": ingest_measurement,
            "migrate": migrate_measurement,
            "replay_with_manifest": replay_measurement,
            "reconstruct": reconstruct_measurement,
            "verify_replay_with_output": verify_measurement,
        },
        "manifest": {
            "byte_count": manifest["byte_count"],
            "empty_line_count": manifest["empty_line_count"],
            "record_count": manifest["record_count"],
            "ingestion_state": manifest["ingestion_state"],
            "verification_level": manifest["verification_level"],
            "source_contract": manifest["source_contract"],
            "full_source_hash": manifest["full_source_hash"],
            "input_evidence_hash": manifest["input_evidence_hash"],
            "output_stream_hash": manifest["output_stream_hash"],
            "manifest_hash": manifest["manifest_hash"],
            "replay_id": manifest["replay_id"],
            "manifest_bytes": len(manifest_bytes),
            "canonical_format": verified.get("canonical_format"),
        },
        "bleed_work_dir": str(binary_workload_dir),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=DEFAULT_BINARY)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--work-dir", type=Path, default=None)
    parser.add_argument(
        "--keep",
        action="store_true",
        help="keep generated datasets and stores in the work directory",
    )
    args = parser.parse_args(argv)

    binary = args.binary.resolve()
    if not binary.is_file():
        print(
            f"error: release binary not found at {binary}; run "
            "`cargo build --release --locked` first",
            file=sys.stderr,
        )
        return 2

    if args.work_dir is None:
        parent = Path("/tmp/opencode")
        if parent.is_dir():
            work_dir = Path(tempfile.mkdtemp(prefix="aegis-bench-", dir=parent))
        else:
            work_dir = Path(tempfile.mkdtemp(prefix="aegis-bench-"))
    else:
        work_dir = args.work_dir.resolve()
        if work_dir.exists():
            shutil.rmtree(work_dir)
        work_dir.mkdir(parents=True)
    args.work_dir = work_dir

    try:
        results = {
            "schema": "aegis.phase4.benchmark.v1",
            "date_utc": _datetime.datetime.now(_datetime.timezone.utc).isoformat(),
            "method": "single invocation per operation via /usr/bin/time -f '%e %U %S %M'",
            "environment": {
                "platform": platform.platform(),
                "kernel": platform.release(),
                "architecture": platform.machine(),
                "cpu_model": cpu_model(),
                "cpu_count_affinity": len(os.sched_getaffinity(0))
                if hasattr(os, "sched_getaffinity")
                else os.cpu_count(),
                "rustc": rustc_version(),
                "git_head": git_head(),
                "binary": str(args.binary),
                "binary_sha256": sha256_file(binary),
            },
            "commands": {
                "build": "cargo build --release --locked",
                "runner": "python3 scripts/benchmark_phase4.py --output docs/phase4/benchmark-results.json",
                "workloads": {
                    "empty": "0 bytes",
                    "one_record": "b'{\"a\":1}\\n'",
                    "1000_records": '1000 lines of \'{"a":<index>,"b":2}\\n\', index 0..999',
                    "100000_records": '100000 lines of \'{"a":<index>,"b":2}\\n\', index 0..99999',
                    "max_record_1MiB": 'one 1,048,000-byte JSON payload \'{"pad":"aaa..."}\' + LF',
                    "crlf_heavy_1000": "1000 CRLF lines; every third line is empty, otherwise '{\"a\":<index>}\\r\\n'",
                    "legacy_1000": "1000_records dataset, modern ingest, source tables dropped then explicit `store migrate`",
                },
            },
            "workloads": [],
        }
        for spec in make_workloads():
            print(f"running workload {spec['name']}...", file=sys.stderr)
            workload = run_workload(binary, args.work_dir, spec)
            workload.pop("bleed_work_dir", None)
            results["workloads"].append(workload)
            manifest = workload["manifest"]
            measurements = workload["measurements"]
            print(
                "  replay={:.4f}s reconstruct={:.4f}s verify={:.4f}s".format(
                    measurements["replay_with_manifest"]["wall_s"],
                    measurements["reconstruct"]["wall_s"],
                    measurements["verify_replay_with_output"]["wall_s"],
                )
                + f" manifest_hash={manifest['manifest_hash']}",
                file=sys.stderr,
            )
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {args.output}", file=sys.stderr)
        return 0
    finally:
        if args.keep:
            print(f"kept work directory: {args.work_dir}", file=sys.stderr)
        else:
            shutil.rmtree(args.work_dir, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
