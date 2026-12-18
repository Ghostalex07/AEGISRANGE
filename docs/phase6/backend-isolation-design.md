# Backend Isolation Design

This document describes the implemented Phase 6.4 isolated execution boundary for the optional local detection backend. It is a design/implementation record, not a claim of complete sandbox security.

## Modes

| Mode | Selection | Outcome contract | Boundary |
|---|---|---|---|
| Trusted | default / `--isolation trusted` | `aegis.detection.outcome/v1` (Phase 6.3 exact schema) | Operator-trusted local process; private cwd, cleared env, timeout/output polling and process-group kill only. Not a sandbox. |
| Isolated | explicit `--isolation isolated` | `aegis.detection.outcome/v2` with `execution_profile` | Optional Bubblewrap + `prlimit` sandbox. Fails closed if unavailable or launch fails; never falls back to trusted. |

## Workspace layout

Before launch, AEGISRANGE creates a private per-run temporary directory containing:

- `input/input.jsonl` — deterministic projection of the verified stage records (non-empty payload + LF; empty lines omitted and counted), mounted read-only at `/input/input.jsonl`;
- `input/rules.yml` — exact validated ruleset bytes copied into the run, mounted read-only at `/input/rules.yml`;
- `work/` — writable sandbox `/work`; host-side stdout/stderr files and version probe files are outside `/work` and not visible to the backend;
- `work/tmp/` — private `/tmp` bind mount for `TMPDIR=/tmp` and writable scratch; also under the workspace file/byte guard.

The backend runs with `HOME=/work`, `TMPDIR=/tmp`, `TZ=UTC`, `LANG=C`, `LC_ALL=C`, `PYTHONHASHSEED=0`, `PYTHONDONTWRITEBYTECODE=1` and `PATH=/usr/bin:/bin`, inside a cleared environment.

## Command construction

Inputs are validated before any process launch. `build_isolated_launch` constructs argv arrays without a shell:

1. Outer `/usr/bin/prlimit` applies `--as=<memory_bytes>`, `--cpu=<cpu_seconds>`, `--fsize=<file_size_bytes>`, `--nofile=<open_files>`, `--core=0` to the Bubblewrap process tree.
2. `/usr/bin/bwrap` launches with:
   `--unshare-all --unshare-user --disable-userns --die-with-parent --new-session --cap-drop ALL`.
3. Read-only `/usr/lib`, optional `/usr/lib64`, `/usr/bin`; symlinks `/bin -> usr/bin`, `/lib -> usr/lib`, optional `/lib64 -> usr/lib64`; optional read-only `/etc/ld.so.cache`, `/etc/passwd`, `/etc/group`.
4. `--proc /proc`, `--dev /dev`.
5. `--bind <work> /work`, `--bind <work>/tmp /tmp`.
6. `--ro-bind <input.jsonl> /input/input.jsonl`, `--ro-bind <rules.yml> /input/rules.yml`.
7. `--ro-bind <backend> /opt/zircolite/<filename>` and, when present as a plain non-symlink directory, `--ro-bind <backend_parent>/_internal /opt/zircolite/_internal`.
8. `--chdir /work`, `--clearenv`, fixed `--setenv` pairs.
9. Discovered host `prlimit` is read-only bound at `/opt/aegis-tools/prlimit`; command inside the namespace: `/opt/aegis-tools/prlimit --nproc=<max_processes> -- /opt/zircolite/<filename> <backend args>`. Outer prlimit (as/cpu/fsize/nofile/core) wraps bwrap; nproc is applied inside the namespace to avoid breaking unprivileged user-namespace creation.

`RLIMIT_NPROC` is set inside the new user/PID namespace because an outer low `RLIMIT_NPROC` caused unprivileged Bubblewrap user-namespace creation to fail with `EAGAIN` on the tested host.

## Host-to-sandbox and sandbox-to-host boundaries

- The host evidence stores, pipeline bundle, experiment, backend parent directory, home directory and unrelated temp trees are **not** bind-mounted.
- Host namespace paths `/work` and `/tmp` are backed by a private 0700 workspace under `/dev/shm`; startup verifies its `st_dev` differs from the input/rules temp directory, backend executable and `_internal` runtime (failing closed otherwise) so hardlink/`linkat` cannot create writable aliases to read-only inodes. A symlink created inside the workspace cannot resolve host paths; final workspace validation rejects symlinks, hardlinked regular files (`nlink > 1`), special files and excessive entries/depth before host output reads.
- Output files (`detections.json`, `performance.json`) are opened on the host only after exit/timeout cleanup and after symlink/workspace validation; regular-file size checks and bounded reads remain in force.
- Executable and ruleset bytes are hashed before/after using the existing Phase 6.3 BLAKE3 consistency domains. Read-only mounts prevent in-sandbox modification; host-side concurrent changes remain a documented operator-trusted-parent TOCTOU limit.

## Resource limits

Defaults (validated trusted operator inputs; never experiment fields):

| Limit | Default | Bounds | Enforcement |
|---|---:|---|---|
| Wall timeout | 120 s | 1–3600 s CLI/API | Parent polling + process-group SIGKILL |
| CPU time | 300 s | 1–3600 s | `prlimit --cpu` |
| Address space | 1 GiB | 128 MiB–4 GiB | `prlimit --as` |
| Max file size | 32 MiB | 1–256 MiB | `prlimit --fsize` + output caps |
| Open files | 256 | 32–4096 | `prlimit --nofile` |
| Processes | 256 | 32–4096 | inner `prlimit --nproc` |
| Workspace bytes | 64 MiB | 4 MiB–1 GiB | Parent workspace guard |
| Workspace files | 256 | 16–4096 | Parent workspace guard |

Workspace guards and output-size polling are polling-based and therefore best-effort between poll intervals; kernel file-size/CPU/address-space limits provide stronger enforcement. Per-run cgroup v2 accounting was not available to unprivileged uid 1000 on the tested host and is not claimed.

## Failure behavior

Without tools, without unprivileged user namespaces, on invalid limits, launch failure, symlink residue, workspace limit violation, backend launch failure or timeout, isolated mode returns detection execution failure (exit 35) and publishes no outcome. There is no fallback to trusted mode. Existing trusted-mode contract and exit behavior remain unchanged.
