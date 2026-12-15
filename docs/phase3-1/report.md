# Fase 3.1 — Informe de endurecimiento de integridad y consistencia

> **Nota posterior (Fase 3.2):** AUDIT3-008 quedó **FIXED** para almacenes nuevos y migrados mediante identidad de fuente completa (`full_source_hash`, `aegis.source.v1`); ver [docs/phase3-2/report.md](../phase3-2/report.md) y ADR-0019. Este informe histórico se conserva.

**Fecha:** 2026-12-15  
**Alcance:** corregir AUDIT3-001, AUDIT3-002, AUDIT3-003 y AUDIT3-004 de la auditoría independiente de Fase 3; evaluar y corregir los hallazgos secundarios AUDIT3-005, AUDIT3-006 y AUDIT3-007; mantener AUDIT3-008/009 como limitaciones documentadas. Sin Fase 4.

## 1. Resultado

**PASS.** Los cuatro hallazgos obligatorios están corregidos, con pruebas de regresión que reproducen los escenarios originales y comprueban que ya no pasan como `intact`/éxito. La suite pasa de **143 a 154 pruebas** (11 nuevas) y se mantienen todas las pruebas previas.

## 2. AUDIT3-001 — Metadatos

- **Estado anterior:** `verify` aceptaba como `intact` la edición de `max_*`, `dataset_path`, `config_fingerprint`, `initial_source_size` y `ingestion_id` (reproducción T02).
- **Corrección:** `verify_ingestion` recalcula `config_fingerprint` desde los límites almacenados y constantes de contrato; recalcula `ingestion_id` desde ruta + fingerprint; valida la canonicalidad de `dataset_path`; comprueba `initial_source_size` frente a checkpoint/EOF; valida `failure_code`/`failure_message` contra el registro inválido. Issues nuevos: `INGESTION_CONFIG_FINGERPRINT_MISMATCH`, `INGESTION_ID_MISMATCH`, `INGESTION_DATASET_PATH_INVALID`, `INGESTION_SOURCE_SIZE_INCONSISTENT`, `FAILURE_METADATA_MISMATCH`.
- **Archivos:** `src/store.rs` (`verify_ingestion`, sobre `IngestionRow` y checkpoint); `tests/store_api.rs`.
- **Test regresión:** `verify_detects_ingestion_metadata_tampering`, `verify_detects_tampered_ingestion_id_with_repointed_children`, `verify_detects_impossible_completion_and_failure_states`.
- **Resultado real:** la reproducción T02 devuelve exit **14** `metadata_inconsistent` con `INGESTION_CONFIG_FINGERPRINT_MISMATCH`, `INGESTION_ID_MISMATCH` y `COMPLETE_CHECKPOINT_NOT_AT_EOF`; el caso de `config_fingerprint` alterado devuelve `checkpoint_invalid` (15) con el issue de fingerprint.
- **Limitaciones:** son comprobaciones de consistencia, no autenticidad; una reescritura coordinada de todos los metadatos y hashes sigue fuera del modelo (AUDIT3-009).

## 3. AUDIT3-002 — Estados y checkpoints

- **Estado anterior:** una ingestión forzada a `complete=1` con checkpoint en offset 3/10 pasaba `intact` (T03); `in_progress` con checkpoint final también.
- **Corrección:** `complete` exige `checkpoint.next_offset == initial_source_size`, sin fallo ni registros inválidos (`COMPLETE_CHECKPOINT_NOT_AT_EOF`, `INGESTION_STATUS_INCONSISTENT`). `failed` exige exactamente un registro inválido y metadatos de fallo coincidentes (`FAILURE_METADATA_MISMATCH`). `initial_source_size` no puede ser menor que el offset (`INGESTION_SOURCE_SIZE_INCONSISTENT`). Se documenta y prueba que `in_progress` con checkpoint al EOF es un estado **recuperable legítimo** (posible corte tras un lote que termina justo en EOF antes de la transacción final); `verify` lo acepta y la reanudación lo completa.
- **Archivos:** `src/store.rs` (`verify_ingestion`, `load_records` ampliado con `issue_message`); `docs/phase3/checkpoint-and-resume.md`, ADR-0018; `tests/store_api.rs`.
- **Tests regresión:** `verify_detects_impossible_completion_and_failure_states`, `in_progress_with_final_checkpoint_is_recoverable_not_corrupt`.
- **Resultado real:** T03 devuelve exit **14** `metadata_inconsistent` con `COMPLETE_CHECKPOINT_NOT_AT_EOF`; el estado `in_progress` al EOF verifica `intact`, se reanuda (`resumed=true`) y completa.
- **Limitaciones:** no sustituye la verificación de durabilidad física; la coherencia de transacciones se mantiene por código y pruebas existentes.

