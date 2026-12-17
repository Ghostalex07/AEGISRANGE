# Phase 5 — Comparison and First-Divergence Model

**Status:** Phase 5.6 implemented and Phase 5.7 hardened/closed (`aegis experiment compare <STORE> <MANIFEST> [--format text|json]`, `src/experiment_compare.rs`). Comparison remains an observation/reporting capability, not detection diagnosis or a PASS/FAIL verdict on rules; Phase 5 closure evidence is in [phase5-7-report.md](phase5-7-report.md).

## 1. Purpose

`aegis experiment compare` answers, for a verified experiment manifest over a verified store:

- Does the final derived stream differ from the original reconstructed stream, and if so what is the first raw byte/record/field difference?
- Which earliest transformation step introduced that difference?
- What record-level changes (drop, duplicate, reorder, field add/remove/replace/type/truncation) are observable?
- Are byte framing/empty-line positions preserved or changed?

It does **not** evaluate Sigma/detections, diagnose detection loss, or decide whether an experiment hypothesis succeeded. Those belong to later phases.

## 2. Baselines and layers

A run manifest embeds a definition whose transformations are applied sequentially. Compare always uses **the verified original stream as baseline** and evaluates cumulative step outputs:

```text
baseline/stage 0 = original bytes (derived-domain hash of original bytes)
stage 1 = output after transformations[0]
stage 2 = output after transformations[1]
...
stage N = final output
```

Recomputation uses the same read-only store snapshot and versioned transform/canonicalization contracts as run/verify. The manifest's stored summaries are checked first (verification order in `execution-architecture.md`); comparison fails with 29/30 if manifest/evidence is invalid. A definition with zero transformations is valid and compares byte-identical (baseline property).

## 3. Comparison dimensions and ordering

The comparison report presents, deterministically:

1. **Stream-level:**
   - input and final hashes/lengths/record/empty counts;
   - `byte_identical` boolean (raw final bytes == original bytes);
   - if not identical, first differing raw byte offset (0-based), expected/actual byte or truncation/extension indication, expected/actual lengths and hashes;
   - per-step summary: `step_index`, `transform_id`, `op`, `affected_record_count`, cumulative counts, whether cumulative stream bytes changed from baseline/previous step, `before_stream_hash`/`after_stream_hash`.
2. **Record-level:** alignment using original source record index + deterministic derived-instance provenance (duplicates/reorder); counts of records unchanged, modified, added/duplicated, removed/dropped, moved/reordered; first affected `source_record_index`, working index, responsible `transform_id`/`step_index`. Empty-line frames are reported separately as immutable framing slots preserved.
3. **Field-level:** for JSON records, JSON Pointer location of observed changes and classification: `field_added`, `field_removed`, `type_changed`, `value_changed`, `string_truncated`, `timestamp_shifted`/invalid (when applicable), with before/after summaries and responsible transform. A `rename_field` is observable as remove+add at final JSON level; the transformation trace/step attribution identifies it as the rename operation rather than pretending a generic diff knows intent. "Incorrect normalization" is observed as field replacement/type/value change and attributed to the declared transform.
4. **Attribution rule:** the earliest transformation step whose cumulative output differs from the prior cumulative output for that record/field/byte offset owns the difference. If an earlier step changes bytes and a later step changes them back to original, final bytes may be byte-identical while provenance still lists both steps; report must not claim “no transformations happened”.
5. **Conservative statuses/flags:** `byte_identical` is a factual flag, not a PASS verdict; no `PASS`/`FAIL` detection outcome. If comparison cannot recompute because evidence/manifest is invalid, command fails with existing/verification errors rather than returning a misleading empty diff. If optional external output disagrees with recomputed output, `verify --output` reports `OUTPUT_MISMATCH` at its first differing offset; `compare` without external output is still a recomputation comparison.

## 4. Record and framing semantics in comparisons

