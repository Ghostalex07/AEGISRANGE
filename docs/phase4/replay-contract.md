# Phase 4 — Replay Contract

**Status:** implemented in Phase 4 (canonical manifest, exact-byte replay, manifest-last publication, independent verify-replay); see [p4-8-report.md](p4-8-report.md). Normative contract remains in force.

## 1. Terminology and semantics

Phase 4 fixes four terms; they must not be conflated:

1. **Reconstruction** — recovery of the original physical byte stream from stored evidence (`records` payload bytes + framing/terminator bytes + `empty_lines`), with no semantic JSON parsing or transformation.
2. **Phase 4 replay (exact-byte replay)** — a deterministic, ordered traversal of the original stored records with **semantic revalidation** through existing `interpret_payload` (UTF-8/JSON/duplicate-key/depth/schema), producing the **exact original byte stream** and a provenance manifest. It does not execute detection rules, transformations, fault injection or any external pipeline. CLI description: “Deterministically replay validated records as the exact original byte stream; does not execute detection rules.”
3. **Future semantic replay** — execution of reconstructed or parsed events through a processing pipeline or detection engine; out of scope (Phases 5–7).
4. **Future transformed replay** — replay after controlled event modification or fault injection; out of scope (Phase 5+).

No generic replay engine/plugin framework is introduced in Phase 4; `ReplaySource` is a small synchronous record iterator for the current CLI and future wrappers.

## 2. Determinism definition (measurable)

For a fixed SQLite read snapshot, `ingestion_id`, and `replay_contract`, Phase 4 replay must produce identical output across repeated runs, process restarts, hosts, locales/timezones, working directories and output paths:

- identical emitted byte sequence and length;
- identical order (`payload_start` numeric ascending; sequential `record_index`/`line_number`);
- identical `input_evidence_hash`, `output_stream_hash`, counts and manifest canonical bytes/hashes/`replay_id`;
- manifest contains no timestamps, random values, absolute paths, host/user names, PID, tool build version or locale formatting;
- output/manifest target paths are presentation only, never semantic inputs;
- no user-configurable replay transformations/options exist in `aegis.replay.v1`; only the versioned contract and fixed exact-byte mode.

`source_identity_status` terminology from the initial draft is refined to `verification_level` (see §4) to state evidence trust explicitly.

## 3. Versioned contracts and domains (confirmed against source)

Existing Phase 3 hash domains/contracts in `src/hashing.rs` are unchanged:

- domains: `"aegis.raw.payload.v1\0"`, `"aegis.raw.evidence.v1\0"`, `"aegis.raw.prefix.v1\0"`, `"aegis.raw.source.v1\0"`, `"aegis.config.v1\0"`, `"aegis.ingestion.v1\0"`;
- constants: `HASH_CONTRACT="aegis.raw.v1"`, `STORE_SCHEMA_VERSION="aegis.store/v1"`, `SOURCE_CONTRACT="aegis.source.v1"`.

New Phase 4 identifiers/domains (implemented in P4-4; see [p4-8-report.md](p4-8-report.md)):

| Name | Value/encoding | Purpose |
|---|---|---|
| `REPLAY_CONTRACT` | `"aegis.replay.v1"` | Exact-byte replay semantics version/string |
| `MANIFEST_CONTRACT` | `"aegis.replay.manifest.v1"` | Manifest schema/field-set version string |
| `replay_config_fingerprint` | `blake3:<hex>` of `"aegis.replay.config.v1\0" \|\| lenprefixed("aegis.replay.v1") \|\| lenprefixed("exact_bytes")` | Binds replay semantics/config; included in body |
| manifest body hash domain | `"aegis.replay.manifest-hash.v1\0"` | Dedicated BLAKE3 domain over canonical manifest body bytes; kept distinct from the schema-version string to avoid domain/version confusion |
| `manifest_hash` | `blake3:<hex>` of `"aegis.replay.manifest-hash.v1\0" \|\| canonical_body_bytes` | Binds canonical manifest body; excludes `manifest_hash`/`replay_id` (no recursion) |
| `replay_id` | `"rep_"` + first 32 lowercase hex chars of `BLAKE3("aegis.replay.id.v1\0" \|\| lenprefixed(manifest_hash_string))` | Deterministic 128-bit opaque identifier derived from `manifest_hash`; not a signature/security boundary |
| `input_evidence_hash` | `blake3:<hex>` of existing source domain `"aegis.raw.source.v1\0" \|\| reconstructed input bytes` | Binds input bytes replayed; compared to stored `full_source_hash` when modern verified |
| `output_stream_hash` | `blake3:<hex>` of existing source domain `"aegis.raw.source.v1\0" \|\| emitted bytes` | Binds emitted replay stream; exact-byte mode requires equality with `input_evidence_hash` |

