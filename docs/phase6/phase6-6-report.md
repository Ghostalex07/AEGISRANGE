# Phase 6.4 Implementation Report — Detection Backend Isolation, Trust Hardening & Adversarial Validation

Date: 2026-12-18
Baseline: `5ad68d55eb225901409627599b92bc70ebe79319` (`feat(phase6.3): evaluate local detection backend and impact`)
Status: implementation, testing, real-backend validation, benchmark, audit disposition and documentation complete; commit/push/CI evidence recorded in the delivery report.

## A. Executive summary and verdict

**Verdict: PASS for the documented bounded isolation profile.**

Phase 6.4 adds an optional, explicit `isolated` execution mode for the Phase 6.3 local Zircolite integration. It uses host-provided Bubblewrap (`bwrap`) and util-linux `prlimit`; neither is vendored or installed by AEGISRANGE and neither becomes a CI or project dependency. Trusted execution remains the default and its Phase 6.3 v1 behavior is unchanged. Explicit isolated mode fails closed if required tools, permissions or namespaces are unavailable; there is no silent fallback to trusted mode.

The isolated profile is demonstrated by deterministic adversarial fake-backend tests and by real Zircolite v4.11.0 execution:

- minimal read-only root containing only `/usr/lib`, `/usr/lib64` (if present), `/usr/bin`, standard symlinks and optional `/etc/ld.so.cache`, `/etc/passwd`, `/etc/group`; the backend executable and optional plain `_internal` directory read-only at `/opt/zircolite`; read-only input/rules at `/input`; private writable `/work` and private `/tmp` backed by a separate `/dev/shm` 0700 workspace verified by `st_dev` to prevent hardlink escape; `/proc` and `/dev` in new namespaces;
- independent user, mount, PID, IPC, UTS and network namespaces (`--unshare-all --unshare-user --disable-userns`), no Linux capabilities (`--cap-drop ALL`), `--die-with-parent`, `--new-session`;
- no host home, host `/tmp`, `/var`, `/run`, `/sys`, `/etc/resolv.conf`, `/etc/ssl` or arbitrary mounts; no host network, host loopback or DNS;
- kernel resource limits via outer `prlimit` (`RLIMIT_AS`, `RLIMIT_CPU`, `RLIMIT_FSIZE`, `RLIMIT_NOFILE`, `RLIMIT_CORE=0`) and inner `/opt/aegis-tools/prlimit --nproc` applied inside the sandbox namespaces (discovered host binary bound read-only, exact supported version required), plus wall timeout, process-group termination and workspace file/byte guards;
- trusted mode emits `aegis.detection.outcome/v1` exactly as Phase 6.3; isolated mode emits `aegis.detection.outcome/v2` with a strict `execution_profile` recording mechanism/version, model, timeout and limits. The reader accepts both v1 and v2; v2 golden hash/id are pinned;
- existing 441 tests and all Phase 5/6.1/6.2/6.3 contracts/exit codes remain intact; 16 new tests bring the suite to **457 passing**.

This is **not** a complete sandbox, kernel-exploit defence, seccomp policy, MAC policy, formal verification, external penetration test or production certification. A malicious operator-trusted backend can still fabricate valid-looking detections. See §S and §U.

## B. Initial repository state and baseline

- Branch `main`, clean working tree synchronized with `origin/main`, HEAD `5ad68d55eb225901409627599b92bc70ebe79319`; baseline ancestor confirmed.
- Read `AGENTS.md`, Phase 6.3 report, ADR-0026, backend evaluation, experiment contract, outcome manifest, CLI, trust and benchmark docs, `src/detection.rs`, CLI detection command, fake-backend tests and CI workflow.
- Host: Linux 6.8 x86_64, unprivileged user namespaces enabled; `/usr/bin/bwrap` Bubblewrap 0.9.0, `/usr/bin/prlimit` util-linux 2.39.3, `firejail`, `unshare`, `strace` available for evaluation. No host configuration, sudo or system security setting was changed.

