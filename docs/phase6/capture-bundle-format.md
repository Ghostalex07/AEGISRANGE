# Phase 6.1 — Capture Bundle Format and Semantic Contract Reference

This document describes the implemented `aegis.capture.bundle/v1` sidecar format and the closed `aegis.capture.contract/v1` vocabulary. The normative decision is [ADR-0024](../decisions/0024-capture-bundle-two-stage-comparison.md); implementation comparisons should be read with the trust limits in [capture-trust-and-limitations.md](capture-trust-and-limitations.md).

## Capture bundle

A bundle is one strict JSON object (UTF-8 without BOM, duplicate keys rejected, nesting depth at most 127, maximum raw/canonical size 16 MiB). Unknown and missing fields are rejected. It contains no telemetry payloads.

```json
{
  "bundle_contract": "aegis.capture.bundle/v1",
  "bundle_id": "bnd_<32 lowercase hex>",
  "stage_a": {
    "stage_id": "collector",
    "store_path": "captures/collector.db",
    "ingestion_id": "ing_<32 lowercase hex>"
  },
  "stage_b": {
    "stage_id": "normalizer",
    "store_path": "captures/normalizer.db",
    "ingestion_id": "ing_<32 lowercase hex>"
  },
  "links": [
    {
      "key": "opaque-correspondence-token",
      "stage_a_record": 0,
      "stage_b_record": 0
    }
  ],
  "contract": {
    "contract_version": "aegis.capture.contract/v1",
    "rules": [
      {"id": "preserve-id", "op": "preserve", "pointer": "/id"},
      {"id": "rename-old", "op": "rename", "from": "/old", "to": "/new"},
      {"id": "remove-secret", "op": "remove", "pointer": "/secret"},
      {"id": "add-normalized", "op": "add", "pointer": "/normalized", "value": true},
      {
        "id": "convert-count",
        "op": "type_convert",
        "pointer": "/count",
        "conversion": "integer_to_string"
      },
      {"id": "normalize-ts", "op": "timestamp_normalize", "pointer": "/ts"},
      {"id": "truncate-msg", "op": "truncate", "pointer": "/msg", "max_bytes": 3}
    ]
  }
}
```

### Stage references

- `stage_a` is the earlier captured boundary and `stage_b` the later one. Stage IDs are distinct, 1–64 ASCII characters from `[A-Za-z0-9._:-]`.
- `store_path` is 1–4096 bytes without control characters. Relative paths resolve against the bundle file's parent directory; absolute paths are also accepted. Paths never appear in reports.
- `ingestion_id` must have the existing `ing_` + 32 lowercase hex shape and exist in the referenced store.
- Both stores must be distinct regular files (hardlink/symlink/path aliases to the same file rejected). The bundle must not alias either store or their SQLite sidecars (`-wal`, `-shm`, `-journal`). Non-regular/FIFO/device/directory paths are rejected before SQLite opens.
- Each stage is opened through the existing read-only Phase 4/5 evidence verification path. Schema, orphan, metadata, checkpoint, hash, framing and semantic evidence checks are mandatory; partial/failed ingestions fail with inherited error codes. Explicitly migrated legacy complete evidence is reported as `legacy_migrated_internal_only` with no source identity/hash upgrade; it is never silently migrated or treated as modern.

### Bundle identity

1. Canonicalize the root object **excluding `bundle_id`** using `aegis.canonical-json.v1` (sorted keys, exact number handling, compact encoding).
2. `bundle_hash = BLAKE3("aegis.capture.bundle-hash.v1\0" || canonical_body_bytes)` formatted `blake3:<64 hex>`.
3. `bundle_id = "bnd_" + first 32 hex of BLAKE3("aegis.capture.bundle-id.v1\0" || u64be(len(bundle_hash)) || bundle_hash)`.

`bundle_id` in the file must match recomputation. Existing Phase 1–5 hash domains are unchanged. Unkeyed BLAKE3 is consistency/tamper-evidence, not authentication.