## 4. AUDIT3-003 — Reanudación

- **Estado anterior:** reanudar con `last_record_hash` corrupto devolvía exit 0, sobrescribía el hash y `verify` acababa `intact` (T05). Con `payload_hash` previo corrupto devolvía éxito y solo `verify` posterior detectaba el daño (T05b).
- **Corrección:** antes de cualquier escritura, `ingest_file_inner` ejecuta `verify_ingestion` sobre la ingestión `in_progress` existente. Evidencia corrupta → `STORE_CORRUPT` (exit 13); checkpoint/metadatos inconsistentes → `INTEGRITY_CHECKPOINT_INVALID` (exit 15). No se modifica ninguna fila, hash ni checkpoint si falla.
- **Archivos:** `src/store.rs` (`ingest_file_inner`, `validate_checkpoint_on_resume`); `src/store.rs` pruebas unitarias; `docs/phase3/checkpoint-and-resume.md`.
- **Tests regresión:** `resume_rejects_corrupted_last_record_hash_without_rewriting_it`, `resume_rejects_corrupted_evidence_hashes_without_writing`, `resume_rejects_corrupted_record_offset_and_prefix_hash_without_repair` (unitarias con hook de interrupción determinista).
- **Resultado real:** T05 exit **15** `INTEGRITY_CHECKPOINT_INVALID` (`CHECKPOINT_LAST_RECORD_MISMATCH`), `last_record_hash` corrupto preservado, estado `in_progress`/`complete=0`, 1 registro; T05b exit **13** `STORE_CORRUPT` (`RECORD_PAYLOAD_HASH_MISMATCH`), `payload_hash` corrupto preservado, sin escrituras.
- **Limitaciones:** la comprobación es del prefijo persistido, no de la fuente completa; un cambio de sufijo no procesado con igual tamaño/prefijo sigue siendo AUDIT3-008.

## 5. AUDIT3-004 — Filas huérfanas

- **Estado anterior:** `verify` ignoraba huérfanos en `records`, `empty_lines` y `checkpoints` insertados con `foreign_keys=OFF` (T04).
- **Corrección:** `verify_orphans` consulta cada tabla hija con `NOT EXISTS` contra `ingestions` y reporta `ORPHAN_RECORDS`, `ORPHAN_EMPTY_LINES`, `ORPHAN_CHECKPOINTS` con estado `metadata_inconsistent` (exit 14). Ingestas sin checkpoint siguen produciendo `MISSING_CHECKPOINT` (15). No se borran filas.
- **Archivos:** `src/store.rs` (`Store::verify`, `verify_orphans`); `tests/store_api.rs`.
- **Test regresión:** `verify_detects_orphan_records_empty_lines_and_checkpoints`.
- **Resultado real:** T04 exit **14** `metadata_inconsistent` con los tres códigos de huérfano; los huérfanos permanecen en la base (no reparación).
- **Limitaciones:** no ejecuta `PRAGMA integrity_check` de páginas; detecta inconsistencias relacionales/estructurales de tablas, no corrupción física de páginas.

## 6. Hallazgos secundarios

