# AGENTS.md

## Stack

Rust 1.91.1, edition 2024, crate `aegisrange` (lib + bin `aegis`), synchronous, no async runtime. JSON Schema Draft 2020-12 embedded with `jsonschema` (default features off). JSONL ingestion uses `rustix` (`fs`) for `openat2`/`openat`/`fstat`; no unsafe code in this crate. Persistent evidence uses `rusqlite 0.44.0` (`default-features=false`, `bundled`) and `blake3 1.8.9`.

## Commands

- `cargo test --locked`
- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo build --release --locked`
- `cargo run -- ingest --root fixtures --format json ingest/sample.jsonl`
- `cargo run -- store init /tmp/aegis.db`
- `cargo run -- ingest --root fixtures/ingest --store /tmp/aegis.db --format json sample.jsonl`
- `cargo run -- store verify /tmp/aegis.db --format json`
- `cargo run -- store inspect /tmp/aegis.db --format json`
- `cargo run -- store migrate /tmp/legacy-aegis.db` (explicit legacy migration only)
- `cargo tree --locked --target x86_64-unknown-linux-gnu` for dependency checks.

## Conventions

- `#![forbid(unsafe_code)]`; no network or command execution in validation.
- Phase 3 persistence lives in `src/store.rs` (SQLite schema/transactions/verify/inspect) and `src/hashing.rs` (versioned BLAKE3 domains). `src/store.rs` must keep evidence and checkpoint in the same transaction; `verify` never repairs or rewrites hashes.
- Hash contract: `payload_hash = BLAKE3("aegis.raw.payload.v1\0" || payload)`, `record_hash = BLAKE3("aegis.raw.evidence.v1\0" || u64be(len) || payload || term_code)` (NONE=0, LF=1, CRLF=2), `prefix_hash = BLAKE3("aegis.raw.prefix.v1\0" || bytes[0..next_offset])`; representation `blake3:<64 lowercase hex>`. Changing bytes/domain/order requires a new contract version (ADR-0017).
- SQLite schema contract `aegis.store/v1`; tables `schema_meta`, `ingestions`, `checkpoints`, `records`, `empty_lines`; `foreign_keys=ON`, WAL, `synchronous=FULL`, batch transactions (256 frames).
- Ingestion states: `in_progress` resumable after source/config/checkpoint verification; `complete` duplicate returns 18; `failed` (invalid record persisted with exact bytes) is non-resumable and returns 19. `RECORD_TOO_LARGE` is not persisted and keeps the previous `in_progress` checkpoint.
- Resume must check config fingerprint, initial source size, checkpoint counters against persisted rows, recomputed prefix hash, and the stored source identity (`source_identities`: `aegis.source.v1` + `full_source_hash` over the entire source) before continuing; never use mtime/inode/size as content identity. `SourceHasher` is updated over every processed byte and `complete` requires its hash to equal stored `full_source_hash`; metadata (`size/dev/ino/mtime/ctime`) is only early-mutation detection.
- Source identity migration is additive and **explicit**: `aegis store migrate <STORE>` / `Store::migrate` creates `source_identities` + `legacy_source_ingestions` transactionally (core schema validated before DDL, idempotent, partial state fails closed, read-only rolls back). `Store::open`, `init`, `verify`, `inspect` and `open_connection` must NEVER migrate; legacy stores return `STORE_MIGRATION_REQUIRED` (exit 21; verify status `migration_required`) without writes (including read-only files). Legacy existing IDs are recorded as legacy; legacy in-progress ingestions cannot resume (`SOURCE_IDENTITY_UNAVAILABLE`, 16) while legacy completed evidence remains internally verifiable. Legacy markers are unauthenticated compatibility metadata under AUDIT3-009, not a trust anchor. Do not change `aegis.raw.source.v1` bytes/domain without a new source contract version.
- Phase 3.2.1 verification invariants: `verify` compares `full_source_hash` against reconstructed source-domain evidence whenever reconstructed payload+terminator bytes equal `initial_source_size` (including EOF-covering `in_progress` and `failed` states); orphan checks cover all five child tables (`records`, `empty_lines`, `checkpoints`, `source_identities`, `legacy_source_ingestions`) with `NOT EXISTS`, independent of FK pragma; never repair/delete orphans. Exit 21 (`STORE_MIGRATION_REQUIRED`) is additive and stable.
- New documentation defaults to English; maintain `README.es.md` alongside `README.md`; historical audit/phase docs are preserved (append resolution sections rather than rewriting findings). Keep `docs/README.md`, links, SECURITY/CONTRIBUTING and CI workflow consistent with actual behavior.
- JSON depth contract: at most 127 nested JSON containers total including the root container; the 128th produces `RESOURCE_LIMIT`/`RECORD_RESOURCE_LIMIT` (10). Validation event root+interpreted+125 arrays is OK; ingestion root object+126 arrays is OK.
- `DatasetRoot::open` uses `rustix::fs::open` with `O_DIRECTORY|O_NONBLOCK|O_CLOEXEC` (no FIFO block); fallback `openat` is tested deterministically via private `open_file_with` (ADR-0016).
- Phase 3 codes/exit codes are additive and stable: 12 incompatible version, 13 corrupt, 14 metadata inconsistent, 15 checkpoint invalid, 16 source changed, 17 config mismatch, 18 already complete, 19 previously failed, 20 store write error, 21 `STORE_MIGRATION_REQUIRED`; 3 IO/`STORE_DATASET_CONFLICT`, 4 limits, 9 duplicate, 10 depth, 11 record interpretation. Do not renumber.
- Phase 3.1 invariants (ADR-0018): `verify` recalculates config_fingerprint/ingestion_id, validates canonical dataset_path, initial_source_size and failure metadata; `complete` requires checkpoint at EOF; `in_progress` at EOF is a documented recoverable state; `failed` requires exactly one invalid record with matching failure code/message; verify detects orphan rows in records/empty_lines/checkpoints; resume runs full prior evidence/checkpoint verification before any write and rejects corrupt evidence/checkpoints without repair. Schema structural validation runs on init/open; CLI rejects store path resolving to the dataset (`STORE_DATASET_CONFLICT`). AUDIT3-008/009 remain accepted limitations.
- TDD: write the failing test first, then minimal code. Tests live in `tests/` for API/CLI and in module `#[cfg(test)]` for unit details.
- Unknown fields are rejected with `#[serde(deny_unknown_fields)]` and `additionalProperties: false`; `interpreted` is the intentional free-form exception.
- Errors are typed with `thiserror`; stable automation codes live in `ErrorKind::code` and exit codes in `validation.rs`. Do not renumber 0, 2–10 (9 `DUPLICATE_KEY`, 10 `RESOURCE_LIMIT`).
- JSON objects are parsed with `UniqueValue`; duplicate keys at any depth in the envelope are rejected before `serde_json::Value`.
- `ValidDocument` is the validation boundary: private fields, getters only, obtained only from `validate_bytes`/`validate_file`. Raw `Event`/`Experiment` are DTOs and may represent invalid states; future ingestion/persistence must accept `&ValidDocument` (ADR-0014).
- CLI output uses controlled `Write`/`writeln!`; BrokenPipe on success is exit 0, other stdout write failures exit 3, and a broken stderr must not hide a validation exit code.
- `dataset.path` lexical validation is not authorization to open files; Phase 2 resolves datasets only via `DatasetRoot::open` + `DatasetRoot::open_file` (explicit root, `openat2`/fallback `openat` + `O_NOFOLLOW` + `fstat`), never by joining strings and calling `File::open`.
- Ingestion lives in `src/jsonl.rs` (framing, offsets, limits; no JSON knowledge), `src/ingest.rs` (interpretation/report; fail-fast) and `src/safe_path.rs` (safe open). `interpret_payload` reuses `parse_unique_json` + `validate_value`; do not duplicate validation.
- Ingest issue codes/exit codes are additive and stable: `RECORD_TOO_LARGE`/`DATASET_TOO_LARGE`/`DATASET_TOO_MANY_RECORDS` 4, `RECORD_DUPLICATE_KEY` 9, `RECORD_RESOURCE_LIMIT` 10, `RECORD_UTF8_INVALID`/`RECORD_JSON_INVALID`/`RECORD_SCHEMA_INVALID` 11, path/read errors 3. Do not renumber them.
- Without `--store`, ingest remains the ephemeral Phase 2 path; with `--store` it persists evidence/hashes through `Store`. Still do not add replay, fault injection, normalization output, diagnosis, Sigma or derived event IDs without a new ADR and phase authorization.
- Bound all file reads with `--max-bytes` (default 1 MiB for `validate`) and ingest limits (`--max-file-bytes` 256 MiB, `--max-record-bytes` 1 MiB, `--max-records` 100000). Never trust file size metadata alone.
- Schema versions are exact constants (`aegis.event/v0.1`, `aegis.experiment/v0.1`); a new incompatible shape requires a new version.
- IDs are opaque lowercase hex with prefixes; Phase 1 does not derive or hash them (see ADR-0010).
- Phase 0 docs under `docs/` are historical and must not be rewritten; new decisions go in `docs/decisions/` and Phase 1 docs in `docs/phase1/`.
- Fixtures under `fixtures/valid` and `fixtures/invalid` are part of the tested contract.