## C. Threat model

Assets: original SQLite evidence stores, pipeline/experiment/ruleset/source files, unrelated host files and home directory, credentials/environment, host network services and internet, host process table/resources, outcome publication target and integrity of backend/ruleset/input during execution.

Adversaries considered:
- compromised or malicious backend executable selected by the operator (untrusted native code running with operator uid inside the sandbox);
- ruleset/input attempting to induce unauthorized reads/writes or network access;
- accidental backend writes outside its workspace, excessive output/files/memory/CPU/processes or lingering children;
- concurrent file replacement/aliasing/TOCTOU by host actors (partially mitigated; see §K/§S).

Out of scope / not claimed: kernel or user-namespace 0-day exploits, side channels, physical/hardware attacks, malicious `bwrap`/`prlimit` host tools, malicious operator, compromised host kernel, seccomp syscall filtering, cgroup/disk quota enforcement, authenticity of backend or outcome (hash/version is consistency metadata, not signature).

## D. Linux isolation research

Evaluated mechanisms available without privileged daemons/new Rust dependencies:
- **Bubblewrap (`bwrap`)**: unprivileged user/mount/PID/network namespaces, mount construction, `--die-with-parent`, `--disable-userns`, `--cap-drop ALL`; no root daemon required; practical on Ubuntu with unprivileged user namespaces enabled.
- **`unshare`/`nsenter` manually**: more shell/mount setup, easier to misconfigure, no integrated safe `--die-with-parent`/new-session semantics.
- **`firejail`**: large setuid/helper footprint and profile complexity; not required.
- **`systemd-run` scopes/cgroups**: user session/cgroup delegation not guaranteed; unprivileged cgroup v2 writable quotas were unavailable on host.
- **seccomp/AppArmor/SELinux**: no existing dependency/helper and no host policy assumptions; deferred.
- **containers (Docker/Podman)**: prohibited as mandatory and excessive for local laptop constraints.
- **plain `prlimit` + temp cwd**: no filesystem/network isolation; insufficient alone.

Selected: optional Bubblewrap 0.9.0 with util-linux prlimit 2.39.3; discovered via fixed trusted paths. Research/tests confirmed `RLIMIT_NPROC` must be applied after namespace creation (inside `bwrap`), because wrapping `bwrap` with low `RLIMIT_NPROC` causes `Creating new namespace failed: Resource temporarily unavailable`.

## E. Candidate comparison and selection

| Candidate | Isolation | Privileges/deps | Decision |
|---|---|---|---|
| Bubblewrap + prlimit | mount/PID/user/net/IPC/UTS namespaces, minimal root, `--die-with-parent`, rlimits | unprivileged; optional host utilities; no Cargo dependency | **Selected** |
| Firejail | profiles, namespaces | larger setuid/helper surface, profile sprawl | Rejected |
| systemd-run/cgroup v2 | scoped resources | requires delegated cgroup/user session; not reliably unprivileged | Deferred/not relied on |
| `unshare` scripts | namespaces | error-prone manual mount/cleanup | Rejected |
| seccomp/AppArmor | syscall/MAC | extra policy tooling/assumptions | Deferred |
| Trusted-only Phase 6.3 | process group + timeout only | already present | Retained as explicit trusted compatibility mode |

## F. Architecture and ADR

ADR-0027: `docs/decisions/0027-detection-backend-isolation-and-trust-hardening.md`.

New module `src/detection_isolation.rs` provides isolation types, limit validation, tool discovery/version parsing and deterministic Bubblewrap/prlimit command construction. `src/detection.rs` exposes `DetectionIsolationMode`, `DetectionIsolationLimits`, `DetectionRunOptions`, `DetectionExecutionProfile` and `detection_run_with_options`; existing `detection_run`/`detection_run_with_timeout` remain trusted-compatible wrappers. `src/cli.rs` adds explicit CLI options and renders v2 profile in text; JSON remains canonical.

