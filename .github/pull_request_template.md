## Summary

<!-- What changed and why? Link issue/ADR if applicable. -->

## Contracts and compatibility

- [ ] Evidence bytes/framing unchanged, or documented migration/ADR included
- [ ] No silent repair/overwrite of corrupt evidence
- [ ] No new unsafe code, unnecessary dependency or Phase 4 scope creep
- [ ] Docs/README/README.es updated if user-facing behavior changed

## Validation

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --locked --all-targets --all-features -- -D warnings`
- [ ] `cargo test --locked`
- [ ] `cargo build --release --locked`
- [ ] `git diff --check`

## Security / publication checklist

- [ ] No secrets, tokens, credentials, `.env`, SQLite DB/WAL/SHM, personal paths or temporary datasets staged
- [ ] Tests use temporary data outside the repository
- [ ] Security limitations/docs updated if guarantees changed
