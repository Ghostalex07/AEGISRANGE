# Phase 5 — Controlled Fault Injection Design Report

**Status:** Phase 5.0 research/design complete; **Phase 5.0.1 architecture decisions closed and approved (2026-12-15)**; **Phase 5.1 implemented the `aegis.experiment/v0.2` definition contract/validator and deterministic identity** ([phase5-1-report.md](phase5-1-report.md)); **Phase 5.2 implemented internal engine/writer infrastructure** ([phase5-2-report.md](phase5-2-report.md)); **Phase 5.3 implemented all nine operation semantics** ([phase5-3-report.md](phase5-3-report.md)); **Phase 5.4 implemented read-only evidence integration, `aegis experiment run`, canonical manifests and manifest-last publication** ([phase5-4-report.md](phase5-4-report.md)); **Phase 5.5 implemented independent read-only `aegis experiment verify`** ([phase5-5-report.md](phase5-5-report.md)); **Phase 5.6 implemented observational read-only `aegis experiment compare`** with Phase 5.5 integrity gate, streaming byte/framing/record/JSON Pointer comparison, provenance matching and conservative attribution ([phase5-6-report.md](phase5-6-report.md)). Phase 5.7 hardening/benchmarks/closure remains unimplemented. No SQLite schema or production dependency changes exist. ADR-0022 is Accepted for the approved design contract; ADR-0023 remains Proposed pending Phase 5.7 closure acceptance (comparison now implemented).

**Date:** 2026-12-15

**Design package:** this report; [research](research.md); [problem definition](problem-definition.md); [fault taxonomy](fault-taxonomy.md); [experiment contract](experiment-contract.md); [transformation model](transformation-model.md); [execution architecture](execution-architecture.md); [provenance and integrity](provenance-and-integrity.md); [comparison model](comparison-model.md); [security review](security-review.md); [test matrix](test-matrix.md); [implementation plan](implementation-plan.md); ADRs [0022](../decisions/0022-declarative-fault-experiment-contract.md) and [0023](../decisions/0023-experiment-provenance-verification-and-comparison.md).

## 1. Executive summary

Phase 5 should add controlled, deterministic semantic fault injection over **immutable stored evidence**, with no store schema change. The smallest coherent design is:

- a declarative, content-addressed experiment definition (`aegis.experiment/v0.2`, new version; existing v0.1 frozen) naming one verified `ingestion_id`, a seed, explicit limits and an ordered list of v1 transformations;
- a synchronous, bounded, deterministic transformation engine that preserves untouched record/frame bytes and writes only field-selected records with a versioned canonical JSON serializer;
- external derived JSONL output plus a self-contained canonical run manifest (`aegis.experiment.manifest.v1`) published manifest-last with explicit incomplete-publication exit 31;
- independent `experiment verify` recomputation (manifest/definition/evidence/hashes/optional output first-difference) and observational `experiment compare` first-divergence attribution;
- additive exit codes 27–31; no SQLite schema/migration, no new production dependency, no `unsafe`, no detection/Sigma/diagnosis, no network/live-system chaos.

**Decision status (Phase 5.0.1):** the architecture decisions are approved and closed: Option A stateless external artifacts; `aegis.experiment/v0.2` with frozen v0.1; exact numeric canonicalization policy; strict RFC 3339 `shift_timestamp` contract; per-record provenance and explicit JSONL framing rules. **Phase 5.1 completed** experiment-definition validation/canonical identity; **Phase 5.2 completed** engine/writer infrastructure; **Phase 5.3 completed** all nine operation primitives; **Phase 5.4 completed** `experiment run`, canonical manifests and manifest-last publication; **Phase 5.5 completed** independent `experiment verify`; **Phase 5.6 completed** observational `experiment compare` and first-divergence attribution; hardening/benchmarks/closure remains gated/unimplemented (Phase 5.7).

## 2. Current baseline

Verified on 2026-12-15 before writing this package:

- Branch `main`, HEAD `12156ad47f7e37eac860fb3b5e440668d153a4cb` (`docs(phase4.1): complete independent re-audit and closure`), clean working tree.
- GitHub Actions run `49573861112` for that SHA: completed, conclusion `success`.
- Local `cargo test --locked`: **243 tests passed** (63 library unit tests and integration suites listed in README); no ignored/failed tests.
- Existing stack: Rust 1.91.1 edition 2024, synchronous, `#![forbid(unsafe_code)]`, `aegis` CLI, SQLite `aegis.store/v1` with exact schema/DDL allowlist, BLAKE3 versioned contracts, read-only reconstruction/replay/verify-replay, manifest-last publication, explicit legacy migration, Phase 4.1 audit clearance.
- `aegis.experiment/v0.1` is minimal/frozen; Phase 0 drafts and ADR-0006 were not implemented and conflict in parts with current schema/contracts; this package documents refinements instead of silently reinterpreting them.
- **Phase 5.1 implementation verified:** strict `aegis.experiment/v0.2` validator/canonicalizer/IDs and `aegis experiment validate`; see [phase5-1-report.md](phase5-1-report.md).
- **Phase 5.2 infrastructure verified:** internal frame model, selectors/stream hash domains, incremental `DerivedWriter`, output limits, spool-backed engine, provenance/step summaries and internal test-only operation tests; 293 tests total; see [phase5-2-report.md](phase5-2-report.md). No v1 operation execution/CLI run/manifests.
- **Phase 5.3 operations verified:** all nine deterministic v1 transformations, RFC 6901 JSON Pointer resolution, combined JSON depth enforcement, UTF-8 scalar truncation, strict integer RFC 3339 timestamp shifting, framing/cardinality/provenance behavior and `execute_experiment_definition`; 313 tests at that milestone; see [phase5-3-report.md](phase5-3-report.md).
- **Phase 5.4 run/publication verified:** `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>`, read-only snapshot/evidence eligibility (modern complete, modern EOF in-progress, migrated legacy; rejects partial/failed/corrupt/missing), canonical manifest golden vectors/hash/run ID, 0600 exclusive temps and manifest-last publication with exit 31 cleanup tests, reproducible reports, no evidence/store mutation; 331 tests at that milestone; see [phase5-4-report.md](phase5-4-report.md).
- **Phase 5.5 verification implemented and tested:** `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`, strict bounded manifest parser/canonical diagnostic, independent hash/ID/definition/step checks, streaming output/framing/JSON verification, read-only SQLite provenance/binding and deterministic reexecution comparison, self-contained vs store-verified reports, exit 0/3/29/30 and inherited evidence errors, read-only/nonmutation tests and independent golden output/manifest vector; **345 tests total**; see [phase5-5-report.md](phase5-5-report.md).
- **Phase 5.6 comparison implemented and tested:** `aegis experiment compare <STORE> <MANIFEST> [--format text|json]`, Phase 5.5 integrity gate, private recomputed derived output, streaming byte/framing comparison with 0-based offsets and payload/terminator/framing/position/truncation/extension classification, provenance `(source_record_index, copy_ordinal)` record matching, deterministic RFC 6901 field diffs with type/length-only summaries and 100-entry detail caps, conservative first-observed/first-responsible/last-affecting attribution, deterministic text/JSON reports and failure reports, read-only/nonmutation and 400-record bounded-detail tests; **376 tests total**; see [phase5-6-report.md](phase5-6-report.md). Phase 5.7 hardening/benchmarks/closure remains pending.

## 3. Research findings

Primary-source review ([research.md](research.md), accessed 2026-12-15) covered chaos/fault-injection and deterministic simulation (Principles of Chaos Engineering, FoundationDB Simulation, Antithesis, TigerBeetle VOPR, Pumba, AWS FIS, Linux fault-injection docs, Chaos Mesh, Jepsen, LitmusChaos, Toxiproxy), JSON patch/pointer/jq, telemetry/detection/normalization (OpenTelemetry Collector, Sigma spec/sigma-cli/pySigma, OCSF, ECS), provenance/integrity (in-toto, SLSA, W3C PROV, Merkle/Certificate Transparency), and property-based/data-corruption testing (QuickCheck, Hypothesis, proptest, PyJFuzz).