No database migration, Cargo dependency, unsafe code, arbitrary command execution from experiment JSON, signing/key management or network service was added.

## G. Execution modes and backward compatibility

- **Trusted (default)**: Phase 6.3 behavior, `aegis.detection.outcome/v1`, exact fields preserved; operator explicitly trusts backend/host.
- **Isolated**: explicit `--isolation isolated` or `DetectionIsolationMode::Isolated`; requires Bubblewrap/prlimit; unavailable tools, namespace failure or invalid limits fail closed with exit 35 (`DETECTION_EXECUTION_FAILED`), never fallback.
- **Reader compatibility**: `detection_read_outcome` accepts v1 and v2 strictly. v1 rejects `execution_profile`; v2 requires exact strict profile. v1 golden tests remain; v2 golden body hash `blake3:b8338c397e4edf4a86a75e1a3f1aa552d9cb8dad36c5823a3fbb4a153ebaba58`, outcome id `out_7359248ffda129c5030be9f3654c587d`.
- `detection compare` accepts complete validated outcomes of either mode and reports semantic changes; outcome IDs differ when v2 profile metadata is part of canonical identity. This is documented compatibility, not a hidden downgrade.

## H. Filesystem isolation

Bubblewrap starts an empty mount namespace: read-only `/usr/lib`, `/usr/lib64` (when host path exists), `/usr/bin`, symlinks `/bin -> usr/bin`, `/lib -> usr/lib`, optional `/lib64 -> usr/lib64`, optional minimal `/etc/ld.so.cache`, `/etc/passwd`, `/etc/group`, `/proc`, `/dev`, writable `/work` and private `/tmp` backed by a separate `/dev/shm` 0700 workspace whose `st_dev` is verified distinct from input/rules/backend/`_internal` (preventing hardlink-based write-through), read-only `/input/input.jsonl` and `/input/rules.yml`, read-only backend executable file at `/opt/zircolite/<name>` and optional plain `_internal` directory at `/opt/zircolite/_internal`. No host root/home/tmp/var/run/sys/ssl/resolv.conf is mounted. Host evidence stores, experiment, pipeline and outcome destination are not mounted. Backend cannot modify read-only input/rules/backend; attempts fail. Backend-created symlinks cannot escape the mount namespace; host rejects any symlink in the sandbox workspace after isolated execution and rejects symlink output paths. Workspace symlink rejection and path-aware host reads are tested.

## I. Network isolation

`--unshare-all --unshare-user --disable-userns` creates a new network namespace with only namespace loopback and no host/external routes. No `/etc/resolv.conf` or `/etc/hosts` is mounted. Verified adversarial test: backend attempting host loopback listener connection, external `192.0.2.1:9` connection and DNS `getaddrinfo("example.invalid")` succeeds only in trusted positive control; isolated mode blocks all and no connection reaches host listener. No network access is required for the pinned offline Zircolite workload.

## J. Process lifecycle and resource controls

Explicit trusted defaults: wall timeout 120 s (1..3600), CPU 300 s, memory 1 GiB, file size 32 MiB, open files 256, max processes 256, workspace 64 MiB, max workspace files 256; validated bounded CLI flags (`--timeout-seconds`, `--sandbox-memory-mib`, `--sandbox-cpu-seconds`, `--sandbox-file-size-mib`, `--sandbox-open-files`, `--sandbox-max-processes`, `--sandbox-workspace-mib`, `--sandbox-max-workspace-files`) are operator-only trusted inputs; experiment JSON cannot set them. Outer `prlimit` enforces AS/CPU/FSIZE/NOFILE/CORE; inner `/opt/aegis-tools/prlimit --nproc=<N>` inside sandbox (read-only bind of the discovered host `prlimit`) enforces process count; wall-clock poll and output-file/workspace byte/file guards kill process tree on violation; Unix process group + `bwrap --die-with-parent` + `--new-session` terminate children/grandchildren; scratch directories removed best-effort. Tested CPU busy loop, 512 MiB allocation under 256 MiB limit, timeout with marker grandchild, workspace file/size limits, special FIFO rejection, hardlink attempts against input/rules/backend, symlink cleanup and kernel-exposed `/proc/self/limits` values (7/256MiB/1MiB/64/64/0); no residual marker process observed.

