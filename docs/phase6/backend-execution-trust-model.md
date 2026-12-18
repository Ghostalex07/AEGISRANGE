# Backend Execution Trust Model

This trust model separates consistency, selection, isolation, authenticity and outcome truthfulness. None implies the next.

| Property | What Phase 6.4 provides | What it does not prove |
|---|---|---|
| File consistency | BLAKE3 hashes of backend executable, ruleset, input projection and evidence; executable rehash before/after; read-only sandbox mounts for input/rules/backend | Authenticity, upstream authorship, absence of a concurrent host TOCTOU, or that the software is benign |
| Trusted operator selection | Explicit `--backend` executable path and trusted CLI limit/isolation options | That the operator or installed binary is uncompromised |
| Runtime isolation | Optional Bubblewrap namespaces, minimal readonly root, private `/work` and `/tmp` on a separate `/dev/shm` filesystem verified distinct by `st_dev`, hardlink (`nlink > 1`) and special-file rejection, no host home/evidence mounts, unshared network/PID/user/IPC namespaces, no capabilities, dropped nested userns, resource limits | Kernel exploit resistance, seccomp syscall filtering, cache/side-channel isolation, full disk/memory accounting, complete sandbox certification |
| Backend authenticity | Version banner exact check (`v4.11.0` / `Zircolite - v4.11.0`) and executable hash in v2 execution profile | Cryptographic signature or upstream provenance; no signature mechanism was demonstrated or added |
| Outcome authenticity | Canonical outcome manifest hash/ID binds semantic fields, evidence identities, profile and limits | That a malicious backend reported truthful results; a malicious backend can fabricate valid-looking JSON and semantic outcomes |

## Threat classes targeted

- Backend accidentally or maliciously reading host home files, credentials, SSH keys, unrelated temp directories, evidence stores, experiment/pipeline bundles, or backend sibling files.
- Backend modifying input projection, ruleset, its own executable (inside sandbox), final host outcome destination, or writing outside its workspace.
- Backend using symlinks in the shared filesystem namespace to escape to host paths.
- Backend reaching host loopback, local network services, external networks or DNS from the offline run.
- Backend leaving child/grandchild processes behind after timeout or consuming unbounded CPU, address space, file descriptors, process count, file size or workspace.
- Backend producing malformed, partial, false-version or out-of-range results; these remain fail-closed through Phase 6.3 validation.

## Explicit residual risks

- No seccomp filter is applied; accessible syscalls are constrained mainly by namespaces, mounts, capabilities and rlimits.
- Unprivileged user namespaces and Bubblewrap themselves are part of the trusted computing base; kernel/userns/bwrap vulnerabilities can break isolation.
- An operator-supplied malicious `bwrap`/`prlimit` or compromised host can break all guarantees.
- A malicious backend can still consume resources within allowed limits, return fabricated valid-looking outcomes, or exploit allowed interfaces; isolation is not truthfulness.
- Polling-based workspace/output checks have small race windows between polls; kernel `RLIMIT_FSIZE`/`RLIMIT_AS`/`RLIMIT_CPU` are the primary backstops for those dimensions.
- No per-run cgroup v2 quotas; no aggregate multi-thread memory quota beyond per-address-space limits; no strict disk quota beyond file-size and workspace polling.
- Host-side file replacement between validation and execution (trusted-parent TOCTOU) remains possible; hashes and read-only binds reduce but do not eliminate operator-trusted filesystem assumptions.
- Record/report identity remains unkeyed consistency metadata (AUDIT3-009), not signatures or attestation.
