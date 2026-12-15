# ADR-0017 — Evidencia persistente, hashing y checkpoints (Fase 3)

- **Fecha:** 2026-12-15
- **Estado:** aceptado
- **Complementa:** ADR-0002 (SQLite), ADR-0004/0011 (bytes y hashing), ADR-0014 (frontera), ADR-0015 (lector JSONL).

## Contexto

Fase 2 conservaba bytes exactos solo en memoria y no había forma de demostrar que una evidencia sobrevive al cierre del proceso, que los bytes no se alteraron ni que una ingestión interrumpida puede reanudarse sin duplicar u omitir registros. Se requiere un almacén local, síncrono, sin servidor, con contrato de bytes y hashes versionado, identidad explícita y verificación que no repare silenciosamente.

## Decisión

### 1. Modelo de evidencia

- **Payload:** bytes exactos del registro, excluyendo terminador; no se reserializa JSON ni se normaliza.
- **Terminador:** metadato de framing (`LF`, `CRLF`, `NONE`; longitudes 1, 2, 0). Forma parte del hash de evidencia del registro y de la reconstrucción del prefijo, pero no del `payload_hash` ni de `payload_len`.
- **Línea vacía:** no es registro; se persiste en `empty_lines` con línea, offset y terminador para reconstruir el archivo sin ambigüedad.
- **Ingestión:** una fila por `dataset_path` lógico y `config_fingerprint`. Estado `in_progress`, `complete` o `failed`, con `complete` booleano coherente.
- **Registro inválido:** se persiste con `validation_status='invalid'`, bytes exactos, hash y código/mensaje del issue; la ingestión pasa a `failed` (`complete=0`) y no es reanudable. El checkpoint incluye ese registro para que la evidencia quede íntegra y el fallo sea terminal.
- **Registro demasiado grande:** no se persiste (no hay payload completo dentro del límite); se reporta `RECORD_TOO_LARGE` y la ingestión queda `in_progress` con el checkpoint anterior. Reintentar con la misma configuración vuelve a encontrarlo sin duplicar lo ya persistido.

### 2. Hashing BLAKE3 versionado

Algoritmo `blake3-256`; representación `blake3:<64 hex minúscula>`. Cada función usa un dominio distinto:

| Hash | Entrada exacta |
|---|---|
| `payload_hash` | `"aegis.raw.payload.v1\0" || payload_bytes` |
| `record_hash` (evidencia) | `"aegis.raw.evidence.v1\0" || u64be(payload_len) || payload_bytes || code(1)` con `code`: `NONE=0`, `LF=1`, `CRLF=2` |
| `prefix_hash` | `"aegis.raw.prefix.v1\0" || bytes[0..next_offset]` (incremental con `PrefixHasher`) |
| `config_fingerprint` | `"aegis.config.v1\0" || u64be(max_file_bytes) || u64be(max_record_bytes) || u64be(max_records) || lenprefixed(STORE_SCHEMA_VERSION) || lenprefixed(HASH_CONTRACT) || lenprefixed(HASH_ALGORITHM) || lenprefixed("json-depth-containers-127")` |
| `ingestion_id` | primeros 128 bits hex de `BLAKE3("aegis.ingestion.v1\0" || lenprefixed(dataset_path) || lenprefixed(config_fingerprint))`, prefijo `ing_` |

`lenprefixed(x) = u64be(len(x)) || x`. `read_buffer_bytes` queda fuera de la configuración semántica. Los hashes no llevan clave ni firma: detectan corrupción/inconsistencia local, **no autentican** al autor ni impiden que quien controle la base reescriba bytes y hashes coordinadamente.

### 3. Identidad

- **Dataset lógico:** `dataset_path` relativo bajo la raíz confiable, único en el almacén.
- **Ejecución de ingestión:** `ingestion_id` determinista de ruta lógica + configuración semántica; no usa timestamps ni rutas absolutas.
- **Integridad de bytes:** `record_hash` por registro, `prefix_hash` en checkpoint y `prefix_hash` final al completar.
- `initial_source_size` es metadato de tamaño inicial para detectar cambios de longitud en reanudación; no se usa como identidad de contenido. La identidad de contenido son los hashes.

### 4. Persistencia SQLite

`rusqlite 0.44.0`, `default-features=false`, feature `bundled` (SQLite embebido). Sin servidor, sin async, sin ORM. Contrato de esquema `aegis.store/v1`, `hash_contract=aegis.raw.v1`, `hash_algorithm=blake3-256`.

Tablas: `schema_meta`, `ingestions`, `checkpoints`, `records`, `empty_lines`. Claves primarias y foráneas con `ON DELETE CASCADE`; `CHECK` de longitudes, offsets, terminadores, estados y hashes presentes; índices `(ingestion_id, payload_start)` en `records` y `empty_lines` para verificación/inspección ordenada. `PRAGMA foreign_keys=ON`, `journal_mode=WAL`, `synchronous=FULL`, `busy_timeout=5s`.