Limitations: no cgroup quotas; memory/process/disk enforcement is per-kernel-rlimit/polling at 25 ms intervals, so transient overshoot/search possible; no seccomp; `RLIMIT_NPROC` is per-UID, not per-sandbox on all kernels; workspace file count/bytes are polled not quota-enforced; `RLIMIT_FSIZE`/watch checks may terminate with signal; descendant cleanup tested for common cases, not hostile fork-bomb exhaustion of host.

## K. Executable and ruleset integrity

Backend path is operator-supplied; canonical regular non-symlink executable validated, bounded ≤16 MiB, hashed with BLAKE3 domain `aegis.detection.backend-executable.v1` before/after execution; changed executable fails. Isolated mode mounts only executable + optional plain `_internal` read-only, preventing backend self-modification; trusted mode remains vulnerable to backend self-write but post-hash detects changes. Ruleset exact bytes hashed before run; rules copy read-only in isolated mode and read-only bind prevents modification; input projection hashed and read-only bound. Symlink/hardlink/path alias conflicts checked before outcome publication against experiment/pipeline/ruleset/backend/all stage stores and SQLite sidecars. Residual: host-side replacement during execution (TOCTOU) cannot be fully eliminated with path-based hashing; selected tools/backend are operator-trusted; hash/version banner/checksum demonstrate consistency only, not authenticity or upstream provenance (no upstream signature was verified/assumed).

## L. Outcome provenance and trust

v2 outcome adds strict `execution_profile` with: `isolation`, `mechanism`, `mechanism_version`, `resource_mechanism`, `resource_mechanism_version`, `profile`, `filesystem_model`, `network_model`, `private_tmp`, `network_isolated`, `wall_timeout_seconds`, `resource_limits` (CPU/memory/file size/open files/processes/workspace bytes/files). `backend_executable_hash`, ruleset/stage evidence/projection hashes, backend config/version, status/completeness remain bound in both versions. v2 canonical outcome id covers profile; v1 reader preserved. Profile metadata is reproducible configuration metadata, not attestation: it does not prove actual isolation if tools are compromised or kernel compromised, and a malicious backend can fabricate detection results. No decorative signature field was added.

## M. Adversarial tests and exact results

`tests/phase6_4_isolation.rs` (7 tests) and module tests (4) exercise:
- filesystem attacks: read host-only secret, enumerate `/home`, read unrelated host temp dir, write `/usr/lib`, modify read-only input/rules/backend, write host outcome path, create/cross symlink escape; isolated all blocked and outcome complete; trusted positive control observes host secret and errors exit 35; host files unchanged.
- network attacks: trusted loopback connection succeeds (control error 35); isolated loopback/external/DNS all fail, no listener accept; isolated outcome complete.
- symlink output rejected exit 35; workspace max 16 files with 80-file backend rejected exit 35; file size limit 1 MiB vs 2 MiB backend rejected exit 35; no outcome published.
- memory 256 MiB vs 512 MiB allocation caught by backend and outcome complete; CPU 1 s busy loop rejected exit 35 < 8 s; timeout 1 s with grandchild marker rejected exit 35 and no residual `/proc/*/cmdline` marker; isolated self-modify backend attempt remains complete due read-only mount.
- v2 profile/v1 reader compatibility; CLI isolated JSON/text and invalid limit exit 2; golden v2 vector; tool missing/version parsing/limits validation unit tests.
- Tests use synthetic temp files/harmless endpoints only; no credentials/home contents accessed.

## N. Real Zircolite execution results

