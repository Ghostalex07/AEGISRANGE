# ADR-0024 — Two-Stage Capture Bundle and Semantic Comparison Contract (Phase 6.1)

- **Status:** Accepted for Phase 6.1 pilot implementation (2026-12-17). Implementation-dependent evidence (tests, audit, benchmarks) is recorded in [phase6-1-report.md](../phase6/phase6-1-report.md).
- **Baseline:** Phase 6.0 research at commit `73f01e2b88693072fee9568a8be6080c0c373a2a`.
- **Related:** ADR-0023 (Phase 5 evidence/provenance/verification/comparison), ADR-0021 (replay), ADR-0017 (store/hashes), `docs/phase6/research/architecture-options.md`, `implementation-roadmap.md`.

## Context

Phase 6.0 research recommended a conditional GO for Direction A: compare two independently captured telemetry stages from immutable AEGIS evidence using explicit record correspondence and a closed declarative contract. Phase 6.1 authorizes only that narrow pilot: two existing stores, two logical stages, explicit opaque link keys, a small relation vocabulary, conservative ambiguity handling, deterministic read-only reports and no schema migration, live collector, arbitrary scripts or Sigma execution.

The public format and CLI must be fixed before implementation so contracts are not invented ad hoc. This ADR defines the external capture bundle, semantic contract, report invariants, limits, trust model and additive compatibility guarantees.

## Decision

### 1. Capture bundle `aegis.capture.bundle/v1`

A bounded canonical-JSON-compatible sidecar file with an exact closed object schema (unknown fields and duplicate keys rejected; UTF-8 without BOM; depth ≤127 via the Phase 5 parser):

```json
{
  "bundle_contract": "aegis.capture.bundle/v1",
  "bundle_id": "bnd_<32 lowercase hex>",
  "stage_a": {"ingestion_id": "ing_<32 lowercase hex>", "stage_id": "<id>", "store_path": "<path>"},
  "stage_b": {"ingestion_id": "ing_<32 lowercase hex>", "stage_id": "<id>", "store_path": "<path>"},
  "links": [
    {"key": "<opaque-key>", "stage_a_record": 0, "stage_b_record": 0}
  ],
  "contract": {
    "contract_version": "aegis.capture.contract/v1",
    "rules": [
      {"id": "R1", "op": "rename", "from": "/old", "to": "/new"}
    ]
  }
}
```

- `stage_id` is 1–64 ASCII characters from `[A-Za-z0-9._:-]`; stages must have distinct IDs. `stage_a` is the earlier capture boundary, `stage_b` the later boundary.
- `store_path` is a 1–4096-byte path string without NUL/control characters. Relative paths resolve against the bundle file's parent directory; absolute paths are allowed. The report never includes paths.
- The two stages must resolve to distinct regular files (hardlink/symlink/path alias to the same file rejected) and must not alias the bundle or store SQLite sidecars (`-wal`, `-shm`, `-journal`). Non-regular/FIFO/device/directory paths are rejected before SQLite opens.
- Bundle file max **16 MiB**, read with nonblocking `rustix` open plus opened-metadata regular-file check and `Read::take(limit+1)`; BOM/invalid UTF-8/duplicate keys/unknown fields/depth >127 rejected. The captured evidence payloads are not loaded into the bundle.
- `links` max **100,000**, deterministic declaration order preserved for evaluation but report details sorted by stage record indices. Each `stage_a_record` and `stage_b_record` is an unsigned integer index into the verified ingestion's zero-based record indices. Duplicate record references (same A or same B appearing in more than one link), self-contradictory mappings, and record indices outside the verified capture are rejected as invalid/conflicting links.
- `key` is **1–128 bytes of printable ASCII without whitespace/control (0x21..=0x7E)**. Keys are opaque correspondence claims, not authenticated identities. Multiple different record pairs claiming the same key are accepted syntactically but all such links are marked `ambiguous`; no pair is silently selected. This intentionally exposes duplicate correspondence in the report. Duplicate record references or repeated identical link declarations remain bundle validation errors.
- No content hashes, content similarity, array positions or timestamps are used for fallback matching. A record without an explicit valid link remains unlinked.