- Because unchanged records preserve exact bytes and transformed records use canonical JSON, a field change may also change whitespace/key order of the selected record. The report distinguishes "record selected/rewritten" from actual value-level changes; `byte_identical` plus field diff should be read together.
- Empty-line frames never move/change in v1; their frame positions are preserved. Reorder permutes record payload/provenance among slots without moving empty lines; terminator bytes belong to frame slots. Comparison reports both record logical order differences and slot/byte differences if they diverge.
- Duplicated records share the source record provenance with deterministic copy ordinal; report counts them as added emissions, not as new source evidence.
- Dropped records are missing emissions; original evidence remains in store and is still the baseline.
- A corrupted output file never mutates store/manifest; comparison/verify are read-only and report the first 0-based difference.

## 5. Output and exit semantics

- `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` computes the report after verification. Differences are a successful comparison: exit **0** (`byte_identical: false` if differences).
- Invalid/oversized/schema-invalid manifest: 29; failed self/evidence/output verification: 30; missing/unreadable store/ingestion/evidence errors preserve 21/22/23/13/14/15/3; CLI usage 2.
- Text output is stable human-readable with fixed field ordering; JSON output is deterministic key/value structure (implementation pins exact report schema in P5.6; no timestamps, absolute paths, host names, random IDs).
- Memory is bounded by explicit experiment limits: streams are compared incrementally without loading full streams, report details are capped (`MAX_COMPARE_RECORD_DETAILS=100`, `MAX_COMPARE_FIELD_DETAILS=100`, `MAX_COMPARE_POINTER_BYTES=512` with `pointer_truncated`), and aggregate/per-step counts remain complete. The implementation keeps O(records) record/frame metadata plus compact merged empty-line intervals (at most O(records)), proportional to bounded record/byte limits (≤100,000 records, ≤256 MiB output, ≤1 MiB record), plus one bounded payload and fixed buffers; it performs read-only SQLite snapshot passes/recomputes into a private temporary derived file. Reports are ephemeral and not manifest inputs.
- Comparison never writes store, manifest or output files.

## 6. Example (non-normative)

Definition removes `/process/command_line` from record 0 then duplicates record 1. Report concepts:

```text
byte_identical: false
first_difference: byte offset 13, step 0 ("T-001", remove_field), source_record_index 0
record_changes: modified 1, duplicated 1, dropped 0, moved 0
field_changes: field_removed /process/command_line (record 0, source_record_index 0)
steps: T-001 changed cumulative bytes; T-002 duplicated 1 record
```

Exact output bytes/offsets are pinned by implementation tests, not by this design.


## 7. Phase 5.6 implementation notes

