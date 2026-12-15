# Phase 4 — Test Plan Matrix (Phase 4.1 Refinement)

**Status:** implemented and passing after Phase 4.1 hardening (local `cargo test --locked`: 243 tests total, preserving all 170 pre-Phase-4 tests). Phase 4 tests live in `tests/reconstruct_api.rs`, `tests/replay_api.rs`, `tests/replay_manifest.rs`, `tests/cli_reconstruct.rs`, `tests/cli_replay.rs`, `tests/cli_verify_replay.rs`, `tests/phase4_hardening.rs`, `tests/phase4_1_integrity.rs`, `tests/phase4_1_hardening.rs`, module unit tests in `src/reconstruct.rs`, `src/replay_manifest.rs`, `src/replay.rs`, and publication failure-injection unit tests in `src/publication.rs`. P0/P1 matrix items covering reconstruction/framing, canonical golden vectors, semantic/verify-replay mismatches, snapshot concurrency, publication failure injection/cleanup/crash-between-renames, stdout/broken-pipe policy, read-only nonmutation, malformed/huge manifest, bounded input, non-regular paths, orphan/metadata validation, strict schema structure and resource/path safety are covered; actual benchmark environment/results are in [p4-8-report.md](p4-8-report.md), and reproducible benchmark results are in [p4-1-3-report.md](p4-1-3-report.md)/`benchmark-results.json`. Original priority labels are preserved below.

## 1. Reconstruction (unit/API)

| ID | Scenario | Expected | Contract | Priority |
|---|---|---|---|---|
| P4-REC-001/002/003 | LF/CRLF/NONE records | Exact payload+terminator bytes; NONE only final; byte length exact | reconstruction §1–3 | P0 |
| P4-REC-004/005/006 | Empty lines/trailing empty/empty file/repeated payloads | Exact bytes, line/empty counts, no dedup; empty file 0 bytes valid | reconstruction §1–3 | P0 |
| P4-REC-007 | Unicode/escapes/spaces/numbers mixed framing | No JSON reserialization; byte-exact | reconstruction §1–2 | P0 |
| P4-REC-008..013 | NONE before another frame; gaps/overlaps/duplicates; wrong lengths/offsets/terminators; non-sequential line/record index; payload/record hash mismatch; checkpoint/count mismatch | Reject before successful output; exact issue/first frame | reconstruction §3–4 | P0 |
| P4-REC-014 | Modern full source hash mismatch | Reject corrupt 13 | reconstruction §3, §5 | P0 |
| P4-REC-015 | Modern `in_progress_at_eof` valid | Allowed, state flag; exact bytes/full hash | reconstruction §5 | P0 |
| P4-REC-016 | Genuinely partial modern `in_progress` / failed | Reject 23, no output | reconstruction §5 | P0 |
| P4-REC-017 | Migrated legacy complete valid | Allowed `legacy_migrated_internal_only`, null source fields; internal checks only | reconstruction §5–6 | P0 |
| P4-REC-018 | Legacy in-progress/failed/unmigrated | 23/21; no writes/output | reconstruction §5 | P0 |
| P4-REC-019/020 | Unknown ingestion ID/prefix; invalid empty terminator | 22 / framing rejection | reconstruction §7 | P0 |
| P4-REC-021 | Corrupted/inconsistent legacy complete evidence (bad hash/frame/checkpoint) | Reject 13/14/15; not treated as valid due migration | reconstruction §5 | P0 |
| P4-REC-022 | Read-only snapshot concurrent writer during reconstruction | Stable snapshot; consistent output/rejection | architecture §4 | P1 |

## 2. Canonical manifest serialization and hashing

