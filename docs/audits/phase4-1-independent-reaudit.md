# Phase 4.1 Independent Re-Audit

**Date:** 2026-12-15
**Baseline audited:** `cd4ed3381e8768806636a0430d0ad51c0665d411` (after P4.1.3; final P4.1.4 documentation/benchmark residual fixes recorded below)
**Original audit:** [phase4-independent-audit.md](phase4-independent-audit.md) (original findings preserved unchanged)
**Verdict:** **PASS** after P4.1.4 residual documentation/benchmark-correction fixes. Independent reviewer verification was static/read-only; runtime execution was performed separately by the remediation operator as recorded below.

## Method and independence limits

- A separate read-only `security-auditor` subagent reviewed HEAD source/tests/docs for the six original findings and searched for regressions. It had no write access and its shell tool was denied, so it could not execute builds/tests/CLI/benchmarks; its individual statuses are labelled "(static)" in that review.
- The remediation operator separately ran the relevant tests and targeted CLI experiments (`cargo test --locked --test phase4_1_integrity --test phase4_1_hardening`, sparse 16 MiB manifest timing/RSS, manual orphan/metadata-tampered stores, reproducible benchmark rerun) to confirm runtime behavior.
- This is a repository-contained re-audit, not an external third-party audit, pen test, fuzzing campaign or formal proof. No new production code was added in P4.1.4; only documentation corrections and regenerated benchmark raw results were made after the independent static pass.

## Original finding statuses

| Finding | Independent reviewer status | Runtime/operator confirmation | Final status | Evidence |
|---|---|---|---|---|
| AUDIT4-001 — orphan evidence rows ignored by Phase 4 commands | FIXED (static) | `phase4_1_integrity` 4/4 passed; manual orphan `records` insert with FK off -> reconstruct exit 14, zero stdout, `EVIDENCE_METADATA_INCONSISTENT` | **FIXED** | `src/store.rs` `find_orphan_rows` covers all five child tables with `NOT EXISTS` independent of FK pragma; `src/reconstruct.rs` rejects first orphan before output; shared by reconstruct/replay/ReplaySource/verify-replay; tests `tests/phase4_1_integrity.rs` cover all five tables API/CLI, no repair/writes. |
| AUDIT4-002 — ingestion metadata validation skipped | FIXED for selected ingestion (static) | `phase4_1_integrity` 4/4; manual `dataset_path='../outside/data.jsonl'` -> replay exit 14 and no output/manifest files | **FIXED** (selected ingestion) | Shared `ingestion_metadata_issues` validates canonical dataset path, limits/config fingerprint and recomputed ingestion ID; `reconstruct` also checks `initial_source_size`/source identity. Tests cover each field. `store verify` remains store-wide over all ingestions; Phase 4 validates the selected ingestion (documented residual below). |
| AUDIT4-003 — unbounded manifest read/allocation | FIXED (static); execution not tested by independent reviewer | `phase4_1_hardening` 3/3; sparse 16 MiB manifest `verify-replay` exited 24 in 0.00s with 4,608 KB max RSS, structured `manifest_invalid` JSON | **FIXED** | `MAX_MANIFEST_BYTES = 64 KiB` enforced before UTF-8/JSON parse; CLI `read_manifest_bounded` metadata regular-file/size check before open + opened-file check + `Read::take(MAX+1)`; output path regular-file checks; tests cover exact/over bound, sparse huge file, directory/FIFO/device paths, whitespace semantics. |
| AUDIT4-004 — schema validator accepted extra objects/altered DDL | FIXED (static); migrated legacy compatibility not executed by reviewer | `phase4_1_hardening` 3/3 (extra table/view/trigger/index, missing index, altered CHECK DDL); `phase4_1_integrity` migrated-legacy test passed; existing store suite passed | **FIXED** | `validate_schema_structure` exact base/source table and index allowlist, autoindex checks, normalized expected DDL equality, FK/index checks; used by init/open/read-only paths; still no schema migration. |
| AUDIT4-005 — docs/AGENTS inconsistencies and overstated claims | PARTIALLY FIXED at static pass; residuals found | Residual docs/JSON items fixed in P4.1.4; link checker/grep re-run clean | **FIXED** | Original fixes: orphan/metadata/schema wording, `OpenOptions::create_new` qualification, publication-target vs read-only symlink scope, AGENTS Phase 4/4.1 refresh, P4-8 addendum, test count 243. P4.1.4 closed reviewer residuals: added this re-audit and `p4-1-4-report.md`, fixed malformed report link, corrected p4-1-1 temp-file claim, clarified historical AGENTS Phase 3.1 orphan scope, regenerated benchmark JSON matching current script schema. |
| AUDIT4-006 — benchmark generator/raw results not committed/reproducible | FIXED in structure (static); rerun not tested by reviewer | Script rerun matched all manifest hashes/IDs/counts/levels for all 7 workloads against committed results; raw JSON regenerated with current script schema | **FIXED** | `scripts/benchmark_phase4.py` (stdlib only, deterministic datasets, `/usr/bin/time` + perf_counter wall, byte-exact/canonical/verify assertions, environment/binary SHA) and `docs/phase4/benchmark-results.json` (now includes `time_utility_wall_s` matching script output); report table/environment updated. |

## New regressions / residual risks

- No new CRITICAL or HIGH issue found by static review or runtime checks; no unsafe code, schema migration, dependency addition or existing Phase 3 hash-domain change introduced.
- Accepted/non-blocking residuals:
  - **Concurrent malicious filesystem TOCTOU:** manifest/output paths use metadata pre-checks plus opened-file regular-file checks; an actor replacing a path between check and open under an operator-trusted parent could still race (a FIFO swap could block at `open`). Parent directories remain operator-trusted per security review; concurrent malicious filesystem actors are outside the model.
  - **Selected-ingestion metadata scope:** Phase 4 commands validate the selected ingestion's metadata while `store verify` checks all ingestion rows. An unrelated corrupted ingestion row does not block access to a valid selected one; orphan rows are still checked store-wide. This matches the remediation scope and is documented for future hardening.
  - **Orphan scan cost:** orphan detection scans all five child tables on each scan pass; bounded correctness/memory is preserved, and very large stores may pay repeated scan cost (performance optimization possible later without changing behavior).
  - **Single-run benchmarks:** timings are local single-run observations with `/usr/bin/time` decimal formatting assumed locale-stable by the tooling; manifest hashes/IDs are deterministic and matched on rerun.
  - **Documentation history:** historical P4-8 measurements and the original audit findings remain preserved; P4.1.3/4 addenda and this report state the superseding remediation behavior.

## Validation

- P4.1.4 final gates (operator): `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets --all-features -- -D warnings`; `cargo test --locked` (243 tests); `cargo build --release --locked`; `git diff --check`.
- Independent reviewer did not execute tests (tool permission denied); runtime results above are operator-executed and reproducible with the committed commands.

## Final verdict

**PASS** — all six original findings (AUDIT4-001..006) are remediated with tests/runtime evidence and documentation corrections; remaining items are documented non-blocking residual risks/accepted model boundaries. No external audit/fuzzing/formal verification is claimed.