**Identity and hashing:** canonicalize the bundle object excluding `bundle_id` with `aegis.canonical-json.v1`; compute `bundle_hash = BLAKE3("aegis.capture.bundle-hash.v1\0" || canonical_body_bytes)` (`blake3:<64 hex>`) and `bundle_id = "bnd_" + first 32 hex of BLAKE3("aegis.capture.bundle-id.v1\0" || length_prefixed(bundle_hash))`. Both are new additive hash domains; existing Phase 1–5 domains/bytes/order are unchanged. `bundle_id` must match recomputation. Unkeyed hashes are consistency/integrity bindings, not signatures.

### 2. Closed semantic contract `aegis.capture.contract/v1`

`contract.rules` max **256** declarations, each with unique `id` (1–64 `[A-Za-z0-9._:-]`) and exact allowed fields per `op`. Pointers are strict non-empty RFC 6901 JSON Pointers, max **1024 bytes**, rejecting malformed `~` escapes; lookups navigate objects and arrays. A contract declares expectations between captured endpoints; it is never executed as code and does not prove an internal transformation or causality.

| `op` | Required fields | Exact expectation |
|---|---|---|
| `preserve` | `pointer` | Value at `pointer` is structurally identical in A and B (both absent is vacuously satisfied). Any mismatch/unilateral presence is violated. |
| `rename` | `from`, `to` (`from != to`) | Value at A `from` appears at B `to` with identical JSON value, and B has no value at `from`. Both absent is vacuously satisfied. Source present with target missing/different or source still present in B is violated. If A already contains both source and destination fields, the declared operation overwrites destination with the source value while removing source; this is satisfied when B matches that endpoint. Source absent but target/path present is `unknown` (cannot confirm the target came from the declared source); unsupported traversal is `unsupported`. |
| `remove` | `pointer` | Destination B has no value at `pointer`. If B still contains it, violated (including unilateral source absence). A present and B absent is a satisfied declared change; both absent is vacuously satisfied. |
| `add` | `pointer`, `value` | A fixed JSON literal `value` (bounded ≤64 KiB canonical JSON; no expressions/derived values) must exist at B `pointer` and equal the literal. It may insert or overwrite; if A already equals the literal it is satisfied without a change, otherwise a satisfied declared change. Missing/different destination is violated. |
| `type_convert` | `pointer`, `conversion` (`integer_to_string` or `string_to_integer`) | Exact decimal, no float coercion: `integer_to_string` requires A integer JSON number (signed/unsigned, not float) equal to the canonical decimal string at B; `string_to_integer` requires A canonical decimal integer string (`0` or `-?[1-9][0-9]*`, rejecting `-0`, `+`, leading zeros, overflow) equal to B integer JSON number. Wrong source/destination type, non-canonical text or out-of-range/inexact value is violated. Both absent vacuously satisfied; source absent/destination present is `unknown`; unsupported traversal is `unsupported`. |
| `timestamp_normalize` | `pointer` | A and B must be strings in strict uppercase-`T` RFC 3339-like syntax `YYYY-MM-DDTHH:MM:SS[.f1..f9](Z\|±HH:MM)` (length ≤40) with a year in `0001..=9999` and valid calendar/clock fields, rejecting leap seconds and `-00:00` (unknown local offset). B must be canonical UTC with `Z`, instant exactly equal at nanosecond precision computed in integer arithmetic (i128 total nanoseconds; no floating point), and equal fractional digit width (preserving precision). Any violation is `declared_but_violated`; both absent vacuously satisfied; source absent/destination present is `unknown`; unsupported pointer traversal is `unsupported`. |
| `truncate` | `pointer`, `max_bytes` (1..=1,048,576) | A and B must be strings. B must equal the deterministic UTF-8 scalar-boundary prefix of A of at most `max_bytes` bytes (largest char boundary ≤ max; no malformed cutting/replacement). If A fits within the limit, B must equal A. Wrong/missing/wrong-type destination is violated; both absent vacuous; source absent/destination present is `unknown`; unsupported traversal is `unsupported`. |

**Statuses (precise):**