| ID | Scenario | Expected | Contract | Priority |
|---|---|---|---|---|
| P4-CAN-001 | Fixed logical manifest → canonical JSON bytes | Exact canonical byte golden vector (UTF-8/no BOM/no whitespace/lexicographic keys/no trailing newline); vectors generated and pinned during P4 implementation, not invented in design | replay §4–5 | P0 |
| P4-CAN-002 | Same logical manifest built in different field insertion orders | Identical canonical bytes, manifest_hash, replay_id | replay §3–5 | P0 |
| P4-CAN-003 | Pretty-printed/reordered equivalent JSON input to verify-replay | Semantic validation recomputes canonical body and accepts if values/hashes match; optional canonical-byte check reports formatting only | replay §4, §6 | P0 |
| P4-CAN-004 | Unicode strings (non-ASCII direct UTF-8), control chars/quotes/backslashes | Minimal escapes per rules; non-ASCII direct; stable bytes/hash | replay §4 | P0 |
| P4-CAN-005 | u64 boundaries (0, 2^63, u64::MAX); floats/negative/leading zeros/exponents | Integers canonical accepted; prohibited numeric forms rejected 24 | replay §4, §6 | P0 |
| P4-CAN-006 | BOM, invalid UTF-8, duplicate keys, malformed JSON | Reject `REPLAY_MANIFEST_INVALID` 24 | replay §4, §6 | P0 |
| P4-CAN-007 | Missing required field / unknown field / unsupported manifest or replay contract | Reject 24; no silent reinterpretation | replay §6 | P0 |
| P4-CAN-008 | Future manifest version with new fields | v1 rejects unknown/unsupported; explicit version dispatch required for v2 | replay §6 | P1 |
| P4-CAN-009 | Manifest hash derivation order/recursion | Body excludes manifest_hash/replay_id; manifest_hash over canonical body; replay_id from manifest_hash; no circularity; golden stable replay_id | replay §3–4 | P0 |
| P4-CAN-010 | Tampered manifest_hash/replay_id/body field | Structurally valid + wrong hash/id → 25; malformed hash/id format → 24; no repair | replay §6 | P0 |
| P4-CAN-011 | Legacy manifest fields null/verification level | `legacy_migrated_internal_only`, null `source_contract`/`full_source_hash` canonical; verify rejects upgrade to modern 25 | replay §5, §7 | P0 |
| P4-CAN-012 | Manifest field swap between modern/legacy/in_progress/complete | Reject 25 `VERIFICATION_LEVEL_MISMATCH`/field mismatch | replay §7–8 | P0 |

## 3. Exact-byte replay and verification

| ID | Scenario | Expected | Priority |
|---|---|---|---|
| P4-RPL-001 | Replay complete mixed-framing dataset | Exact bytes == reconstruction; input/output hashes match full source hash | P0 |
| P4-RPL-002 | Repeated runs/restarts/locale/TZ/CWD paths | Same bytes, canonical manifest bytes, hashes, replay_id | P0 |
| P4-RPL-003 | Semantic revalidation AEGIS envelope/plain JSON; invalid record path | Valid accepted; invalid rejected before output/manifest | P0 |
| P4-RPL-004 | Modern/EOF-in-progress/legacy complete eligibility | Correct verification_level/ingestion_state/source fields; no upgrade | P0 |
| P4-RPL-005 | Incomplete/failed/legacy partial/unmigrated | No output/manifest; 23/21; state untouched | P0 |
| P4-RPL-006 | Verify-replay valid manifest (with/without output) | Exit 0; structured verified status | P0 |
| P4-RPL-007 | Verify-replay output altered byte k/truncated/extended | Exit 25; first differing 0-based offset/length/hash reported | P0 |
| P4-RPL-008 | Verify-replay never mutates store/manifest/output | Read-only/no writes; file hashes unchanged | P0 |
| P4-RPL-009 | Legacy manifest vs modern store and vice versa | Exit 25; never silently upgrade | P0 |
| P4-RPL-010 | Concurrent SQLite writer during replay snapshot | Consistent snapshot output; no mixed rows | P1 |

## 4. Publication protocol and filesystem safety

