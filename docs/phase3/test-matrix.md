# Fase 3 — Matriz de pruebas

**Fecha:** 2026-12-15  
**Total del proyecto (Fase 3.1):** **154 pruebas en verde** (40 unitarias lib, 11 CLI ingest, 7 CLI store, 20 CLI validate, 7 hashing API, 22 ingest API, 15 store API, 32 validation API). 0 fallidas, 0 ignoradas, 0 doc-tests.

Fase 3 añadió **24** pruebas: 7 hashing, 8 store API, 6 CLI store y 3 unitarias de reanudación. Fase 3.1 añadió **11** regresiones (3 unitarias lib + 7 store API + 1 CLI store). Las 119 pruebas previas (98 Fases 1–2 + 21 Fase 2.1) se conservan en verde.

## 0. Regresiones Fase 3.1 (11)

| Prueba | Hallazgo / cobertura |
|---|---|
| `verify_detects_ingestion_metadata_tampering` | AUDIT3-001: límites, `dataset_path`, `config_fingerprint`, `initial_source_size` manipulados → 14/15 con issue |
| `verify_detects_tampered_ingestion_id_with_repointed_children` | AUDIT3-001: `ingestion_id` falso con hijos repuntados → `INGESTION_ID_MISMATCH` |
| `verify_detects_impossible_completion_and_failure_states` | AUDIT3-002: `complete` con checkpoint no final → `COMPLETE_CHECKPOINT_NOT_AT_EOF`; `failed` con código distinto → `FAILURE_METADATA_MISMATCH` |
| `in_progress_with_final_checkpoint_is_recoverable_not_corrupt` | AUDIT3-002: `in_progress` al EOF es recuperable, `verify` intacto y reanudación completa |
| `verify_detects_orphan_records_empty_lines_and_checkpoints` | AUDIT3-004: huérfanos en las tres tablas → 14 y `ORPHAN_*`, sin borrar filas |
| `resume_rejects_corrupted_last_record_hash_without_rewriting_it` | AUDIT3-003: `last_record_hash` corrupto → 15 y hash preservado (unitaria) |
| `resume_rejects_corrupted_evidence_hashes_without_writing` | AUDIT3-003: `payload_hash`/`record_hash` corruptos → 13 y hashes preservados (unitaria) |
| `resume_rejects_corrupted_record_offset_and_prefix_hash_without_repair` | AUDIT3-003: línea/offset y `prefix_hash` corruptos → 15 sin reparación (unitaria) |
| `equivalent_logical_paths_do_not_create_duplicate_ingestions` | AUDIT3-005: `./data.jsonl` no crea segunda ingestión → 18 |
| `store_init_rejects_structurally_malformed_schema` | AUDIT3-006: esquema malformado → `STORE_CORRUPT` 13 |
| `cli_ingest_rejects_store_path_that_resolves_to_the_dataset` | AUDIT3-007: ruta directa y hardlink → `STORE_DATASET_CONFLICT` 3, store sin cambios |

AUDIT3-008/009 permanecen como limitaciones aceptadas sin test de corrección (T06/T12 de la auditoría).

## 1. Hashing (`tests/hashing_api.rs`, 7)

| Prueba | Cubre |
|---|---|
| `raw_blake3_matches_the_known_empty_vector` | Vector oficial BLAKE3 de entrada vacía; constantes de algoritmo/contrato |
| `domain_hashes_are_versioned_hex_and_payload_is_exact` | Formato `blake3:<64 hex>`; espacios cambian payload hash; determinismo |
| `record_hash_depends_on_payload_and_terminator_but_payload_hash_does_not` | Terminador LF/CRLF/NONE cambia evidencia y no payload; longitud distinta |
| `prefix_hash_is_incremental_and_covers_all_bytes` | Incremental = directo; 1 byte cambia hash; separación de dominios |
| `config_fingerprint_is_stable_and_depends_only_on_semantic_limits` | Estable; `read_buffer_bytes` excluido; cada límite semántico influye |
| `ingestion_id_is_deterministic_and_depends_on_path_and_config` | `ing_`+32 hex; ruta/config deterministas |
| `golden_domain_vectors_are_pinned` | Vectores dorados de payload, evidencia y prefijo |

## 2. Store API (`tests/store_api.rs`, 8)

