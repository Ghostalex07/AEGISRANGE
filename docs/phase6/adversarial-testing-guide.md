# Adversarial Backend Testing Guide

The controlled fake-backend suite in `tests/phase6_4_isolation.rs` exercises isolation, resource and output-integrity behavior using temporary synthetic fixtures only. It never reads real user credentials or home-directory contents as test data.

## Running the tests

```sh
cargo test --locked --test phase6_4_isolation
cargo test --locked detection_isolation
```

Isolated tests require the optional `bwrap` and `prlimit` utilities described in [linux-isolation-requirements.md](linux-isolation-requirements.md). Tests are deterministic and use fake Zircolite-compatible shell backends; real Zircolite verification is recorded separately in the Phase 6.4 report and benchmark script.

## Test matrix

| Area | Adversarial backend behavior | Expected result / verification |
|---|---|---|
| Filesystem | Read an embedded host-only secret path; `ls /home`; enumerate an unrelated host temp dir; write `/usr/lib`; append `/input/input.jsonl` or `/input/rules.yml`; append its own `/opt/zircolite/...` file; write an embedded host outcome path; create symlink to host path and try reading it; attempt hardlinks to input/rules/backend | Isolated run succeeds with complete outcome only if every attempt fails (hardlinks fail with EXDEV because workspace is on a distinct filesystem); trusted positive control exits 35 when the host secret is readable; host files remain unchanged |
| Network | Python socket connect to host `127.0.0.1` listener, `192.0.2.1:9` TEST-NET, and DNS lookup `example.invalid` | Trusted control connects to host listener and fails execution; isolated run completes, listener has no accepted connection, DNS/outbound fail |
| Symlink/output | Create `detections.json` as symlink to `/etc/passwd` | Isolated run fails closed exit 35; outcome not published; host target not read |
| Workspace limits | Create 80 files with max files 16; write 2 MiB with file-size limit 1 MiB; memory allocate 512 MiB under 256 MiB limit; CPU busy loop under 1 s CPU limit; timeout with background grandchild and ignored SIGTERM | File/workspace/CPU/timeout fail exit 35 and no outcome; memory attempt raises MemoryError and run completes; no residual marker process in `/proc/*/cmdline`; no outcome on failure |
| Integrity | Attempt to self-modify backend; modify rules/input; malformed JSON; false version; partial scan at exit 0; empty rule ID; out-of-range row | Self-modification inside sandbox fails read-only and complete outcome results; existing Phase 6.3 tests cover strict version/output/partial/rule-index failures in trusted mode; isolated mode uses same validator and read-back path |

## Cleanup and immutability checks

- Each test uses a private `tempfile::TempDir` and unique fake backend name; no generated files remain in the repository.
- Source evidence stores, pipeline bundles, rulesets and host secrets are hashed/compared before and after runs; no SQLite sidecar or outcome target is created on rejected paths.
- Process cleanup checks scan `/proc/*/cmdline` for a unique marker after timeout and assert none remain.
- Tests do not claim kernel exploit resistance or that a malicious native backend cannot fabricate valid output; they demonstrate the implemented mount/namespace/rlimit/output boundaries and fail-closed behavior.
