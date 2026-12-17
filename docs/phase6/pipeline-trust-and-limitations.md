# Phase 6.2 — Trust Model, Evidence Safety and Limitations

**Status:** Implemented security boundary notes for Phase 6.2 (2026-12-17). This builds on [Phase 6.0 threat model](research/threat-model.md), Phase 6.1 [capture-trust-and-limitations.md](capture-trust-and-limitations.md), and ADR-0024/0025. It is not an external security certification.

## 1. What the implementation preserves

- **Read-only evidence:** every stage store is opened with the Phase 6.1 immutable read-only SQLite/no-sidecar path (`open_verified_stage`); no store is migrated, repaired or written. Existing WAL/SHM/journal sidecars or sidecar metadata errors fail closed (exit 3) before SQLite opens.
- **Phase 4/5/6.1 verification:** each stage must pass verified read-only ingestion/evidence checks; legacy stores stay `legacy_migrated_internal_only` and are never upgraded; corrupt/incomplete/ineligible evidence inherits existing error codes.
- **Strict bounded parsing:** v2 bundle/contract parsing uses the shared strict JSON parser (UTF-8, no BOM, duplicate/unknown keys rejected, depth ≤127), raw/canonical bundle ≤16 MiB, nonblocking regular-file reads, 3..=16 stages, boundaries exactly adjacent/ordered/unique, ≤100,000 links and ≤256 total rules. Report JSON/text >4 MiB is rejected with exit 33 and no partial display.
- **Path/sidecar isolation:** bundle and every stage store must be regular files, distinct canonical files, not aliases/hardlinks/symlinks of each other, and not equal to another stage's or the bundle's SQLite sidecars. Non-regular (directory/FIFO/device) inputs fail before blocking. Operator-trusted parent directories and TOCTOU after checks remain accepted limits carried from Phase 5.
- **No code execution:** captured data, link keys, pointers and contracts are treated as data. There is no script, regex evaluator, shell/network call, unsafe code or new dependency.
- **Determinism/privacy:** reports contain no paths, timestamps, environment data or raw payload values; only indices/line numbers, type/length summaries, payload hashes, bounded RFC 6901 pointers (`512` bytes + `...`), counts and fixed limitation strings. No runtime temp/spool files are created by diagnosis.
- **Resource bounds:** links/rules/stages/bundles/report/detail caps are explicit; pointer/detail/restoration vectors are capped while aggregate counts remain complete. Restoration traversal has a hard visit budget (`1,000,000`) and emits `restoration_observations_truncated` rather than unbounded recursion. Arithmetic counts are bounded by the link/record limits; report rendering fails if size exceeds cap.

## 2. Correspondence trust limits

- A link key is only an explicit **claim** under an operator/harness capture protocol. It does not prove authenticity, source identity or that two payloads are the same logical event. A malicious or mistaken producer can forge/collide keys; AEGIS reports ambiguity/conflicts only for the supplied claims.
- No payload similarity, content hash, timestamp, ordering or position fallback exists. Identical payloads with different keys are unlinked/ambiguous as declared; reordered records pair only via explicit keys.
- Duplicate keys across different source records are all `ambiguous` and excluded from contract/lineage evaluation. Same-source/same-key multiple targets are accepted only as explicit duplication with source/target statuses and counts; no implicit many-to-one is allowed.
- Missing correspondence never proves an event was absent from the real world; restored values prove only equality to an earlier captured value on an explicit chain.

## 3. Explicit non-claims

- No root-cause attribution, external component blame or causal proof; observed boundary inventory is not fault origin.
- No authenticity/signature claim: unkeyed BLAKE3 is consistency/tamper-evidence against accidental or non-coherent modification; a coherent local rewriter can rewrite bundle, stores and expected hashes.
- No claim that a declared contract is security-correct or complete; `declared_and_satisfied` means satisfied relative to the operator's supplied contract.
- No claim of general semantic equivalence, information-loss proof or tampering detection beyond byte/framing/canonical-JSON/closed-contract observations.
- No live capture, collector instrumentation, Sigma/SIEM/detection execution, root-cause engine, UI/network service or database schema change.
- No formal verification, external fuzzing campaign, coverage claim or production stress guarantee. Tests are deterministic oracle/adversarial fixtures plus local release benchmarks.

## 4. Known functional limits

- Strict linear 3–16 stage pipelines only; DAG/branching/merge/cycle semantics are rejected.
- Stage captures must be existing valid AEGIS evidence; arbitrary malformed/non-JSON captured streams are `unsupported` if parse-incompatible inside valid evidence, and raw invalid capture is deferred.
- Empty-line frames are counted per stage but unpaired.
- A source record referenced by explicit duplication contributes `explicit_duplication_source` rather than a pair-class source bucket; its target links carry pair classifications. `disappearance`/`appearance` count unlinked sides per boundary, not proven event loss/creation.
- Restoration compares canonical JSON values/absence at pointers along explicit unambiguous chains; it is an observation, not proof of pipeline behavior, and may be truncated by caps.
- Contract-only violations without record byte/structural difference are reported in rule findings/status counts but do not create a fabricated record-level earliest boundary.
- Trusted-parent TOCTOU and plaintext captured evidence remain the operator's responsibility.
