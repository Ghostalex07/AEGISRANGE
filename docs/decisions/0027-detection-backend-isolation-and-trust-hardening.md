# ADR-0027 — Optional Bubblewrap isolation and trust hardening for the local detection backend

- **Status:** **Accepted at Phase 6.4 closure (2026-12-18) as an optional, operator-enabled isolated execution profile** after local gates, adversarial tests, real Zircolite trusted/isolated validation, benchmarks, independent static audit disposition and documentation. Trusted execution remains the default compatibility mode; isolated mode is explicit and fail-closed. Historical status: Proposed pending Phase 6.4 closure evidence.
- **Evidence:** [phase6-6-report.md](../phase6/phase6-6-report.md), [backend-isolation-design.md](../phase6/backend-isolation-design.md), [backend-execution-trust-model.md](../phase6/backend-execution-trust-model.md), [isolation-benchmark-results.json](../phase6/isolation-benchmark-results.json); pinned v2 golden outcome vector `blake3:b8338c397e4edf4a86a75e1a3f1aa552d9cb8dad36c5823a3fbb4a153ebaba58` / `out_7359248ffda129c5030be9f3654c587d`.
- **Date:** 2026-12-18
- **Related:** ADR-0026, Phase 6.3 report, `src/detection_isolation.rs`, `src/detection.rs`, `tests/phase6_4_isolation.rs`

## Context

Phase 6.3 executes an operator-supplied Zircolite v4.11.0 executable as a trusted local process. That keeps the local-first architecture simple, but a malicious or compromised backend inherits the operator's host filesystem view, network namespace and user process rights. A temporary working directory, cleared environment and process-group timeout are not a sandbox.

Phase 6.4 evaluates whether AEGISRANGE can run its pinned backend with meaningfully reduced host access, bounded resources and controlled filesystem access without adding mandatory services, unsafe code, Cargo dependencies or a hidden downgrade path.

## Decision

Add an optional, explicit **isolated execution mode** using unprivileged Bubblewrap (`bwrap`) and util-linux `prlimit`, selected only by trusted operator input (`aegis detection run --isolation isolated ...`).

- **Trusted mode remains available and is the default.** It preserves the Phase 6.3 behavior and `aegis.detection.outcome/v1` manifests exactly. It is not a sandbox and is documented as trusted-process mode.
- **Isolated mode fails closed** when `bwrap`, `prlimit`, unprivileged user namespaces or the isolation launch fail. There is no automatic fallback to trusted mode.
- Isolated runs emit `aegis.detection.outcome/v2` with a strict `execution_profile` object describing the mechanism versions, isolation profile, filesystem/network models and resource limits. The reader accepts v1 and v2; v1 inputs remain byte-for-byte compatible.
- The backend executable is never taken from the experiment or pipeline bundle. It remains an explicit operator `--backend` path. Only the canonical executable file and an optional plain sibling `_internal` runtime directory (required by the pinned Zircolite standalone bundle) are bind-mounted read-only into the sandbox; the parent directory is not mounted.
- Input projection and the ruleset copy are mounted read-only at `/input/input.jsonl` and `/input/rules.yml`. The backend receives a private writable `/work` directory and a private `/tmp` bound to a directory inside that workspace. Output files are read back on the host only after the backend exits, after rejecting symlinks anywhere in the private workspace.
- The root filesystem inside the sandbox contains only read-only host runtime resources needed by the pinned dynamically linked backend (`/usr/lib`, `/usr/lib64` when present, `/usr/bin`, standard `/bin`, `/lib`, `/lib64` symlinks and optional `/etc/ld.so.cache`, `/etc/passwd`, `/etc/group`), namespace-local `/proc` and minimal `/dev`. Host `/home`, `/root`, `/tmp`, `/var`, `/run`, `/sys`, `/etc/ssl`, `/etc/resolv.conf`, arbitrary mounts and evidence stores are not mounted.
- Bubblewrap flags: `--unshare-all --unshare-user --disable-userns --die-with-parent --new-session --cap-drop ALL`. This creates new user, mount, PID, network, IPC and UTS namespaces by default, disables nested user namespaces, kills the namespace init when bwrap's parent dies, creates a new terminal session and drops capabilities. The network namespace has no external route or host loopback; DNS resolution therefore fails without network access.
- Resource controls are kernel-enforced where practical: outer `prlimit` applies `--as`, `--cpu`, `--fsize`, `--nofile` and `--core=0`; `/usr/bin/prlimit --nproc=<N>` is invoked inside the created sandbox because setting a low outer `RLIMIT_NPROC` prevents unprivileged bwrap user-namespace creation on the tested host. The CLI additionally applies wall-clock and output-size polling and a bounded workspace file/byte guard.
- Limits are explicit trusted operator inputs with validated clap ranges and API validation; they are never read from experiment JSON. Defaults: wall timeout 120 s, CPU 300 s, address space 1 GiB, file size 32 MiB, open files 256, processes 256, workspace 64 MiB / 256 files.

## Alternatives considered

- **Trusted process only (status quo):** retained as default and for hosts without isolation utilities, but does not satisfy reduced host-access goals.
- **Firejail:** available on the test host, but larger/less predictable host integration, setuid installation assumptions and profile complexity; Bubblewrap is a smaller unprivileged primitive with explicit bind list and no daemon.
- **unshare/chroot manually or nsenter:** more custom namespace/mount setup, higher risk of incorrect mount propagation and privilege handling.
- **systemd-run/cgroups v2:** cgroup v2 delegation is not writable by an unprivileged user on the tested host; systemd-run introduces host-service assumptions and is not portable to minimal environments.
- **Docker/Podman/VM:** violates local-first/minimal-infra constraints and would add mandatory heavyweight dependencies.
- **seccomp BPF filter:** stronger syscall filtering would require libseccomp/unsafe or a filter compiler; deferred as a residual hardening opportunity rather than claiming seccomp coverage.
- **Upstream signatures:** Zircolite publishes release checksum files checked in Phase 6.3, but no upstream cryptographic signature verification was demonstrated. No invented signing/key-management mechanism is added; hashes remain consistency identities, not authenticity proofs.

## Consequences

- Hosts can run the full project without Bubblewrap/prlimit; only explicit isolated mode requires them. Isolated mode on a host without tools or user namespaces exits with the execution failure code and no outcome manifest.
- Isolated outcomes carry additional verifiable-by-construction profile metadata; this metadata is not an attestation that the backend reported truthful results. A malicious backend can fabricate valid-looking output in either mode.
- The threat model is bounded: this reduces accidental/malicious backend access to the host filesystem, home, unrelated temp directories, evidence stores and network; it does **not** claim kernel exploit resistance, seccomp syscall isolation, cache/side-channel protection, full resource-accounting isolation or production sandbox certification.
- Real Zircolite semantic outcomes match trusted mode; `outcome_contract`, `execution_profile`, outcome IDs and limitations legitimately differ because security metadata changes canonical identity.

## Acceptance evidence

Phase 6.4 recorded adversarial tests, real Zircolite trusted/isolated execution, benchmarks, documentation and independent static audit disposition in `docs/phase6/phase6-6-report.md`. Historical note: this ADR was Proposed until that closure evidence was complete; it is now Accepted with the residual limitations stated above and in the closure report. No kernel-exploit resistance, complete sandbox, aggregate cgroup memory accounting, seccomp/MAC confinement, authenticity proof or production certification is claimed.