- `declared_and_satisfied`: a rule was evaluated and the declared relation holds at the endpoints (including vacuously both-absent); when the endpoints actually changed under the relation, a bounded finding detail is emitted.
- `declared_but_violated`: a rule was applicable and the endpoint state contradicts the declared relation (including missing required destination/source or wrong type/value/precision).
- `undeclared_change`: a recursive JSON structural difference not covered by any declared rule or deeper pointer under a rule's pointer(s).
- `unknown`: rule applicability cannot be determined conservatively (for example a required source field is absent while the declared destination exists for rename/type_convert/timestamp_normalize/truncate).
- `unsupported`: pointer traversal encounters a structurally unsupported/non-container step (e.g., applying an object-member transformation through a scalar or malformed array token in the path).

Contract rule results count per linked pair evaluation; undeclared results count observed structural differences. Rules are evaluated independently; any violated/undeclared change dominates record classification conservatively. Declared expectations never prove what happened inside an unobserved pipeline.

### 3. Comparison and record classifications

For each unambiguous linked pair, AEGIS parses both verified record payloads with the strict exact-number JSON model and compares: exact payload byte identity/difference count, terminator/framing, recursive structural equality/differences at RFC 6901 pointers (object keys sorted; arrays indexed), then contract rules, coverage and conservative statuses. Coverage of a rule pointer includes descendants (`pointer` or `pointer + "/..."`). A linked pair with no semantic/byte difference is unchanged; identical JSON with different payload/terminator bytes is representation-only.

Closed record classification vocabulary (counted once per stage record; a pair classification increments the same class for its A and B records):

- `matched_unchanged` — linked pair, payload and terminator byte-identical and structurally identical.
- `matched_representation_only` — linked pair, structurally identical JSON values but payload bytes and/or terminator differ (for example key order/whitespace/framing); no semantic change.
- `matched_expected_change` — linked pair structurally different, at least one expected change is covered, and all rule results are satisfied (no violated/undeclared/unknown/unsupported).
- `matched_unexpected_change` — any `declared_but_violated` or `undeclared_change` finding.
- `matched_unknown` — any `unknown` finding and no unexpected change.
- `unsupported` — any `unsupported` finding and no unexpected/unknown finding.
- `unlinked_stage_a` / `unlinked_stage_b` — stage record has no link declaration (never inferred by content/position).
- `ambiguous` — link participates in a duplicate-key group; no confident comparison/attribution is made and contract rules are not evaluated for that pair.

Precedence: unexpected > unknown > unsupported > expected/semantic diff > representation-only/unchanged. Each stage status count sums to that stage's verified record count. Empty-line frames are counted/reported per stage; they are not records and gain no implicit identity.

**First observed divergence:** with only two captures, the boundary is always `stage_a_to_stage_b`. `earliest_observed_boundary` reports the verified linked pair with the smallest stage-A record index that has an observed payload/terminator/structural difference (a contract-only violation with identical endpoints does not invent a boundary); it never names an internal transformation or claims causality. Unlinked, ambiguous and empty-line counts remain visible separately.

### 4. Report and CLI

- `aegis capture validate <BUNDLE> [--format text|json]` strictly validates the bundle, contract, paths and both referenced evidence stores read-only (including explicit link record ranges) and prints deterministic validation summary.
- `aegis capture compare <BUNDLE> [--format text|json]` performs the same mandatory verification then reads only explicit linked records (via read-only snapshot random lookup after full snapshot verification), compares and emits deterministic JSON/text; differences are a successful observation (exit 0). No store/bundle writes, no repair/migration, no report publication, no overwrite/delete. Both commands are local, synchronous and network-free.
- Report contract `aegis.capture.report/v1`. Deterministic field order/key order, no timestamps/paths/hostnames/raw values; type/length/shape summaries, hashes, record indices/line numbers, bounded/truncated pointers and reasons only. Bounded detail caps (500 record details, 500 contract findings; aggregate counts always complete) and rendered report cap 4 MiB. Stage evidence summaries include verification level/source contract/full source hash/input evidence hash/counts; evidence errors preserve Phase 4/5 codes. Legacy evidence remains `legacy_migrated_internal_only` and is never upgraded.
- New additive exit codes: **32 `CAPTURE_BUNDLE_INVALID`** (bundle/contract/link/path-validation-of-record-ranges error) and **33 `CAPTURE_COMPARISON_FAILED`** (non-inherited comparison/report failure). I/O/path conflict remains **3**; evidence failures preserve existing 12/13/14/15/21/22/23; success 0; usage 2. Existing codes 0, 2–31 are unchanged.
- New additive hash domains listed above. Existing `aegis.store/v1`, replay/experiment manifests, exit codes, CLI commands and golden vectors are unchanged. No new dependency or `unsafe` code.

