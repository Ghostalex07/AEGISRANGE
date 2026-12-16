# ADR-0022 — Declarative Fault Experiments as External Derived Artifacts (Phase 5.0)

- **Status:** **Accepted for Phase 5 design (Phase 5.0.1, 2026-12-15).** Contract decisions closed: Option A, `aegis.experiment/v0.2`, exact numeric canonicalization, timestamp/framing/per-record provenance requirements. **Phase 5.1 implemented the definition contract, strict validation, canonicalization, definition hash/experiment ID and `aegis experiment validate`** ([phase5-1-report.md](../phase5/phase5-1-report.md)). **Phase 5.2 implemented internal engine/writer infrastructure** ([phase5-2-report.md](../phase5/phase5-2-report.md)). **Phase 5.3 implemented all nine v1 operation semantics and `execute_experiment_definition`** ([phase5-3-report.md](../phase5/phase5-3-report.md)). **Phase 5.4 implemented read-only persisted-evidence integration, `aegis experiment run`, canonical `aegis.experiment.manifest.v1` generation (manifest hash/run ID) and manifest-last publication with exit 31** ([phase5-4-report.md](../phase5/phase5-4-report.md)); **Phase 5.5 implemented independent read-only `aegis experiment verify`** ([phase5-5-report.md](../phase5/phase5-5-report.md)); `experiment compare`, Phase 5.7 hardening/benchmarks/closure and independent-detection claims remain unimplemented.
- **Date:** 2026-12-15
- **Baseline:** Phase 4.1 (`main` at `12156ad47f7e37eac860fb3b5e440668d153a4cb`, 243 tests, CI run `49573861112` success)
- **Related:** ADR-0003 (JSON format), ADR-0006 (fault-injection intent), ADR-0014 (`ValidDocument` boundary), ADR-0017/0018/0019/0020 (store/integrity/source identity/migration), ADR-0021 (reconstruction/replay)
- **Design package:** [docs/phase5/report.md](../phase5/report.md), [problem-definition.md](../phase5/problem-definition.md), [experiment-contract.md](../phase5/experiment-contract.md), [transformation-model.md](../phase5/transformation-model.md), [execution-architecture.md](../phase5/execution-architecture.md)

## Context

Phase 4.1 provides immutable byte-exact evidence in `aegis.store/v1`, read-only reconstruction/exact replay, canonical replay manifests and independent verification. The next research capability is controlled fault injection: deliberately corrupting a telemetry stream to study integrity loss and later detection behavior.

The repository already contains:

- a minimal frozen `aegis.experiment/v0.1` validation document with `dataset.path`, `seed` and metadata but no faults;
- historical Phase 0 design/ADR-0006 proposing stage-boundary faults (`after_ingest`/`after_normalize`/`after_replay`), `faults[]`, derived `record_id`s and store growth;
- an exact SQLite schema allowlist/DDL validator where adding tables changes schema version/compatibility and read-only Phase 4 behavior.

Phase 4.1 read-only commands must remain immutable/read-only and `aegis.store/v1` must not be changed by this phase. A Phase 5 design that silently alters store schema, existing `aegis.experiment/v0.1`, or Phase 4 hash/replay contracts is unacceptable.

## Decision

Adopt a **declarative, content-addressed experiment definition (`aegis.experiment/v0.2`) executed statelessly against read-only evidence with external derived artifacts**:

1. **New definition contract:** `aegis.experiment/v0.2` uses `transformations[]`, `transform_contract: "aegis.transform.v1"`, `source.ingestion_id`, explicit `limits` and `seed`; strict schema/no unknown fields/no duplicate keys/bounded regular file; existing v0.1 remains frozen.
2. **Content-derived identity:** canonicalize the definition with `aegis.canonical-json.v1`; `definition_hash` uses new domain `aegis.experiment.definition-hash.v1\0`; `experiment_id` is `exp_`+32 hex derived from `definition_hash`. No timestamps, paths, hostnames or human-assigned IDs in identity.
3. **Small deterministic operation set:** v1 transformations are `remove_field`, `add_field`, `rename_field`, `replace_value`, `truncate_string`, `shift_timestamp`, `drop_record`, `duplicate_record`, `reorder_records`. Selection is `all`, explicit current indices, or seeded hash-ranked sample using new domain `aegis.experiment.select.v1\0`. Field targets use strict RFC 6901 JSON Pointers to object members. No scripts, jq, regex/expressions, network or command execution.
4. **Original evidence immutable:** all commands use read-only SQLite snapshots and Phase 4 evidence/eligibility verification. Original bytes/frames/hashes/checkpoints/source identity are never written or repaired. A zero-transformation baseline emits byte-exact original bytes. Unmodified frames preserve exact bytes/terminators/empty lines; only records selected by field transformations are rewritten using `aegis.canonical-json.v1`.
5. **External derived artifacts:** generated derived JSONL output and canonical run manifests are new external files; no SQLite experiment tables/columns/migration. Option A (stateless) is selected over Option B (persisted metadata) and Option C (hybrid) for this phase.
6. **Refinement of ADR-0006:** retain non-mutation, deterministic fault selection, fail-on-missing-target and no-command-execution principles, but replace stage-boundary event model with a single ordered frame-preserving transformation pipeline and external derived artifacts. No normalized stage or derived store rows are invented.
7. **Additive contract/exit plan:** Phase 5 exit codes start at 27 (`EXPERIMENT_DEFINITION_INVALID`), 28 (`TRANSFORMATION_FAILED`), 29 (`EXPERIMENT_MANIFEST_INVALID`), 30 (`EXPERIMENT_VERIFICATION_FAILED`), 31 (`EXPERIMENT_PUBLICATION_INCOMPLETE`); existing exits 0, 2–26 unchanged.

