# Phase 4 — Security Review and Threat Model (Phase 4.1 Refinement)

**Status:** implemented review closure (P4-0..P4-8) and Phase 4.1 audit remediation (P4.1.1–P4.1.4); see [p4-8-report.md](p4-8-report.md), [p4-1-1-report.md](p4-1-1-report.md)/[p4-1-2-report.md](p4-1-2-report.md)/[p4-1-3-report.md](p4-1-3-report.md)/[p4-1-4-report.md](p4-1-4-report.md) and [the Phase 4.1 re-audit](../audits/phase4-1-independent-reaudit.md). The threat model and accepted limitations below are preserved; no external third-party audit is claimed.

## 1. Trust boundaries and verification levels

| Asset | Trust |
|---|---|
| `aegis` source/binary/toolchain | Trusted |
| SQLite store (operator-selected `--store`) | Trusted path; contents may be corrupt/tampered; consistency checks detect inconsistencies, not authenticity |
| Stored hashes/source identity | Integrity metadata; unkeyed BLAKE3 cannot authenticate authorship or resist a writer rewriting all evidence/hashes consistently (AUDIT3-009) |
| Output/manifest paths (`--output`, `--manifest`) | Explicit operator-selected paths; final targets must never be overwritten or followed if symlinks; parent directories treated as operator-trusted (same as `--store`) |
| `verify-replay` manifest/output paths | Untrusted read-only inputs: manifest strict UTF-8/JSON/schema parsing, hard 65,536-byte regular-file bound, independent recomputation; output regular-file streaming compare; read-only opens may follow symlinks; never mutated |
| Legacy migration marker | Unauthenticated compatibility metadata, not a trust anchor |

Evidence verification levels (preserved into manifest as `verification_level`):

- **`modern_source_verified`:** modern `source_identities` row valid (`source_contract="aegis.source.v1"`, size), reconstructed source-domain hash matches stored `full_source_hash`, internal evidence/checkpoint valid; includes `complete` and `in_progress_at_eof`.
- **`legacy_migrated_internal_only`:** explicitly migrated legacy complete evidence with no modern source identity; internal hashes/framing/checkpoint verified, `source_contract=null`/`full_source_hash=null`; never upgraded by replay/verify.
- **invalid/inconsistent/ineligible:** corrupt/missing metadata/framing/offsets/checkpoint/orphans, partial/failed ingestions, legacy partial, unmigrated legacy; rejected before output/manifest (13/14/15/21/23) and never eligible for manifest creation/verification as complete.

Security distinctions: reconstruction correctness = bytes match stored frames; evidence consistency = hashes/offsets/counts/checkpoint invariants; source identity verification = modern full_source_hash matches; cryptographic authenticity = **not provided**; provenance against malicious SQLite writer = **not provided** (AUDIT3-009). No MAC/signature/key management in Phase 4.

## 2. Threat analysis

| Threat | Control / failure behavior | Classification |
|---|---|---|
| Malformed/corrupt evidence (payload/terminator/offsets/order/counts/checkpoint/hashes) | Pre-verification pass recomputes frame invariants, payload/record hashes, prefix/source hashes, counts/checkpoint before output; reject 13/14/15; no repair/manifest | Detected/prevented from success |
| Missing/duplicate/reordered/altered frames or extra bytes | Offset/line/index/terminator checks, counts/checkpoint/source hash/length, first mismatch reported | Detected |
| Tampered source identity or attempted legacy→modern upgrade | Modern source contract/size/full hash recomputed; manifest verification_level recomputed and must match; legacy never upgraded; mismatch 25 | Detected |
| Malicious manifest (BOM, invalid UTF-8, duplicate keys, unknown/missing fields, malformed numbers/floats, bad hash/ID, unsupported version, oversized input) | Strict parser/validator; duplicate/unknown/missing/non-canonical values rejected 24; hard 65,536-byte bound enforced before parsing/full allocation; semantic vs canonical-byte rules defined; canonical body/hash recomputed | Detected/rejected |
| Manifest hash tampering / manifest from another ingestion/store/output | `manifest_hash` over canonical body excluding replay_id; `replay_id` derived from manifest_hash; recompute all fields/levels; mismatch 25; optional output byte compare | Detected |
| Database writer rewrites evidence+hashes+source identity+manifest coherently | No keyed authenticity; AUDIT3-009 | Accepted limitation |
| Writer changes DB between pre-check and emission | One SQLite read transaction snapshot for both passes; recheck hashes while emitting | Mitigated within SQLite snapshot model; malicious kernel/connection out of scope |
| Corrupted/tampered canonical manifest formatting | Producer emits canonical bytes; verify-replay parses semantically and recomputes canonical body/hash; equivalent pretty/reordered JSON accepted only if hashes/IDs recompute correctly; canonical-byte check is stricter optional/golden diagnostic | Mitigated |
| Path traversal/symlink/existing output or manifest target | Explicit operator paths; targets must be absent/distinct/non-symlink; temp sibling created exclusively with `OpenOptions::create_new` (`O_CREAT|O_EXCL` at a new hidden sibling path; no explicit `O_NOFOLLOW` flag is set, and an exclusively created new leaf cannot already be a symlink); no-replace rename; no `--force`; reject unresolved target collisions with the store; never delete existing files | Prevented for overwrite/final symlink; parent dir trust declared |
| Output/manifest same path or collision with store/source | Reject before temp creation/publish; compare canonical parent directory + filename for target collision (covering path aliases) and require absent targets; store collision rejected; existing source dataset target is refused as an existing file | Prevented |
| Output published, manifest publication fails | Manifest-last commit marker: manifest absent means output uncommitted; attempt remove just-published output (created by us via no-replace); if cleanup fails report path; distinct exit 26 `REPLAY_PUBLICATION_INCOMPLETE`; never claim two-file atomicity | Explicit incomplete failure mode |
| Process killed between output and manifest publish | Output without manifest = uncommitted; temp files may remain; rerun from scratch/new paths; no false manifest | Accepted/limitation, identifiable |
| Disk full/filesystem error/injected write failure | Temp file removal best-effort; no target published if before publish; if after output publish, exit 26/cleanup best-effort; non-zero exit; no manifest on failed replay | Mitigated/detected |
| stdout broken pipe/failure | Pre-verify before first byte; stdout cannot rollback; only write manifest after full stdout write+flush; with `--manifest` failure/broken pipe → no manifest; broken pipe exits 26 when manifest requested, non-pipe stdout I/O exits 3, stdout-only uses existing BrokenPipe policy (0) | Documented limitation; no false manifest |
| Manifest-only mode confusion | Not supported without replay output; verify-replay never creates manifest | Prevented by design |
| Concurrent output file modification after publication | Verify-replay with `--output` streams and compares bytes, reporting first 0-based differing offset/length/hash | Detected on verification |
| Resource exhaustion/huge records/counts/integers/oversized manifest/non-regular inputs | Streaming merge + bounded record/buffers; no full-file buffering; checked arithmetic/invariants; strict manifest schema/no arrays/floats; hard `MAX_MANIFEST_BYTES` 65,536-byte cap with bounded regular-file reads; regular-file checks for `verify-replay` output; existing ingestion limits | Mitigated; no unbounded allocations |
| Unsafe code/command execution/network | `#![forbid(unsafe_code)]`, no shell/network/dataset code execution; JSON parsing only | Prevented by design |
| Legacy marker spoofing / old mixed evidence | Explicit migration; legacy classification preserved, never modern; AUDIT3-009 accepted | Disclosed limitation |