| Prueba | Cubre |
|---|---|
| `store_init_open_is_idempotent_and_rejects_missing_or_corrupt_files` | Init idempotente; ausente `STORE_NOT_INITIALIZED` 3; corrupto `STORE_CORRUPT` 13 |
| `ingest_persists_exact_payload_bytes_offsets_hashes_and_completes` | Bytes exactos (CRLF/LF/NONE, Unicode, espacios/orden), offsets, líneas, índices, hashes, línea vacía, reapertura, verify, inspect |
| `empty_file_completes_with_zero_records` | Archivo vacío completo, checkpoint 0, prefijo vacío, intacto |
| `invalid_record_is_persisted_as_failed_evidence_and_not_resumable` | UTF-8 inválido persistido exacto, `invalid`, checkpoint incluye el registro, estado `failed`, no reanudable (19), verify intacto |
| `oversized_record_is_reported_and_keeps_an_in_progress_checkpoint` | `RECORD_TOO_LARGE` no persiste registro; checkpoint previo; reintento reanuda sin duplicar |
| `config_mismatch_and_duplicate_ingestion_are_explicit` | Config distinta 17; completa duplicada 18; segundo dataset lógico permitido |
| `verify_detects_tampering_without_rewriting_evidence` | Payload/hash, evidencia, contador, prefijo y checkpoint ausente; estados 13/14/15; no repara bytes |
| `incompatible_schema_version_is_rejected` | `schema_meta` v999 → 12 |

## 3. CLI store (`tests/cli_store.rs`, 6)

| Prueba | Cubre |
|---|---|
| `cli_store_init_ingest_inspect_verify_roundtrip` | init idempotente, ingest `--store` JSON, inspect JSON, verify JSON/texto, campos y hashes |
| `cli_ingest_duplicate_and_config_mismatch_are_rejected` | Exits 18/17, stderr vacío stdout/error esperado |
| `cli_verify_reports_corrupt_metadata_and_checkpoint_statuses` | Tampering vía SQLite: corrupt 13, metadata 14, checkpoint 15 |
| `cli_verify_reports_incompatible_storage_and_corruption_errors_structurally` | Reporte JSON estructurado para ausente 3, incompatible 12, corrupto 13 |
| `cli_inspect_missing_store_and_store_init_errors_use_stderr_codes` | Inspect ausente 3; init corrupto 13 |
| `cli_help_lists_store_subcommands_and_ingest_store_option` | `store init|verify|inspect` y `ingest --store` |

## 4. Unitarias de reanudación (`src/store.rs`, 3)

| Prueba | Cubre |
|---|---|
| `resume_after_interruption_completes_without_duplicates_or_omissions` | Hook tras commit del primer frame; checkpoint parcial; verify intacto; resume completa; índices 0..2 únicos; sin líneas vacías duplicadas; completo duplicado 18 |
| `resume_rejects_changed_truncated_extended_or_reconfigured_sources` | Prefijo alterado, archivo extendido, truncado → 16; config distinta → 17 |
| `resume_rejects_corrupt_or_missing_checkpoints` | Contador de checkpoint corrupto / checkpoint ausente → 15 |

## 5. Cobertura de requisitos Fase 3

| Requisito | Evidencia |
|---|---|
| Bytes exactos por registro | `ingest_persists_exact_payload_bytes_offsets_hashes_and_completes`, `invalid_record_is_persisted...`, `check(blob length)` |
| Terminador distinguido de payload | Hash y pruebas de terminador LF/CRLF/NONE + offsets |
| Reconstrucción del archivo | Verificación recalcula prefijo desde `records` + `empty_lines`; test de resume con vacías/CRLF/EOF |
| BLAKE3 versionado y dominios separados | 7 pruebas de hashing, golden vectors |
| SQLite local, esquema versionado, constraints | Tests store/CLI, DDL en `persistence-schema.md` |
| Identidad dataset/ejecución/integridad | `dataset_path`, `ingestion_id`, `initial_source_size`, hashes; tests de hashing y config |
| Checkpoint atómico con evidencia | Hook de interrupción + verify + reanudación; rollback por transacción |
| Reanudación rechaza cambios/corrupción | 3 unitarias de reanudación + `oversized...` retry |
| Verificación detecta corrupción sin reparar | `verify_detects_tampering_without_rewriting_evidence`, CLI tampering |
| CLI coherente y sin falsos éxitos | 6 CLI store + tests previos de ingest/validate; stdout rendering |
| Errores de base/permisos/corrupción | Ausente, corrupta, incompatible, tampering; error de escritura SQLite se mapea a 20 (sin prueba de disco lleno real) |

## 6. Limitaciones de pruebas

- Disco lleno real de SQLite no se simuló; sí escritura de stdout `/dev/full` y fallos de writer. El error de escritura de base se cubre por mapeo de errores.
- No hay proptest/fuzz/benchmarks ni datos reales de producción.
- `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy` no instalados; no ejecutados.
- La interrupción entre transacciones se prueba con hook interno determinista, no matando el proceso.