## Alternatives considered

1. **Option B — persist experiment definitions/runs/artifacts in SQLite immediately.** Queryable history and foreign-key binding are attractive, but require changing `aegis.store/v1`/exact schema validation, migration/rejection behavior for existing stores, new orphan/schema/read-only rules, mutable state and retention. Phase 5 does not need a catalog to prove replay/verification, and Phase 4 already deferred replay history. Rejected for Phase 5.0.
2. **Option C — hybrid SQLite metadata + external large outputs.** More pragmatic storage-wise than B, but still requires schema migration/version bump and artifact-path/retention/crash consistency design. Keep as a future evolution only if a concrete history/query need is approved by a new ADR and migration design. Rejected now.
3. **Extend `aegis.experiment/v0.1` in place or overload `faults[]`.** Breaks frozen validation/schema (`additionalProperties:false`, `deny_unknown_fields`) and conflates minimal validation document with evidence-bound execution. Rejected; new `v0.2` preserves old contract.
4. **In-place mutation with backup of store rows.** Easier file generation but threatens original evidence integrity, auditability and Phase 4 read-only guarantees. Rejected.
5. **jq/JSON Patch interpreter or embedded script engine.** Expressive but adds version-dependent serialization, permissive JSON Patch unknown-field semantics, and arbitrary execution/security surface. Rejected; borrow JSON Pointer syntax only.
6. **Raw-byte/UTF-8/JSON-syntax corruption in v1.** Valuable future fault family but requires separate byte-level frame contract and conflicts with valid JSON transformation/verification model. Deferred explicitly.

## Consequences

### Positive

- Preserves existing evidence, schema, hashes and read-only verification guarantees; no migration is required.
- Experiment identity/definition is deterministic, portable, reviewable and self-contained in run manifest.
- Every operation is bounded, reject-by-default and attributable through per-step hashes/counts; independent verifier can recompute from store without trusting artifacts.
- Seed ranking uses existing BLAKE3 dependency (no new runtime dependency/PRNG crate); synchronous, unsafe-free implementation path.

### Phase 5.0.1 numeric/framing/provenance closure

- **Numeric canonicalization:** exact lexical integers in `i64::MIN..=u64::MAX` (positive/zero `Unsigned(u64)`, negative `Signed(i64)`); integers are never converted to `f64`; outside-range integers rejected (`EXPERIMENT_NUMBER_OUT_OF_RANGE`); integer `-0` canonicalizes to `0`. Non-integer lexical forms (`.`/`e`) map to finite IEEE-754 binary64 with overflow/underflow rejection, preserving `-0.0`; non-integers are distinct from integers (`1` vs `1.0`, `1000` vs `1e3`) and canonicalized by the pinned existing `serde_json 1.0.157`/`zmij 1.0.23` finite-f64 formatter (shortest roundtrip; `.0` integral floats; lowercase `e` with explicit sign/no leading zeros). This is a documented binary64 semantic policy, not arbitrary decimal exactness. To avoid default `serde_json::Value` integer-overflow-to-f64 loss and avoid changing shared parsing via `serde_json/arbitrary_precision`, Phase 5 uses a scoped strict parser with no new dependency or Cargo feature.
- **Future `shift_timestamp` contract:** strict RFC 3339 only (`YYYY-MM-DDTHH:MM:SS[.1..9 digits](Z|±HH:MM)` with explicit offset, uppercase `T`/`Z`, year 0001–9999, seconds 00–59, valid Gregorian date/time and offset, `-00:00` rejected); normalize to UTC with exact integer-nanosecond arithmetic and signed integer-millisecond `delta_ms` (no floats); canonical output `YYYY-MM-DDTHH:MM:SS[.fraction]Z` preserving input fractional digit width; invalid/overflow fail explicitly. Not implemented in Phase 5.1.
- **Per-record provenance:** deterministic recomputable chain original record → ordered definitions → each application/instance → intermediate/final derived record, supporting earliest-step first-divergence attribution; detailed trace format remains implementation-dependent pending P5.2–P5.5.
- **JSONL framing:** explicit rules for untouched (exact payload/terminator), field-modified (canonical payload, slot terminator), dropped (frame removed), duplicated (inserted after source; source `NONE`→`LF`, copy `NONE`; else copy source terminator), reordered (payload/provenance permuted among listed slots; slot terminators/empty lines fixed), baseline exact bytes; empty lines never records.

