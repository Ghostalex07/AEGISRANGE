# Contributing to AEGISRANGE

Thank you for considering a contribution. AEGISRANGE is a local-first Rust security-engineering laboratory; correctness, auditable evidence and clear documentation matter more than feature count.

## Ground rules

- Work on Linux with Rust **1.91.1** (edition 2024, MSRV 1.91). Do not upgrade dependencies without justification.
- Keep the crate synchronous and **unsafe-free** (`#![forbid(unsafe_code)]`). No async runtime unless explicitly justified by an ADR.
- Never reserialize JSON to store or hash evidence; preserve exact payload bytes and separators.
- Never silently repair, overwrite or discard evidence/checkpoints. Fail closed with typed errors.
- Bound file/record reads; do not trust metadata as content identity.
- Do not add cloud services, telemetry upload, external databases or unnecessary dependencies.
- Do not start Phase 4 functionality in a Phase 3.x change without prior design discussion.

## Development workflow

1. Read `AGENTS.md`, `docs/phase3-2/report.md`, `docs/phase3-2/source-identity-design.md` and relevant ADRs.
2. Open an issue or discussion for non-trivial behavior/contract changes before coding.
3. Write a failing test first (TDD) using temporary stores/datasets; never modify real user data.
4. Implement the smallest coherent change; update docs/ADRs when contracts change.
5. Run the full validation suite before opening a PR:

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked
git diff --check
```

6. Review the staged diff and ensure no `.db`, WAL/SHM, `.env`, credentials, temporary fixtures or personal paths are committed.

## Documentation

- English is the default for new/updated documentation; keep `README.es.md` in sync when user-facing features change.
- Historical audit documents must not be rewritten: add resolution sections or follow-up reports.
- Use relative Markdown links and verify them.
- Record architectural decisions as ADRs under `docs/decisions/`.
- Do not claim security guarantees or test coverage that the implementation and tests do not demonstrate.

## Pull request checklist

- [ ] Tests added/updated and passing (deterministic, temporary data only)
- [ ] `fmt`, `clippy -D warnings`, `test --locked`, `build --release --locked` pass
- [ ] Docs/ADR updated if behavior or contracts changed
- [ ] No secrets, credentials, local paths, SQLite DB/WAL/SHM or build artifacts staged
- [ ] Change is coherent and scoped; no unrelated rewrite

## Reporting security issues

Follow [SECURITY.md](SECURITY.md); do not open public issues for exploitable vulnerabilities.
