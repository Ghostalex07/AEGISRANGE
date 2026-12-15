# Phase 4 — Reconstruction Contract

**Status:** implemented in Phase 4 (exact reconstruction, snapshot/frame validation, verification levels); see [p4-8-report.md](p4-8-report.md). Byte semantics remain exact and normative.

## 1. Definition of exact reconstruction

For one ingestion, **exact reconstruction** is the deterministic byte string formed by concatenating, in strictly increasing `payload_start` order, every persisted non-empty record payload followed immediately by its recorded terminator bytes, and every persisted empty-line row's terminator bytes:

```text
output = frame[0].bytes || frame[1].bytes || ... || frame[k-1].bytes
```

where a frame is one of:

| Persisted frame | Emitted bytes |
|---|---|
| `records` row with payload `P` and terminator `LF` | `P` followed by `0x0A` |
| `records` row with payload `P` and terminator `CRLF` | `P` followed by `0x0D 0x0A` |
| `records` row with payload `P` and terminator `NONE` | `P` only |
| `empty_lines` row with terminator `LF` | `0x0A` only |
| `empty_lines` row with terminator `CRLF` | `0x0D 0x0A` only |

No JSON parsing, reserialization, normalization, whitespace/escaping/Unicode rewriting, newline conversion or sorting by semantic values is allowed. Payload bytes are copied verbatim from `records.payload` (`BLOB`), including invalid UTF-8 if present in stored evidence (though replay additionally requires valid records); terminators are reconstructed from the stored `terminator` metadata, not guessed from payload content.

## 2. Canonical examples

Example A — mixed framing:

```text
Stored frames:
record_index=0 line=1 payload=b'{"a":1}'       terminator=CRLF payload_start=0 next_offset=9
empty_line       line=2 payload_start=9         terminator=LF   next_offset=10
record_index=1 line=3 payload=b'{ "b": 2 }'     terminator=LF   payload_start=10 next_offset=21
record_index=2 line=4 payload=b'{"c":3}'        terminator=NONE payload_start=21 next_offset=28

Reconstruction: b'{"a":1}\r\n\n{ "b": 2 }\n{"c":3}'
Length: 28 bytes
```

Example B — empty file: zero records and zero empty lines → `b""` (0 bytes); valid only if ingestion is complete and source identity/length is 0 (modern) or checkpoint is complete (legacy).

Example C — repeated payloads and trailing empty lines: two identical payloads with different offsets both emit their exact bytes; a trailing empty LF line emits `0x0A`; no deduplication or trimming occurs.

## 3. Frame ordering and invariants

Before any successful emission, reconstruction independently verifies:

1. Ingestion exists for exact `ingestion_id`; requested ID is matched exactly (no prefix/substring matching).
2. Storage schema is current/migrated (`aegis.store/v1` with source identity tables); legacy stores require explicit `store migrate` (existing exit 21) before reconstruction.
3. Frame sequence, merging `records` and `empty_lines` sorted by numeric `payload_start`:
   - first `payload_start == 0`;
   - each frame's `payload_start == previous_next_offset` (no gaps, overlaps or duplicate offsets);
   - `payload_len > 0` for records; payload BLOB length equals `payload_len`;
   - `payload_end = payload_start + payload_len`;
   - terminator ∈ {LF,CRLF,NONE} and `terminator_len` matches 1/2/0;
   - `next_offset = payload_end + terminator_len` for records; for empty lines `payload_len = 0`, terminator ∈ {LF,CRLF}, `next_offset = payload_start + terminator_len`;
   - `line_number` is sequential physical line numbers starting at 1, including empty lines;
   - `record_index` for records is sequential starting at 0, excluding empty lines;
   - **`NONE` terminator may appear only on the final frame**; a record with `NONE` followed by another frame is invalid (impossible for the JSONL reader and rejected as metadata inconsistency).