`lenprefixed(x) = u64be(len(x)) || x`. No change to existing stored evidence hash contracts or domains. Derivation is acyclic:

1. Build manifest **body** (all fields except `replay_id`, `manifest_hash`) from validated evidence/replay results.
2. Serialize body canonically (§4) → `canonical_body_bytes`.
3. `manifest_hash = BLAKE3(manifest-hash domain || canonical_body_bytes)`.
4. `replay_id = rep_ + first 128 bits of BLAKE3(replay-id domain || lenprefixed(manifest_hash_string))`.
5. Serialize full manifest (body + `manifest_hash` + `replay_id`) canonically for file output. Neither `manifest_hash` nor `replay_id` is included in the body hash; full-document canonical bytes do include them sorted with all keys.

`manifest_hash` is the canonical-body binding; `replay_id` is a deterministic opaque lookup/truncated identifier derived from it; `input_evidence_hash`/`output_stream_hash` bind bytes and use existing `aegis.raw.source.v1` domain; `replay_config_fingerprint` binds replay contract/config semantics. None is a signature or proof against a full database writer (AUDIT3-009).

## 4. Canonical manifest serialization (normative)

**Canonical JSON** is a deterministic UTF-8 byte encoding (JSON grammar RFC 8259) with these exact rules:

- **Encoding:** UTF-8 only; BOM prohibited; invalid UTF-8 rejected; no trailing newline and no leading/trailing whitespace; final file bytes equal the canonical full-manifest bytes exactly.
- **Whitespace:** none between tokens (`{"a":1,"b":2}` style); no pretty-printing in canonical form.
- **Objects/fields:** v1 body and full manifest have a fixed complete field set; all required fields always present; absent optional semantics are represented by explicit JSON `null` (`source_contract`, `full_source_hash`), never by omission; unknown fields rejected. Object members are serialized in deterministic lexicographic order of field names by UTF-8 byte sequence (all v1 names are ASCII). No duplicate keys (parser rejects duplicates at any depth).
- **Arrays:** none in manifest v1; if a future version defines arrays, canonical rules require schema-defined order and no reordering unless explicitly semantic; canonical serializer preserves array order.
- **Strings:** double-quoted; escape only `"` (`\"`), `\` (`\\`), and control characters U+0000–U+001F using short escapes `\b`, `\f`, `\n`, `\r`, `\t` where applicable, otherwise `\u00xx` with lowercase hex; non-ASCII Unicode characters emitted directly as UTF-8 (not `\u` escaped); `/` not escaped; no escape of U+2028/U+2029 required. Parser/validator accepts only canonicalizable Unicode scalars and producer emits the rules above.
- **Numbers:** only unsigned 64-bit integers (`u64`) in manifest v1, decimal with no leading zero (except `0`), no `+`, no exponent, no fraction, no negative values; floating-point values are prohibited and rejected by strict validation. Booleans/null (where allowed) lowercase; v1 has no booleans.
- **Resource bound (hardening):** serialized manifest input is capped at 65,536 bytes (`MAX_MANIFEST_BYTES`); the parser and `verify-replay` reject larger inputs with `REPLAY_MANIFEST_INVALID` (24) before parsing or full allocation. Manifest and verification output paths must be regular files; non-regular paths (directories, FIFOs, devices) are rejected read-only with I/O exit 3.
- **Nulls:** explicit `null` for `source_contract`/`full_source_hash` only in `legacy_migrated_internal_only` cases; modern verified requires non-null values; other fields never null.
- **Canonical body vs full manifest:** body excludes only `manifest_hash` and `replay_id`; full manifest includes all body fields plus those two, sorted lexicographically. Example structural canonical body (hash values shown as placeholders, not hash vectors):

```json
{"byte_count":53,"empty_line_count":1,"full_source_hash":"<blake3:...>","ingestion_id":"<ing_...>","ingestion_state":"complete","input_evidence_hash":"<blake3:...>","manifest_contract":"aegis.replay.manifest.v1","output_stream_hash":"<blake3:...>","record_count":3,"replay_config_fingerprint":"<blake3:...>","replay_contract":"aegis.replay.v1","source_contract":"aegis.source.v1","status":"complete","verification_level":"modern_source_verified"}
```

Full manifest canonical bytes add `"manifest_hash":"<blake3:...>"` and `"replay_id":"rep_<32hex>"` in lexicographic key order. Exact hash values/vectors must be generated during P4 implementation and pinned as golden tests; no invented vectors appear in this design.

## 5. Manifest fields (v1)

| Field | Type | Why necessary / derivation |
|---|---|---|
| `manifest_contract` | string | Manifest schema/version for compatibility; constant |
| `replay_contract` | string | Replay semantics version; constant |
| `ingestion_id` | `ing_[0-9a-f]{32}` | Associates replay with original ingestion; validated against store |
| `ingestion_state` | `"complete"` or `"in_progress_at_eof"` | Distinguishes genuine completion from accepted EOF-covering recoverable state; derived from stored state + evidence/EOF predicate |
| `verification_level` | `"modern_source_verified"` or `"legacy_migrated_internal_only"` | Preserves evidence classification/trust level; never upgraded by replay/verification |
| `source_contract` | string or null | `"aegis.source.v1"` only when modern source identity verified; null for legacy |
| `full_source_hash` | `blake3:<hex>` or null | Stored modern source identity when verified; null legacy (no claim) |
| `replay_config_fingerprint` | `blake3:<hex>` | Binds replay contract/config semantics |
| `input_evidence_hash` | `blake3:<hex>` | Reconstructed input bytes hash (source domain); compared to full source hash when verified |
| `output_stream_hash` | `blake3:<hex>` | Emitted bytes hash (source domain); exact-byte replay must equal input hash |
| `byte_count` | u64 | Input/output byte length; equals `initial_source_size` for accepted full evidence |
| `record_count` | u64 | Non-empty records replayed; recomputed |
| `empty_line_count` | u64 | Empty lines replayed; recomputed |
| `status` | `"complete"` | Present in successful manifest only; failure produces no manifest |
| `manifest_hash` | `blake3:<hex>` | Canonical-body hash per §3–4; excluded from body |
| `replay_id` | `rep_[0-9a-f]{32}` | Deterministic ID derived from manifest_hash; excluded from body |

No timestamp, host/user, PID, paths, tool build version or random fields.

## 6. Compatibility and validation layers

- **Semantic validation (`verify-replay`):** parse UTF-8 JSON (no BOM; reject invalid UTF-8/JSON/duplicate keys/unknown fields/missing required/wrong types/non-canonical values such as floats or bad number forms); check contracts; check `manifest_hash` against canonicalized body; check `replay_id` against manifest_hash; recompute all fields from the store and compare. Field ordering and insignificant whitespace in the supplied manifest file do **not** change semantic validity because canonical body bytes/hashes are recomputed from parsed values; an equivalent pretty-printed/reordered JSON manifest with the same semantic values and hashes validates semantically. Producer always emits canonical bytes.
- **Canonical-byte validation (optional stricter check/golden tests):** verifies the file's raw bytes equal the canonical full document bytes byte-for-byte. Failure here indicates non-canonical formatting, not a value/hash error unless parser/hash checks fail; `verify-replay` is semantic by default and reports canonical formatting as informational/diagnostic only (or a future flag may require it; not needed in Phase 4 default).
- **Missing/unknown/unsupported:** missing required field or unknown field in `aegis.replay.manifest.v1` → `REPLAY_MANIFEST_INVALID` (24); unsupported `manifest_contract`/`replay_contract` → 24 (future software may explicitly support newer versions; v1 manifests remain under v1 rules; no silent reinterpretation).
- **Future version fields:** adding/removing/reinterpreting fields requires a new `manifest_contract`/`replay_contract` version and explicit version dispatch; unknown fields in v1 are rejected, not ignored.
- **Hash tampering:** malformed `manifest_hash`/`replay_id` syntax → 24; structurally valid but wrong `manifest_hash`/`replay_id`/fields/output → 25 `REPLAY_VERIFICATION_FAILED` with issue.

## 7. Eligibility and verification levels

| Evidence category | Reconstruct | Replay + manifest | Manifest/verify-replay rules |
|---|---|---|---|
| Modern complete, valid source identity/full hash/frames | Yes | Yes (`modern_source_verified`, `ingestion_state=complete`) | Manifest verified; must stay modern; mismatch is 25 |
| Modern `in_progress` at EOF, full source hash/evidence verified | Yes | Yes (`modern_source_verified`, `in_progress_at_eof`) | Same; state must match |
| Migrated legacy complete, internal evidence/checkpoint valid | Yes | Yes (`legacy_migrated_internal_only`, `source_contract=null`, `full_source_hash=null`) | Must remain legacy; never upgrade to modern |
| Legacy partial/in-progress or failed, any failed ingestion | No (23) | No (23), no manifest | Not eligible |
| Genuinely incomplete modern `in_progress` | No (23) | No (23) | Not eligible |
| Corrupted/inconsistent modern or legacy evidence (bad hash/framing/offsets/checkpoint/missing metadata/orphans/unsupported contract) | No (13/14/15) | No (13/14/15), no manifest | Not eligible |
| Unmigrated legacy store | No (21) | No (21), no writes | Existing explicit `store migrate` required |

If `verify-replay` sees a manifest claiming `modern_source_verified` while store evidence is legacy (or vice versa), reject 25 `VERIFICATION_LEVEL_MISMATCH`; never silently upgrade legacy evidence.

## 8. Failure states and exit codes

Existing codes 0, 2–21 unchanged. Additive Phase 4 codes:

- 22 `INGESTION_NOT_FOUND`; 23 `INGESTION_NOT_COMPLETE`; 24 `REPLAY_MANIFEST_INVALID`; 25 `REPLAY_VERIFICATION_FAILED`; **26 `REPLAY_PUBLICATION_INCOMPLETE`** (manifest-last commit failure: output published but manifest not published, or stdout+manifest output failed before manifest write; see publication protocol in `architecture.md` §8 and `security-review.md`).
- Output path exists/symlink/same physical file/store/source/path collision/IO errors → existing exit 3 (with clear stderr code); no target overwrite.

`verify-replay`: first mismatch order deterministic: manifest parse/schema (24) → contracts/version → manifest_hash/replay_id (25) → ingestion existence/eligibility → frame/evidence invariants (first bad frame by `payload_start`) → checkpoint/counts/prefix → source identity/verification_level/full hash → derived manifest fields → output file bytes (first differing offset/0-based, lengths/hash) if supplied. Without `--output`, verifies manifest consistency with store replay; it does not prove an arbitrary external file.

## 9. Atomic publication protocol (summary; details in architecture/security)

Ordinary filesystems do not provide a portable atomic transaction across two files. Phase 4 uses **Option A — manifest-last commit marker** when both `--output` and `--manifest` are requested:

1. Require both target paths absent/distinct and not symlinks/store/source collisions; create both temp siblings exclusively via `OpenOptions::create_new` (`O_CREAT|O_EXCL`; no explicit `O_NOFOLLOW`, new leaf cannot be pre-existing symlink); write/verify complete output temp and canonical manifest temp; sync files.
2. Publish output temp with no-replace rename. Then publish manifest temp with no-replace rename. Manifest existence indicates a committed replay. If manifest publication fails after output publication, attempt to remove the just-published output (tailored to our no-overwrite creation) and report distinct `REPLAY_PUBLICATION_INCOMPLETE` (exit 26); if cleanup fails, report the uncommitted output path explicitly. A process killed between renames leaves output without manifest; that output is identifiable as uncommitted (missing manifest) and must not be treated as complete provenance.
3. **stdout:** pre-verify all evidence before first byte; emit bytes with bounded buffer; only after stdout write/flush completes without error write/publish manifest. BrokenPipe/partial stdout cannot be rolled back: no manifest is produced; without `--manifest` existing BrokenPipe policy applies; with `--manifest`, report `REPLAY_PUBLICATION_INCOMPLETE` (26) for failed/closed stdout before manifest, or I/O 3 for non-pipe write error.
4. **Manifest-only without output is not supported:** `store replay` always emits replay bytes (stdout or `--output`); `--manifest` is a sidecar/commit marker. `verify-replay` only reads/verifies a manifest; it never creates one.
5. **Output-only:** single temp file + sync + no-replace publish; atomic single-file publication.

No claim of true two-file atomicity is made; the manifest is the commit marker and exit 26/cleanup behavior is explicit. Full protocol/failure matrix is in `architecture.md` and `security-review.md`.

## 10. Atomic replay / no resume

Replay is **atomic/non-resumable**: no progress persisted in SQLite; no replay state tables; interruption requires rerun from scratch; re-run is deterministic with same `replay_id`/hashes. Existing output/manifest paths must not exist; no `--force`/overwrite. No schema migration in Phase 4; existing explicit legacy migration remains untouched. Future persisted replay history requires a new explicit ADR+migration.

## 11. Version compatibility

Changing framing interpretation, order, validation boundary, manifest fields, canonical JSON rules, hash encodings, replay config semantics or publication protocol semantics requires a new replay/manifest contract version and explicit version dispatch; existing `aegis.raw.*` evidence domains are never reinterpreted. v1 manifests remain under v1 rules; legacy evidence stays `legacy_migrated_internal_only` across versions.