### Costs and limitations

- No durable experiment catalog/history in SQLite; users manage files/manifests. Option C remains future work requiring explicit migration/ADR.
- Field-selected records are canonical-reserialized; untouched records preserve bytes. Whitespace/key-order changes on touched records are observable and documented, not hidden.
- Output+manifest publication is manifest-last commit marker, not two-file atomicity; crashes can leave uncommitted output/temp/spool residue.
- Legacy complete evidence stays `legacy_migrated_internal_only` with null source fields and is never upgraded.
- Unkeyed BLAKE3/manifests are integrity consistency, not signatures/authenticity (AUDIT3-009).
- No detection evaluation/diagnosis/Sigma/network/kernel/disk faults; no raw-byte syntax corruption in v1.
- Implementation is incremental: Phase 5.1 implements only definition contract/validation; engine/manifests/verification/comparison are not implemented until later phases. Golden vectors must be independently derived/pinned in implementation.

## Evidence

Design documents: `docs/phase5/{report,research,problem-definition,fault-taxonomy,experiment-contract,transformation-model,execution-architecture,provenance-and-integrity,comparison-model,security-review,test-matrix,implementation-plan}.md`; complementary ADR-0023. Repository baseline verified 2026-12-15: clean `main` at `12156ad47f7e37eac860fb3b5e440668d153a4cb`, CI run `49573861112` success, 243 local tests passing. Phase 5.0.1 design closure commit `498d2caa0d2a16271b7a54e67527f0362329dd94` CI run `49593414228` success. Phase 5.1 implementation evidence: `src/experiment_contract.rs`, `src/hashing.rs` additive domains, `src/cli.rs` `experiment validate`, `tests/experiment_contract.rs` (15), `tests/cli_experiment.rs` (9), 4 module unit tests, [phase5-1-report.md](../phase5/phase5-1-report.md). Phase 5.2 implementation evidence: `src/transform.rs` internal engine/frame/writer/selector/spool/provenance infrastructure, additive selector/stream hash domains/functions, exit 28 constant, shared strict JSON codec wrappers, 12 module unit tests and `tests/transform_api.rs` (10; golden selector/stream vectors), [phase5-2-report.md](../phase5/phase5-2-report.md); 293 tests total. Phase 5.3 implementation evidence: all nine v1 operations in `src/transform.rs`, RFC 6901 JSON Pointer resolution, UTF-8 scalar truncation, strict integer RFC 3339 timestamp shifting, framing/provenance/copy-ordinal/reorder slot semantics, public library `execute_experiment_definition`, 2 additional module tests and `tests/transform_operations.rs` (18 tests), [phase5-3-report.md](../phase5/phase5-3-report.md); 313 tests total. Phase 5.4 implementation evidence: `src/experiment_manifest.rs` canonical writer/body/full types, additive `experiment_manifest_hash`/`experiment_run_id` domains, read-only `ReplaySource::open_with_summary` adapter, `src/experiment.rs` run API/report, experiment-specific 0600 manifest-last publication with exit 31, CLI `experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>`, golden manifest vectors and run/publication tests (18 new; **331 total**), [phase5-4-report.md](../phase5/phase5-4-report.md). Phase 5.5 implementation evidence: `src/experiment_verify.rs` strict bounded manifest parser/independent canonical serializer, hash/ID/step verification, streaming output/framing/JSON scanner/comparator, read-only SQLite provenance/reexecution and CLI `experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`, 14 new API/CLI/golden/adversarial tests (**345 total**), [phase5-5-report.md](../phase5/phase5-5-report.md); no SQLite schema/dependency/unsafe changes.