The provided helper example `examples/capture_bundle_seal.rs` computes the ID from a bundle body JSON (with or without a placeholder `bundle_id`) and writes a canonical sealed bundle:

```bash
cargo run --release --locked --example capture_bundle_seal -- body.json bundle.json
```

It creates the output with `create_new` and refuses overwrite.

## Explicit correspondence

`links` is an array of deterministic one-to-one declarations. The first pilot deliberately supports only one-to-one stage references:

- `stage_a_record` and `stage_b_record` are zero-based verified record indices. Every `stage_a_record` must appear at most once, every `stage_b_record` at most once; duplicate or conflicting record references are rejected.
- `key` is 1–128 bytes of printable ASCII (`0x21..=0x7E`, no whitespace/control). It is an **operator-declared opaque correspondence claim**, not an authenticated event ID.
- Multiple different links claiming the same key are allowed syntactically. Every link in that duplicate-key group is classified `ambiguous`; contract rules are not evaluated and no pair is selected. This makes duplicate correspondence visible.
- A verified record with no link is `unlinked_stage_a` or `unlinked_stage_b`. Equal payloads, canonical hashes, positions and timestamps are **never** used as fallback identity.
- A later record with no baseline link is unlinked, not automatically called a newly generated event. A dropped record appears as an unlinked baseline record.
- Record indices outside the verified record counts are rejected as invalid bundle references (exit 32).
- Empty-line frames are counted per stage but have no record index or implicit correspondence and are not paired.

## Closed semantic contract

`contract.rules` has at most 256 rules. Each rule has a unique `id` (1–64 `[A-Za-z0-9._:-]`) and an `op`. All pointers are non-empty RFC 6901 JSON Pointers, max 1024 bytes; malformed `~` escapes are rejected. Lookups traverse objects and arrays.

Rules apply to every unambiguous linked record pair. A rule is an **endpoint expectation**, not an executable normalizer or proof of an internal component.

| Operation | Fields | Exact semantics |
|---|---|---|
| `preserve` | `pointer` | Structural JSON equality at `pointer` in A and B. Both absent is satisfied without a change; mismatch or unilateral presence is `declared_but_violated`. |
| `rename` | `from`, `to` (distinct) | A `from` value is structurally equal to B `to`, and B has no `from`. Both absent is vacuously satisfied. Source present with missing/different target or source still present in B is violated. Source absent while target/other path is present is `unknown`. If A already has both source and destination, A source is expected to appear at B target and overwrite destination; if B target matches A source and source is removed, it is satisfied. |
| `remove` | `pointer` | B must not contain `pointer`. If B contains it, violated. A present/B absent is a satisfied declared removal; both absent is vacuously satisfied. |
| `add` | `pointer`, `value` (fixed JSON literal ≤64 KiB canonical) | B must contain `value` at `pointer`. Values are fixed literals only—no expressions, derived values or code. Missing/mismatched destination is violated. A absent/different and B matching is a satisfied declared change; if A already equals the literal it is satisfied without a change. |
| `type_convert` | `pointer`, `conversion` | Only two exact conversions: `integer_to_string` requires A integer number (signed/unsigned, not float) and B equal canonical decimal string; `string_to_integer` requires A canonical decimal integer string (`0` or `-?[1-9][0-9]*`, rejecting `-0`, `+` and leading zeros, range checked exact integer) and B equal integer number. Wrong type, non-canonical text, out-of-range or mismatch is violated. Both absent vacuous; source absent/destination present `unknown`. |
| `timestamp_normalize` | `pointer` | Both strings. A accepts strict uppercase-`T` RFC 3339-like `YYYY-MM-DDTHH:MM:SS[.f1..f9](Z\|±HH:MM)` (length ≤40, year `0001..=9999`) with valid calendar/clock fields, rejecting leap seconds and `-00:00`. B must use `Z`, have the same instant at exact integer-nanosecond precision (i128 arithmetic; no float), and preserve fractional digit width. Invalid source/destination, non-UTC destination, instant mismatch or precision change is violated; both absent vacuous; source absent/destination present `unknown`. |
| `truncate` | `pointer`, `max_bytes` (1..=1,048,576) | Both strings. B must equal the exact UTF-8 scalar-boundary prefix of A of at most `max_bytes` bytes (no malformed boundary or replacement character). If A fits within the limit, B must equal A. Wrong type/missing/mismatch is violated; both absent vacuous; source absent/destination present `unknown`. |