Real Zircolite v4.11.0 on Phase 6.3 fixture (`/tmp/opencode/phase63-real-e2e`) ran trusted and isolated for raw/collector/indexer. Trusted raw outcome SHA-256 `8ad725c8019ae4d6410a6ee0af415b1dce5ba8d423311e4b123c36323daabd74`; isolated raw outcome SHA-256 `bf6fc05449603e79aa4f8926afc0a3b863b00b89bbf0846b3c95d590b5f48132`; repeated raw runs per mode byte-identical (trusted collector `db35ef08...`, indexer `127f5529...`; isolated collector `5974be09...`, indexer `e7668f22...`). Semantic fields match across all three stages (status, backend identity/config/executable hashes, rules, matches, projections, evidence/experiment/pipeline/ruleset hashes, counts, events, rule errors; raw 4 rules/5 matches, collector 3/4, indexer 2/2). Expected security differences: trusted v1 vs isolated v2 profile/outcome_id; compare report differs only in stage outcome IDs and the one additional isolated-mode limitation (telemetry/first-boundary/change summaries equal: 2 boundaries, 8 rule-change entries, 4 changed, preserved 5, lost 3, gained 1, lost-without-correspondence 1, ambiguous 0). Before/after fixture file hashes unchanged; no SQLite sidecars; no residual Zircolite processes; real minimal sandbox uses executable + `_internal` + minimal `/usr` `/etc` subset only.

## O. Trusted versus isolated benchmarks

Script: `scripts/benchmark_phase6_4.py`; methodology: `docs/phase6/isolation-benchmarking.md`; raw results: `docs/phase6/isolation-benchmark-results.json`. Five Phase 6.3 workloads × 3 repetitions; same release binary/backend/dataset/rules/host; trusted v1 vs isolated v2. Metrics per mode: validate, summed per-stage `detection run`, compare wall/user/system/max RSS, per-stage medians, determinism and cross-mode semantic equality; isolation overhead computed. Setup/ingestion/sealing excluded; per-run temp workspace creation/cleanup included in wall time; peak temp disk not instrumented; single-host observations, no CPU pinning/warmup, not production throughput. Final raw results: [isolation-benchmark-results.json](isolation-benchmark-results.json) (generated `2026-12-18T11:24:47Z`; release binary SHA-256 `4ba0e27f6db75b63490d1882044dd3f04e30e58818624790ed9d1f9ea219f85b`; Zircolite executable SHA-256 `a3fcac6849f4a54a3a74c0ac33a6bf050d4b61de687ef775195510167336b768`; git base `5ad68d55...`, dirty tree because the benchmark pins the final release binary). All five workloads reported `cross_mode_semantics_equal: true`, semantic determinism and compare determinism true.

| Workload | Trusted run total wall s / peak RSS KiB | Isolated run total wall s / peak RSS KiB | Trusted compare s | Isolated compare s | Isolated - trusted wall s | Ratio |
|---|---:|---:|---:|---:|---:|---:|
| small_three_stage (3 stages, 20 records, 5 rules) | 2.45 / 69,680 | 2.54 / 18,448 | 0.01 | 0.01 | +0.09 | 1.0367 |
| medium_three_stage (3 stages, 200 records, 5 rules) | 2.40 / 69,736 | 2.60 / 18,816 | 0.04 | 0.04 | +0.20 | 1.0833 |
| larger_three_stage (3 stages, 1,000 records, 5 rules) | 2.54 / 69,964 | 2.78 / 20,004 | 0.16 | 0.16 | +0.24 | 1.0945 |
| many_rules_three_stage (3 stages, 200 records, 40 rules) | 2.40 / 69,820 | 2.95 / 18,612 | 0.03 | 0.04 | +0.55 | 1.2292 |
| four_stage (4 stages, 200 records, 5 rules) | 3.48 / 69,680 | 3.52 / 18,868 | 0.05 | 0.05 | +0.04 | 1.0115 |

