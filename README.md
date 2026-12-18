# AEGISRANGE

**English** | [Español](README.es.md)

[![Rust](https://img.shields.io/badge/Rust-1.91%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](LICENSE-MIT)
[![CI](https://github.com/Ghostalex07/AEGISRANGE/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Ghostalex07/AEGISRANGE/actions/workflows/ci.yml)
[![Repository](https://img.shields.io/badge/GitHub-Ghostalex07%2FAEGISRANGE-181717?logo=github)](https://github.com/Ghostalex07/AEGISRANGE)

> Local-first telemetry integrity and detection engineering lab — preserve exact evidence bytes, verify what the pipeline actually observed, and locate the first stage where observability or detection breaks.

**Status:** Phases 0–4 implemented, including Phase 4.1 audit remediation. **457 tests passing locally.** Phase 4 adds exact-byte reconstruction, deterministic exact-byte replay with canonical manifests, manifest-last publication and independent `verify-replay`: see [P4-8 report](docs/phase4/p4-8-report.md), [P4.1.1](docs/phase4/p4-1-1-report.md), [P4.1.2](docs/phase4/p4-1-2-report.md), [P4.1.3](docs/phase4/p4-1-3-report.md) and [ADR-0021](docs/decisions/0021-reconstruction-and-deterministic-replay.md). **Phase 5.0.1 architecture decisions are closed; Phase 5.1 implements the strict `aegis.experiment/v0.2` definition validator (`aegis experiment validate`) and deterministic experiment identity; Phase 5.2 implements deterministic engine/writer infrastructure; Phase 5.3 implements all nine v1 operation semantics; Phase 5.4 implements read-only evidence integration, `aegis experiment run`, canonical `aegis.experiment.manifest.v1` generation and manifest-last publication; Phase 5.5 implements independent `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`; Phase 5.6 implements observational read-only `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` with integrity gate, streaming byte/framing/record/JSON Pointer comparison and conservative provenance attribution.** Phase 5.7 completes security hardening, deterministic property/adversarial tests, reproducible release benchmarks, documentation consolidation and formal Phase 5 closure; see [Phase 5 design report](docs/phase5/report.md), [Phase 5.1 report](docs/phase5/phase5-1-report.md), [Phase 5.2 report](docs/phase5/phase5-2-report.md), [Phase 5.3 report](docs/phase5/phase5-3-report.md), [Phase 5.4 report](docs/phase5/phase5-4-report.md), [Phase 5.5 report](docs/phase5/phase5-5-report.md), [Phase 5.6 report](docs/phase5/phase5-6-report.md), [Phase 5.7 report](docs/phase5/phase5-7-report.md), [Phase 5 benchmarks](docs/phase5/benchmark-results.json), [ADR-0022 (accepted for design)](docs/decisions/0022-declarative-fault-experiment-contract.md) and [ADR-0023 (accepted at closure)](docs/decisions/0023-experiment-provenance-verification-and-comparison.md). **Phase 6.1 implements the two-stage capture comparison pilot (`aegis capture validate|compare <BUNDLE> [--format text|json]`)** with a verified read-only capture bundle/contract, explicit one-to-one opaque link claims, conservative ambiguity/status handling, deterministic reports and adversarial tests; see [Phase 6.1 report](docs/phase6/phase6-1-report.md), [capture bundle format](docs/phase6/capture-bundle-format.md), [CLI guide](docs/phase6/cli-capture.md), [trust/limits](docs/phase6/capture-trust-and-limitations.md), [benchmarks](docs/phase6/benchmark-results.json) and [ADR-0024](docs/decisions/0024-capture-bundle-two-stage-comparison.md). Phase 6.2 implements strict linear 3–16-stage diagnosis (`aegis capture diagnose <BUNDLE> [--format text|json]`, v2 bundles) with explicit cross-stage correspondence, boundary contracts, earliest observed divergence, restoration observations, deterministic reports and conservative ambiguity/duplication handling; see [Phase 6.2 report](docs/phase6/phase6-2-report.md), [pipeline bundle format](docs/phase6/pipeline-bundle-format.md), [diagnosis semantics](docs/phase6/pipeline-diagnosis-semantics.md), [CLI guide](docs/phase6/cli-capture-pipeline.md), [trust/limits](docs/phase6/pipeline-trust-and-limitations.md), [benchmarks](docs/phase6/pipeline-benchmark-results.json) and [ADR-0025](docs/decisions/0025-multi-stage-linear-capture-diagnosis.md). Phase 6.3 implements the opt-in local detection-impact feasibility integration with pinned Zircolite v4.11.0 (`aegis detection validate|run|compare`), strict experiment/outcome/comparison contracts, deterministic outcome manifests and read-only correlation with capture diagnosis; see [Phase 6.3 report](docs/phase6/phase6-3-report.md), [backend evaluation](docs/phase6/detection-backend-evaluation.md), [experiment contract](docs/phase6/detection-experiment-contract.md), [outcome manifest](docs/phase6/detection-outcome-manifest.md), [CLI guide](docs/phase6/cli-detection.md), [trust/limits](docs/phase6/detection-trust-and-limitations.md), [benchmarks](docs/phase6/detection-benchmark-results.json) and [ADR-0026](docs/decisions/0026-local-detection-backend-integration.md). Phase 6.4 adds optional explicit Bubblewrap/prlimit isolation for the local detection backend (`aegis detection run --isolation isolated`), hardening filesystem/network/process/resource boundaries while preserving trusted default v1 behavior and adding strict v2 isolated outcomes; see [Phase 6.4 report](docs/phase6/phase6-6-report.md), [isolation design](docs/phase6/backend-isolation-design.md), [trust model](docs/phase6/backend-execution-trust-model.md), [Linux requirements](docs/phase6/linux-isolation-requirements.md), [CLI](docs/phase6/cli-detection-isolation.md), [adversarial testing](docs/phase6/adversarial-testing-guide.md), [benchmark](docs/phase6/isolation-benchmarking.md), [raw results](docs/phase6/isolation-benchmark-results.json) and [ADR-0027](docs/decisions/0027-detection-backend-isolation-and-trust-hardening.md). Phase 6 verdict remains CONDITIONAL GO; a native detection-engine/Sigma execution implementation remains out of scope.

---

## Table of contents

1. [Introduction](#introduction)
2. [The problem](#the-problem)
3. [Why telemetry integrity matters](#why-telemetry-integrity-matters)
4. [Key features](#key-features)
5. [How it works](#how-it-works)
6. [Architecture overview](#architecture-overview)
7. [Data and evidence integrity model](#data-and-evidence-integrity-model)
8. [Current project status](#current-project-status)
9. [Technology stack](#technology-stack)
10. [Installation and prerequisites](#installation-and-prerequisites)
11. [Build instructions](#build-instructions)
12. [Usage examples](#usage-examples)
13. [Example CLI workflows](#example-cli-workflows)
14. [Testing instructions](#testing-instructions)
15. [Documentation index](#documentation-index)
16. [Roadmap](#roadmap)
17. [Security considerations and limitations](#security-considerations-and-limitations)
18. [Contributing](#contributing)
19. [License](#license)
20. [Author and attribution](#author-and-attribution)

---

## Introduction

AEGISRANGE is a local, deterministic Rust laboratory for **security telemetry integrity**. It ingests JSONL datasets under an explicit trusted root, preserves the exact original bytes of every record, stores durable evidence in SQLite, hashes with versioned BLAKE3 domains, and verifies that stored evidence, checkpoints and source identity remain consistent across runs, crashes and resumes.

It is intentionally small and auditable: one synchronous Rust crate, one binary, one local SQLite database, no cloud and no services.

### What AEGISRANGE is not

AEGISRANGE is **not**:

- a SIEM or log lake;
- a general-purpose detection engine or full Sigma runtime;
- a replacement for existing telemetry platforms (Wazuh, Falco, OpenTelemetry collectors, etc.);
- a cloud security service or hosted dashboard;
- an attack simulation platform;
- an immutable forensic appliance or a signed chain-of-custody system.

Its focus is narrower: **exact-byte evidence, reproducible ingestion, integrity verification, controlled failure scenarios and evidence-backed diagnosis** for detection engineering experiments.

---

## The problem

A detection rule can fail even when the rule itself is correct. The event may never have been generated, may have been dropped during collection, altered or reordered during parsing/normalization, duplicated on retry, truncated at a size limit, or indexed differently by the backend. When something breaks, teams often lack a reproducible way to ask: *at which stage did the telemetry stop matching what actually happened, and what exact bytes prove it?*

AEGISRANGE approaches telemetry as a pipeline and produces verifiable evidence about each stage instead of assuming the pipeline preserved the original event.

## Why telemetry integrity matters

- **Detection engineering:** a rule test is only meaningful if the input event was not silently normalized or lost before evaluation.
- **Incident response and forensics:** exact original bytes and explicit transformations make findings reproducible and reviewable.
- **QA and reproducibility:** seeds, configuration fingerprints, hashes, offsets and checkpoints let two runs be compared instead of guessed.
- **Local labs:** analysts can experiment with failure modes without shipping sensitive telemetry to a third-party service.

---

## Key features

| Capability | What is implemented |
|---|---|
| Event/experiment validation | JSON Schema Draft 2020-12 (`aegis.event/v0.1`, `aegis.experiment/v0.1`), duplicate-key rejection at any depth, bounded JSON depth (127 containers), strict RFC 8259/JSON syntax checks, controlled CLI writes |
| Bounded JSONL ingestion | Streaming reader with LF/CRLF/EOF framing, exact offsets/line/record indices, exact payload bytes, empty-line tracking, configurable file/record/count limits, fail-fast interpretation |
| Safe dataset opening | Explicit trusted root, relative path validation, `openat2` with `RESOLVE_BENEATH|NO_SYMLINKS|NO_MAGICLINKS` plus component-wise `openat` + `O_NOFOLLOW` fallback, `fstat` regular-file check, non-blocking directory root |
| Durable evidence store | SQLite (`rusqlite` bundled, synchronous, WAL, `synchronous=FULL`), schema `aegis.store/v1`, transactional evidence + checkpoint updates |
| Versioned hashing | BLAKE3-256 with separated domains (`aegis.raw.payload.v1`, `aegis.raw.evidence.v1`, `aegis.raw.prefix.v1`, `aegis.config.v1`, `aegis.ingestion.v1`, `aegis.raw.source.v1`) |
| Source identity (Phases 3.2 / 3.2.1) | Full source hash (`aegis.source.v1`) established before ingestion, verified before every resume and at completion (including EOF-covering `in_progress`/`failed` states in `verify`); metadata checks for early concurrent-mutation detection; orphan detection across all five child tables; explicit `store migrate` for legacy stores (`STORE_MIGRATION_REQUIRED`, exit 21) |
| Integrity verification | `store verify` detects payload/evidence/hash corruption, metadata tampering, impossible states/checkpoints, orphan rows, source identity tampering and version incompatibility — without auto-repair |
| Exact reconstruction & replay (Phase 4) | Read-only SQLite snapshots reconstruct exact bytes (`store reconstruct`); exact-byte replay with semantic revalidation via `interpret_payload` (`store replay`); canonical manifest with `manifest_hash`/`replay_id`; modern `modern_source_verified` vs migrated `legacy_migrated_internal_only` levels; no legacy upgrade |
| Replay publication & verification | Exclusive same-parent temp files, no-replace publication, manifest-last commit marker for `--output` + `--manifest` (exit 26 on incomplete publication); `store verify-replay` independently recomputes evidence/manifest and reports first differing output byte in text/JSON without mutating inputs |
| Deterministic identity | Canonical logical dataset path + semantic configuration fingerprint → `ing_` + 128-bit hex id; no timestamps in identity |
| Local privacy | No network, no cloud, no execution of dataset content, no elevated privileges required for processing; `#![forbid(unsafe_code)]` in this crate |

> Scope reminder: Phase 4 implements exact-byte reconstruction and replay (not detection execution). Phase 5.1 implements experiment-definition validation/deterministic identity; Phase 5.2 implements frame/engine/writer/selector/spool infrastructure; Phase 5.3 implements all nine v1 operation semantics; Phase 5.4 implements `aegis experiment run` over read-only stored evidence with canonical manifests and manifest-last publication; Phase 5.5 implements independent read-only `aegis experiment verify` with strict manifest parsing, hash/ID recomputation, streaming output verification and optional SQLite provenance/reexecution; Phase 5.6 implements observational read-only `aegis experiment compare` with the verifier gate, streaming byte/framing/record/JSON Pointer diffs, provenance matching and conservative attribution (no detection PASS/FAIL or diagnosis). Phase 5.7 completes hardening, deterministic property/adversarial tests, reproducible release benchmarks and formal Phase 5 closure (ADR-0023 accepted). Phase 6.0 research/design (Detection Pipeline Diagnosis) is complete ([final report](docs/phase6/research/phase6-0-final-report.md), CONDITIONAL GO); Phase 6.1 implements the narrow two-stage capture comparison pilot ([report](docs/phase6/phase6-1-report.md)) with read-only verified captures, explicit opaque links, closed contracts and deterministic reports. Phase 6.2 implements strict linear 3–16-stage diagnosis ([report](docs/phase6/phase6-2-report.md), [semantics](docs/phase6/pipeline-diagnosis-semantics.md)) over v2 bundles with explicit multi-stage correspondence, earliest observed divergence and conservative restoration observations, while rejecting content-based identity guessing, unverified links, arbitrary scripts, live collectors and general DAGs. Phase 6.3 evaluates and integrates a pinned local Zircolite v4.11.0 backend for opt-in detection-impact feasibility ([report](docs/phase6/phase6-3-report.md), [ADR-0026](docs/decisions/0026-local-detection-backend-integration.md)), with explicit experiment/outcome/correlation contracts and no native detection engine or Sigma implementation. Phase 6.4 implements optional explicit backend isolation (Bubblewrap + prlimit) with adversarial tests, trusted/isolated real Zircolite validation, v2 execution profile metadata and benchmarks; it is a documented bounded profile, not a complete sandbox or production certification. Phase 6 detection-impact integration is **opt-in/conditional local feasibility**; normalized event derivation, a general diagnosis engine and a native Sigma execution engine remain **not implemented**. AEGISRANGE is not a full detection engine today.

---

## How it works

### Source identity and resume lifecycle (implemented)

```mermaid
flowchart LR
    A[Dataset path] --> B[DatasetRoot::open_file]
    B --> C[Stream full source: full_source_hash]
    C --> D[Create ingestion + initial checkpoint + source identity in one transaction]
    D --> E[Process frames in batches]
    E --> F[Check descriptor metadata before batch commit]
    F -->|changed| X[RESUME_SOURCE_CHANGED exit 16; rollback batch]
    F -->|stable| G[Insert exact bytes + hashes + advance checkpoint]
    G --> H{EOF?}
    H -->|no| E
    H -->|yes| I{processed hash == stored full hash?}
    I -->|no| X
    I -->|yes| J[Mark complete]
    J --> K[store verify: recompute hashes and source identity]
```

```mermaid
flowchart TD
    S[Start ingest] --> Q{Existing canonical dataset_path?}
    Q -->|no| N[Hash whole source before any DB write<br/>Insert source identity]
    Q -->|yes| V[Verify stored evidence + checkpoint]
    V -->|corrupt| ERR1[STORE_CORRUPT exit 13]
    V -->|invalid checkpoint| ERR2[INTEGRITY_CHECKPOINT_INVALID exit 15]
    V -->|legacy partial| ERR3[SOURCE_IDENTITY_UNAVAILABLE exit 16]
    V -->|intact| H[Stream whole source:<br/>prefix_hash + full_source_hash]
    H -->|mismatch| ERR4[RESUME_SOURCE_CHANGED exit 16]
    H -->|match| R[Seek to next_offset and continue batches]
    N --> R
    R --> DONE[Complete only if processed hash == stored full hash]
```

---

## Architecture overview

```mermaid
flowchart LR
    DS[Dataset JSONL] --> ING[Ingestion Engine<br/>bounded reader + safe paths]
    ING --> VAL[Validation<br/>UTF-8, unique JSON, depth, schemas]
    ING --> HASH[Versioned BLAKE3 hashing]
    VAL --> STORE[(SQLite Evidence Store)]
    HASH --> STORE
    STORE --> VER[store verify]
    STORE --> INS[store inspect]
    STORE --> REC[store reconstruct / replay]
    REC --> MAN[Canonical manifest]
    STORE --> VRF[store verify-replay]
    MAN --> VRF
    VER --> OUT[Structured JSON/text status]
    INS --> OUT
```

**Implemented modules**

| Module | Responsibility |
|---|---|
| `src/jsonl.rs` | Streaming byte-level JSONL framing, offsets, terminators, limits; no JSON interpretation |
| `src/ingest.rs` | Record interpretation, fail-fast reporting, issue codes |
| `src/safe_path.rs` | Explicit-root safe opening (`openat2`/fallback `openat`, `fstat`, `O_NOFOLLOW`) |
| `src/validation.rs` | Schema/version classification, duplicate-key rejection, JSON depth, semantic checks, `ValidDocument` boundary |
| `src/hashing.rs` | Versioned hash domains for payload, evidence, prefix, source, config and ingestion id |
| `src/store.rs` | SQLite schema/migrations, transactions, checkpoints, resume verification, `verify`, `inspect`, read-only open helper |
| `src/reconstruct.rs` | Read-only snapshot, ordered evidence frame validation, eligibility/verification levels, exact-byte reconstruction |
| `src/replay_manifest.rs` | Strict canonical manifest codec/parser/schema, manifest hash and replay ID derivation |
| `src/replay.rs` | `ReplaySource`, semantic revalidation replay, streaming output comparison and independent verify-replay |
| `src/publication.rs` | Exclusive temp files, no-replace publication, manifest-last combined protocol and incomplete-publication cleanup |
| `src/cli.rs` | `aegis validate`, `aegis ingest`, `aegis store init|reconstruct|replay|verify-replay|migrate|verify|inspect`; controlled stdin/stdout/stderr exit policy |

---

## Data and evidence integrity model

- **Original bytes win:** each record payload is stored as an exact BLOB with newline terminator kept separately (`LF`, `CRLF` or `NONE`). JSON is never reserialized for storage or hashing.
- **Reconstruction:** `records` + `empty_lines` + offsets + terminators reconstruct the processed prefix byte-for-byte.
- **Evidence hashes:**
  - `payload_hash`: `BLAKE3("aegis.raw.payload.v1\0" || payload)`
  - `record_hash`: `BLAKE3("aegis.raw.evidence.v1\0" || u64be(payload_len) || payload || terminator_code)`
  - `prefix_hash`: `BLAKE3("aegis.raw.prefix.v1\0" || bytes[0..next_offset])`
  - `full_source_hash`: `BLAKE3("aegis.raw.source.v1\0" || full source bytes)`
  - `config_fingerprint` and deterministic `ingestion_id` bind semantic limits and logical path.
- **Atomic checkpoints:** each batch commits evidence rows and the corresponding checkpoint in a single SQLite transaction; `complete` is set only after EOF verification.
- **Fail-closed verification:** `store verify` never repairs or overwrites evidence. Statuses: `intact` (0), `incompatible_version` (12), `corrupt` (13), `metadata_inconsistent` (14), `checkpoint_invalid` (15), `storage_access_error` (3).
- **Source identity status (AUDIT3-008):** fixed for new/migrated stores; resume validates the whole source hash and prefix; concurrent writes cause explicit failure rather than silent version mixing. This is detection, **not** an OS immutable snapshot. A plain unkeyed BLAKE3 digest does not prove authorship (AUDIT3-009).

Detailed contracts: [integrity contract](docs/phase3/integrity-contract.md), [persistence schema](docs/phase3/persistence-schema.md), [checkpoint and resume](docs/phase3/checkpoint-and-resume.md), [source identity design](docs/phase3-2/source-identity-design.md).

---

## Current project status

| Phase | Status | Summary |
|---|---|---|
| 0 | Completed | Research, competitor/originality analysis, ADRs, architecture, risk and roadmap |
| 1 / 1.1 | Completed | Event/experiment model v0.1, JSON Schema, `aegis validate`, duplicate-key/depth/CLI hardening |
| 2 / 2.1 | Completed | Safe bounded JSONL ingestion, duplicate/depth handling, FIFO-safe root, deterministic fallback tests |
| 3 | Completed | Persistent SQLite evidence store, BLAKE3 contract, checkpoints, resume, `store verify|inspect` |
| 3.1 | Completed | Integrity hardening: metadata binding, state/checkpoint invariants, resume pre-verification, orphan detection, schema/canonical-path guards |
| 3.2 / 3.2.1 | Completed | Source identity (`full_source_hash`, `aegis.source.v1`); Phase 3.2.1 verification/migration hardening: EOF source-hash checks for all states, orphan detection in all tables, explicit `store migrate`, trust-model documentation |
| 4 | Completed | Exact-byte reconstruction, deterministic exact-byte replay with semantic revalidation, canonical manifest, manifest-last publication, independent `verify-replay`, hardening and benchmarks |
| 5 | Completed / closed | `aegis.experiment/v0.2` contract/validator, `aegis experiment validate`, all nine operations, `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>`, canonical `aegis.experiment.manifest.v1`/manifest hash/run ID, exclusive 0600 temps, manifest-last publication/exit 31, `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`, observational `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` with integrity gate, streaming byte/framing/record/RFC6901 diffs, provenance matching, bounded reports and conservative attribution, hardening/property tests, independent static audit remediation, reproducible release benchmarks and closure (no detection/diagnosis) |
| 6+ | Not started | Diagnosis/Sigma/Linux collector/release quality phases |

**Tests:** 457 passing locally (`cargo test --locked`): 102 library unit tests and integration suites for CLI, experiment definitions/runs, transformation engine/writer/operations, manifest golden vectors, hashing, ingestion, store, validation, reconstruction, replay, publication, integrity, schema hardening, deterministic Phase 5 property/adversarial regressions, Phase 6.1 two-stage capture comparison, Phase 6.2 multi-stage diagnosis and Phase 6.3 detection experiment/adapter/outcome/correlation contracts and Phase 6.4 backend isolation/adversarial tests. Local release benchmarks are recorded in [docs/phase5/benchmark-results.json](docs/phase5/benchmark-results.json), [docs/phase6/benchmark-results.json](docs/phase6/benchmark-results.json), [docs/phase6/pipeline-benchmark-results.json](docs/phase6/pipeline-benchmark-results.json), [docs/phase6/detection-benchmark-results.json](docs/phase6/detection-benchmark-results.json) and [docs/phase6/isolation-benchmark-results.json](docs/phase6/isolation-benchmark-results.json); no external fuzzing campaign, formal verification, coverage percentage or production stress certification is claimed.

---

## Technology stack

- **Language:** Rust 1.91.1, edition 2024, MSRV 1.91; synchronous; **no unsafe code** in this crate (`#![forbid(unsafe_code)]`).
- **CLI:** `clap` 4.6 (derive).
- **Serialization/validation:** `serde` 1.0, `serde_json` 1.0, `jsonschema` 0.66 (Draft 2020-12, default features off, embedded schemas).
- **Persistence:** `rusqlite` 0.44 (`bundled` SQLite, no default features), WAL + `synchronous=FULL`.
- **Integrity hashing:** `blake3` 1.8.
- **Linux path safety:** `rustix` 1.1 (`fs` feature).
- **Errors:** `thiserror` 2.0.
- **Tests:** `assert_cmd`, `predicates`, `tempfile`.

`Cargo.lock` pins 120 packages; 84 unique packages are in the normal Linux dependency tree. Security audit tools (`cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`) are not installed in the current local environment and have not been executed.

---

## Installation and prerequisites

Requirements:

- Linux (x86_64 tested; path safety uses Linux `openat2`/fallback `openat`)
- Rust toolchain **1.91.1** or compatible stable with edition 2024
- `git` only for cloning the repository
- No Docker, database server, cloud account or root privileges required for validation/ingestion

```console
git clone https://github.com/Ghostalex07/AEGISRANGE.git
cd AEGISRANGE
rustc --version
cargo --version
```

## Build instructions

```console
cargo build --release --locked
./target/release/aegis --help
```

The built binary is `target/release/aegis`. `Cargo.lock` is committed and all validation commands use `--locked`.

---

## Usage examples

```console
# Validate an event or experiment document
cargo run --locked -- validate fixtures/valid/event-minimal.json
# OK event aegis.event/v0.1

# Ingest JSONL without persistence (in-memory report)
cargo run --locked -- ingest --root fixtures/ingest sample.jsonl
cargo run --locked -- ingest --root fixtures/ingest --format json sample.jsonl

# Persistent evidence store
cargo run --locked -- store init /tmp/aegis.db
cargo run --locked -- ingest --root fixtures/ingest --store /tmp/aegis.db --format json sample.jsonl
cargo run --locked -- store verify /tmp/aegis.db --format json
cargo run --locked -- store inspect /tmp/aegis.db --format json

# Phase 4: reconstruct/replay from stored evidence (read-only SQLite snapshot)
# Use the ingestion_id reported by ingest (ing_...)
cargo run --locked -- store reconstruct /tmp/aegis.db <INGESTION_ID>
cargo run --locked -- store replay /tmp/aegis.db <INGESTION_ID> --output /tmp/replayed.jsonl --manifest /tmp/replay-manifest.json
cargo run --locked -- store verify-replay /tmp/aegis.db /tmp/replay-manifest.json --output /tmp/replayed.jsonl --format json

# Phase 5.1: validate an experiment definition without executing it (no store access)
cargo run --locked -- experiment validate <EXPERIMENT.json> --format json

# Phase 5.4: run an experiment over read-only stored evidence and publish output + manifest
cargo run --locked -- experiment run <EXPERIMENT.json> --store /tmp/aegis.db --output /tmp/derived.jsonl --manifest /tmp/experiment-manifest.json --format json

# Phase 5.5: independently verify manifest + actual output (add --store for provenance/reexecution)
cargo run --locked -- experiment verify /tmp/experiment-manifest.json --output /tmp/derived.jsonl --store /tmp/aegis.db --format json

# Phase 5.6: compare verified original evidence with recomputed derived output (read-only; differences exit 0)
cargo run --locked -- experiment compare /tmp/aegis.db /tmp/experiment-manifest.json --format json

# Phase 5.7: reproducible release benchmarks (manual; requires /usr/bin/time)
cargo build --release --locked --example bench_phase5_engine
python3 scripts/benchmark_phase5.py --output docs/phase5/benchmark-results.json

# Phase 6.1: two-stage capture validation/comparison (read-only, local)
cargo run --locked -- capture validate /tmp/capture-bundle.json --format json
cargo run --locked -- capture compare /tmp/capture-bundle.json --format text

# Phase 6.2: linear 3-16 stage diagnosis (read-only, local)
cargo run --locked -- capture validate /tmp/pipeline-bundle.json --format json
cargo run --locked -- capture diagnose /tmp/pipeline-bundle.json --format text

# Phase 6.1/6.2: reproducible capture benchmarks (manual; requires /usr/bin/time)
cargo build --release --locked --example capture_bundle_seal
cargo build --release --locked --example capture_pipeline_bundle_seal
python3 scripts/benchmark_phase6.py --output docs/phase6/benchmark-results.json
python3 scripts/benchmark_phase6_pipeline.py --output docs/phase6/pipeline-benchmark-results.json

# Legacy stores require explicit migration; verify/inspect never migrate implicitly:
cargo run --locked -- store verify /tmp/legacy-aegis.db --format json
# exit 21: {"status":"migration_required",...,"issues":[{"code":"STORE_MIGRATION_REQUIRED",...}]}
cargo run --locked -- store migrate /tmp/legacy-aegis.db
# OK store migrated aegis.store/v1
cargo run --locked -- store verify /tmp/legacy-aegis.db --format json
```

Example store verification result:

```json
{"status":"intact","schema_version":"aegis.store/v1","hash_contract":"aegis.raw.v1","ingestions_checked":1,"records_checked":3,"issues":[]}
```

### Exit codes

| Code | Meaning |
|---:|---|
| 0 | Success / `intact` |
| 2 | CLI usage error |
| 3 | I/O or path error (`OPEN_IO_ERROR`, `SYMLINK_REJECTED`, `STORE_DATASET_CONFLICT`, …) |
| 4 | Size/record limit or store config invalid |
| 5–8 | Validation: syntax, unsupported version, schema, semantic |
| 9 | Duplicate JSON key |
| 10 | JSON resource/depth limit |
| 11 | Record interpretation problem (UTF-8/JSON/schema) |
| 12 | Incompatible store schema/contract version |
| 13 | Corrupt evidence or SQLite store |
| 14 | Metadata/state/orphan inconsistency |
| 15 | Invalid checkpoint |
| 16 | Source changed/unavailable on resume |
| 17 | Ingestion configuration mismatch |
| 18 | Ingestion already complete |
| 19 | Previous ingestion failed and is not resumable |
| 20 | Store write error |
| 21 | Legacy store migration required (`store verify`/`inspect`/`init` do not auto-migrate; run `store migrate`) |
| 22 | Ingestion ID not found |
| 23 | Ingestion not complete/eligible (partial, failed, legacy partial) |
| 24 | Replay manifest invalid (syntax, schema, contracts, prohibited values) |
| 25 | Replay verification failed (hash/id/field/level/output mismatch) |
| 26 | Replay publication incomplete (manifest-last failure after output publication or stdout+manifest failure; cleanup/status reported) |
| 27 | Experiment definition invalid (`aegis experiment validate`/`run`; schema/contracts/fields/pointers/IDs/limits) |
| 28 | Transformation failed (target/type/order/timestamp/JSON/depth/output-limit or framing error; no target publish) |
| 29 | Experiment manifest invalid (syntax/schema/contracts/embedded definition/fields/canonical bounds; verify) |
| 30 | Experiment verification failed (identity/hash/step/provenance/output mismatch; verify) |
| 31 | Experiment publication incomplete (manifest-last failure after output publication; cleanup/status reported) |

---

## Example CLI workflows

### 1. Validate fixtures

```console
cargo test --locked
cargo run --locked -- validate fixtures/valid/experiment-minimal.json
```

### 2. Preserve a JSONL dataset and verify it

```console
aegis store init ./lab.db
aegis ingest --root ./datasets --store ./lab.db --format json sample.jsonl
aegis store verify ./lab.db --format json
aegis store inspect ./lab.db --format json
```

### 3. Resume after an interruption

A partial ingestion remains `in_progress` only if the source is unchanged and verifiable. Re-running the same command with the same path and limits resumes after validating stored evidence and `full_source_hash`. Changed prefix/suffix/size/configuration returns a non-zero error and never silently completes.

### 4. Explicit legacy migration

A legacy store is one created before source identity tables (`source_identities`, `legacy_source_ingestions`) existed. `store verify`, `store inspect` and `store init` never migrate implicitly: they return `migration_required` / `STORE_MIGRATION_REQUIRED` with **exit code 21** and perform no writes, including on read-only files. Migration is explicit, additive, transactional and idempotent; legacy in-progress ingestions remain non-resumable, while existing evidence is preserved:

```console
# Inspect/verify on a legacy store reports migration required (no writes)
aegis store verify ./legacy.db --format json
# exit code 21; JSON status "migration_required", issue STORE_MIGRATION_REQUIRED

# Explicit migration (requires write access; read-only fails with store write error 20)
aegis store migrate ./legacy.db
# OK store migrated aegis.store/v1

# Normal verification and inspection after migration
aegis store verify ./legacy.db --format json
aegis store inspect ./legacy.db --format json
```

### 5. Reconstruct, replay and verify Phase 4 evidence

`store reconstruct` recovers the exact original bytes from stored frames without JSON parsing. `store replay` semantically revalidates each record through `interpret_payload` and emits the same exact bytes; with `--manifest` it writes a canonical provenance manifest. Output and manifest targets must be new files; combined publication uses the manifest as the last commit marker (not two-file atomicity). `store verify-replay` independently recomputes everything from the store and can compare an output file byte-by-byte, reporting the first differing 0-based offset.

```console
# Exact reconstruction to stdout or a new file
aegis store reconstruct ./lab.db <INGESTION_ID> --output ./reconstructed.jsonl
# Exact-byte replay with canonical manifest commit marker
aegis store replay ./lab.db <INGESTION_ID> --output ./replayed.jsonl --manifest ./replay.json
# Independent verification (text or JSON report; never mutates inputs)
aegis store verify-replay ./lab.db ./replay.json --output ./replayed.jsonl --format json
```

### 6. Run with local offline toolchain

All core functionality is local and synchronous; `--offline` works after dependencies are cached:

```console
cargo test --locked --offline
```

---

## Testing instructions

```console
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked
```

Test groups (457 total): library unit tests (102), CLI experiment (9), CLI experiment compare (4), CLI experiment run (3), CLI experiment verify (3), CLI capture (4), CLI capture pipeline (2), CLI detection (1), CLI ingest (11), CLI reconstruct (6), CLI replay (9), CLI store (10), CLI validate (20), CLI verify-replay (9), capture API (24), capture pipeline API (11), detection API (11), experiment compare API (24), experiment contract (15), experiment manifest (2), experiment run API (4), experiment verify API (11), hashing API (8), ingest API (22), Phase 4 hardening (4), Phase 4.1 integrity (4), Phase 4.1 hardening (3), reconstruct API (4), replay API (5), replay manifest (10), store API (23), transform API (10), transform operations (18), validation API (32), Phase 5 hardening (8), phase6_4 isolation (11). Test fixtures live under `fixtures/`; tests create temporary stores/datasets outside the repository. Phase 4 benchmark environment/results are recorded in [docs/phase4/p4-8-report.md](docs/phase4/p4-8-report.md); reproducible runners/raw results are `scripts/benchmark_phase5.py`/[docs/phase5/benchmark-results.json](docs/phase5/benchmark-results.json), `scripts/benchmark_phase4.py`/[docs/phase4/benchmark-results.json](docs/phase4/benchmark-results.json) `scripts/benchmark_phase6.py`/[docs/phase6/benchmark-results.json](docs/phase6/benchmark-results.json) and `scripts/benchmark_phase6_pipeline.py`/[docs/phase6/pipeline-benchmark-results.json](docs/phase6/pipeline-benchmark-results.json), `scripts/benchmark_phase6_3.py`/[docs/phase6/detection-benchmark-results.json](docs/phase6/detection-benchmark-results.json), and `scripts/benchmark_phase6_4.py`/[docs/phase6/isolation-benchmark-results.json](docs/phase6/isolation-benchmark-results.json) (see [P4.1.3](docs/phase4/p4-1-3-report.md), [phase5-7-report.md](docs/phase5/phase5-7-report.md), [phase6-1-report.md](docs/phase6/phase6-1-report.md), [phase6-2-report.md](docs/phase6/phase6-2-report.md), [phase6-3-report.md](docs/phase6/phase6-3-report.md) and [phase6-6-report.md](docs/phase6/phase6-6-report.md)).

---

## Documentation index

The central English index is [docs/README.md](docs/README.md). Key entry points:

- **Architecture and overview:** [docs/architecture/overview.md](docs/architecture/overview.md), [Phase 3 design](docs/phase3/design.md), [source identity design](docs/phase3-2/source-identity-design.md)
- **Research and prior art:** [docs/research/](docs/research/), [competitive analysis](docs/research/competitive-analysis.md), [originality analysis](docs/research/originality-analysis.md), [Rust ecosystem](docs/research/rust-ecosystem.md), [research log](docs/research/research-log.md)
- **Architecture Decision Records:** [docs/decisions/](docs/decisions/) (ADR-0001…0023), including [ADR-0017 store](docs/decisions/0017-persistent-evidence-store.md), [ADR-0018 Phase 3.1](docs/decisions/0018-phase3-1-integrity-hardening.md), [ADR-0019 source identity](docs/decisions/0019-source-identity-and-immutability.md), [ADR-0020 explicit migration](docs/decisions/0020-explicit-legacy-migration-and-verification-hardening.md), [ADR-0021 Phase 4 replay](docs/decisions/0021-reconstruction-and-deterministic-replay.md), [ADR-0022 Phase 5 experiment contract (accepted for design; Phase 5.1 validation implemented)](docs/decisions/0022-declarative-fault-experiment-contract.md), [ADR-0023 Phase 5 provenance/verification/comparison (accepted at Phase 5.7 closure)](docs/decisions/0023-experiment-provenance-verification-and-comparison.md)
- **Phase 5 design, validation, engine, operations, run/publication, verification and comparison:** [Phase 5.0 design report](docs/phase5/report.md), [Phase 5.1 implementation report](docs/phase5/phase5-1-report.md), [Phase 5.2 implementation report](docs/phase5/phase5-2-report.md), [Phase 5.3 implementation report](docs/phase5/phase5-3-report.md), [Phase 5.4 implementation report](docs/phase5/phase5-4-report.md), [Phase 5.5 implementation report](docs/phase5/phase5-5-report.md), [Phase 5.6 implementation report](docs/phase5/phase5-6-report.md), [Phase 5.7 closure report](docs/phase5/phase5-7-report.md), [Phase 5 benchmark results](docs/phase5/benchmark-results.json), [research](docs/phase5/research.md), [experiment contract](docs/phase5/experiment-contract.md), [transformation model](docs/phase5/transformation-model.md), [provenance](docs/phase5/provenance-and-integrity.md), [security review](docs/phase5/security-review.md), [implementation plan](docs/phase5/implementation-plan.md)
- **Phase 4 replay and reconstruction:** [report](docs/phase4/report.md), [architecture](docs/phase4/architecture.md), [reconstruction contract](docs/phase4/reconstruction-contract.md), [replay contract](docs/phase4/replay-contract.md), [security review](docs/phase4/security-review.md), [test matrix](docs/phase4/test-matrix.md), [P4-8 closure and benchmarks](docs/phase4/p4-8-report.md), [P4.1.1 integrity remediation](docs/phase4/p4-1-1-report.md), [P4.1.2 manifest/store hardening](docs/phase4/p4-1-2-report.md), [P4.1.3 docs and reproducible benchmarks](docs/phase4/p4-1-3-report.md), [P4.1.4 re-audit closure](docs/phase4/p4-1-4-report.md), [Phase 4 independent audit](docs/audits/phase4-independent-audit.md), [Phase 4.1 re-audit](docs/audits/phase4-1-independent-reaudit.md), [implementation reports](docs/phase4/p4-0-report.md)
- **Phase 3.2.1 hardening:** [report](docs/phase3-2-1/report.md), [verification hardening](docs/phase3-2-1/verification-hardening.md), [migration contract](docs/phase3-2-1/migration-contract.md), [security review](docs/phase3-2-1/security-review.md), [test matrix](docs/phase3-2-1/test-matrix.md)
- **Ingestion:** [Phase 2 design](docs/phase2/ingestion-design.md), [Phase 2.1 hardening](docs/phase2-1/report.md)
- **Persistence and integrity:** [integrity contract](docs/phase3/integrity-contract.md), [persistence schema](docs/phase3/persistence-schema.md), [checkpoint and resume](docs/phase3/checkpoint-and-resume.md), [Phase 3 report](docs/phase3/report.md), [Phase 3.1 report](docs/phase3-1/report.md)
- **Security reviews:** [Phase 3 security review](docs/phase3/security-review.md), [Phase 3.1 security review](docs/phase3-1/report.md), [Phase 3.2 security review](docs/phase3-2/security-review.md), [Phase 3.2.1 security review](docs/phase3-2-1/security-review.md), [Phase 2 security review](docs/phase2/security-review.md)
- **Audits:** [Phase 1 audit](docs/audits/PHASE1-TECHNICAL-AUDIT.md), [Phase 3 independent audit and resolutions](docs/audits/PHASE3-INDEPENDENT-AUDIT.md), [Phase 3.2 independent audit and Phase 3.2.1 remediation](docs/audits/PHASE32-INDEPENDENT-AUDIT.md)
- **Testing:** [Phase 4 test matrix](docs/phase4/test-matrix.md), [Phase 4 benchmarks and hardening](docs/phase4/p4-8-report.md), [P4.1.3 reproducible benchmark results](docs/phase4/p4-1-3-report.md), [Phase 3.2.1 test matrix](docs/phase3-2-1/test-matrix.md), [Phase 3.2 test matrix](docs/phase3-2/test-matrix.md), [Phase 3 test matrix](docs/phase3/test-matrix.md), [Phase 2.1 test matrix](docs/phase2-1/test-matrix.md), [testing strategy](docs/architecture/testing-strategy.md)
- **Roadmap and risks:** [docs/architecture/roadmap.md](docs/architecture/roadmap.md), [docs/architecture/risks.md](docs/architecture/risks.md)

Historical Phase 0–3.1 documents are primarily in Spanish and are preserved for audit traceability; newer documentation is in English. The [Phase 3.2.1 report](docs/phase3-2-1/report.md) summarizes current status in English; the [Phase 3.2 report](docs/phase3-2/report.md) is historical for Phase 3.2.

---

## Roadmap

| Phase | Focus | State |
|---|---|---|
| 0 | Research, originality, architecture, ADRs | Done |
| 1 / 1.1 | Event/experiment model, validation CLI, hardening | Done |
| 2 / 2.1 | Safe JSONL ingestion and hardening | Done |
| 3 / 3.1 / 3.2 / 3.2.1 | Persistent evidence, hashing, checkpoints, integrity hardening, source identity, explicit migration | Done |
| 4 | Deterministic reconstruction/replay over persisted evidence, canonical manifests, publication and verify-replay | Done |
| 5 | Controlled fault injection | Completed / closed (Phases 5.1–5.7 implemented, hardened, audited, benchmarked and documented); Phase 6 implementation started in Phases 6.1–6.2 |
| 6 | Rule-based diagnosis with evidence | Phase 6.0 research, 6.1 two-stage comparison, 6.2 strict linear multi-stage diagnosis, 6.3 opt-in local detection-impact feasibility integration and 6.4 opt-in Bubblewrap/prlimit isolation implemented (`aegis capture validate|compare|diagnose`, `aegis detection validate|run|compare`, ADR-0024/0025/0026/0027); [Phase 6.4 report](docs/phase6/phase6-6-report.md); native detection engine/Sigma execution integration not implemented |
| 7 | Sigma interoperability (deferred) | Not started |
| 8 | Linux collector / auditd / eBPF (advanced, deferred) | Not started |
| 9 | Quality, release, CI hardening | Not started |

No release artifact, hosted service or dashboard exists yet.

---

## Security considerations and limitations

- **Not an authentication system:** unkeyed BLAKE3 detects corruption/inconsistency, not authorship. An attacker with write access to the SQLite store can rewrite evidence and hashes consistently (AUDIT3-009). MAC/signature or external anchoring is future work.
- **Source identity is detection, not a snapshot:** full source hashing and metadata checks prevent silent completion on changed content, but there is no OS snapshot/lease; concurrent writes may cause explicit failure (`RESUME_SOURCE_CHANGED`, 16). Legacy v1 in-progress ingestions without source identity cannot be resumed (`SOURCE_IDENTITY_UNAVAILABLE`, 16). Legacy stores are migrated only via explicit `store migrate`; verify/inspect on a legacy store return `STORE_MIGRATION_REQUIRED` (21) without writing (including read-only files). Legacy markers are unauthenticated compatibility metadata, not a trust anchor against a database writer (AUDIT3-009).
- **Trust model:** the `--root` directory and `--store` path are explicit operator-trusted paths; dataset content and relative paths are untrusted and bounds-checked. Hardlinks/mounts inside the root remain trust-boundary limits.
- **No confidentiality at rest:** SQLite/WAL files are plaintext; rely on OS permissions/disk encryption if needed.
- **Phase 4 verification boundaries:** reconstruction/replay/verify-replay open SQLite read-only and never repair evidence or trust stored hash columns or manifest values alone. They enforce shared read-only schema/DDL, orphan (all five child tables) and selected-ingestion metadata validation before output; parsed manifest input is hard-capped at 64 KiB and regular-file checked. Legacy complete evidence stays `legacy_migrated_internal_only` with null `source_contract`/`full_source_hash` and is never upgraded; unkeyed BLAKE3 still provides no authenticity against a writer rewriting all evidence and hashes (AUDIT3-009).
- **Publication is not two-file atomicity:** combined `--output` + `--manifest` uses a manifest-last commit marker. If manifest publication fails after output publication, cleanup of the just-published output is attempted and exit 26 `REPLAY_PUBLICATION_INCOMPLETE` reports the limitation; a crash between renames can leave output without manifest (uncommitted) and temp files may remain. `stdout` cannot be rolled back; with `--manifest`, failed/broken stdout writes no manifest (exit 26 for broken pipe, 3 for non-pipe I/O). `--output` / `--manifest` publication targets must be new regular-file paths; existing targets and symlinks are never overwritten or followed during publication. Read-only inputs (`verify-replay` manifest/output and SQLite store paths) may follow symlinks, require regular files where applicable, and never mutate them. `--store` must not resolve to the same file as the dataset (`STORE_DATASET_CONFLICT`, 3).
- **Phase 5.1 definition-validation boundaries:** `aegis experiment validate` reads only a bounded regular definition file (65,536-byte cap, depth 127), rejects duplicate/unknown fields and unsupported numbers, and never opens SQLite or executes transformations. Exact integers never pass through `f64`; non-integers use finite binary64 semantics (not arbitrary decimal precision), with overflow/underflow rejected. Definition hashes/IDs use unkeyed versioned BLAKE3 domains and are not signatures.
- **Phase 5.2/5.3 transform boundaries:** `src/transform.rs` enforces exact untouched bytes/terminators, incremental derived writer output with prechecked limits (payload/record/byte counts, checked addition, terminators included in bytes), poisoned failure state after write/limit errors, deterministic BLAKE3 selector ranking, and spool files created exclusively (0600 on Unix) in a caller-supplied trusted directory with best-effort cleanup (plaintext crash residue possible, no secure-erase claim). Phase 5.3 implements all nine v1 operations (field add/remove/rename/replace, UTF-8 scalar truncation, strict integer RFC 3339 timestamp shifting, drop/duplicate/reorder). Selector/stream hashes are unkeyed consistency identities, not signatures.
- **Phase 5.4 run/publication boundaries:** `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>` opens SQLite read-only and verifies evidence/eligibility before streaming into the transform engine; original evidence and the original dataset path are never mutated/read. Outputs must be new distinct paths (not symlinks/existing targets/store/definition aliases); temps are exclusive hidden `0600` siblings synced before no-replace publication output-then-manifest; manifest failure after output attempts cleanup of only the just-published output and returns exit 31 with explicit uncommitted-output reporting when cleanup fails. Crash residue/spool plaintext and operator-trusted parent TOCTOU limits remain; manifests are not signatures.
- **Phase 5.5 verify boundaries:** `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]` is read-only over manifest/output/store and never repairs or mutates artifacts. Strict bounded manifest parsing rejects invalid/oversized/duplicate/depth/unknown/legacy-modern-inconsistent structures as exit 29; valid manifests with recomputed identity/hash/step/output/provenance mismatches fail exit 30; access/path conflicts exit 3 and inherited evidence errors preserve 12/13/14/15/21/22/23. Without `--store`, verification is `self_contained`: step selector/affected-count/cardinality semantics are checked for internal consistency, but original source input/provenance, deterministic re-execution and actual input-driven step hashes cannot be proven; with `--store`, it verifies read-only SQLite eligibility/binding and deterministically re-executes via shared Phase 5.3 primitives in an isolated non-publishing pipeline (private 0700 per-run system-temp directory with exclusive 0600 spool files, best-effort cleanup; TMPDIR trust/crash plaintext residue possible) comparing exact output bytes and all step summaries. Unkeyed BLAKE3 provides integrity/consistency, not authenticity; operator-trusted parent TOCTOU remain out of scope.
- **Phase 5.6 compare boundaries:** `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` is read-only/observational: no external output argument, no store/manifest/output mutation and no original dataset read. It reuses the Phase 5.5 verifier as an integrity gate over privately recomputed derived output; invalid manifest exits 29, failed verification/gate exits 30 (failure reports have `status:"failed"`, `verified:false` and no comparison metrics), inherited evidence errors preserve 12/13/14/15/21/22/23, path conflicts exit 3, and differences exit 0 with `status:"compared"`. Byte/framing comparison streams with 0-based offsets and payload/terminator/framing/position/truncation/extension classification; records match only by `(source_record_index, copy_ordinal)` provenance, never JSON content; field diffs use deterministic RFC 6901 pointers and type/length/shape summaries only (no raw sensitive values) with 100 record/100 field detail caps. Attribution distinguishes first observed divergence, unique provable first responsible transformation and last affecting transformation, otherwise `unknown`; per-step/per-field intermediate values are not persisted and duplicate copies are not field-diffed. Memory holds O(records/frames) metadata bounded by experiment limits plus one bounded payload/fixed buffers; private `0700`/`0600` temp output/spool may leave plaintext crash residue; unkeyed BLAKE3, legacy internal-only/no upgrade and shared-primitive reexecution remain accepted limits. Comparison is not detection/diagnosis or a PASS/FAIL verdict. Phase 5.7 hardening/closure also rejects non-regular/FIFO/device store and definition paths before blocking, enforces canonical-definition size caps, rejects raw CR/LF writer payloads, escapes pointer/control diagnostics, validates manifest semantic invariants before publication, and uses randomized Phase 5 temp/spool names; accepted limits remain AUDIT3-009, trusted-parent TOCTOU, plaintext temp/spool crash residue, legacy internal-only, record-level byte/record last-affecting attribution, conservative/unknown field attribution and duplicate copies not field-diffed. **Phase 5 is closed (ADR-0023 accepted).**
- **No network / no command execution:** validation, ingestion, reconstruction, replay and verification do not execute dataset content or detection rules. The CLI opens only local files; `--store` must not resolve to the same file as the dataset (`STORE_DATASET_CONFLICT`, 3).
- **No production-readiness claim:** this is a lab/experimental engineering project; deterministic in-tree property/adversarial tests and local release benchmarks exist (see [phase5-7-report.md](docs/phase5/phase5-7-report.md)), but no external fuzzing campaign, formal verification, production stress certification, external security certification or dependency vulnerability scan has been completed. Independent static audit occurred with shell denied and runtime gates rerun by the operator. Security tools `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy` were unavailable locally.

Please report security issues privately via [GitHub Security Advisories](https://github.com/Ghostalex07/AEGISRANGE/security/advisories/new) — see [SECURITY.md](SECURITY.md).

---

## Contributing

Contributions, bug reports and design discussions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) before opening a pull request. Keep changes small, tested and consistent with the project constraints: synchronous Rust, no unsafe, no unnecessary dependencies, exact byte preservation, deterministic tests and no silent success on corrupted evidence.

---

## License

Licensed under **MIT OR Apache-2.0** at your option (see [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE)). Third-party rules (for example Sigma rules in future phases) retain their own licenses and attribution; this repository does not copy code from incompatible-license projects.

## Author and attribution

AEGISRANGE is maintained by **Ghostalex07** and contributors. Research references and prior art are attributed in [docs/research/github-references.md](docs/research/github-references.md) and [docs/research/competitive-analysis.md](docs/research/competitive-analysis.md).
