# Phase 5 — Execution Architecture

**Status:** Phase 5.0 design; Phase 5.1 implemented `src/experiment_contract.rs` and `aegis experiment validate`; Phase 5.2 implemented engine/writer infrastructure; Phase 5.3 implemented all nine v1 operation semantics; Phase 5.4 implemented read-only evidence integration, `aegis experiment run`, canonical manifest creation and manifest-last publication; **Phase 5.5 implemented independent `aegis experiment verify`** ([phase5-5-report.md](phase5-5-report.md)); **Phase 5.6 implemented read-only `aegis experiment compare`** with the Phase 5.5 integrity gate, streaming byte/framing/record/JSON Pointer diffs, provenance matching and conservative attribution ([phase5-6-report.md](phase5-6-report.md)); **Phase 5.7 completed security/correctness hardening, deterministic property/adversarial tests, release benchmarks and Phase 5 closure** ([phase5-7-report.md](phase5-7-report.md), [benchmark-results.json](benchmark-results.json)). Normative behavior is in `experiment-contract.md`, `transformation-model.md`, `provenance-and-integrity.md` and `comparison-model.md`.

## 1. Recommended model: stateless experiment artifacts over read-only evidence

Phase 5 uses a stateless execution model consistent with Phase 4:

```text
existing SQLite evidence (read-only snapshot)
        + experiment definition (JSON file)
        + versioned transformation/canonicalization contracts
                    |
                    v
        derived JSONL output file + canonical run manifest file
                    |
                    v
   experiment verify / compare (read-only recomputation, no mutation)
```

- Original evidence remains only in `aegis.store/v1`; no new tables, columns, migrations or schema version changes.
- Experiment definitions, derived output and run manifests are external files. The manifest is self-contained and embeds the canonical definition, so verification needs only the store, the manifest and (optionally) the external output file.
- `experiment run`, `verify`, `compare` and `validate` never write SQLite. `run` writes only new derived output/manifest files through the publication protocol; `verify`/`compare` are read-only.
- This is Option A (stateless) in `report.md` §14; Option C (hybrid SQLite metadata + external outputs) is deferred until a concrete history/query requirement justifies an explicit schema migration and ADR.

## 2. Module layout (P5.1+) and existing reuse

Additive modules; no generic plugin framework:

| Module | Responsibility |
|---|---|
| `src/experiment_contract.rs` | `aegis.experiment/v0.2` schema/types, strict bounded parsing, static validation, canonical JSON encoder, `definition_hash`/`experiment_id` |
| `src/transform.rs` | **Phase 5.2/5.3/5.4/5.6/5.7 implemented:** input/working frame/record model, deterministic selectors, incremental `DerivedWriter`/limits, spool-backed ordered engine, step summaries/provenance primitives, all nine operation semantics, JSON Pointer/structural/timestamp primitives, public `PipelineReport`/`execute_experiment_definition`, used by `experiment run` and isolated verify reexecution; crate-private trace metadata (`execute_experiment_definition_with_trace`) without changing public provenance/manifest contracts; Phase 5.7 rejects raw CR/LF payloads in writer/spool, uses checked `try_reserve` for reorder offsets, escapes untrusted pointer tokens in runtime errors and randomizes spool filenames. |
| `src/experiment_manifest.rs` | **Phase 5.4/5.7 implemented:** `aegis.experiment.manifest.v1` body/full types, canonical structural codec (21-field body/23-field full manifest), manifest hash/run ID using new domains and 262 144-byte cap; `validate_semantic_invariants` checks verifier-equivalent source/step/selection/limit/hash-chain invariants and `run_experiment` calls it before publication. The independent strict bounded verification parser/semantic diagnostics live in `experiment_verify.rs` (not a duplicate manifest parser). |
| `src/experiment.rs` | **Phase 5.4 implemented:** `run_experiment`, `execute_experiment_definition_to_writer`, read-only `ReplaySource` evidence adapter, `ExperimentRunReport`, typed run errors and manifest construction; legacy/DTO types preserved. |
| `src/experiment_verify.rs` | **Phase 5.5/5.6/5.7 implemented:** strict bounded `aegis.experiment.manifest.v1` parser/canonical diagnostic, independent hash/ID recomputation, semantic step checks, streaming output scanner/comparator, read-only `--store` binding/reexecution, structured report/issue/scope model; exposes crate-private exact-parsed gate (`verify_experiment_parsed`) and manifest self-consistency precheck reused by compare. |
| `src/experiment_compare.rs` | **Phase 5.6/5.7 implemented:** public `compare_experiment` report/error/failure-report types, cheap manifest self-consistency rejection before trace, Phase 5.5 exact-parsed gate reuse, private temp derived output, streaming byte/comparator and compact frame layout scanner, provenance-key record matching, RFC 6901 deterministic field diff with bounded safe detail caps/pointer truncation, conservative first-observed/first-responsible/last-affecting attribution (field last-affecting pointer-targeted; record/byte last-affecting record-level and documented), conservative classification heuristics, deterministic text/JSON rendering via CLI. |
| `src/publication.rs` | **Phase 5.4 implemented:** experiment-specific `ExperimentAtomicNewFile` pair (0600 exclusive temps, no-replace rename, manifest-last publication, exit 31 cleanup reporting and target conflicts against definition/store/targets) alongside unchanged Phase 4 replay publication primitives. |
| `src/hashing.rs` (extend) | Add only Phase 5 versioned domains/functions listed in `provenance-and-integrity.md`; existing `aegis.raw.*`/`aegis.replay.*` bytes unchanged |
| `src/cli.rs` (extend) | Add `experiment {validate,run,verify,compare}` subcommands, output/error/exit policy; existing commands unchanged |
| `src/validation.rs` (extend) | Add exit constants 27–31 only; preserve existing 0, 2–26; no renumbering |