Key findings:

- Mature fault systems separate experiment definition/targets/actions/guardrails/observability; deterministic simulation binds seed **and code/config version**, not seed alone.
- JSON Patch/Pointer supply operation/path vocabulary but are permissive/byte-lossy and carry no provenance; jq/interpreter serialization is version/precision-dependent and should not be embedded.
- OTel Collector has ordered transform/filter processors but is not a documented controlled fault-injection framework and does not preserve original bytes/provide independent verification.
- Sigma/OCSF/ECS are detection/schema vocabularies, not mutation/provenance contracts.
- in-toto/SLSA/PROV/Merkle contribute plan-vs-step evidence, artifact hashes and domain separation, but signing/PKI/transparency claims must not be copied without trust anchors.
- Property-based testing contributes invariants/shrinking/state machines, not proof or an authoritative failure store.
- A defensible (not unique) contribution is the **composition**: immutable exact-byte evidence + versioned deterministic transformation definitions + canonical manifests + independent recomputation + precise first-divergence attribution in one local, synchronous, unsafe-free Rust tool. No absolute originality claim is made.

## 4. Problem definition

Define and verify deterministic semantic corruptions of stored telemetry without mutating original evidence, so future work (Phase 6 diagnosis/detection experiments) can study where integrity/detection breaks. Phase 5 answers “what exactly changed and can it be reproduced/verified?”; it does not evaluate detections or diagnose failure causes.

Goals: strict declarative operations; read-only immutable evidence; reproducible deterministic output/IDs; five separate layers (original evidence, definition, transformations, generated output, verification result); self-contained manifest and manifest-last publication; independent verify; first byte/record/field divergence and earliest step attribution; bounded inputs/memory; fail-closed typed errors; existing guarantees/tests preserved.

Non-goals: SQLite schema/catalog, normalization stage, raw byte/UTF-8/line-ending corruption in v1, arbitrary scripts/regex/predicates, detection/Sigma/diagnosis, network/kernel/disk/live-system chaos, signatures/MAC/anchors, REST/UI/cloud/async. Details: [problem-definition.md](problem-definition.md).

## 5. Fault taxonomy

Categories: **A structural** (field removal/addition/rename/nesting/shape); **B type/value/normalization** (type change, explicit null, replacement, incorrect normalization, string truncation, defaults/floats); **C temporal** (timestamp shift/format/precision/removal/type; no clock manipulation); **D cardinality/ordering** (record drop/duplicate/reorder; raw truncation/merge/split deferred); **E encoding/framing** (canonical reserialization on touched records supported; line-ending mutation and invalid UTF-8/JSON/duplicate-key generation deferred); **F schema/contract** (schema version/required field/extra field recipes via literals); **G transport/live provenance** out of v1.

First-version scope is deliberately small: nine JSON operations (`remove_field`, `add_field`, `rename_field`, `replace_value`, `truncate_string`, `shift_timestamp`, `drop_record`, `duplicate_record`, `reorder_records`) with fail-on-missing-target semantics, explicit current-record-index/sample selection and exact frame-slot rules. Taxonomy entries map to primitives; no dedicated script/normalization engine. Details: [fault-taxonomy.md](fault-taxonomy.md).

## 6. Proposed experiment model

