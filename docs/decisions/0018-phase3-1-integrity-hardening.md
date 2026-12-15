# ADR-0018 — Endurecimiento de integridad y consistencia (Fase 3.1)

- **Fecha:** 2026-12-15
- **Estado:** aceptado
- **Cierra:** AUDIT3-001, AUDIT3-002, AUDIT3-003, AUDIT3-004; corrige además AUDIT3-005, AUDIT3-006 y AUDIT3-007.
- **Relacionado:** ADR-0017 (almacén persistente), `docs/audits/PHASE3-INDEPENDENT-AUDIT.md`.

## Contexto

La auditoría independiente de Fase 3 demostró cuatro fallos de verificación/reanudación: metadatos de ingestión manipulables sin detección, estados de completitud incoherentes aceptados, reanudación sin verificar evidencia/checkpoint previos (con reparación silenciosa de `last_record_hash`) y filas huérfanas ignoradas. También confirmó tres debilidades LOW: rutas lógicas equivalentes duplicaban ingestas, `store init` aceptaba esquemas malformados y `--store` podía coincidir con el dataset.

## Decisiones

### 1. Vinculación y recálculo de metadatos en `verify` (AUDIT3-001)

`verify_ingestion` recalcula:

- `config_fingerprint` a partir de `max_file_bytes`, `max_record_bytes`, `max_records` almacenados y las constantes de contrato/versión; discrepancia → `INGESTION_CONFIG_FINGERPRINT_MISMATCH`.
- `ingestion_id` a partir de `dataset_path` y `config_fingerprint`; discrepancia → `INGESTION_ID_MISMATCH`.
- Validez/canonicalidad de `dataset_path`; ruta no segura o no canónica → `INGESTION_DATASET_PATH_INVALID`.
- `initial_source_size` frente al checkpoint: offset posterior al tamaño → `INGESTION_SOURCE_SIZE_INCONSISTENT`; ingestión `complete` con offset distinto del tamaño inicial → `COMPLETE_CHECKPOINT_NOT_AT_EOF`.
- Coherencia del fallo: ingestión `failed` debe tener exactamente un registro inválido y `failure_code`/`failure_message` iguales al `issue_code`/`issue_message` de ese registro; si no → `FAILURE_METADATA_MISMATCH`.

No se añade autenticidad: estos recálculos detectan manipulación inconsistente, no una reescritura coordinada de todos los metadatos y hashes.

### 2. Invariantes de estado y checkpoint (AUDIT3-002)

- `complete`: `complete=1`, sin `failure_code`/`failure_message`, sin registros inválidos y `checkpoint.next_offset == initial_source_size`.
- `failed`: `complete=0`, exactamente un registro inválido, metadatos de fallo coincidentes.
- `in_progress`: `complete=0`, sin fallo ni registros inválidos; `checkpoint.next_offset <= initial_source_size`.
- **`in_progress` con checkpoint al EOF es un estado recuperable legítimo**, no corrupción: puede producirse si un lote de 256 frames termina exactamente en EOF y el proceso se interrumpe antes de la transacción final que marca `complete`. `verify` lo acepta como `intact`; una reanudación posterior lee EOF y completa la ingestión. Está documentado para no confundirlo con un estado imposible.
- `complete` con checkpoint anterior al EOF o estado/complete incoherente se detecta con `COMPLETE_CHECKPOINT_NOT_AT_EOF`/`INGESTION_STATUS_INCONSISTENT`.

### 3. Verificación previa a la reanudación (AUDIT3-003)

Antes de continuar una ingestión `in_progress`, `Store::ingest_file_inner` ejecuta `verify_ingestion` sobre la ingestión y el prefijo ya persistidos, sin escribir en la base:

- evidencia corrupta (hashes de payload/evidencia, longitudes, framing) → `STORE_CORRUPT` (exit 13) con detalle de issues, sin modificar filas ni checkpoint;
- checkpoint o metadatos inconsistentes (`CHECKPOINT_LAST_RECORD_MISMATCH`, `CHECKPOINT_PREFIX_HASH_MISMATCH`, contadores, offsets/líneas, configuración) → `INTEGRITY_CHECKPOINT_INVALID` (exit 15), sin sobrescribir `last_record_hash` ni ningún otro campo.