| ID | Estado anterior | Corrección / decisión | Archivos | Test / resultado |
|---|---|---|---|---|
| AUDIT3-005 rutas equivalentes | `data.jsonl` y `./data.jsonl` creaban 2 ingestas | `canonical_dataset_path` elimina `.` iniciales y rechaza componentes no canónicos; se usa para `dataset_path`, `ingestion_id` y lookup | `src/store.rs` | `equivalent_logical_paths_do_not_create_duplicate_ingestions`: segunda ingesta exit 18 `INGESTION_ALREADY_COMPLETE`, 1 ingestión `data.jsonl`; T07 reproducido corregido |
| AUDIT3-006 esquema malformado | `store init` devolvía OK con tablas homónimas de una columna | `validate_schema_structure` comprueba columnas/PK, FK con cascada, índices y fragmentos CHECK vía PRAGMAs/`sqlite_master` | `src/store.rs` | `store_init_rejects_structurally_malformed_schema`: exit 13 `STORE_CORRUPT`; T01 corregido |
| AUDIT3-007 `--store` = dataset | ingest leía la propia base SQLite y persistía bytes de la BD | CLI compara `dev`/`ino` del descriptor del dataset y de la ruta del almacén; conflicto → `STORE_DATASET_CONFLICT` exit 3 antes de leer/persistir | `src/cli.rs`, `src/store.rs` (`StoreError::DatasetConflict`) | `cli_ingest_rejects_store_path_that_resolves_to_the_dataset` (ruta directa y hardlink): exit 3, stderr `STORE_DATASET_CONFLICT`, store intacto con 0 ingestas; T14 corregido |
| AUDIT3-008 sufijo no procesado | cambio de igual tamaño en sufijo se mezcla y `verify` lo acepta (T06) | **Limitación aceptada**; se documenta explícitamente el riesgo de mezcla y se diseña `full_source_hash`/snapshot/lease sin implementarlo (ADR-0018 §8) | `docs/phase3/checkpoint-and-resume.md`, ADR-0018 | T06 sigue siendo exit 0 por diseño; documentado |
| AUDIT3-009 BLAKE3 sin clave | sustitución coordinada pasa `intact` (T12) | **Limitación aceptada**; sin firma/MAC en Fase 3.1 | `docs/phase3/security-review.md`, ADR-0018 | Sin cambio; documentado |

## 7. Tests y resultados reales

- **Nuevas pruebas (11):**
  - `tests/store_api.rs` (7): `verify_detects_ingestion_metadata_tampering`, `verify_detects_tampered_ingestion_id_with_repointed_children`, `verify_detects_impossible_completion_and_failure_states`, `in_progress_with_final_checkpoint_is_recoverable_not_corrupt`, `verify_detects_orphan_records_empty_lines_and_checkpoints`, `equivalent_logical_paths_do_not_create_duplicate_ingestions`, `store_init_rejects_structurally_malformed_schema`.
  - `src/store.rs` unitarias (3): `resume_rejects_corrupted_last_record_hash_without_rewriting_it`, `resume_rejects_corrupted_evidence_hashes_without_writing`, `resume_rejects_corrupted_record_offset_and_prefix_hash_without_repair`.
  - `tests/cli_store.rs` (1): `cli_ingest_rejects_store_path_that_resolves_to_the_dataset`.
- **Suite completa:** `cargo test --locked` → **154 passed, 0 failed**:
  40 lib unit, 11 `cli_ingest`, 7 `cli_store`, 20 `cli_validate`, 7 `hashing_api`, 22 `ingest_api`, 15 `store_api`, 32 `validation_api`, 0 doc-tests.
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: OK.
- `cargo build --release --locked`: OK; binario `target/release/aegis` **11 071 568 bytes**, SHA-256 `c072fa8dc9df58d4eb957be2ae6fad313783c6b1b9f6348c1a20fcfa1a5296ae`.
- Reproducciones originales con el binario release nuevo: T01 exit 13; T02 exit 14; T03 exit 14; T04 exit 14; T05 exit 15 preservando hash; T05b exit 13 preservando hash; T07 exit 18; T14 exit 3 `STORE_DATASET_CONFLICT`; T06 sigue como limitación documentada.
- `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`: no instalados; no ejecutados.

## 8. Dependencias modificadas

**Ninguna.** `Cargo.toml`/`Cargo.lock` sin cambios (`rusqlite 0.44.0` bundled, `blake3 1.8.9` ya existentes; 120 paquetes en lock, 84 entradas únicas en árbol normal Linux).

## 9. Riesgos y limitaciones restantes

- AUDIT3-008: cambio de sufijo no procesado con igual tamaño/prefijo puede mezclar versiones; se propone `full_source_hash` al inicio (segunda lectura O(tamaño), cambia contrato/checkpoint si se adopta) o snapshot/lease.
- AUDIT3-009: hashes sin clave no autentican autoría; requiere MAC/firma/anclaje externo.
- Sin fuzzing, proptest, benchmarks ni auditoría de dependencias instalada; sin prueba de corte eléctrico real.
- `verify` sigue abriendo SQLite en lectura/escritura (aunque no modifica filas); abrir en solo lectura es una mejora recomendada no implementada.
- `store init` sobre almacén existente de solo lectura sigue devolviendo OK sin comprobar permisos de escritura.

## 10. Conclusión

Los cuatro hallazgos obligatorios de la auditoría independiente quedan **FIXED** con regresiones reproducibles; los tres LOW evaluados también se corrigen. Fase 3.1 queda lista para revisión y publicación; Fase 4 no se inicia.
