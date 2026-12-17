# Security Policy

## Project status

AEGISRANGE is a pre-1.0 local-first engineering laboratory. It is **not production-ready** and makes no security certification claim. Only the `main` branch is supported; no released versions are maintained yet.

## Reporting a vulnerability

Please **do not** open a public issue for security vulnerabilities that could expose users or data. Use GitHub's private vulnerability reporting:

1. Go to the repository **Security** tab → **Advisories** → **Report a vulnerability**.
2. Include affected commit/version, reproduction steps, impact and any proposed fix.
3. Maintainers will acknowledge and coordinate a fix/disclosure through the advisory.

Repository: https://github.com/Ghostalex07/AEGISRANGE/security/advisories/new

## Declared threat model and scope

- Trusted: the `aegis` binary/source, the explicit `--root` directory and the explicit `--store` path chosen by the local operator.
- Untrusted: dataset JSONL content, relative dataset paths and malformed/corrupted stores.
- Out of scope: malicious kernel/filesystem, OS-level attackers with root, supply-chain compromise of the Rust toolchain, cloud/multi-tenant isolation, side-channel attacks, and full-database rewrite adversaries for unkeyed BLAKE3 hashes.

## Known security limitations (documented, not hidden)

- **AUDIT3-009 / authenticity:** unkeyed BLAKE3 verifies consistency/corruption, not authorship. An attacker with SQLite write access can rewrite evidence, checkpoints, source identity hashes and the `legacy_source_ingestions` compatibility marker consistently. No MAC, signature or external anchor is implemented yet. Legacy markers are unauthenticated compatibility metadata, not a trust anchor against a database writer.
- **AUDIT3-008 / source immutability:** Phase 3.2 prevents silent version mixing on resume/completion using `full_source_hash` and metadata checks, but it is **not** an OS snapshot or lease. Concurrent modification can cause an explicit failure; it is not prevented at the filesystem level. Legacy in-progress ingestions without source identity are non-resumable.
- **Legacy migration:** `store verify`/`inspect`/`init` never migrate legacy stores; they return `STORE_MIGRATION_REQUIRED` (exit 21) without writing (including read-only files). Migration requires explicit `store migrate`, which validates the core schema before DDL and uses one additive transaction. Legacy complete evidence remains internally verifiable but does not carry retroactive source-identity proof; legacy in-progress ingestions are non-resumable.
- **At rest:** SQLite and WAL files are plaintext; rely on OS permissions and full-disk encryption as appropriate.
- **Phase 5.4 experiment run/publication:** `experiment run` opens SQLite read-only, verifies evidence before publishing and never modifies original evidence; output and manifest targets must be new distinct paths (not symlinks/existing files/store/definition/SQLite sidecar aliases). Temporary output/manifest/spool files are exclusive hidden files (`0600` on Unix) with best-effort cleanup; spools derived telemetry and crash residue may contain plaintext. Publication is manifest-last, not two-file atomic: crash/failure between renames can leave uncommitted output/temp/spool residue; incomplete-publication returns exit 31 and reports any uncommitted output path if cleanup fails. Manifests embed the canonical experiment definition (including title/literals) and are written `0600`; treat them as potentially sensitive. Unkeyed BLAKE3 manifest/stream hashes and embedded definitions are consistency/integrity mechanisms, not signatures or authenticity proof; operator-trusted parent directories/TOCTOU remain outside the model. A non-BrokenPipe stdout failure while writing the optional run status report occurs after targets may already be committed and returns exit 3 per CLI policy; inspect targets before retrying.
- **Phase 5.5 experiment verify:** `experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]` is read-only over manifest/output/store; it never repairs, rewrites, migrates or publishes. Manifest parsing is bounded to 262,144 bytes from regular files with UTF-8/no BOM/no duplicate/unknown fields, depth ≤127, exact integer counts and strict embedded-definition validation; struct invalid exits 29, mismatch/invalid output exits 30, access/path conflict exits 3 and inherited evidence errors preserve 12/13/14/15/21/22/23. Without `--store`, scope is self-contained: selector/affected-count/cardinality semantics are checked internally, but original source provenance, reexecution and input-driven step hashes cannot be proven; with `--store`, read-only SQLite evidence is reverified and the shared Phase 5.3 engine is deterministically re-executed for byte comparison in an isolated non-publishing pipeline using a private `0700` per-run system-temp directory containing exclusive `0600` spool files with best-effort cleanup (TMPDIR trust/crash plaintext residue possible). Path alias/symlink/sidecar conflicts are rejected; read-only symlinks to regular files are allowed; metadata checks plus nonblocking open reject special files/FIFOs without blocking. Output JSON validation accepts any strict JSON root value with ingest-compatible unique-key/UTF-8/no-BOM/depth rules; text issue/limitation output escapes control characters and truncates; legacy reports set `source_evidence_verified=false` with explicit internal-only limitations. Unkeyed BLAKE3 verification provides integrity/consistency, not authenticity against a consistent rewrite, and operator-trusted-parent TOCTOU remains outside the model; comparison/first-divergence was Phase 5.6 scope.
- **Phase 5.6 experiment compare:** `experiment compare <STORE> <MANIFEST> [--format text|json]` is strictly read-only/observational over store/manifest and a privately recomputed derived output (no external output argument, no SQLite/artifact mutation, no original dataset read). It reuses the Phase 5.5 verifier as a mandatory integrity gate; invalid manifest exits 29, failed verification exits 30, inherited evidence errors preserve 12/13/14/15/21/22/23, path conflicts exit 3, differences exit 0, and failures emit `status:"failed"`/`verified:false` reports without comparison metrics. Comparison uses private `0700` temp directories with exclusive `0600` output/spool files (TMPDIR trust, plaintext crash residue possible), streams baseline/derived bytes with bounded buffers and 0-based offsets, matches records only by `(source_record_index, copy_ordinal)` provenance, reports ambiguous/unknown cases honestly, emits only type/length/shape field summaries with 100 record + 100 field detail caps (no raw sensitive values/titles/paths), and sanitizes text report fields. Attribution is conservative (first observed, unique provable first responsible, last affecting, else unknown); per-step/per-field intermediate values are not persisted and duplicate copies are not field-diffed. Memory includes O(records) trace/layout metadata plus compact merged empty-line runs bounded by experiment limits plus one bounded payload; unkeyed BLAKE3 remains consistency/integrity, not authenticity; legacy stays internal-only; operator-trusted-parent TOCTOU and shared-primitive reexecution remain accepted limitations. Phase 5.6/5.7 hardening also rejects non-regular/FIFO/device store paths before SQLite open, uses randomized temp/spool suffixes where available, enforces both input and canonical definition byte caps, rejects raw CR/LF writer payloads, and escapes untrusted pointer tokens/control characters in runtime diagnostics.
- **Phase 5.7 hardening and closure:** independent static audit of complete Phase 5 (shell denied; operator reran runtime gates) resulted in no Critical/High findings and remediation of medium/low findings: canonical-definition cap consistency, public manifest semantic-invariant validator (`validate_semantic_invariants`, called by `experiment run`), compare pre-trace self-consistency gate, nonblocking definition/store regular-file checks, randomized Phase 5 temp/spool names, writer/spool raw CR/LF rejection, escaped pointer-token diagnostics, pointer-level field last-affecting attribution, conservative field classification and safer benchmark tooling work-directory handling. Deterministic in-tree property/adversarial regression tests were added; release benchmarks are recorded for reproducible local observation. No external fuzzing campaign, formal verification, coverage percentage, production stress guarantee or external security certification is claimed; `docs/phase5/phase5-7-report.md` records audit limitations, benchmark environment/results and remaining accepted limits.
- **Path limits:** hardlinks and mounts inside a trusted dataset root are outside the path confinement model.
- **Tooling:** `cargo-audit`, `cargo-deny`, `gitleaks` and `trivy` were not installed in the local development environment and have not been run here; CI runs the core Rust checks but not external security scanners yet.
- **Robustness:** deterministic in-tree property/regression tests exist (`tests/phase5_hardening.rs`), but no external `proptest`/`cargo-fuzz` campaign, formal verification, coverage percentage or production stress certification is claimed; local release benchmark results are recorded in `docs/phase5/benchmark-results.json` and include environment/methodology/limitations.