New strict JSON schema `aegis.experiment/v0.2` (v0.1 untouched): `schema_version`, `transform_contract: "aegis.transform.v1"`, `title`, optional `description`, `seed` (≤2^53−1), `source.ingestion_id`, explicit `limits` (`max_output_bytes`, `max_output_records`, `max_output_record_bytes` bounded by existing hard ceilings) and ordered `transformations[]` (≤64). No paths/outputs in definitions; hard 64 KiB bounded regular-file cap; unknown/missing fields, duplicate keys, BOM/invalid UTF-8/depth violations rejected (exit 27). Canonical JSON `aegis.canonical-json.v1` defines acyclic `definition_hash` and `experiment_id` (`exp_`+32 hex); no timestamps/host/locale. Details: [experiment-contract.md](experiment-contract.md).

## 7. Transformation semantics

Input is verified evidence frames (records + empty lines). Empty lines stay at original frame positions. Untouched records retain exact bytes/terminators; field-selected records are rewritten with `aegis.canonical-json.v1`; zero-transformation baseline is byte-identical to reconstruction. Operations use RFC 6901 JSON Pointers to object members; selectors are `all`, explicit ascending indices or seeded deterministic BLAKE3-ranked sample using `aegis.experiment.select.v1\0` (seed+step index+working index, no PRNG/platform randomness). `drop_record` removes record frames leaving empty lines; `duplicate_record` inserts immediately after source with deterministic `NONE`→LF/duplicate NONE rule; `reorder_records` permutes payloads among explicitly listed slots keeping slot terminators/empty lines. Fail on missing/existing/type/order/timestamp/output-limit conditions (exit 28), no silent skips; sequential composition; bounded streaming with optional exclusive temp spool; no new dependencies. `shift_timestamp` uses strict RFC 3339 subset and deterministic UTC proleptic-Gregorian arithmetic. Details: [transformation-model.md](transformation-model.md).

## 8. Evidence preservation model

All Phase 5 commands open SQLite `SQLITE_OPEN_READ_ONLY` with busy timeout/foreign keys and one read snapshot; reuse Phase 4 schema/DDL, orphan, metadata, frame/checkpoint/source checks. Never write/repair/migrate original evidence; unmigrated legacy returns 21. Eligibility matches Phase 4: modern complete/EOF `in_progress_at_eof` → `modern_source_verified`; migrated legacy complete → `legacy_migrated_internal_only` null source fields never upgraded; partial/failed/legacy-partial/corrupt rejected 13/14/15/22/23. Input is reconstructed only from store frames (never original dataset path). Derived output is external, explicitly not evidence, never inserted into store. Details: [provenance-and-integrity.md](provenance-and-integrity.md).

## 9. Execution architecture

Stateless Option A: read-only evidence + definition → external derived output + self-contained manifest; verify/compare recompute read-only. `experiment run` requires new `--output` and `--manifest` (no stdout transformed mode); pre-verifies evidence; runs bounded ordered transforms; writes output temp, computes step/final hashes/counts, writes manifest temp, syncs both, publishes output then manifest no-replace (commit marker); failure after output publish attempts cleanup and exits 31 with uncommitted output report if needed; crash leaves uncommitted output/temp/spool residue, no false manifest. No SQLite tables/migration. Proposed modules `experiment_contract`, `transform`, `experiment_manifest`, `experiment`, small reuse of publication/hashing/cli. Details: [execution-architecture.md](execution-architecture.md).

## 10. Provenance model

Five non-conflated layers: immutable store evidence; experiment definition; applied transformations (recomputed per-step summaries); generated output; ephemeral verification/comparison result. Self-contained canonical manifest `aegis.experiment.manifest.v1` (cap 256 KiB) embeds canonical definition, contracts, definition hash/experiment ID, source binding/state/level/source fields, input hash/counts, output hash/counts, ordered step summaries (`step_index`, `transform_id`, `op`, affected count, before/after stream hashes, cumulative counts). Body excludes `manifest_hash`/`run_id`; full sorted. New versioned domains for definition hash, experiment ID, selector rank, derived stream/step hash, manifest body hash, run ID (`aegis.experiment.*.v1\0`); input evidence hash uses existing source domain; existing domains unchanged. Acyclic derivation; no timestamps/paths/host; local unkeyed hashes not authenticity. Verify recomputes in fixed order and never trusts manifest; optional output comparison reports first differing 0-based offset/lengths/hashes/bytes and never mutates. Details: [provenance-and-integrity.md](provenance-and-integrity.md).

