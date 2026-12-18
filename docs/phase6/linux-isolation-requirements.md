# Linux Isolation Capability Requirements

Isolated mode is optional and Linux-specific. Trusted mode and all non-detection commands work without these prerequisites.

## Required external utilities for `--isolation isolated`

- `bubblewrap` (`bwrap`) — tested with `bubblewrap 0.9.0` at `/usr/bin/bwrap`. Fixed lookup candidates are `/usr/bin/bwrap`, `/bin/bwrap`, `/usr/local/bin/bwrap`; the binary must be a regular executable file.
- util-linux `prlimit` — tested with `prlimit from util-linux 2.39.3` at `/usr/bin/prlimit`; fixed lookup candidates are `/usr/bin/prlimit`, `/bin/prlimit`, `/usr/local/bin/prlimit`. The discovered binary is mounted read-only inside the sandbox at `/opt/aegis-tools/prlimit` and invoked there for the inner `RLIMIT_NPROC` step (fixed supported version `util-linux 2.39.3`; other versions fail closed).

No sudo, daemon, Docker/Podman or mandatory backend installation is required. Package names on Debian/Ubuntu: `bubblewrap` and `util-linux` (example: `apt-get install bubblewrap util-linux` — not executed by AEGISRANGE). Do not install packages automatically; the host may lack them and isolated mode then fails closed.

## Kernel/host assumptions

- Linux with unprivileged user namespaces enabled (`kernel.unprivileged_userns_clone=1` or distro equivalent; tested host kernel 6.8.0-155-generic, x86_64).
- Ability to create user, mount, PID, network, IPC and UTS namespaces without elevated privileges.
- Access to required read-only runtime paths: `/usr/lib`, `/usr/bin`, optional `/usr/lib64`, and optional `/etc/ld.so.cache`, `/etc/passwd`, `/etc/group`.
- Synchronous, local, unprivileged execution; cgroup v2 delegation was not available/writable for uid 1000 on the tested host and is not required.

## Capability and privilege behavior

- `/usr/bin/bwrap` is launched unprivileged and uses its user-namespace mapping; inside the sandbox capabilities are dropped with `--cap-drop ALL`; nested user namespaces are disabled with `--disable-userns`.
- The backend process should observe no effective capabilities (`CapEff: 0` in the prototype probe), a PID namespace where `/proc` shows only sandbox processes, and a network namespace with no external interface/route.
- `prlimit` inherits the caller's privileges and sets rlimits without elevation. `RLIMIT_NPROC` is applied inside the new namespace by the inner read-only-bound `/opt/aegis-tools/prlimit` because applying it before namespace creation caused `EAGAIN` on the tested host.

## Operational checks

Isolated mode probes exact `--version` output for both tools and records their versions in `execution_profile`. Missing tools, malformed version output, permission/namespace errors, or launch failure return exit 35 and publish no outcome. There is no downgrade to trusted mode.

To verify locally (requires installed tools and the external Zircolite backend):

```sh
target/release/aegis detection run experiment.json --stage raw \
  --backend /path/to/Zircolite --outcome /tmp/outcome.json \
  --isolation isolated --format json
```

Trusted mode remains `--isolation trusted` (default), and existing v1 outcomes remain readable.