- **Integrity gate first:** `compare_experiment(store_path, manifest_path)` rejects manifest/store/SQLite-sidecar path aliases and non-regular store paths (exit 3), reads/parses the bounded manifest (exit 29), rejects cheap manifest self-consistency/hash/ID/step/limit failures before opening evidence or executing transformations (exit 30), then recomputes the derived stream with the deterministic trace pipeline into a private `0700` temporary directory (randomized suffix where available, `0600` exclusive output/spool files, best-effort cleanup; crash residue may contain plaintext), and calls the Phase 5.5 verifier over the exact parsed manifest bytes (`verify_experiment_parsed`, no second manifest-path read) against that recomputed output and the read-only store. Any gate error preserves its code/exit (29/30/3/12/13/14/15/21/22/23); any failed gate report returns a failed compare error (exit 30) instead of a valid-looking comparison report. The original dataset path is never read; store/manifest/existing output files are never modified or migrated. Derived rescanning recomputes each record payload hash and cumulative stream hash/bytes/counts against the verified trace/manifest and enforces expected record/empty-line counts early; empty-line frames are stored as compact merged runs rather than per-line spans.
- **CLI and reports:** `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` (no external output argument; the derived stream is deterministically recomputed and verified). Differences are a successful comparison with exit 0. Failures print deterministic `ExperimentCompareFailureReport` fields (`status:"failed"`, `verified:false`, `error_code`, `error_message`, issues, limitations) with the mapped exit code and no comparison metrics. Success `ExperimentCompareReport` fields pin IDs/hashes/counts, verification status/level/scope, `byte_identical`, `byte_difference_count`, framing summary, bounded `first_difference`, `record_changes` + capped details, `field_changes` + capped details, per-step summary, provenance change/divergence flags and fixed limitations. No timestamps, environment details, definition titles or raw sensitive values appear; text fields are control-character sanitized/truncated and JSON uses standard escaping.
- **Streaming byte/framing layer:** baseline frames stream from a verified read-only `ReplaySource` snapshot; derived output is reopened and scanned without loading the full stream, pairing record spans with trace metadata. Pure byte comparison tracks 0-based absolute offsets, expected/actual bytes, differing-byte count, and classifies the first difference as `payload`, `terminator`, `framing`, `position`, `truncation`, or `extension`. LF/CRLF/NONE/empty-line framing must be valid; empty-line count and record terminator changes are summarized; `framing_identical` reflects unchanged empty-line count and zero terminator changes.
- **Provenance record matching:** baseline original record key is `(source_record_index, 0)`; derived copies use `(source_record_index, copy_ordinal)`. Matching never uses JSON content. Statuses cover `unchanged`, `modified`, `representation_only` (payload bytes differ but strict parsed JSON is equal), `framing_only` (payload equal bytes, terminator changed), `reordered` (reorder transformation moved final working position), `removed`, `removed_copies`, `duplicated`, `new_without_provenance`, and `ambiguous`; moved/payload/framing/structural flags and counts are tracked alongside primary status. Content-equal records with different provenance identities remain distinct; copies whose source was dropped still count as duplicates; malformed/conflicting trace keys are reported honestly as ambiguous/unknown. Removed copies are aggregated with the first copy detailed.
- **Field layer:** for matched original records whose strict JSON differs, recursive deterministic RFC 6901 diffing (object keys sorted; arrays by index; `~0`/`~1` escaping; empty pointer only for root non-object differences) emits `field_added`, `field_removed`, `type_changed`, `value_changed`, `string_truncated`, and `timestamp_shifted`. Rename remains observable remove+add and is flagged `observed_as_rename` when an applied rename targets that pointer. Report summaries use only type and length/shape (never raw values); field pointers longer than 512 bytes are truncated with `...` and flagged `pointer_truncated` before JSON/text rendering. Duplicate copies are record-matched but not field-diffed against the source.
- **Attribution:** the additive crate-private trace (`execute_experiment_definition_with_trace`) records per-record step bitmasks (applied, observable, payload-change, framing-change, reorder-move), added step, last application, and removed original/copy counts without changing public `RecordLineage` or manifest/hash contracts. Each detail/first-difference reports `first_observed_divergence`, `first_responsible_transformation` (only when provable: unique applied/payload-changing candidate for a field, or a singleton candidate for record/first-difference status), and `last_affecting_transformation`; ambiguous/multi-candidate sets (including combined drop+reorder or multi-bit position/framing masks) or untraceable cases return `unknown` with a reason. For field details, `last_affecting_transformation` is the latest applied/payload-changing transformation whose pointer target can affect that field; for record details and byte-level first differences it remains the record's last application/removal/addition step (the report limitation documents this record-level scope because per-byte/per-step intermediate values are not persisted). New/recreated copy trace states start from their addition step rather than inheriting stale parent masks. Field classification is conservative: `string_truncated`/`timestamp_shifted` require the last effective pointer operation to be the matching truncate/shift op (with strict RFC 3339 shape including offsets for timestamps); replace+truncate or replace+shift combinations that are not provable fall back to `value_changed`. `provenance_changes_observed` distinguishes applied/reverted transformations while `provenance_divergence_observed` reports observable divergence, so byte-identical reverted runs never claim “no transformations happened”. Per-step summaries include removed-record counts and changed-from-previous/baseline flags.
- **Limits/complexity:** baseline snapshot + Phase 5.5 gate reexecution/comparison + compare pass means multiple streaming passes; time is linear in stream bytes/records times passes plus field diff traversal of modified records; memory holds O(records) trace/record-span metadata plus compact merged empty-line runs bounded by definition/ingestion limits, one record payload at a time, and bounded detail/pointer caps (100 record, 100 field, 512-byte pointer); temporary disk is proportional to intermediate spool/output streams. Matching ambiguity, legacy internal-only/no modern upgrade, unkeyed BLAKE3 non-authenticity, operator-trusted temp parent/crash residue, and shared-primitive reexecution remain explicit report limitations.