## Documentation

Start with `docs/phase3-2-1/report.md` (current state), `docs/phase3-2/report.md`, `docs/phase3-2-1/{verification-hardening,migration-contract,security-review,test-matrix}.md`, `docs/phase3/report.md`, `docs/phase3/design.md`, `docs/phase3/integrity-contract.md`, `docs/phase3/persistence-schema.md`, `docs/phase3/checkpoint-and-resume.md` and `docs/phase3/security-review.md`. Phase 3.2.1 decisions are ADR-0020; Phase 3.2 decisions are ADR-0019; Phase 3.1 decisions are ADR-0018. Audit trails are `docs/audits/PHASE3-INDEPENDENT-AUDIT.md` and `docs/audits/PHASE32-INDEPENDENT-AUDIT.md` (original findings preserved + resolution/remediation sections). Phase 2.1 hardening is in `docs/phase2-1/` and ADR-0016; Phase 2 contract basis is `docs/phase2/` and ADR-0011/0013/0015; Phase 3 decisions are ADR-0017. Historical Phase 1 docs live in `docs/phase1/`, Phase 1.1 in `docs/phase1-1/`, decisions in `docs/decisions/`, research in `docs/research/`, and audits in `docs/audits/`.

## Git

Do not commit or push unless the user asks. Current expected branch is `main` with no commits yet.