4. Counts and final offset agree with checkpoint/ingestion:
   - record count = number of `records` rows; empty-line count = number of `empty_lines` rows;
   - final `next_offset` = checkpoint `next_offset` and reconstructed byte count;
   - checkpoint `last_record_hash` equals hash of final record (or NULL if no records);
   - checkpoint `config_fingerprint`/contracts/prefix hash are coherent (reusing `store verify` logic).
5. Every stored record hash is checked against independently recomputed bytes:
   - `payload_hash = BLAKE3("aegis.raw.payload.v1\0" || payload)` equals stored `payload_hash`;
   - `record_hash = BLAKE3("aegis.raw.evidence.v1\0" || u64be(payload_len) || payload || terminator_code)` equals stored `record_hash`, with codes NONE=0, LF=1, CRLF=2.
6. Streaming prefix hash over emitted bytes equals checkpoint `prefix_hash` (`aegis.raw.prefix.v1`).
7. Streaming source-domain hash over emitted bytes (`aegis.raw.source.v1`) equals `source_identities.full_source_hash` when a modern source identity is present.
8. Output byte length equals `initial_source_size` for complete/EOF-covering accepted ingestions.

Violation of any invariant produces an explicit error and **no successful reconstruction**. No repair, rewrite, truncation or skipped frame is allowed. If a violation is discovered during the emission pass after output started (e.g., concurrent database tampering), the operation exits non-zero, removes its temporary output file if applicable, and never writes a success manifest; the first discovered issue determines the reported error/offset.

## 4. Missing/duplicate/reordered/altered data: detection point

| Corruption | First detection point |
|---|---|
| Missing record/empty line | offset gap or count/checkpoint mismatch in frame scan |
| Duplicate record/empty line | duplicate `payload_start`/line/index or count mismatch |
| Reordered frames | out-of-order `payload_start`/line/record index |
| Altered payload byte | recomputed `payload_hash` mismatch at that record |
| Altered terminator | recomputed `record_hash` and/or `next_offset`/prefix mismatch |
| Missing empty line | offset/line gap and empty-line count mismatch |
| Extra bytes/frame | offset/count/checkpoint or prefix/source hash mismatch |
| Wrong stored offset/length | frame invariant check before hash |
| Wrong source identity | `source_identities` hash/contract/size check and source-domain hash mismatch |
| Wrong record count/checkpoint | count and checkpoint validation |

All checks operate on recomputed bytes and framing, not solely on stored hash columns.

## 5. Verification levels and eligibility matrix

Phase 4 distinguishes four verification levels:

| Level | Meaning | Reconstruct | Replay + manifest | Verify-replay |
|---|---|---|---|---|
| **modern_source_verified** | Current schema; valid `source_identities` row (`aegis.source.v1`), size/contract, and recomputed full-source hash matches stored `full_source_hash`; frames/checkpoint valid; no invalid records | Yes (complete, or modern `in_progress_at_eof`) | Yes; manifest `verification_level="modern_source_verified"`, `source_contract="aegis.source.v1"`, `full_source_hash` non-null | Yes; must remain modern; manifest/source hash mismatch or attempted legacy-to-modern upgrade → 25 |
| **legacy_migrated_internal_only** | Explicitly migrated legacy store; no modern `source_identities` row/full source hash; internal evidence/frame hashes, checkpoint prefix hash, offsets/counts/complete state verified | Yes only for complete legacy evidence; `ingestion_state="complete"` | Yes; manifest `verification_level="legacy_migrated_internal_only"`, `source_contract=null`, `full_source_hash=null` | Yes; must remain legacy; never upgraded to modern source proof |
| **ineligible/incomplete** | Modern genuinely partial `in_progress`, any `failed` ingestion, legacy `in_progress`/partial/failed | No → `INGESTION_NOT_COMPLETE` (23), no output | No (23), no manifest | Not eligible (manifest for such ingestion rejected 25) |
| **invalid/inconsistent** | Corrupted hashes/framing/offsets/terminators/counts, missing required metadata, checkpoint inconsistency, orphan rows/unsupported contracts, legacy/migration structural corruption | No → 13/14/15/21, no output | No, no manifest | Not eligible; reject 13/14/15/21/25 as appropriate |