Reuse strongly preferred over duplication:

- `store::open_read_only_connection` + one read transaction (`BEGIN DEFERRED`/first SELECT) for a consistent historical snapshot; schema/orphan/metadata checks and legacy migration errors stay centralized.
- `reconstruct::{verify_evidence_connection, emit_verified_connection, ...}` / public `ReplaySource` for ordered frames and semantic revalidation (`interpret_payload`, duplicate-key/depth/UTF-8 checks). Phase 5 code must live in-crate if using `pub(crate)` helpers.
- `experiment_contract` reuses the Phase 5 strict exact-number JSON parser/canonicalizer; Phase 5.2 exposes `parse_json_value`/`canonicalize_json_value` wrappers for the shared record codec. Phase 5.2's internal engine uses `TempSpool` files in an explicitly supplied operator-trusted spool directory (exclusive create-new, 0600 on Unix, best-effort drop cleanup; plaintext crash residue documented) rather than loading the whole dataset into memory; writer calls remain incremental.
- `publication::{AtomicNewFile, ...}` create-new temp/no-replace rename/parent-sync/cleanup; extend only where needed for experiment error codes and manifest-last cleanup semantics. No overwrite/force flags.
- Existing `cli` controlled `Write` output helpers and BrokenPipe/stdout failure policy; new commands report to stdout only after successful verification (except bounded error reports), never mix raw output bytes with status.

### 2.1 Rust implementation considerations

- **serde/serde_json:** keep existing `serde` derive + `#[serde(deny_unknown_fields)]` / strict schema validation and the existing duplicate-key-rejecting parse path; new types use explicit enums/newtypes and reject unknown operation variants/fields. No YAML/new serialization dependency. Reuse existing `jsonschema` only if it does not duplicate the typed validation path.
- **Validation boundary:** input records still pass through `interpret_payload`/`ValidDocument`/unique-key/depth checks before transformation. Derived output is intentionally allowed to violate AEGIS schemas after declared corruption and must not be passed off as a `ValidDocument`; isolated transformed values are derived JSON, not validated evidence.
- **Replay abstractions:** reuse `ReplaySource`/read-only frame helpers and `VerificationLevel`/eligibility rules; keep Phase 4 replay manifest codec separate from experiment manifest codec. Do not build a generic plugin/trait framework; use closed enums for the bounded v1 operation set.
- **SQLite access:** reuse `open_read_only_connection`, one read transaction snapshot, existing metadata/orphan/schema checks; no DDL/pragmas that write, no new tables, no direct SQLite writes in Phase 5.
- **BLAKE3 domains:** add only new `aegis.experiment.*.v1\0` domains in `src/hashing.rs`; reuse existing `SourceHasher`/`aegis.raw.source.v1` for input evidence hashes; preserve all existing domains/vectors and pin Phase 5 golden vectors.
- **Errors and CLI:** typed `thiserror` errors with stable code/exit methods; add exit constants 27–31 in `validation.rs`; reuse controlled `Write`/BrokenPipe/stdout failure policy and deterministic text/JSON rendering; no panic/unwrap on data paths.
- **Bounded input:** reuse metadata regular-file checks + `Read::take(limit+1)` patterns for definition/manifest/original inputs; enforce output limits incrementally; bounded JSON depth 127; no whole-stream buffering; spool/temp cleanup best-effort with documented crash residue.
- **Unsafe/sync/dependencies:** retain `#![forbid(unsafe_code)]`, synchronous execution and no Tokio. No new production dependencies are proposed: existing `serde`, `serde_json`, `blake3`, `clap`, `thiserror`, `rustix`, `rusqlite` suffice. Seeded selection uses BLAKE3 ranking instead of a PRNG crate; strict timestamp parsing/arithmetic prefers a small std-only bounded implementation, and any proposed `time`-type dependency in P5.3 would require explicit MSRV/license/maintenance/security justification first. Test-only property tooling remains optional and must not affect the product build.