Pointer traversal that encounters a non-container or malformed array token is `unsupported`. Overlapping rules are evaluated independently; findings are conservative (any violation or undeclared change dominates).

### Contract result statuses

- `declared_and_satisfied`: rule expectation holds at the endpoints, including vacuous both-absent. A detail finding is emitted only when an actual endpoint change was observed (for example a satisfied rename/remove/add/conversion/normalization/truncation or `add` inserting/replacing).
- `declared_but_violated`: rule was applicable and endpoints contradict it.
- `undeclared_change`: recursive JSON structural difference not covered by any rule pointer (or descendant under a covered pointer).
- `unknown`: applicability is indeterminate conservatively (source absent while declared destination/other path is present for rename/type conversion/timestamp/truncation).
- `unsupported`: pointer traversal cannot be evaluated structurally.

## Record comparison and classifications

For each unambiguous pair AEGIS computes exact payload byte equality/count, terminator equality, recursive structural differences under RFC 6901 pointers, and contract coverage. Object property order/whitespace differences are representation-only when structural JSON values are equal. No raw values are emitted in reports; only type names, lengths (string bytes/array/object size), paths, hashes, counts and statuses.

Closed per-stage record classifications (each stage's counts sum to its verified record count):

- `matched_unchanged` — payload bytes and terminator identical, structural JSON identical.
- `matched_representation_only` — structural JSON identical but payload bytes and/or terminator differ (key order, whitespace, framing).
- `matched_expected_change` — structural change covered by satisfied declarations; no violation/undeclared/unknown/unsupported.
- `matched_unexpected_change` — any violated or undeclared change.
- `matched_unknown` — any unknown finding and no unexpected change.
- `unsupported` — any unsupported finding and no unexpected/unknown finding.
- `unlinked_stage_a` / `unlinked_stage_b` — no explicit link.
- `ambiguous` — duplicate-key link group; no comparison/contract attribution.

Precedence: unexpected > unknown > unsupported > expected/semantic difference > representation-only/unchanged.

`earliest_observed_boundary` is always `stage_a_to_stage_b` with the smallest stage-A record index among linked pairs with an observed payload/terminator/structural difference. It does not names an internal transform or claim causality. Unlinked, ambiguous and empty-line differences remain in counts.

## Limits

Hard enforced limits: bundle ≤16 MiB raw and canonical; exactly 2 stages; links ≤100,000; key ≤128 bytes; stage ID ≤64 bytes; store path ≤4096 bytes; rules ≤256; rule ID ≤64 bytes; pointer ≤1024 bytes; add literal canonical ≤64 KiB; truncate max ≤1 MiB; JSON depth ≤127; record detail entries ≤500; finding detail entries ≤500; rendered report ≤4 MiB. Pointer strings in report details are truncated to 512 bytes with a flag. Aggregate counts are complete even when detail vectors are capped. Inherited evidence limits come from ingestion and Phase 4/5 verification.

Memory retains the bounded bundle/link map plus at most one/two linked record payloads during comparison; full records are fetched by indexed read-only record lookup only after the whole evidence snapshot has been verified. Comparison time is O(evidence verification + links × rules + structural differences × path depth × log(rule pointers)), using a rule-pointer prefix index; explicit links prevent content-matching O(n²) scans. The capture path opens clean closed stores through SQLite immutable read-only URI mode and refuses any existing WAL/SHM/journal sidecar before opening; see trust/limitations.