Interpretation: for these small local workloads, external Zircolite startup dominates. Isolated run-total medians were 0.04–0.55 s higher (about 1.2–22.9% overhead) in all five workloads; compare remained <=0.16 s. The observed outer-process peak RSS was about 18–20 MiB isolated versus about 70 MiB trusted; this is recorded as an observation of the measured process entry and is not presented as proof of a general memory reduction (the backend is the same executable, and RSS accounting across namespaces/process trees was not separately micro-instrumented). These are local observations without CPU pinning or warmup, not production throughput guarantees.

## P. Independent audit findings

Independent `security-auditor` review was **static-only** because shell/runtime access was denied to the auditor (`permission denied: shell`); source inspection was performed and the operator executed all tests, real backend runs, benchmarks and gates. **No Critical findings.**

| Severity | Finding | Disposition |
|---|---|---|
| High | Hardlink escape against read-only bind mounts (writable `/work` on the same filesystem could `link(2)`/`linkat` read-only input/rules/backend/`_internal` inodes and write through them). | **Fixed.** Isolated work/tmp now live in a separate `/dev/shm` 0700 workspace; startup verifies distinct `st_dev` from input/rules/backend/`_internal` and fails closed otherwise. Final workspace validation rejects symlinks, hardlinked regular files (`nlink > 1`) and special files. Adversarial `fs-attack` now attempts hardlinks to input, rules and backend and only succeeds when those attempts fail. |
| Medium | Workspace guard counted only regular files, ignored directories/special files and recursive depth was unbounded; polling can overshoot transiently. | **Fixed/mitigated.** Iterative bounded traversal counts all entries (directories, files, symlinks, special), rejects special files and hardlinks, caps depth at 32 and entry count; final post-run check rejects symlinks/hardlinks/special. Polling overshoot remains a documented limit because unprivileged filesystem quotas/cgroup fs controls are unavailable without host configuration. |
| Medium | RLIMIT_CPU/RLIMIT_AS are per-process, not aggregate across forked children; max_processes bounds process count. | **Partially mitigated / documented.** Outer prlimit enforces AS/CPU/FSIZE/NOFILE/CORE; inner prlimit enforces NPROC inside namespaces; timeout/output/workspace polling and process-group kill bound lifetime and output. No aggregate cgroup v2 memory/CPU accounting is claimed (uid1000 cannot manage cgroups on target host); residual documented in report/trust docs. |
| Low | Tool versions were only syntactically validated; inner `/usr/bin/prlimit` hardcoded; `_internal` metadata errors ignored. | **Fixed.** Exact supported versions `bubblewrap 0.9.0` and util-linux `2.39.3` are required; discovered prlimit is bind-mounted read-only at `/opt/aegis-tools/prlimit` and invoked inside; `_internal` NotFound is skipped while other metadata errors fail closed; unit tests reject unsupported versions. |
| Low | V2 profile version fields accepted loose printable strings; compare ignored differing profiles and always used generic limitations. | **Fixed.** Profile parser requires exact supported mechanism/resource versions; `detection compare` requires uniform execution profile across all stages (mixed v1/v2 or differing profiles exit 36) and appends an isolated-mode observational limitation. Tests cover malformed metadata and mixed profiles. |
| Low | Undeletable workspace residue on chmod attacks; cleanup errors ignored. | **Fixed best-effort.** TempDirGuard Drop recursively restores owner permissions and retries removal; forced cleanup remains best-effort and crash/chmod residue is documented as plaintext. |
| Low | Version probe/backend version outputs were not size-watched. | **Fixed.** Both probes and backend version runs pass 64 KiB stdout/stderr watched limits. |
| Low | Trusted-mode process-group kill can be escaped by `setsid`/group changes; isolated mode relies on PID namespace teardown. | **Accepted documented limitation.** Trusted mode remains operator-trusted compatibility; isolated timeout test verifies no residual grandchild carrying a marker remains in host `/proc` after timeout. |
| Low | Documentation contradiction on sandboxing/network isolation; test gaps and weak assertion. | **Fixed.** Trust docs/report/ADR updated; regression tests added for hardlink attempts, special workspace FIFO, missing/unsupported tool versions, malformed v2 profile / v1 extra profile, mixed-profile comparison, backend modification during execution, kernel `/proc/self/limits` visibility and tightened assertions. |
| Info | `_internal` runtime tree is ~206 MiB and contains at least one symlink; full hashing was not added. | **Accepted documented residual.** `_internal` is exposed read-only in the isolated mount namespace and separate-filesystem workspace blocks hardlink writes; host-side TOCTOU on the operator-trusted Zircolite tree remains under the trusted-operator model and is stated in the trust model. |