## 3. Run pipeline (`aegis experiment run`)

```mermaid
flowchart TD
    A["Read and validate definition<br/>bounded regular file"] -->|invalid| E27["Exit 27"]
    A -->|valid| B["Compute definition_hash / experiment_id"]
    B --> C["Open store read-only snapshot"]
    C --> D{"Store/schema/orphans/metadata<br/>selected ingestion eligible?"}
    D -->|"21/22/23/13/14/15"| EFail["Fail closed; no target published"]
    D -->|yes| E["Stream verified original frames:<br/>input hash, counts, level"]
    E --> F["Apply transformations in order<br/>bounded streaming/spooling"]
    F -->|"target/type/order/limit failure 28"| EFail
    F --> G["Write output temp; compute per-step hashes/counts"]
    G --> H["Build manifest body + canonical bytes<br/>manifest_hash / run_id"]
    H --> I["Write manifest temp; sync both temps"]
    I --> J["Publish output no-replace, then manifest no-replace"]
    J -->|"manifest publication failure"| K["Attempt output cleanup;<br/>report incomplete publication exit 31"]
    J -->|success| L["Exit 0; optional status report"]
```

Key properties:

1. **Pre-verify source evidence before writing any derived output.** Reuse Phase 4 eligibility and semantic revalidation. Invalid, corrupt, partial, failed, legacy-partial or unmigrated evidence fails with existing codes 13/14/15/21/22/23 and creates no targets.
2. **No stdout mode for transformed runs.** `experiment run` requires new `--output FILE` and `--manifest FILE` targets. This removes the non-rollbackable stdout problem for derived experiments and makes the manifest commit marker mandatory. Output-only/stdout experiment runs are intentionally deferred; raw exact-byte replay remains available via `store replay`.
3. **Both artifacts built and verified before publication.** Write output to exclusive hidden temp sibling in the output parent; compute output hash, byte/record/empty counts, step hashes; write canonical manifest to exclusive hidden temp sibling in the manifest parent; sync both; publish output no-replace, then manifest no-replace (manifest is commit marker). Manifest publication failure after output publish attempts cleanup of the just-published output and returns exit **31** `EXPERIMENT_PUBLICATION_INCOMPLETE`, reporting the uncommitted output path explicitly if cleanup fails. Parent-sync failure after manifest publish is reported as incomplete durable commit per existing Phase 4 policy; never claim success on failed sync.
4. **No two-file atomicity claim.** A crash/kill between renames can leave output without manifest (uncommitted) and temp files behind; rerunning requires fresh target names or explicit operator cleanup. No existing file is overwritten, deleted or followed at final target paths.
5. **Target failures clean up temps.** Definition/evidence/transformation failures remove unpublished temps best-effort and leave target paths unchanged.
6. **No source file access.** The original dataset path is not read; only verified SQLite snapshot frames are used.

### Streaming and ordered transformations

The engine must keep memory bounded: at most one record payload (+ fixed buffers and bounded plan/step metadata) in memory. Ordered transformations that require global reordering/duplication and later passes may use an internal temporary spool artifact (exclusive create-new hidden file, same trusted directory policy, deleted on completion/failure best-effort). Spool files contain derived telemetry in plaintext and are **not** a commit marker; a crash may leave them and operators must treat them as sensitive residue. Implementations may avoid spooling for simpler plans but must not load the entire stream. Output limits are checked incrementally so duplicate amplification stops before crossing `max_output_bytes`/`max_output_records`/`max_output_record_bytes`.

## 4. Verify pipeline (`aegis experiment verify`)

