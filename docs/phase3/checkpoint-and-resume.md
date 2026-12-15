# Fase 3 — Checkpoints y reanudación

**Fecha:** 2026-12-15

## 1. Contenido del checkpoint

Por cada ingestión se persiste: `next_offset` (bytes procesados `[0, next_offset)`), `next_line_number`, `record_count`, `empty_line_count`, `prefix_hash`, `last_record_hash`, `config_fingerprint`, `schema_contract` y `hash_contract`.

- `next_offset` es el `next_offset` del último frame confirmado (incluye terminador y líneas vacías).
- `record_count` cuenta registros no vacíos persistidos (válidos o el inválido terminal); `empty_line_count` cuenta líneas vacías.
- `prefix_hash` es `BLAKE3("aegis.raw.prefix.v1\0" || bytes fuente [0, next_offset))`, calculado incrementalmente al procesar los frames y al verificar el prefijo.
- `last_record_hash` es el `record_hash` del último registro persistido, o `NULL` si no hay registros.

## 2. Atomicidad

Cada lote (hasta 256 frames) se ejecuta en una transacción SQLite que inserta filas de evidencia y actualiza el checkpoint. El estado `complete` solo se marca en la transacción final tras EOF. Un fallo de base revierte el lote completo; un cierre entre transacciones deja un prefijo coherente con evidencia y checkpoint del mismo lote.

Prueba determinista (`store::tests::resume_after_interruption_completes_without_duplicates_or_omissions`): la primera ingestión se interrumpe con un hook interno **después del commit** del primer frame; el checkpoint queda en offset 8, `record_count=1`, estado `in_progress` y `verify` intacto. Al reabrir y repetir la ingestión se reanuda, completa los 3 registros y 1 línea vacía sin duplicados (índices 0,1,2) ni omisiones, con `prefix_hash` igual al hash del archivo completo.

## 3. Algoritmo de reanudación

Al invocar `Store::ingest_file` sobre un `dataset_path` existente:

1. Si `config_fingerprint` difiere → `INGESTION_CONFIG_MISMATCH` (17).
2. Si estado es `complete` → `INGESTION_ALREADY_COMPLETE` (18).
3. Si estado es `failed` → `INGESTION_PREVIOUSLY_FAILED` (19).
4. Si estado es `in_progress`:
   - **verificación previa completa (Fase 3.1):** ejecuta `verify_ingestion` sobre la evidencia/checkpoint ya persistidos sin escribir; evidencia corrupta (hashes de payload/evidencia, longitudes, framing) → `STORE_CORRUPT` (13); checkpoint/metadatos inconsistentes (`last_record_hash`, `prefix_hash`, contadores, offsets/líneas, configuración) → `INTEGRITY_CHECKPOINT_INVALID` (15), preservando los datos originales sin sobrescribir;
   - tamaño actual del fichero distinto de `initial_source_size` → `RESUME_SOURCE_CHANGED` (16);
   - checkpoint ausente, contadores que no coinciden con las filas persistidas, contrato o fingerprint incoherentes, contadores negativos o offset mayor que el tamaño → `INTEGRITY_CHECKPOINT_INVALID` (15);
   - lee exactamente `next_offset` bytes desde el inicio, calcula el hash con dominio de prefijo; EOF antes o hash distinto → `RESUME_SOURCE_CHANGED` (16);
   - hace `seek(next_offset)` y crea `JsonlReader::with_start(offset=next_offset, line=next_line_number, record_index=record_count)`;
   - el reporte devuelto incluye totales acumulados del almacén (registros válidos/inválidos, líneas vacías, bytes procesados) y `resumed=true`.

Nunca se reanuda una ingestión `failed` porque su registro inválido ya está persistido y continuar ocultaría el fallo. Una ingestión `in_progress` con `next_offset == initial_source_size` (lote que terminó justo en EOF antes de la transacción final) es un estado **recuperable legítimo**: `verify` lo acepta y la reanudación lee EOF y marca `complete`. En cambio, `complete` con checkpoint anterior al EOF o `failed` sin registro inválido/metadatos coincidentes se detectan como inconsistentes.

**Límite AUDIT3-008 (actualizado en Fase 3.2):** un cambio de sufijo no procesado con igual tamaño y prefijo ya no se acepta silenciosamente en almacenes nuevos o migrados: se guarda `full_source_hash` (`aegis.source.v1`) y se verifica el archivo completo antes de reanudar y al completar; ver [docs/phase3-2/report.md](../phase3-2/report.md) y ADR-0019. Las ingestas legacy `in_progress` sin identidad de fuente no se reanudan. Sigue sin existir snapshot/lock inmutable: una escritura concurrente puede provocar fallo explícito, no éxito silencioso.

## 4. Casos soportados y rechazados

| Caso | Comportamiento |
|---|---|
| Corte después de un lote, fuente intacta | Reanuda sin duplicar/omitir |
| EOF sin frames nuevos (p. ej. archivo vacío o corte justo al final) | Completa el estado y verificaciones |
| Archivo truncado | Rechaza `RESUME_SOURCE_CHANGED` (16) por tamaño/prefijo |
| Archivo extendido o reducido | Rechaza `RESUME_SOURCE_CHANGED` (16) por tamaño inicial |
| Bytes del prefijo modificados con el mismo tamaño | Rechaza `RESUME_SOURCE_CHANGED` (16) por `prefix_hash` |
| Configuración distinta (límites) | Rechaza `INGESTION_CONFIG_MISMATCH` (17) |
| Checkpoint ausente o contadores incoherentes | Rechaza `INTEGRITY_CHECKPOINT_INVALID` (15) |
| Ingestión completa repetida | Rechaza `INGESTION_ALREADY_COMPLETE` (18) |
| Ingestión fallida repetida | Rechaza `INGESTION_PREVIOUSLY_FAILED` (19) |
| Cambio en el sufijo no procesado con igual tamaño y prefijo | **No detectable**: es indistinguible de entrada nueva aún no leída. Se documenta como límite; no se usa `mtime`/inodo |

## 5. Límites

- El checkpoint no incluye un hash del archivo completo inicial (solo del prefijo procesado y del tamaño inicial). Un cambio en bytes no procesados con el mismo tamaño no se detecta hasta procesarlos como entrada nueva.
- No hay compactación, borrado, exportación ni migración de checkpoints en Fase 3.
- La durabilidad depende de SQLite con `synchronous=FULL`; la protección frente a un atacante con escritura arbitraria en la base requiere firma fuera de alcance.
