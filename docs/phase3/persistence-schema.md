# Fase 3 — Esquema de persistencia SQLite

**Fecha:** 2026-12-15  
**Esquema:** `aegis.store/v1`  
**Dependencia:** `rusqlite 0.44.0`, `default-features = false`, `features = ["bundled"]`.

## 1. Configuración de conexión

En apertura/creación se aplican: `PRAGMA foreign_keys = ON`, `PRAGMA journal_mode = WAL`, `PRAGMA synchronous = FULL`, `busy_timeout = 5000 ms`. Sin extensiones, sin red, sin servidor. Un fichero que no es SQLite o no contiene `schema_meta` se rechaza como `STORE_CORRUPT`/`STORE_INCOMPATIBLE_VERSION`; no se sobrescribe.

**Validación estructural (Fase 3.1):** `load_meta` comprueba columnas y PK de las cinco tablas con `PRAGMA table_info`, FK con `ON DELETE CASCADE` hacia `ingestions(ingestion_id)` con `PRAGMA foreign_key_list`, existencia de índices esperados y fragmentos `CHECK` esenciales en `sqlite_master`; un esquema con nombres homónimos pero forma incorrecta se rechaza como `STORE_CORRUPT`. `verify` detecta además filas huérfanas en `records`, `empty_lines` y `checkpoints` (`ORPHAN_*`, estado `metadata_inconsistent`).

## 2. Tablas

### `schema_meta`

Fila única `singleton=1` con `schema_version`, `hash_contract`, `hash_algorithm`. Valores admitidos exactos: `aegis.store/v1`, `aegis.raw.v1`, `blake3-256`. Cualquier otro valor → `STORE_INCOMPATIBLE_VERSION` (12). También se comprueba que existan las cuatro tablas de datos.

### `ingestions`

Identidad y estado lógico de una ingestión:

- `ingestion_id TEXT PRIMARY KEY` (`ing_` + 32 hex)
- `dataset_path TEXT NOT NULL UNIQUE` (ruta lógica relativa)
- `config_fingerprint TEXT NOT NULL`
- `max_file_bytes`, `max_record_bytes`, `max_records` (`INTEGER >= 0`)
- `initial_source_size INTEGER >= 0` (metadato, no identidad de contenido)
- `status TEXT` ∈ {`in_progress`, `complete`, `failed`}
- `complete INTEGER` ∈ {0,1}, con `CHECK` que exige `complete=1` solo si `status='complete'`
- `failure_code`, `failure_message`: presentes solo si `status='failed'`

Sin timestamps ni rutas absolutas.

### `checkpoints`

Una fila por ingestión (`ingestion_id PRIMARY KEY REFERENCES ingestions ON DELETE CASCADE`):

- `next_offset >= 0`, `next_line_number >= 1`
- `record_count >= 0`, `empty_line_count >= 0`
- `prefix_hash` y `last_record_hash` (nullable si aún no hay registros)
- `config_fingerprint`, `schema_contract`, `hash_contract`

El checkpoint se actualiza en la misma transacción que las filas de evidencia del lote.

### `records`

Una fila por registro no vacío, clave primaria `(ingestion_id, record_index)` y FK a `ingestions` con cascada:

- `record_index >= 0`, `line_number >= 1`
- `payload_start >= 0`, `payload_len > 0`, `payload_end`, `next_offset`
- `terminator` ∈ {`LF`,`CRLF`,`NONE`} y `terminator_len` ∈ {0,1,2} con `CHECK` de correspondencia
- `payload BLOB NOT NULL` con `CHECK(length(payload) = payload_len)`
- `payload_hash`, `record_hash`
- `validation_status` ∈ {`valid`,`invalid`}
- `issue_code`, `issue_message` (obligatorios si `invalid`, nulos si `valid`)

`CHECK`: `payload_end = payload_start + payload_len`, `next_offset = payload_end + terminator_len`.

### `empty_lines`

Una fila por línea vacía, clave primaria `(ingestion_id, line_number)` y FK con cascada:

- `payload_start >= 0`
- `terminator` ∈ {`LF`,`CRLF`} y `terminator_len` ∈ {1,2} coherentes
- `next_offset = payload_start + terminator_len`

Permite reconstruir el archivo exacto y verificar el prefijo.

## 3. Índices y justificación

- `UNIQUE(dataset_path)` en `ingestions`: una ingestión lógica por ruta; acelera la búsqueda de reanudación/duplicado.
- `PRIMARY KEY(ingestion_id, record_index)` y `(ingestion_id, line_number)`: acceso ordenado y unicidad por ingestión.
- `idx_records_ingestion_start(ingestion_id, payload_start)` y `idx_empty_lines_ingestion_start(ingestion_id, payload_start)`: verificación por orden de offset y reconstrucción del prefijo sin escaneo completo de la tabla.
- No se añaden índices sobre hashes ni payloads: no se consultan por esos campos.

## 4. Transacciones

- Inicialización: creación de esquema en transacción; commit antes de devolver éxito.
- Ingestión: lotes de hasta 256 frames por transacción; inserción de evidencia + `UPDATE checkpoints` + estado de ingestión.
- Registro inválido: inserción como `invalid`, checkpoint del lote y `UPDATE ingestions SET status='failed'` en la misma transacción; después se detiene.
- `RECORD_TOO_LARGE` o error fatal de lectura/límite: no se inserta el frame ofensivo; se confirma el lote con los frames válidos anteriores y su checkpoint; el estado permanece `in_progress`.
- EOF: transacción final marca `complete=1`, limpia fallo y guarda checkpoint final.
- Cualquier error SQLite durante un lote hace rollback; el estado de la base no incluye evidencia parcial del lote.

## 5. Consultas de verificación/inspección

- `Store::verify` lee todas las ingestiones ordenadas por `ingestion_id`, sus filas de `records` y `empty_lines`, y el checkpoint; no escribe.
- `Store::inspect` lee `schema_meta`, ingestiones, checkpoints y conteos agregados de registros válidos/inválidos y líneas vacías; no devuelve payloads.
- `StoreIngestOutcome` y las salidas CLI no incluyen rutas absolutas ni bytes de payload; el acceso a bytes originales queda en la base SQLite para fases posteriores.