1. Read manifest as bounded regular file (≤ **262 144 bytes**, `MAX_EXPERIMENT_MANIFEST_BYTES`; metadata regular check then open/opened-file check then `Read::take(limit+1)` as in Phase 4.1). Missing/unreadable/non-regular → exit 3; oversize/malformed/schema/unsupported contract/duplicate key/BOM/invalid UTF-8/depth/unknown/missing field/invalid numbers/invalid embedded definition/invalid legacy-modern combinations → exit **29**.
2. Strict semantic parse of manifest; recompute canonical definition bytes and `definition_hash`/`experiment_id` from embedded definition; recompute canonical manifest body hash and `run_id`; compare (mismatch → failed verification exit **30**; `canonical_format` diagnostic kept separate so semantic pretty/reordered manifests are accepted with `canonical_format=false`).
3. Verify ordered steps/counts/transform IDs/ops/hash chains against embedded definition; malformed structural combinations exit 29, semantic mismatches exit 30.
4. Without `--store`: open output as regular read-only file and stream-verify size/hash/framing/record/empty-line counts/strict JSON record validity; validate step selectors/affected-count/cardinality/hash-chain semantics internally against embedded definition; report `scope=self_contained`, explicitly mark source input/evidence, reexecution and input-driven step hashes as unverified limitations; never claim original source proof.
5. With `--store`: reject non-regular store paths (directory/FIFO/device) before SQLite open; open store read-only snapshot; verify store structure/orphans/metadata and referenced ingestion; reject legacy unmigrated (21), missing (22), ineligible (23), corrupt/inconsistent (13/14/15), incompatible (12); recompute input hash/counts, verification level/state/source fields and compare against manifest. Open/scan actual output (regular-file checks/nonblocking open; missing/nonregular → 3) collecting output issues, then re-execute transformations deterministically from verified source using shared Phase 5.3 primitives in an isolated non-publishing pipeline (private `0700` per-run system-temp directory with randomized suffix where `/dev/urandom` is available, exclusive `0600` spool files, best-effort cleanup and documented crash residue), verifying every step count/hash and final output fields/hash against both manifest and actual output bytes; report first differing 0-based offset/lengths/hashes/bytes where applicable. Never trust manifest summaries. Mismatch → exit **30**. Output scan runs before reexecution and is compared after step/reexecution checks; `output_verified` reports output-layer match (actual output bytes/framing/counts vs manifest and reexecuted output) independently of intermediate step verification, while overall `verified` requires all issues empty; all mismatches remain failures regardless of flag details.
6. CLI shape is `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>] [--format text|json]`; `--output` is required. Verify never mutates store, manifest or output. Success exit 0; verification mismatch exit 30; invalid manifest exit 29; access/I/O and path conflicts exit 3; inherited SQLite/evidence errors preserve 12/13/14/15/21/22/23. Reports are deterministic text/JSON with scope, verification flags, actual output fields, issues and limitations (including unkeyed-hash non-authenticity).

**Fixed first-mismatch order (implemented):** manifest read/parse/schema/contracts and cheap self-consistency checks (3/29/30) → store/ingestion eligibility and frame/evidence validation (21/22/23/13/14/15) → manifest/store summary binding (30) → actual output open/scan (3/30 issues) → deterministic reexecution and step/output consistency checks (30) → expected-vs-actual output byte comparison (30). The actual output scan and byte comparison run even when reexecution later finds a mismatch; all issues are collected and `verified` is false if any remain.

## 5. Compare pipeline (`aegis experiment compare`)

- Takes `<STORE> <MANIFEST> [--format text|json]` (no external output argument; derived output is deterministically recomputed and verified). It rejects manifest/store/SQLite-sidecar path aliases and non-regular store paths (exit 3), reads/parses the bounded manifest (29), rejects cheap manifest self-consistency failures before opening evidence/running trace (30), runs the trace pipeline into a private `0700` temporary directory with exclusive `0600` output/spool files, and invokes the Phase 5.5 exact-parsed gate against that recomputed output and the read-only store. Any gate error preserves its code/exit (29/30/3/12/13/14/15/21/22/23); a failed gate report becomes a `status:"failed"`/`verified:false` failure report (exit 30) without comparison metrics. See `comparison-model.md` §7.
- Streams baseline frames from a verified read-only snapshot and scans recomputed derived output into frame spans paired with the crate-private trace; compares raw bytes incrementally with 0-based offsets and `payload`/`terminator`/`framing`/`position`/`truncation`/`extension` first-difference classification. Record matching uses `(source_record_index, copy_ordinal)` provenance identity only (never JSON content), covering unchanged/modified/representation-only/framing-only/reordered/removed/removed-copy/duplicated/new-without-provenance/ambiguous states and bounded details (`MAX_COMPARE_RECORD_DETAILS=100`, `MAX_COMPARE_FIELD_DETAILS=100`; aggregate counts complete).
- For modified original JSON records, recursively diffs strict JSON values with deterministic RFC 6901 pointers (`~0`/`~1`; sorted object keys; array indices), classifying `field_added`/`field_removed`/`type_changed`/`value_changed`/`string_truncated`/`timestamp_shifted`; rename is observable remove+add with `observed_as_rename` attribution. Report summaries contain type/length/shape only, never raw sensitive values. Attribution reports `first_observed_divergence`, unique `first_responsible_transformation` only when provable, and `last_affecting_transformation`, otherwise `unknown` with reason; reverted outputs are byte-identical while `provenance_changes_observed`/`provenance_divergence_observed` and step flags show both steps rather than claiming no transformations.
- Memory is bounded by definition/ingestion limits: trace/frame/record metadata O(records) bounded by ≤100,000 records and safe payload/byte limits, one record payload at a time and fixed buffers, no full-stream buffering, capped report details. Multiple read-only snapshot passes and deterministic reexecution/reexecution comparison may cost time linear in stream/record volume; temporary spool/output plaintext and crash residue remain documented limitations. Comparison is observational: differences are successful results (exit 0); no detection PASS/FAIL or diagnosis.