| ID | Scenario | Expected | Priority |
|---|---|---|---|
| P4-PUB-001 | Output-only success | Temp sibling exclusive create-new (`O_CREAT|O_EXCL`; no explicit `O_NOFOLLOW`, new leaf cannot be pre-existing symlink); sync; no-replace publish; target exact; no temp residue | P0 |
| P4-PUB-002 | Output+manifest success | Both temps built/verified/synced before publish; output then manifest; manifest commit marker; exact canonical manifest | P0 |
| P4-PUB-003 | Existing output file / existing manifest file | Refuse exit 3; existing files unchanged | P0 |
| P4-PUB-004 | Output/manifest same path or physical collision | Refuse before writes; exit 3 | P0 |
| P4-PUB-005 | Output or manifest destination symlink/directory | Refuse; no following/overwriting; exit 3 | P0 |
| P4-PUB-006 | Output/manifest target equals store path or source dataset | Refuse; store/source unchanged | P0 |
| P4-PUB-007 | Output temp write failure/disk full simulated | Nonzero exit; no target publish/manifest; temp cleanup best-effort | P0 |
| P4-PUB-008 | Manifest temp write/verify failure before publish | Neither target published; temps cleaned; no manifest | P0 |
| P4-PUB-009 | Manifest publish failure after output publish | Exit 26 `REPLAY_PUBLICATION_INCOMPLETE`; manifest absent; output removal attempted; if removal fails explicit uncommitted output path reported | P0 |
| P4-PUB-010 | Simulated process kill/interruption between output and manifest renames | Manifest absent; output identifiable as uncommitted; no false complete manifest; rerun from scratch new paths possible | P1 |
| P4-PUB-011 | Temp creation interruption/collision/cleanup failure | No partial final target; reported cleanup limitation; best-effort temp removal | P1 |
| P4-PUB-012 | Same-filesystem sibling temp/rename | Temp created in target parent so rename same filesystem; no cross-device promotion path | P0 |
| P4-PUB-013 | stdout-only reconstruct/replay broken pipe | Existing policy exit 0; no panic; no manifest | P1 |
| P4-PUB-014 | stdout+manifest full success | stdout bytes exact; manifest published only after full write/flush | P0 |
| P4-PUB-015 | stdout+manifest broken pipe/write failure | No manifest; exit 26 (with manifest requested) or 3 for non-pipe IO; stdout not rollback-claimed | P0 |
| P4-PUB-016 | Manifest-only mode attempt | Not supported/usage error; verify-replay never creates manifest | P1 |

## 5. CLI, corruption, limits, benchmarks

| ID | Scenario | Expected | Priority |
|---|---|---|---|
| P4-CLI-001..008 | Commands/help/descriptions/exit codes 0/2/3/13/14/15/21/22/23/24/25/26, text/JSON verify reports, existing 170 tests unchanged | Stable deterministic outputs; raw bytes isolated from stdout status; no regression | P0 |
| P4-DB-001..010 | Missing/duplicate/reordered records/empty lines, payload/terminator/offset/source/checkpoint tamper, orphan rows, legacy states, read-only store, malformed huge manifest | Reject/invariants; no repair; bounded memory; no panic | P0/P1 |
| P4-PERF-001.. | Empty/1/1000/100k records, max record, CRLF-heavy, legacy | Exact outputs/hashes; workflow RSS bounded by largest record+buffers; linear time; record environment/numbers only after implementation | P1 |

## 6. Acceptance and regression

- All Phase 4 P0 tests must pass before CLI release; P1 before phase completion; benchmarks reported with environment/commands, no invented numbers.
- Existing 170 tests remain green; no SQLite schema/migration changes; no changes to existing Phase 3 hash contracts; no implementation until design approval.
- Tests generated for canonical golden bytes/hashes must be produced by the P4 serializer implementation, reviewed and pinned; design values are placeholders only.
