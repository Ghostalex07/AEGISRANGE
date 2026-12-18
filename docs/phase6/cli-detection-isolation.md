# CLI Guide: Detection Backend Isolation and Limits

Phase 6.4 extends `aegis detection run` with optional execution isolation and trusted operator resource controls. See [cli-detection.md](cli-detection.md) for the base validate/run/compare workflow and contracts.

## Isolated run

```sh
aegis detection run experiment.json \
  --stage raw \
  --backend /path/to/Zircolite \
  --outcome /tmp/isolated-outcome.json \
  --isolation isolated \
  --format json
```

- `--isolation trusted` is the default and preserves Phase 6.3 behavior and `aegis.detection.outcome/v1`.
- `--isolation isolated` requires exact supported Bubblewrap `0.9.0` and util-linux `prlimit` `2.39.3` on the host; unavailable/wrong versions, namespace errors or invalid limits are exit 35 with no outcome and **no fallback** to trusted mode.
- Isolated outcomes use `aegis.detection.outcome/v2` and include `execution_profile` (mechanism, tool versions, isolation profile, filesystem/network models and resource limits). The reader accepts v1 and v2 outcomes. Comparison requires a uniform execution profile across all stages (all trusted v1 or all isolated v2); mixing profiles exits 36.
- Existing path/alias protections apply in both modes. Isolated output files are read back only after symlink/workspace validation; isolated `/work` and `/tmp` live on a separate `/dev/shm` workspace whose `st_dev` is verified distinct from input/rules/backend/`_internal` so hardlinks cannot bypass read-only binds.

## Trusted operator options and bounds

| Flag | Default | Bounds/meaning |
|---|---:|---|
| `--timeout-seconds` | 120 | 1–3600 wall-clock timeout; process group killed on expiry |
| `--sandbox-memory-mib` | 1024 | 128–4096 MiB address-space limit (`RLIMIT_AS`) |
| `--sandbox-cpu-seconds` | 300 | 1–3600 s CPU-time limit (`RLIMIT_CPU`) |
| `--sandbox-file-size-mib` | 32 | 1–256 MiB max file size (`RLIMIT_FSIZE`) |
| `--sandbox-open-files` | 256 | 32–4096 open descriptors (`RLIMIT_NOFILE`) |
| `--sandbox-max-processes` | 256 | 32–4096 processes (`RLIMIT_NPROC` inside namespace) |
| `--sandbox-workspace-mib` | 64 | 4–1024 MiB private workspace byte guard |
| `--sandbox-max-workspace-files` | 256 | 16–4096 private workspace file-count guard |

Out-of-range CLI values exit 2 (usage). API callers use `DetectionRunOptions`/`DetectionIsolationLimits::validate()`; invalid limits fail before execution. Limits are never accepted from experiment JSON.

Text output includes `execution_profile` and `execution_limits` lines for isolated runs; JSON output contains the complete canonical manifest. Outcome destination files must be new; existing/symlink targets and aliases to pipeline artifacts, backend, stage stores or SQLite sidecars fail with exit 3.

## Exit codes

Existing detection exits remain: 0 success, 2 CLI usage, 3 IO/path conflict, 34 invalid experiment, 35 execution/isolation failure, 36 outcome invalid; inherited evidence/capture exits are unchanged.