## 6. CLI proposal

```console
aegis experiment validate <EXPERIMENT.json> [--format text|json]
aegis experiment run <EXPERIMENT.json> --store <STORE> --output <FILE> --manifest <FILE> [--format text|json]
aegis experiment verify <MANIFEST.json> --output <FILE> [--store <STORE>] [--format text|json]
aegis experiment compare <STORE> <MANIFEST.json> [--format text|json]
```

`experiment validate` CLI was implemented in Phase 5.1; Phase 5.3 added the operation pipeline; Phase 5.4 implements `experiment run <EXPERIMENT.json> --store <STORE> --output <FILE> --manifest <FILE> [--format text|json]`; **Phase 5.5 implements `experiment verify <MANIFEST.json> --output <FILE> [--store <STORE>] [--format text|json]`** (manifest positional, `--output` required, `--store` optional); **Phase 5.6 implements `experiment compare <STORE> <MANIFEST.json> [--format text|json]`** (no external output argument; differences exit 0; failure reports preserve code/exit). `inspect` is not a separate v1 command: `verify --format json` exposes the verified definition, step/hash summary and binding; `compare --format json` exposes differences. This avoids a command that would display untrusted manifest metadata without verification.
- Reasons for adjustments to the suggested command shapes: file-based manifest verification avoids requiring a SQLite experiment catalog; `verify` takes a manifest path instead of an experiment ID because IDs are content-derived and manifests are portable; `run` requires output+manifest files to avoid partial stdout and make provenance mandatory.
- Error output follows existing CLI convention: deterministic typed issue codes/messages; stdout only for reports/status as controlled by format; BrokenPipe on success preserves exit code; stdout write failures exit 3; stderr failure never masks exit code. No ANSI/color/locale-dependent output.

## 7. Exit codes and shared error handling

Existing codes 0, 2–26 are unchanged. Additive Phase 5 codes (to be added in P5.1 as constants):

| Code | Meaning |
|---:|---|
| 27 | `EXPERIMENT_DEFINITION_INVALID` — invalid/unreadable-format definition, unsupported schema/transform contract, schema/limit/pointer/ID validation failure |
| 28 | `TRANSFORMATION_FAILED` — target missing/existing, type mismatch, invalid order/permutation, timestamp invalid/overflow, output resource limit |
| 29 | `EXPERIMENT_MANIFEST_INVALID` — malformed/oversized/unsupported/invalid manifest schema/embedded definition |
| 30 | `EXPERIMENT_VERIFICATION_FAILED` — definition/manifest/run hash or ID mismatch, evidence/level mismatch, step/output mismatch, external output mismatch |
| 31 | `EXPERIMENT_PUBLICATION_INCOMPLETE` — manifest-last failure after output publication (cleanup attempted; uncommitted output reported if it remains) |

Shared conditions reuse existing codes: 3 I/O/output/usage-adjacent path errors, 2 CLI usage, 21 legacy migration required, 22 ingestion not found, 23 ingestion not eligible, 13/14/15 corrupt/inconsistent/checkpoint evidence, and 0/2 for CLI/stdout policy. `experiment compare` returns 0 for a completed comparison even when differences exist; failed verification returns 29/30/storage codes.

## 8. Crash recovery, idempotence and no resume

- No experiment progress is persisted; a run is atomic from the user's perspective only when manifest is published. Interrupted runs require rerun from scratch; same inputs/contract produce same bytes/hashes/IDs; existing target paths are refused so rerun uses new names.
- No automatic deletion of a previous run's output/manifest on rerun.
- No resumable transformation checkpointing in P5.1–P5.4; adding it would complicate ordering/provenance and is not needed.
- A successful run never appends to or mutates the source store; after run/verify/compare, store bytes remain identical.
