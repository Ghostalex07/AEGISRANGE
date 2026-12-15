# Phase 5 — Comparison and First-Divergence Model

**Status:** Phase 5.0 design only. Comparison is an observation/reporting capability, not detection diagnosis or a PASS/FAIL verdict on rules.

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
- Memory is bounded: report keeps only first difference + aggregate/per-step counts and bounded first-difference details, never all record diffs. Implementation may stream from multiple read-only snapshot passes/temporary derived spool; peak memory is O(largest record + fixed buffers + bounded step/report metadata). Reports are ephemeral and not manifest inputs.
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