## Security-relevant documentation

- [Phase 5 security review](docs/phase5/security-review.md)
- [Phase 5.4 run/publication report](docs/phase5/phase5-4-report.md)
- [Phase 5.5 verification report](docs/phase5/phase5-5-report.md)
- [Phase 5.6 comparison report](docs/phase5/phase5-6-report.md)
- [Phase 5.7 hardening, benchmarks and closure report](docs/phase5/phase5-7-report.md)
- [Phase 5 release benchmark results](docs/phase5/benchmark-results.json)
- [Phase 4 audit remediation](docs/phase4/p4-1-1-report.md)
- [Independent audit and resolutions](docs/audits/PHASE3-INDEPENDENT-AUDIT.md)
- [Phase 3.2.1 security review](docs/phase3-2-1/security-review.md)
- [Phase 3.2 security review](docs/phase3-2/security-review.md)
- [Phase 3.2.1 migration contract](docs/phase3-2-1/migration-contract.md)
- [Source identity design](docs/phase3-2/source-identity-design.md)
- [Phase 3 security review](docs/phase3/security-review.md)
- [ADR-0019 source identity](docs/decisions/0019-source-identity-and-immutability.md)
- [ADR-0017 persistent evidence store](docs/decisions/0017-persistent-evidence-store.md)