Explicit examples:

1. **Modern complete ingestion:** modern_source_verified; reconstruct/replay/manifest/verify all allowed; output byte count == `initial_source_size`, source hash == stored `full_source_hash`.
2. **Modern `in_progress_at_eof`:** persisted frames cover `initial_source_size`, full source hash verified, no invalid records; modern_source_verified with `ingestion_state="in_progress_at_eof"`; allowed; not mislabeled complete.
3. **Migrated legacy complete ingestion:** legacy_migrated_internal_only; reconstruct/replay/manifest allowed with null source contract/full hash; manifest must preserve legacy classification; no modern authenticity claim.
4. **Legacy partial ingestion:** ineligible; reject 23; no output/manifest; legacy `in_progress` also remains non-resumable.
5. **Corrupted modern evidence:** invalid/inconsistent; reject (e.g., payload/record hash mismatch 13, metadata 14, checkpoint 15); no output/manifest/repair.
6. **Inconsistent legacy evidence:** invalid/inconsistent; reject internal hash/frame/checkpoint checks even though legacy; migration alone does not make it eligible or modern.

Legacy partial/failed/unmigrated stores: unmigrated → `STORE_MIGRATION_REQUIRED` (21), no writes; migrated legacy partial/failed → 23. Reconstruction never accesses original dataset path; stored evidence only.

**Security language:** reconstruction correctness means output bytes match stored frame bytes per framing contract; evidence consistency means hashes/offsets/counts/checkpoint invariants hold; source identity verification means modern `full_source_hash` matches; cryptographic authenticity is **not** provided (AUDIT3-009); provenance against a malicious SQLite writer that rewrites all hashes/data consistently is **not** provided. Legacy evidence never acquires modern source proof through migration or replay.

## 6. Legacy evidence

After explicit `store migrate`, a legacy complete ingestion has no source identity row and no `full_source_hash`. Reconstruction/replay still verify frame invariants, record hashes, checkpoint prefix hash, counts and length, compute `output_stream_hash` via existing source-domain (`aegis.raw.source.v1`) as a derived hash, and mark manifest/report `verification_level="legacy_migrated_internal_only"`, `source_contract=null`, `full_source_hash=null`; they never claim the reconstructed hash proves original source identity or that pre-Phase-3.2 evidence was never mixed. Legacy `in_progress`/failed remains non-resumable and ineligible.

## 7. Output guarantees and interface

- **stdout (default):** raw reconstructed bytes only; no status text or JSON mixed into stdout. Errors/warnings go to stderr. Existing BrokenPipe policy applies (successful consumer close returns 0 provisions; reconstruction emits no bytes before the pre-verification pass passes).
- **`--output <FILE>`:** writes to a new file only; refuses existing files, symlinks and any path resolving to the same physical file as the store; writes via sibling temporary file created with `OpenOptions::create_new` (`O_CREAT|O_EXCL` on a new hidden leaf; no explicit `O_NOFOLLOW`, though a newly created exclusive leaf cannot already be a symlink), flushes/syncs data, publishes with no-replace rename; on failure removes temporary file and returns non-zero. Existing publication targets are never overwritten or followed; read-only inputs may follow symlinks where applicable. Reconstruct has no manifest, so output publication is a single-file no-replace publish; combined output+manifest manifest-last protocol applies only to `store replay` (architecture §8).
- **Read-only store:** reconstruction does not write SQLite; legacy stores still require explicit migration to current schema before read commands.
- **Exit codes:** success 0; path/IO/output conflict 3; corrupt/inconsistent/checkpoint issues 13/14/15; migration required 21; ingestion not found 22; ingestion not complete 23. (New codes additive; see replay contract.)

## 8. Non-goals

Phase 4 reconstruction does not parse events, replay transforms, execute detection rules, reconstruct `failed`/partial ingestions, repair corruption, authenticate provenance, or expose arbitrary SQL/filters. Those are deferred or explicitly out of scope.