## Q. Documentation changes

Created: ADR-0027; `phase6-6-report.md`; `backend-isolation-design.md`; `backend-execution-trust-model.md`; `linux-isolation-requirements.md`; `cli-detection-isolation.md`; `adversarial-testing-guide.md`; `isolation-benchmarking.md`; `isolation-benchmark-results.json`. Updated live docs index/README/README.es/AGENTS/SECURITY in this phase; historical reports unchanged.

## R. Git commit, push and CI

Implementation committed on `main` with Phase 6.4 scope; push to `origin/main` and GitHub Actions verification recorded in final delivery response. No force push/history rewrite; no Cargo/dependency/SQLite schema/MSRV/unsafe/historical contract changes.

## S. Explicit residual risks

- Not a complete sandbox: no seccomp/AppArmor/SELinux/MAC, no cgroup memory/CPU/disk quotas; polling limits have overshoot windows; kernel/user-namespace/bwrap/prlimit vulnerabilities remain.
- Malicious/compromised backend can fabricate valid-looking outcome JSON; hashes/version/profile not authenticity or signature proof; no upstream signing claim.
- Host-side TOCTOU/replacement of operator-trusted backend or tools between checks cannot be fully excluded; hash recheck detects observed change only.
- Trusted mode retains host access by design; only explicit isolated mode reduces it.
- Network isolation verified in tests; no DNS/network access claim beyond namespace behavior; no traffic auditing/logging.
- Workspace temps (input projection/rules copy/backend outputs/logs) reside in private temp and removed best-effort; crash residue may remain plaintext; no secure erase claim.
- Only Zircolite v4.11.0 local profile validated; arbitrary backends may need extra read-only runtime files not exposed; fail closed if they fail.

## T. Implemented / tested / independently reviewed / documented / deferred separation

- Implemented: explicit isolated mode, Bubblewrap/prlimit builder and tool fail-closed discovery, minimal mount/network/process/resource profile, v2 execution profile and v1+v2 reader, CLI flags/rendering, adversarial fake suite, benchmark script.
- Tested: 457 local tests (16 new), adversarial fs/network/symlink/workspace/memory/CPU/timeout/self-modify cases, real Zircolite trusted+isolated determinism/immutability/no-sidecar/no-residual, golden v2 vector, CLI bounds; fmt/clippy/full test/release gates.
- Independently reviewed: static-only `security-auditor` review (shell permission denied; operator reran all gates and runtime tests); no Critical findings; High hardlink escape fixed, Medium/Low findings fixed or explicitly dispositioned in §P.
- Documented: ADR-0027 and Phase 6.4 docs/report/live index updates.
- Deferred/not implemented: seccomp/MAC/cgroup quotas, other backends, sandbox for non-detection commands, signing/authenticity, vendorized backend, GUI/network/distributed services, kernel exploit resistance, production certification.

## U. Recommendation for Phase 6.5

Conditional continuation: keep isolated mode explicit and opt-in with host prerequisites documented; do not claim complete sandbox or production certification. Before broadening use: prefer adding seccomp/allowlist or cgroup quotas only if justified and unprivileged-feasible; expand real-backend validation to additional environments/hosts; retain trusted default compatibility; keep backend/outcomes strictly observational; conduct independent runtime penetration testing. Proceed to Phase 6.5 only with explicit authorization and scope limited to hardening/testing rather than additional detection features.
