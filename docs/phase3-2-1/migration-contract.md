# Phase 3.2.1 — Legacy Migration Contract

## Behavior before Phase 3.2.1

`Store::open` and `open_connection` implicitly ran `ensure_source_identity_schema`. Consequently:

- `aegis store verify`/`inspect` on a legacy store wrote new schema tables and legacy rows;
- read-only legacy stores could not be verified (`STORE_WRITE_ERROR`, exit 3).

## Contract after Phase 3.2.1

| Operation | Legacy store (no `source_identities`/`legacy_source_ingestions`) | Modern store | Partial migration state |
|---|---|---|---|
| `store init <STORE>` existing | `STORE_MIGRATION_REQUIRED` (21), no writes | idempotent OK | `STORE_CORRUPT` (13), no writes |
| `store verify <STORE>` | status `migration_required`, issue code `STORE_MIGRATION_REQUIRED`, exit **21**, no writes | normal verification | corrupt 13 |
| `store inspect <STORE>` | `error[STORE_MIGRATION_REQUIRED]`, exit **21**, no writes | normal inspection | corrupt 13 |
| `store migrate <STORE>` | additive transactional migration, exit 0 | idempotent OK | corrupt 13, no repair |
| `store migrate` read-only file | fails `STORE_WRITE_ERROR` (20), transaction rolls back, no tables created | idempotent OK | corrupt 13 |

`STORE_MIGRATION_REQUIRED` is a new error code with **exit code 21**; existing exit codes 0, 2–20 are unchanged. Verify JSON example:

```json
{"status":"migration_required","schema_version":null,"hash_contract":null,"ingestions_checked":0,"records_checked":0,"issues":[{"code":"STORE_MIGRATION_REQUIRED","message":"legacy store schema requires explicit migration; run `aegis store migrate <STORE>`","ingestion_id":null}]}
```

## `store migrate` behavior

1. Opens the existing SQLite store read-write and applies the normal PRAGMAs.
2. Validates the `schema_meta` header/contracts and core schema structure (columns/PK/FK/checks/indexes) **before** writing anything.
3. If both source tables exist: validates them and succeeds idempotently.
4. If neither exists: in one transaction creates `source_identities` and `legacy_source_ingestions` and inserts every existing `ingestions.ingestion_id` into `legacy_source_ingestions`; commits; validates migrated schema.
5. If exactly one exists: fails closed `STORE_CORRUPT`; does not repair or overwrite.
6. Read-only/failed transaction: rolls back completely; retry after permissions are fixed succeeds; evidence rows/hashes remain unchanged.
7. Existing complete legacy ingestions remain internally verifiable after migration. Existing in-progress legacy ingestions remain non-resumable (`SOURCE_IDENTITY_UNAVAILABLE`, 16).

## CLI

```console
aegis store migrate ./store.db
# OK store migrated aegis.store/v1

aegis store verify ./store.db --format json
aegis store inspect ./store.db --format json
```

`store init` remains for creating new stores or confirming an already modern store; it never silently upgrades a legacy store.