## 11. Comparison model

`experiment compare` (implemented Phase 5.6) verifies manifest/store first through the Phase 5.5 gate, recomputes the derived stream into private temporary storage, and compares verified original baseline vs derived output: raw byte first-difference offset (0-based) and payload/terminator/framing/position/truncation/extension classification; record provenance matching by `(source_record_index, copy_ordinal)` counts/status for unchanged/modified/representation-only/framing-only/reordered/removed/removed-copies/duplicated/new-without-provenance/ambiguous records; RFC 6901 field classifications with type/length-only summaries; conservative first-observed/first-responsible/last-affecting attribution; baseline `byte_identical` flag; reverted transformations still show provenance flags/steps. Observations/differences are not detection PASS/FAIL or diagnosis; differences exit 0, invalid/unverifiable inputs use proper errors and never emit valid-looking comparison metrics. Reports are deterministic/bounded (100 record + 100 field details), streams are not fully buffered, metadata is bounded by explicit record/frame limits, no persistent diff database or mutation. Details: [comparison-model.md](comparison-model.md).

## 12. Security analysis

Threats/mitigations: read-only evidence snapshot prevents store mutation; declarative data-only transforms prevent code/command injection; strict bounded regular-file reads/caps/limits prevent bombs/amplification; definitions have no paths/URLs; exclusive create-new temps/no-replace/publication cleanup protect filesystem; strict manifest/schema/hash recomputation prevents tampering/legacy upgrade; field-selected canonical rewrite and untouched-byte preservation are explicit; verification/compare read-only. Residual/accepted limits: AUDIT3-009 no authenticity/signatures/MAC/anchoring against coherent DB+file writer; operator-trusted parent dirs/TOCTOU; manifest-last not two-file atomicity; stdout non-rollback avoided by file-only run; plaintext temp/spool residue; no external audit/fuzzing/formal proof; no detection/Sigma/network/kernel/disk faults. Details: [security-review.md](security-review.md).

## 13. CLI proposal

```console
aegis experiment validate <EXPERIMENT.json> [--format text|json]
aegis experiment run <EXPERIMENT.json> --store <STORE> --output <FILE> --manifest <FILE> [--format text|json]
aegis experiment verify <MANIFEST.json> --output <FILE> [--store <STORE>] [--format text|json]
aegis experiment compare <STORE> <MANIFEST.json> [--format text|json]
```

`experiment validate` (Phase 5.1), `experiment run` (Phase 5.4), `experiment verify` (Phase 5.5; see [phase5-5-report.md](phase5-5-report.md)) and `experiment compare` (Phase 5.6; see [phase5-6-report.md](phase5-6-report.md)) are implemented. No separate `inspect` v1 (`verify --format json` gives verified definition/step summary); no manifest-only/ID-only store lookup because Option A has no catalog; no transformed stdout mode. Outputs controlled/deterministic; existing CLI policies preserved; additive exit codes 27 definition invalid, 28 transformation failed, 29 manifest invalid, 30 verification failed, 31 publication incomplete; existing 0, 2–26 unchanged. Detailed behavior: [execution-architecture.md](execution-architecture.md) §6–7.

## 14. Architecture alternatives

| Option | Description | Assessment |
|---|---|---|
| **A — Stateless external artifacts (recommended)** | Store holds only original evidence; definitions/output/manifests are external files; verify recomputes read-only | Lowest complexity; preserves exact store schema/read-only/Phase 4 model; portable; no migration; no experiment catalog. Consistent with Phase 4 deferred replay history. |
| **B — Persist experiment metadata/outputs in SQLite** | New tables/columns, migrations, FK/orphans/retention | Requires new schema version/migration or breaks exact allowlist/read-only compatibility; more crash/idempotency/artifact-path complexity; no proven query need now. Rejected for Phase 5.0. |
| **C — Hybrid: SQLite metadata/provenance + external large outputs** | Immutable metadata in SQLite, outputs external | Still requires schema version/migration, migration/rejection behavior, artifact path/crash/retention design; viable future evolution only with explicit ADR/migration after concrete history/query need. Deferred. |

