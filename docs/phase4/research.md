# Phase 4 — Research Notes and Differentiation

**Status:** design research (accessed 2026-12-15 unless noted) with Phase 4 implementation benchmark closure; see [p4-8-report.md](p4-8-report.md) for measured Linux/rustc environment, workloads, timings/RSS and hashes, and [p4-1-3-report.md](p4-1-3-report.md) plus `scripts/benchmark_phase4.py`/`benchmark-results.json` for the committed reproducible benchmark runner and raw results. This is focused engineering research, not a systematic literature review.

## 1. External references consulted

| Source | Relevant guidance used |
|---|---|
| SQLite, *Transaction* — https://www.sqlite.org/lang_transaction.html | Read vs write transactions; multiple readers; read transaction sees a historic snapshot while other connections modify the DB; used for one consistent snapshot across pre-verification and replay emission. |
| SQLite, *Write-Ahead Logging* — https://www.sqlite.org/wal.html | WAL reader/writer concurrency context for local read snapshots; no schema/PRAGMA changes proposed. |
| SQLite, *Opening A New Database Connection* / URI filenames — https://www.sqlite.org/c3ref/open.html, https://www.sqlite.org/uri.html | Read-only open mode flags/`mode=ro` rationale for Phase 4 read operations (implementation details to be validated against the pinned rusqlite/libsqlite3-sys version). |
| BLAKE3 repository/specification — https://github.com/BLAKE3-team/BLAKE3 | Versioned BLAKE3-256 hashing; no keyed/authenticated claim for plain hashes; new domains versioned without changing existing evidence domains. |
| JSON Lines — https://jsonlines.org/ | UTF-8, one valid JSON value per line, `\n` terminator, optional `\r\n`/final terminator, BOM forbidden; matches existing framing choices and motivates exact terminator reconstruction. |
| Martin Fowler, *Event Sourcing* — https://martinfowler.com/eaaDev/EventSourcing.html | Event log as source of truth; replay/rebuild from sequence; external side effects must be isolated/disabled during replay. Supports separating exact-byte replay from external detection side effects and recording deterministic provenance. |
| NIST SP 800-86, *Guide to Integrating Forensic Techniques into Incident Response* — https://csrc.nist.gov/pubs/sp/800/86/final | Forensic process/evidence handling and integrity verification context; supports preserving original bytes, recording hashes/process, and documenting limitations rather than overclaiming authenticity. |
| RFC 8259, *The JavaScript Object Notation (JSON) Data Interchange Format* — https://www.rfc-editor.org/rfc/rfc8259 | JSON syntax/string escaping/number grammar basis for the Phase 4.1 canonical manifest rules (stricter profile: UTF-8/no BOM/no whitespace, integers only, no duplicate/unknown fields). |
| RFC 8785 (JCS) context only — https://www.rfc-editor.org/rfc/rfc8785 | Not used as the manifest canonicalization algorithm (JCS includes IEEE-754 number serialization we do not need); motivates explicit deterministic JSON rules rather than relying on “deterministic JSON” informally. |

## 2. Prior art in the project research

Existing `docs/research/competitive-analysis.md` and `docs/research/github-references.md` (2026-12-14) surveyed adjacent tools:

- **Detection-Replay-Lab** (https://github.com/carterlasalle/Detection-Replay-Lab, MIT): offline deterministic replay against Sigma-style rules, ordering/clock, metrics; does not preserve exact evidence bytes or verify source/pipeline integrity.
- **rsigma** (https://github.com/timescale/rsigma, MIT): Rust Sigma parser/eval/correlation/backtest; focuses on rule engine/backtest, not an evidence store or byte-exact replay proof.
- **DetectTrace** (as documented in project research; Apache-2.0): models detection pipeline stages and first failing stage; does not provide a durable reconstructible evidence store or controlled fault injection.
- **Jepsen** (https://github.com/jepsen-io/jepsen, EPL-1.0): histories and deterministic checkers for distributed fault testing; not a telemetry evidence store/byte replay.
- **OpenTelemetry Collector** issues (e.g., https://github.com/open-telemetry/opentelemetry-collector/issues/16061): illustrates loss/duplication/order concerns in telemetry pipelines; OTel is transport/collection, not an evidence store with proof of exact reconstruction.
- **Chaos Mesh** (Kubernetes chaos) and related fault tools: infrastructure failure injection, not semantic telemetry field mutation or provenance-preserving replay.

## 3. What AEGISRANGE Phase 4 adds (honest differentiation)

The individual concepts are not novel:

- event sourcing/event replay; deterministic replay testing; log/evidence hashing; forensic evidence preservation; JSONL replay against rules.

Phase 4's defensible contribution is the **composition and contract**:

1. Durable SQLite evidence that preserves exact payload bytes, terminators, empty lines, offsets, hashes and source identity—not just parsed/reserialized events.
2. Reconstruction/replay defined as a versioned, byte-exact, independently recomputable contract with explicit eligibility rules (complete, modern EOF-recovering in-progress, legacy-unverified, partial/failed rejection).
3. A deterministic, self-contained replay manifest and read-only `verify-replay` that recomputes provenance from evidence and can pinpoint the first differing output byte, without requiring a cloud/SIEM/platform or mutating the store.
4. A future integration point (`ReplaySource`) for controlled fault injection and first-divergence diagnosis, while Phase 4 intentionally avoids claiming detection-engine semantics.

Differentiation is **medium and fragile**, not absolute: replay/regression tools exist; DetectTrace overlaps on stage diagnosis; event sourcing/forensics overlap on replay/evidence concepts. The narrow edge is local-first Rust/SQLite, bit-exact evidence contracts and explicit verification of replay provenance. It depends on executing the contracts correctly and honestly; originality must not be overstated.

## 3.1 Phase 4.1 refinement note

The continuation review did not require a new architecture; it added explicit canonical JSON rules (RFC 8259 profile), acyclicity/hash derivation (`manifest_hash` over canonical body, `replay_id` from manifest hash, dedicated manifest-hash domain), a manifest-last publication protocol instead of unspecified two-file atomicity, explicit verification levels (`modern_source_verified` vs `legacy_migrated_internal_only`), and fixed terminology for reconstruction vs exact-byte replay vs future semantic/transformed replay. Prior research/decisions are preserved.

## 4. Design implications

- Use SQLite read transaction snapshot for consistent two-pass verification/emission; no schema change.
- Keep original byte-level evidence as authority; never reserialize JSON for replay.
- Make determinism and integrity independently recomputable, not dependent on stored manifest trust.
- Make limitations explicit: unkeyed BLAKE3 integrity vs authenticity, legacy evidence unverified source identity, no immutable filesystem snapshot, no resumability.
- Keep the design small and testable under independent review; defer persistence of replay history and transformation/fault features.

## 5. Sources not used / open questions

- No academic paper or external implementation was copied or benchmarked; this design is based on the project contracts and the public documentation above.
- Re-validate SQLite read-only open API details during implementation with the pinned `rusqlite 0.44.0`/`libsqlite3-sys` version; no new dependencies are proposed.
- Benchmark numbers and actual performance are reported only from the executed release-binary measurements in [p4-8-report.md](p4-8-report.md) (empty/1/1000/100k records, ~1 MiB single record, CRLF-heavy, migrated legacy); no fabricated throughput/RSS claims are made here.