Solo si el almacén previo es íntegro se comprueban tamaño/configuración/prefix de la fuente y se continúa. Un fallo de reanudación preserva los bytes originales y el estado corrupto para inspección.

### 4. Filas huérfanas (AUDIT3-004)

`Store::verify` consulta explícitamente, además de iterar ingestas, todas las filas hijas sin padre en `records`, `empty_lines` y `checkpoints` (`LEFT`/`NOT EXISTS` por `ingestion_id`). Cada grupo huérfano produce `ORPHAN_RECORDS`, `ORPHAN_EMPTY_LINES` u `ORPHAN_CHECKPOINTS` con estado `metadata_inconsistent` (exit 14). No se depende solo de `PRAGMA foreign_keys=ON`, que puede desactivarse en otra conexión.

### 5. Rutas lógicas canónicas (AUDIT3-005)

`canonical_dataset_path` elimina componentes `.` iniciales, rechaza componentes vacíos, `.` no iniciales, `..`, rutas absolutas, NUL/controles, `\` y `:`. La ruta canónica se usa para `dataset_path`, `ingestion_id` y la búsqueda de ingestión existente. Así `./data.jsonl` y `data.jsonl` son la misma identidad lógica y la segunda ingesta se rechaza como duplicada.

### 6. Validación estructural del esquema (AUDIT3-006)

`load_meta` valida, además de `schema_meta` y los nombres de tabla:

- columnas y orden de PK de las cinco tablas mediante `PRAGMA table_info`;
- una FK de `checkpoints`/`records`/`empty_lines` hacia `ingestions(ingestion_id)` con `ON DELETE CASCADE` mediante `PRAGMA foreign_key_list`;
- existencia de los índices esperados;
- fragmentos `CHECK` esenciales del DDL en `sqlite_master`.

Un esquema con nombres homónimos pero columnas/PK/FK/constraints incorrectos se rechaza como `STORE_CORRUPT` en `init`/`open`.

### 7. Conflicto almacén–dataset (AUDIT3-007)

La CLI compara la identidad física (`dev`, `inode`) del descriptor del dataset abierto y de la ruta del almacén; si coinciden (misma ruta, symlink o hardlink), se rechaza antes de leer/persistir con `STORE_DATASET_CONFLICT` (exit 3).

### 8. Cambio de sufijo no procesado (AUDIT3-008)

Se mantiene como **limitación aceptada** en Fase 3.1. Evitar la mezcla de versiones requiere una garantía adicional no implementada aquí:

- **(a) `full_source_hash` al iniciar la ingestión:** segunda lectura completa del archivo para guardar el hash del contenido total; coste O(tamaño) adicional por ingesta y almacenamiento de un hash; detecta cambios en sufijo antes de reanudar. No evita cambios concurrentes si el archivo se modifica durante la lectura.
- **(b) Snapshot/lease o verificación de inodo/tamaño/mtime:** copia sellada o descriptor estable; mayor coste de disco/gestión y no protege frente a escrituras concurrentes en el mismo inodo.
- **(c) Política operacional de inmutabilidad:** documentar que el archivo fuente no debe modificarse durante una ingestión reanudable.

La opción (a) es la más compatible con el modelo actual y se propone para una fase posterior si se exige detección de cambios en sufijo no procesado; cambiar el contrato de hashing/checkpoint requerirá versión nueva.

## Consecuencias

- `verify` y la reanudación son ahora coherentes con las garantías documentadas de Fase 3; las reproducciones T02–T05, T05b, T07 y T14 de la auditoría fallan explícitamente.
- No se añaden dependencias ni se modifica el esquema SQLite (`aegis.store/v1`).
- Se añaden códigos de issue (`INGESTION_CONFIG_FINGERPRINT_MISMATCH`, `INGESTION_ID_MISMATCH`, `INGESTION_DATASET_PATH_INVALID`, `INGESTION_SOURCE_SIZE_INCONSISTENT`, `COMPLETE_CHECKPOINT_NOT_AT_EOF`, `FAILURE_METADATA_MISMATCH`, `ORPHAN_RECORDS`, `ORPHAN_EMPTY_LINES`, `ORPHAN_CHECKPOINTS`) y `STORE_DATASET_CONFLICT` (exit 3). Los códigos/exit previos se mantienen.
- La limitación de autenticidad (AUDIT3-009) y la de cambio de sufijo (AUDIT3-008) permanecen explícitas.