### 5. Limits and complexity

Hard enforced bounds: bundle ≤16 MiB, 2 stages fixed, links ≤100,000, link key ≤128 bytes, stage ID ≤64 bytes, store path ≤4096 bytes, rules ≤256, rule ID ≤64 bytes, pointer ≤1024 bytes, add literal canonical size ≤64 KiB, `truncate.max_bytes` ≤1 MiB, report details 500/500, report ≤4 MiB, JSON depth ≤127 via existing parser. Inherited evidence limits come from ingestion/Phase 4/5 (record/stream limits and verification). Memory retains the bounded bundle/link map, O(links) metadata and at most two linked record payloads at once; records are fetched by indexed read-only lookup after full snapshot verification. Time is O(records verification + links × rule count + structural differences × path depth × log(rule pointers)), using a rule-pointer prefix index rather than rescanning all rules per difference; no O(n²) content matching.

### 6. Trust model and compatibility

- Link keys/bundle/contract are operator-declared untrusted claims. No event identity proof, authenticity, signatures, external anchoring, causality, intent or information-loss proof is provided. Unkeyed BLAKE3 provides consistency/integrity only under ADR-0023's accepted limits (trusted parent directories/TOCTOU, coherent rewrite, plaintext captures). Malicious collectors/forged bundles remain outside guarantees; missing evidence/ambiguous links stay visible.
- No detection correctness, Sigma execution or three-plus-stage graph is implemented. Detection impact remains deferred behind Phase 6.D0.
- **Read-only SQLite:** clean closed stores are opened through an immutable read-only URI snapshot resolved from the canonical path to avoid creating/updating WAL/SHM sidecars. Any existing SQLite WAL/SHM/journal sidecar (or sidecar metadata error other than NotFound) causes capture validation/comparison to fail closed (exit 3) before SQLite opens; active/uncheckpointed stores must be closed/checkpointed first.
- The verified original stores are read-only and default `aegis.store/v1` has no migration. Historical Phase 5 contracts/golden vectors remain pinned.

## Alternatives considered

1. **Infer links from content/order or fuzzy JSON similarity.** Rejected: duplicates, identical payloads and mutations make this false attribution; violates the central hypothesis.
2. **Many-to-one/many-to-many link model in the first pilot.** Rejected: ambiguous identity semantics and duplicate-event counting need a separate model; duplicate keys are reported ambiguous, conflicting record mappings rejected.
3. **Arbitrary expression/normalizer DSL for contracts.** Rejected: turns AEGIS into an executable normalizer/script engine with a large semantic/security surface. Fixed closed predicates only.
4. **Bundle stores inline record payloads or store paths in report.** Rejected: duplicates sensitive evidence, prevents evidence binding, leaks local paths; bundle references verified stores and reports hashes/counts only.
5. **SQLite schema graph or live collector adapter.** Deferred/rejected per Phase 6.0: schema migration/runtime infrastructure is disproportionate to the pilot. Sidecar manifests preserve existing store compatibility.
6. **Implement Sigma execution/detection impact here.** Rejected for Phase 6.1: backend-specific execution is outside scope and requires the separate 6.D0 gate.

## Consequences

Positive: a small, verifiable, local cross-stage diagnostic rectangle with explicit identity/contract honesty, no schema/dependency changes and reusable Phase 4/5 evidence verification. Costs/limits: operators must create captures and explicit link declarations; contracts cover only declared relations; two captures cannot prove internal causality; reports are observational; limited to valid JSON captures accepted by existing ingestion; bundle/link metadata retained in memory bounded by limits; plaintext/trust limits inherited from Phase 5.