Also rejected: in-place store mutation/backup; overloading `aegis.experiment/v0.1`; embedded jq/mustache/script/patch permissiveness; transformed stdout+manifest in v1; persistent per-record trace in manifest/SQLite; trusted verification without recomputation; two-file atomicity claim. See ADR-0022/0023.

## 15. ADR summary

- **ADR-0022 (Accepted for design, Phase 5.0.1; Phase 5.1 implemented contract validation):** Declarative `aegis.experiment/v0.2` control definition, deterministic transformation semantics, content IDs/canonical JSON, stateless external derived artifacts (Option A), no SQLite schema/migration, refinement of ADR-0006, exact numeric policy, timestamp/framing/provenance requirements; implementation status tracked per phase (Phase 5.1 contract validation complete).
- **ADR-0023 (Architecture direction accepted; verification and comparison implemented Phases 5.5/5.6; closure pending Phase 5.7):** Self-contained canonical run manifest, versioned provenance/stream/hash domains, five-layer separation, manifest-last publication exit 31, independent verifier fixed ordering, comparison/first-divergence attribution, additive exits 27–31, no authenticity/detection diagnosis claims. Run/manifest/publication implemented Phase 5.4; independent verification implemented Phase 5.5; observational comparison/first-divergence implemented Phase 5.6; status remains Proposed pending Phase 5.7 closure acceptance.

Implementation phases add generated/pinned golden vectors, runtime evidence, tests and closure reports before implementation-dependent decisions are marked Accepted.

## 16. Test strategy

Comprehensive matrix in [test-matrix.md](test-matrix.md): unit/integration/CLI/property/adversarial/golden levels; IDs `P5-CON`, `P5-TRN`, `P5-EVI`, `P5-PUB`, `P5-MAN`, `P5-VER`, `P5-CMP`, `P5-CLI/SEC`, performance. Covers deterministic repeated runs/different seeds, empty/one/large inputs, missing/null/nested/arrays, invalid JSON/definition, duplicate selection, conflicting preconditions, invalid targets, multi-transform ordering, resource limits, corrupt evidence, interrupted/publication failures, output collision, manifest corruption, independent verification, original immutability, legacy behavior, non-regular/oversize adversarial paths, property invariants and real measured benchmarks. Existing 243 tests preserved.

## 17. Implementation roadmap

Phases **5.1 contract/validation (completed)** → **5.2 deterministic engine infrastructure/derived writer (completed)** → **5.3 complete v1 operation primitives/limits/timestamps (completed)** → **5.4 run/manifests/publication (completed)** → **5.5 independent verify (completed)** → **5.6 compare/first-divergence (completed)** → **5.7 security hardening/benchmarks/docs/closure (pending)**. Each has explicit scope, non-goals, files, tests, security requirements, dependencies, acceptance and exit criteria in [implementation-plan.md](implementation-plan.md); Phase 5.7 remains unimplemented/gated and Phase 6 diagnosis/Sigma remains deferred.

## 18. Risks and resolved Phase 5.0.1 decisions

