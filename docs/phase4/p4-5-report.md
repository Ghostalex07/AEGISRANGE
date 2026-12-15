# P4-5 — Deterministic Exact-Byte Replay Engine Report

**Status:** P4-5 completed in working tree. Exact-byte replay library and streaming `ReplaySource` implemented; no replay CLI or publication protocol yet (P4-6 next).

## Implemented

- `src/reconstruct.rs`: extracted reusable two-pass verification/emission internals (`verify_evidence_connection`, `emit_verified_connection`) so reconstruction and replay share identical evidence, framing, checkpoint, source-identity and hash verification. Reconstruction behavior is unchanged.
- `src/replay.rs` (new; exported via `src/lib.rs`):
  - `replay_to_writer` performs a single read-only SQLite snapshot transaction, verifies all frames/hashes/checkpoint/source identity, semantically revalidates every stored record through the existing `interpret_payload` boundary (AEGIS envelopes via `ValidDocument`/schema validation, plain JSON via `Json(Value)`; invalid payloads reject before any output), then emits exact payload and terminator bytes without reserialization or transformation.
  - Revalidated parsed payloads are dropped immediately; memory is bounded per record/frame. Output is re-hashed and byte-counted during emission and must match verified input evidence.
  - `ReplayReport` returns the derived canonical `Manifest` plus verified input/output hashes.
  - `ReplaySource` is a synchronous streaming iterator over ordered record/empty-line frames from a held read-only snapshot, validates eligibility and semantics before iteration, revalidates each record before yielding, and rolls back its read transaction on completion, error or drop. It exposes `ReplayRecord { record_index, line_number, payload, terminator }`; empty lines use `record_index=None` with empty payload.
  - Manifest body construction uses the P4-4 canonical codec/derivation (`MANIFEST_CONTRACT`, `REPLAY_CONTRACT`, fixed exact-byte replay config fingerprint, status `complete`, verified counts/bytes/state/level/source identity), preserving `legacy_migrated_internal_only` with null legacy source fields and never upgrading it.
- Tests:
  - Unit tests in `src/replay.rs` (3): ordered streaming snapshot frames; read-only/no-modification + concurrent-tamper snapshot isolation + semantic tamper rejection; migrated legacy complete internal-only exact replay.
  - `tests/replay_api.rs` (5): all framing fixtures byte-exact/deterministic and manifest-backed; AEGIS envelope + plain JSON semantic revalidation and streaming frames; hash-consistent semantically invalid evidence rejected before output/source; modern EOF in-progress/legacy complete/partial/failed/unmigrated/missing classification; writer error propagation.
- No schema changes, new dependencies, unsafe code, detection/transform execution, or CLI changes.

## Acceptance

- Exact-byte replay equals reconstruction across all framing fixtures and repeated runs produce identical canonical manifest bytes/hashes.
- AEGIS envelope and plain JSON records remain semantically valid through existing validation boundary; tampered invalid payloads fail with exit 13 before output.
- Modern verified complete, EOF-covering in-progress, and migrated legacy complete classifications preserved; ineligible/incomplete/failed/missing/unmigrated cases rejected without output; no legacy upgrade.
- Bounded streaming via `ReplaySource` and `replay_to_writer`.