## 3. Publication protocol summary

- **Combined `--output` + `--manifest`:** both targets absent/distinct; both complete temp files built/verified/synced before any publish; publish output then manifest with no-replace rename; manifest is commit marker. Failure after output publish → cleanup attempt + exit 26; cleanup failure reports explicit uncommitted output path. No two-file atomic guarantee claimed.
- **Output only:** one exclusive temp + sync + no-replace publish; single-file atomic.
- **Manifest only:** unsupported (replay always emits bytes).
- **stdout only:** pre-verify; raw bytes; existing BrokenPipe policy; no manifest.
- **stdout + manifest:** pre-verify; emit stdout; manifest only after complete stdout write/flush; stdout failure/broken pipe → no manifest (broken pipe exit 26 when manifest requested, non-pipe I/O exit 3); cannot rollback stdout.
- Temp files are same-parent/same-filesystem, created exclusively with `OpenOptions::create_new` on a new hidden sibling path (so the leaf cannot be a pre-existing symlink; no explicit `O_NOFOLLOW` flag); file `sync_all` before rename; parent-dir fsync attempted, failure reported (exit 3 or 26 in combined publish after output). Existing targets never overwritten.

## 4. Non-negotiable invariants

- Never read original dataset files for replay; only SQLite evidence snapshot.
- Never repair/delete evidence rows/orphans during reconstruct/replay/verify.
- Never trust manifest/stored hashes without recomputation; never upgrade legacy to modern.
- Never overwrite existing files, follow final symlink, publish manifest without fully verified output, or emit success/manifest on incomplete/failed/legacy-partial evidence.
- Never claim two-file atomicity or BLAKE3 authenticity/malicious-DBA protection; legacy remains unverified source identity.

## 5. Residual/accepted risks

1. AUDIT3-009: no authenticity/signature/MAC; consistent rewrite passes.
2. Legacy complete evidence `legacy_migrated_internal_only`; pre-Phase-3.2 mixed evidence cannot be retroactively proven.
3. No OS snapshot/lock beyond SQLite read snapshot; output files can be modified after publication (verify-replay detects with `--output`).
4. No confidentiality/encryption; raw telemetry to stdout/file controlled by operator.
5. No resumable replay; interruption requires rerun; crash can leave temp files/uncommitted output (manifest absent).
6. Output/manifest parent directories are operator-trusted; no malicious-parent protection.
7. No fuzzing/formal/external security scans; local hardening tests and real single-run release-binary benchmarks are recorded in [p4-8-report.md](p4-8-report.md). Parent directory trust for output/manifest paths remains operator responsibility (malicious concurrent filesystem actors are outside the model).
8. Future replay history/authenticity/anchors deferred.

## 6. Deferred security work

MAC/signature/external anchor for malicious-DB-writer resistance; snapshot/lease for strict concurrent writer prevention; fuzzing/property tests and CI security scanners; optional persisted/authenticated replay history if required in later phases.