**Resolved decisions (approved for implementation):**
1. **Option A stateless external artifacts approved:** SQLite remains exclusively the original evidence store; no schema change/experiment tables; definitions, derived output and manifests are external; validation/execution/verification/comparison never mutate original evidence; `experiment run` requires output+manifest files, no transformed stdout.
2. **Experiment identity/version approved:** `aegis.experiment/v0.2`; v0.1 frozen; content-derived identity; `experiment_id = exp_` + 32 lowercase hex; no timestamps/paths/hostnames/usernames/locale/random values. Definitions use new `aegis.experiment.definition-hash.v1\0`/`aegis.experiment.id.v1\0` domains; existing hash contracts unchanged.
3. **Numeric canonicalization approved:** exact integers `i64::MIN..=u64::MAX` (no integer→f64; out-of-range rejected); integer `-0`→`0`; non-integer lexical forms map to finite IEEE-754 binary64 with overflow/underflow rejection; integer/float values distinct; `-0.0` preserved; canonical bytes from pinned existing `serde_json 1.0.157`/`zmij 1.0.23` formatter; scoped custom strict parser avoids default `serde_json::Value` precision loss and no Cargo feature/dependency change.
4. **Future `shift_timestamp` contract approved:** strict RFC 3339 with explicit offset; uppercase `T`/`Z`, years 0001–9999, seconds 00–59, fractional 0–9 digits, offset range validation, `-00:00` rejected; normalize to UTC; exact integer-nanosecond arithmetic (signed integer ms delta, no floats); one canonical output format preserving fractional digit width; invalid date/time/offset/precision and overflow fail explicitly. Not implemented in Phase 5.1.
5. **Per-record provenance/framing requirements approved:** deterministic original record → ordered steps/applications → intermediate/final derived record relationship and first-divergence attribution; explicit payload/LF/CRLF/NONE/empty-line behavior for untouched/modified/duplicated/dropped/reordered records (details in `transformation-model.md`/`provenance-and-integrity.md`); implementation deferred to P5.2–P5.6.

**Remaining risks/mitigations:** schema/contract drift from historical ADR-0006/Phase 0 drafts (documented refinement; v0.1 untouched); non-integer binary64 conversion loses decimal exactness by design (documented semantic policy + golden vectors; arbitrary decimal precision not claimed); timestamp parser/date arithmetic implementation complexity (strict subset, integer arithmetic, explicit errors); output amplification via duplicates (mandatory limits + incremental checks); temp/spool sensitive plaintext/crash residue (exclusive perms/cleanup/documentation, no secure erase claim); manifest-last crash window (uncommitted output/no false manifest, exit 31); no authenticity (AUDIT3-009 documented); re-execution verification cost (measured later, no invented perf claims).

**Implementation-dependent items still pending/Proposed:** comparison/first-divergence is implemented in Phase 5.6 with an additive crate-private trace (public `RecordLineage`/manifest/hash contracts unchanged); security hardening, release benchmarks, docs closure and ADR acceptance remain Phase 5.7. Phase 6 diagnosis/Sigma remains unimplemented/not claimed.

## 19. Recommendation

**GO — approved for incremental implementation; Phase 5.1 completed.**

The Phase 5.0.1 architecture decisions are closed and consistent with existing Phase 3/4 guarantees, no migration, no new production dependency and no unsafe code. Phase 5.1 implemented the experiment-definition contract/validator, strict canonicalization/hash/ID and `aegis experiment validate`; Phase 5.2 implemented internal frame/record model, selectors, incremental derived writer/limits, spool-backed ordered engine and provenance/step-summary primitives; **Phase 5.3 implemented all nine deterministic v1 operation semantics**; **Phase 5.4 implemented `aegis experiment run`, read-only evidence integration, canonical manifest generation and manifest-last publication**; **Phase 5.5 implemented independent read-only `aegis experiment verify`** (14 new tests; **345 total**; see [phase5-5-report.md](phase5-5-report.md)); **Phase 5.6 implemented observational `aegis experiment compare` and first-divergence attribution** (31 new tests; **376 total**; see [phase5-6-report.md](phase5-6-report.md)). Phase 5.7 hardening/benchmarks/closure remains deferred. ADR-0022 is accepted for the approved design; ADR-0023 remains Proposed pending Phase 5.7 closure acceptance. Do not claim Phase 5 closure or Phase 6 diagnosis/Sigma exists.