La ingestión trabaja en transacciones de lote de hasta 256 frames. Cada transacción inserta evidencia y actualiza checkpoint (y estado de ingestión cuando aplica); un error de base de datos revierte el lote completo. Un error de lectura/limitación de dataset cierra el lote anterior y deja checkpoint coherente; un registro inválido se persiste y marca `failed` en la misma transacción.

### 5. Checkpoints y reanudación

Checkpoint: `next_offset`, `next_line_number`, `record_count`, `empty_line_count`, `prefix_hash`, `last_record_hash`, `config_fingerprint`, `schema_contract`, `hash_contract`. Se actualiza solo en transacción con la evidencia que describe.

Reanudación (`in_progress` únicamente):

1. Rechaza si `config_fingerprint` difiere (`INGESTION_CONFIG_MISMATCH`, 17).
2. Rechaza si el tamaño actual difiere de `initial_source_size` (`RESUME_SOURCE_CHANGED`, 16).
3. Comprueba que los contadores del checkpoint coinciden con las filas persistidas y que el contrato es compatible (`INTEGRITY_CHECKPOINT_INVALID`, 15).
4. Lee y hashea el prefijo fuente `[0, next_offset)` y lo compara con `prefix_hash`; si falta o difiere rechaza (`RESUME_SOURCE_CHANGED`, 16) sin avanzar.
5. Se posiciona en `next_offset` con `JsonlReader::with_start` y continúa desde `next_line_number`/`record_count`.

Una ingestión completa repetida se rechaza (`INGESTION_ALREADY_COMPLETE`, 18); una fallida (`INGESTION_PREVIOUSLY_FAILED`, 19). Un cambio en el sufijo no procesado con el mismo tamaño y mismo prefijo es, por definición, entrada aún no procesada y no puede distinguirse de una ejecución interrumpida; se documenta como límite. No se usa `mtime`/inodo como integridad.

### 6. Verificación

`store verify` comprueba metadatos y versión, existencia de checkpoint, recálculo de hashes de payload y evidencia, longitudes/offsets/líneas/índice de registro, secuencia de frames, contadores y prefijo reconstruido, último hash de registro, estado de ingestión y consistencia de fallos. Nunca corrige ni sobrescribe hashes o bytes. Resultado estructurado (`status` + `issues`):

- `intact` (0);
- `corrupt` (13): hash de payload/evidencia, longitud de blob, terminador desconocido, base corrupta;
- `metadata_inconsistent` (14): contadores, offsets, líneas, índices o estado incoherentes;
- `checkpoint_invalid` (15): checkpoint ausente, contrato/configuración o hashes de checkpoint incoherentes;
- `incompatible_version` (12): `schema_meta` incompatible;
- `storage_access_error` (3): fichero ausente, permisos o error de acceso.

### 7. CLI y códigos

- `aegis store init <STORE>` idempotente si el almacén existente es compatible.
- `aegis ingest --root DIR --store STORE [opciones] REL_PATH` conserva exactamente el comportamiento sin `--store`.
- `aegis store verify <STORE> [--format text|json]` emite reporte estructurado también para errores de apertura.
- `aegis store inspect <STORE> [--format text|json]` muestra metadatos y checkpoints sin volcar payloads.

Códigos nuevos: 12 versión incompatible, 13 corrupto, 14 metadatos inconsistentes, 15 checkpoint inválido, 16 fuente cambiada/truncada, 17 configuración distinta, 18 ingestión completa duplicada, 19 ingestión fallida no reanudable, 20 error de escritura del almacén. Se mantienen 0, 2–11.

## Alternativas rechazadas

- Guardar solo hashes y no bytes: impide reconstruir y verificar la evidencia exacta.
- Reserializar JSON y normalizar: viola la conservación de bytes de ADR-0011.
- Usar `mtime`/tamaño como identidad: no identifica contenido y no es determinista.
- Corregir automáticamente hashes al verificar: destruye la prueba de corrupción.
- Permiso para reanudar ingestas `failed`: ocultaría un registro inválido ya persistido.
- SQLite sin transacciones por lote o checkpoint separado de la evidencia: puede avanzar progreso sin evidencia o duplicar tras un corte.

## Consecuencias y límites

- Local-first, síncrono, sin red, sin firma, sin autenticación de usuarios, sin replay, fallos, diagnóstico, Sigma, Tokio, REST ni cloud.
- La base SQLite y el almacén son confiables para el operador local; un atacante con escritura arbitraria en la base puede reescribir evidencia y hashes de forma coherente. La firma queda fuera de Fase 3.
- No hay checkpoint para archivos modificados en el sufijo no procesado con el mismo tamaño y prefijo; ver límite arriba.
- El coste de escritura es mayor con `synchronous=FULL`; se prioriza durabilidad y verificabilidad.

## Evidencia

`src/hashing.rs`, `src/store.rs`, `src/jsonl.rs` (`with_start`, bytes/códigos de terminador), `src/cli.rs`, `tests/hashing_api.rs`, `tests/store_api.rs`, `tests/cli_store.rs`, `docs/phase3/`.
