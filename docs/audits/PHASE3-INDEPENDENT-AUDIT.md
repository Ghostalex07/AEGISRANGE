# AEGISRANGE — Auditoría independiente de seguridad e integridad (Fase 3)

**Fecha:** 2026-12-15  
**Equipo auditor:** Rust senior / AppSec / DB security / integridad criptográfica / QA-reliability (revisión independiente)  
**Alcance:** Fases 0–3, con foco en `src/hashing.rs`, `src/store.rs`, ingestión, validación, rutas, CLI, esquema SQLite y tests.  
**Estado del repositorio durante la auditoría:** rama `main`, sin commits (`No commits yet on main`), todo sin versionar. No se modificó código, documentos, `Cargo.toml`, `Cargo.lock` ni tests. Solo se creó este informe.

---

## A. Resumen ejecutivo

**Estado general:** el núcleo de Fase 3 es sólido en lo esencial: conserva bytes exactos, separa terminadores de payload, reconstruye el archivo sin ambigüedad, usa BLAKE3 con dominios versionados, mantiene evidencia y checkpoint en la misma transacción y detecta la mayoría de manipulaciones directas de evidencia y framing. Las 143 pruebas del proyecto pasan y las pruebas adversariales independientes confirmaron la reconstrucción exacta y la detección de corrupción de payload/hashes/offsets/checkpoints.

Sin embargo, la auditoría encontró **cuatro problemas MEDIUM confirmados** en las garantías de verificación y reanudación:

1. `store verify` no vincula ni recalcula `dataset_path`, límites, `config_fingerprint` ni `initial_source_size`; su manipulación pasa como `intact` (AUDIT3-001).
2. `store verify` acepta una ingestión marcada `complete` con checkpoint antes del final del archivo, y una ingestión `in_progress` con checkpoint final, sin marcarlo inconsistente (AUDIT3-002).
3. La reanudación no verifica el `last_record_hash` del checkpoint ni los hashes de la evidencia ya persistida; un `last_record_hash` corrupto se sobrescribe silenciosamente al reanudar y el almacén acaba pasando `verify` como intacto (AUDIT3-003).
4. `store verify` ignora filas huérfanas en `records`, `empty_lines` y `checkpoints` (por ejemplo, insertadas con `foreign_keys=OFF` o corrupción); sigue devolviendo `intact` (AUDIT3-004).

Hay además tres hallazgos LOW confirmados: identidad de dataset no canónica (`data.jsonl` vs `./data.jsonl` crea dos ingestas y evidencia duplicada), `store init` acepta un esquema estructuralmente malformado si existen los nombres de tabla y una fila `schema_meta` válida, y no se impide que `--store` coincida con el dataset abierto.

Las limitaciones de BLAKE3 sin clave (sustitución coordinada de evidencia/hashes) y del cambio de sufijo no procesado con igual tamaño/prefijo son **limitaciones aceptadas y documentadas**, no vulnerabilidades nuevas; se reproducen y se detallan para evitar garantías exageradas.

**Evaluación:** Fase 3 sirve como base para laboratorio local y para Fase 4 **solo tras corregir los cuatro puntos MEDIUM** de verificación/reanudación. No se encontró corrupción espontánea de evidencia en el flujo normal ni fallo de atomicidad transaccional en el código revisado.

---

## B. Alcance y metodología

### Archivos inspeccionados

- **Configuración y gobierno:** `AGENTS.md`, `README.md`, `Cargo.toml`, `Cargo.lock`.
- **Código fuente:** `src/lib.rs`, `src/main.rs`, `src/hashing.rs`, `src/store.rs`, `src/jsonl.rs`, `src/ingest.rs`, `src/safe_path.rs`, `src/validation.rs`, `src/event.rs`, `src/experiment.rs`, `src/cli.rs`.
- **Tests:** `tests/hashing_api.rs`, `tests/store_api.rs`, `tests/cli_store.rs`, `tests/ingest_api.rs`, `tests/cli_ingest.rs`, `tests/validation_api.rs`, `tests/cli_validate.rs`, unitarios en módulos.
- **Documentación:** `docs/phase3/*.md`, `docs/phase2-1/*.md`, `docs/phase2/*.md`, `docs/phase1/*.md`, `docs/phase1-1/*.md`, `docs/PHASE0-REPORT.md`, ADR-0001…0017, `docs/audits/PHASE1-TECHNICAL-AUDIT.md`.
- **Esquema SQLite real:** DDL embebido en `src/store.rs` y bases temporales inspeccionadas con `sqlite3`/Python `sqlite3`.

### Herramientas y método

- Revisión estática línea a línea del código crítico y contraste con documentación.
- Ejecución del binario release existente (`target/release/aegis`) sobre datasets y bases **temporales fuera del repositorio** (`/tmp/opencode/audit3/`).
- Manipulación SQL controlada sobre copias temporales de bases (copias con `Connection.backup`), nunca sobre datos del repo.
- Ejecución de la validación oficial: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, `cargo test --locked`, `cargo build --release --locked`, `git diff --check`, `cargo tree --locked`, `cargo tree --duplicates --locked`, `cargo metadata --locked`.
- Pruebas adversariales propias en scripts temporales `/tmp/opencode/audit3/run_audit*.py` (no añadidas al repositorio).

### Limitaciones de la auditoría

- No se simuló un corte eléctrico/fallo hardware real; la atomicidad se evaluó por código, por las pruebas unitarias existentes con hook determinista y por estados SQLite construidos/manipulados en copias. No se afirma haber probado durabilidad física.
- No se realizó fuzzing ni análisis formal; no se ejecutaron `cargo-audit`, `cargo-deny`, `gitleaks` ni `trivy` porque **no están instalados** y no se instalaron.
- No se verificó el algoritmo BLAKE3 contra una implementación externa independiente; se comprobó la fórmula del contrato, los vectores dorados del proyecto y el vector oficial de BLAKE3 vacío en los tests.
- `git diff --check` no analiza archivos sin versionar: con todo el árbol `??`, el comando solo emite el aviso de diffstat sin parche; no detecta espacios en blanco en archivos no rastreados.
- No se probó concurrencia real de modificación del archivo durante la lectura; se analizó por código y se probaron cambios antes de reanudar.

---

## C. Revisión criptográfica

### C.1 Contratos y separación de dominios

`src/hashing.rs` implementa `blake3-256` con representación `blake3:<64 hex minúsculas>` y contrato `aegis.raw.v1`. Todas las entradas usan dominio propio con terminador NUL:

| Función | Bytes exactos hasheados | Observación |
|---|---|---|
| `payload_hash(p)` | `"aegis.raw.payload.v1\0" || p` | Bytes crudos del payload, sin `serde_json::Value` |
| `record_hash(p, t)` | `"aegis.raw.evidence.v1\0" || u64be(len(p)) || p || code(t)` | `u64be` big-endian; `code`: NONE=0, LF=1, CRLF=2 |
| `prefix_hash(b)` | `"aegis.raw.prefix.v1\0" || b` | Incremental con `PrefixHasher`; mismo resultado que directo |
| `config_fingerprint(l)` | `"aegis.config.v1\0" || u64be(max_file) || u64be(max_record) || u64be(max_records) || lenprefixed("aegis.store/v1") || lenprefixed("aegis.raw.v1") || lenprefixed("blake3-256") || lenprefixed("json-depth-containers-127")` | `read_buffer_bytes` excluido deliberadamente |
| `ingestion_id(path, cf)` | primeros 128 bits hex de `BLAKE3("aegis.ingestion.v1\0" || lenprefixed(path) || lenprefixed(cf))` | Prefijo `ing_`; usa la ruta lógica tal cual (ver AUDIT3-005) |

`lenprefixed(x) = u64be(len(x)) || x`. La longitud explícita de payload y de cadenas evita concatenaciones ambiguas; no hay endianness implícita. Los campos opcionales no existen en las entradas de hash; los payloads vacíos están cubiertos por vectores. La versión de contrato está en los dominios y en `HASH_CONTRACT`/`STORE_SCHEMA_VERSION`.

### C.2 Payload hash

Verificación por código: `interpret_payload` no se usa para hashear; `process_batch` pasa `record.payload()` (bytes exactos del lector) a `payload_hash`. Prueba T08 con `{"a":1}`, `{ "a": 1 }`, `{"a":1.0}`, `{"a":"\\u0061"}`, `{"a":"a"}` produjo **5 hashes distintos** y almacenó los bytes exactos; la repetición de `{"a":1}` produjo el mismo hash. No se encontró normalización JSON.

### C.3 Record hash

Incluye dominio, longitud big-endian, payload y código de terminador. T08 y los tests de hashing confirman que LF/CRLF/NONE producen hashes distintos y que el payload hash no cambia por terminador. No se detectaron colisiones lógicas entre representaciones diferentes.

### C.4 Prefix hash

`PrefixHasher` inicializa el dominio y se actualiza en el orden del lector con `payload` + bytes del terminador, incluidas líneas vacías en `process_batch`; en resumen de reanudación se recalcula sobre el prefijo fuente exacto. T08 reconstruyó el archivo desde `records` + `empty_lines` y coincidió byte a byte (79/79 bytes), con `verify` intacto. T11 (terminador de línea vacía alterado o línea vacía eliminada) fue detectado. No se encontró ambigüedad en prefijos de distinta longitud.

### C.5 Config fingerprint e ingestion ID

El fingerprint incluye los tres límites semánticos y las cuatro cadenas de versión/contrato; excluye `read_buffer_bytes`, coherente con la documentación. Cambiar cualquiera de los tres límites cambia el fingerprint (test del proyecto). **Debilidad observada:** `store verify` no recalcula el fingerprint desde las columnas almacenadas ni verifica que `ingestion_id` corresponda a `dataset_path` + fingerprint; eso se registra como AUDIT3-001. `ingestion_id` usa la cadena de ruta sin canonicalizar; `data.jsonl` y `./data.jsonl` producen IDs distintos para el mismo archivo (AUDIT3-005). No es una colisión del hash, sino una identidad lógica no normalizada.

### C.6 Vectores

Los tests de hashing fijan el vector oficial BLAKE3 de vacío (`af1349b9…f3262`) y vectores dorados de payload/evidencia/prefijo. No se observó divergencia entre implementación y vectores.

---

## D. Revisión de SQLite

### D.1 Esquema y restricciones

El DDL real define `schema_meta`, `ingestions`, `checkpoints`, `records` y `empty_lines`, con PK/FK y `CHECK` de longitudes, offsets, terminadores, estados, validación e issues. Son correctas las restricciones de coherencia interna de cada fila (`payload_end = payload_start + payload_len`, `next_offset = payload_end + terminator_len`, `length(payload)=payload_len`, estado/complete, failed/failure). Los índices `(ingestion_id, payload_start)` están justificados para verificación y reconstrucción.

Limitaciones de esquema confirmadas:

- No hay `UNIQUE` por `(ingestion_id, payload_start)` ni `(ingestion_id, line_number)` en `records`; la coherencia entre filas depende de `verify`, que sí detecta solapamientos/gaps por frame.
- `load_meta` solo comprueba nombre de tablas y campos de `schema_meta`, no columnas/constraints/PK/FK reales. `store init` aceptó una base con tablas homónimas malformadas y devolvió `OK store aegis.store/v1` (AUDIT3-006).
- No existe una tabla de auditoría de intentos ni bloqueo de escritura concurrente; el modelo es un escritor local confiable.

### D.2 Foreign keys

El código ejecuta `PRAGMA foreign_keys = ON` en `apply_pragmas` para `init`, `open`, `open_connection`; las conexiones de la aplicación deberían rechazar huérfanos. Sin embargo, SQLite permite desactivar FKs por conexión (o manipular el archivo con otra herramienta); una base puede contener filas huérfanas preexistentes y `verify` no las detecta porque solo itera sobre `ingestions` (AUDIT3-004, reproducido con `PRAGMA foreign_keys=OFF`).

### D.3 Transacciones y WAL

`process_batch` crea una transacción por lote (hasta 256 frames), inserta registros/líneas vacías, actualiza checkpoint y estado de fallo/completado, y hace `commit`; un error SQLite antes del commit provoca rollback al soltar la transacción. La inicialización crea ingestión + checkpoint inicial en otra transacción. No se encontró una ruta de código normal que avance checkpoint sin insertar la evidencia del lote ni que marque completo antes de EOF. La prueba unitaria existente de interrupción tras commit y la manipulación de copias confirman coherencia recuperable; **no se probó un corte físico**.

`apply_pragmas` fija `journal_mode=WAL` y `synchronous=FULL`; `busy_timeout=5s`. La durabilidad física depende de SQLite/SO/hardware y no se afirma resistencia absoluta. `Store::open` se usa con flags `SQLITE_OPEN_READ_WRITE` también en `verify`/`inspect` y reaplica `PRAGMA journal_mode=WAL`; en la prueba T13 los bytes del fichero no cambiaron, pero no es una garantía de apertura estrictamente read-only.

### D.4 Inicialización y bases incompatibles

Probado: base inexistente → `STORE_NOT_INITIALIZED` (3); base válida → idempotente; base con basura/no SQLite → `STORE_CORRUPT` (13) (init/verify); base con `schema_version` superior → `STORE_INCOMPATIBLE_VERSION` (12); base con esquema malformado pero nombres correctos → **init falso OK** (AUDIT3-006). Un fichero de dataset existente no se sobrescribe por `store init` (falla `STORE_CORRUPT`).

---

## E. Revisión de checkpoints

### E.1 Modelo y consistencia

El checkpoint contiene `next_offset`, `next_line_number`, `record_count`, `empty_line_count`, `prefix_hash`, `last_record_hash`, `config_fingerprint`, `schema_contract`, `hash_contract`; se actualiza en la misma transacción que la evidencia. `verify` comprueba contadores, offsets, líneas, secuencia de frames, prefijo reconstruido, último hash de registro, contrato/configuración de checkpoint y estado. En las manipulaciones T10 detectó `CHECKPOINT_OFFSET_MISMATCH`, `RECORD_COUNT_MISMATCH`, `RECORD_COUNT_MISMATCH` con 15, etc.

**Gaps confirmados:**

- El checkpoint no se ata a todos los campos de la ingestión (AUDIT3-001) y `verify` no exige que una ingestión `complete` tenga `next_offset == initial_source_size` ni que `in_progress` no tenga ya el checkpoint final (AUDIT3-002).
- `validate_checkpoint_on_resume` solo verifica fingerprint/contratos/rango/contadores/coincidencia de número de filas y límites; **no verifica** `last_record_hash` ni los hashes de las filas existentes ni la coherencia de `record_index` real (AUDIT3-003).
- No se detectan filas de checkpoint huérfanas (AUDIT3-004).

### E.2 Reanudación con fuente modificada

Con una base parcial generada de forma aislada (copia de primer registro + checkpoint consistente):

- Prefijo modificado, archivo truncado/extendido, configuración distinta y checkpoint ausente/contadores corruptos → rechazados correctamente por el código/pruebas existentes.
- **T05:** cambiar `checkpoints.last_record_hash` a ceros y reanudar → exit 0, completa, sobrescribe el hash corrupto y `verify` devuelve `intact`. Falla la garantía “rechazar checkpoint corrupto” y se produce un efecto de reparación silenciosa (AUDIT3-003).
- **T05b:** corromper `records.payload_hash` ya persistido y reanudar → exit 0 y establece `complete`; `verify` posterior sí detecta `RECORD_PAYLOAD_HASH_MISMATCH` (13), pero la ingesta devolvió éxito sobre un almacén ya corrupto.
- **T06:** cambiar un byte del sufijo no procesado manteniendo tamaño y prefijo (`{"b":2}`→`{"b":3}`) y reanudar → exit 0; la evidencia mezcla prefijo de la versión anterior con sufijo de la nueva y `verify` da `intact`. Está documentado como limitación de cambio no detectable, pero conviene hacer explícito el riesgo de **mezcla de versiones** (AUDIT3-008).

### E.3 Interrupciones, duplicados y omisiones

La prueba unitaria existente `resume_after_interruption_completes_without_duplicates_or_omissions` inyecta un fallo tras el commit del primer lote y comprueba checkpoint parcial, reanudación y ausencia de duplicados/omisiones; se ejecutó en verde. No se realizó una prueba de caída real ni de fallo durante la escritura de SQLite. El análisis de código no encontró una ventana normal de checkpoint sin evidencia. La reanudación no duplica los frames confirmados, pero la falta de validación de evidencia previa (AUDIT3-003) permite completar sobre un prefijo corrupto o silenciar corrupción de `last_record_hash`.

---

## F. Revisión de integridad

### F.1 Corrupción detectada

La matriz T10 (copias temporales) confirmó detección y códigos coherentes:

| Manipulación | Exit | Estado | Issue(s) principal(es) |
|---|---:|---|---|
| Byte de payload (`{"a":1}`→`{"a":2}`) | 13 | `corrupt` | `RECORD_PAYLOAD_HASH_MISMATCH`, `RECORD_EVIDENCE_HASH_MISMATCH`, `CHECKPOINT_PREFIX_HASH_MISMATCH` |
| `payload_hash` | 13 | `corrupt` | `RECORD_PAYLOAD_HASH_MISMATCH` |
| `record_hash` | 13 | `corrupt` | `RECORD_EVIDENCE_HASH_MISMATCH` |
| `prefix_hash` | 15 | `checkpoint_invalid` | `CHECKPOINT_PREFIX_HASH_MISMATCH` |
| `next_offset` de checkpoint | 14 | `metadata_inconsistent` | `CHECKPOINT_OFFSET_MISMATCH` |
| `record_count` | 14 | `metadata_inconsistent` | `RECORD_COUNT_MISMATCH` |
| `line_number` | 14 | `metadata_inconsistent` | `FRAME_LINE_MISMATCH` |
| Terminador LF→CRLF con ajuste de longitud/offset | 13 | `corrupt` | `RECORD_EVIDENCE_HASH_MISMATCH`, `FRAME_OFFSET_MISMATCH`, … |
| Eliminar registro | 15 | `checkpoint_invalid` | `RECORD_COUNT_MISMATCH`, `CHECKPOINT_PREFIX_HASH_MISMATCH`, … |
| Eliminar checkpoint | 15 | `checkpoint_invalid` | `MISSING_CHECKPOINT` |
| Terminador/borrado de `empty_lines` (T11) | 15 | `checkpoint_invalid` | `FRAME_OFFSET_MISMATCH`, `EMPTY_LINE_COUNT_MISMATCH`, `CHECKPOINT_PREFIX_HASH_MISMATCH` |
| `max_record_bytes` de ingestión (T02) | **0** | **`intact`** | — (AUDIT3-001) |
| Estado `complete` con checkpoint no final (T03) | **0** | **`intact`** | — (AUDIT3-002) |
| Estado `in_progress` con checkpoint final (T10) | **0** | **`intact`** | — (AUDIT3-002) |
| Registro/huérfano en tablas (T04) | **0** | **`intact`** | — (AUDIT3-004) |

`verify` no modificó los bytes corruptos en las pruebas (payload tampeado permaneció con ceros tras verify; T13 bytes de fichero sin cambios). No se recalcularon hashes en la base.

### F.2 Límites de autenticidad

BLAKE3 sin clave es una función de integridad, no un MAC/firma. T12 demuestra que sustituir toda la evidencia y metadatos de hashes/checkpoint de un almacén por los de otro almacén válido del mismo tamaño y configuración produce `verify` intacto. Esto es la limitación criptográfica esperada y está documentada en ADR-0017/security-review; no se clasifica como vulnerabilidad, pero **no debe presentarse `intact` como prueba de autenticidad**. Una protección real requeriría clave/MAC, firma asimétrica o anclaje externo append-only.

---

## G. Revisión de ingesta y bytes originales

T08 procesó 7 registros y 1 línea vacía con LF, CRLF, ausencia de terminador final, espacios, `\u0061`, Unicode (`áé漢`), payload repetido y payloads de distinta longitud:

- Los BLOB almacenados coincidieron byte a byte con los payloads de entrada; los offsets fueron absolutos y coherentes; la reconstrucción concatenando payload + terminador en orden de offset fue **exacta** (79 bytes de 79).
- Los terminadores LF/CRLF/NONE se distinguieron; la línea vacía se conservó como fila propia con offset 55, LF, next 56; los payloads repetidos compartieron hash; los 5 primeros payloads tuvieron 5 hashes distintos.
- No se usó serialización JSON intermedia para hashear ni para almacenar; `serde_json` solo se usa para validar/interpretar.
- Registros inválidos: se conservan bytes exactos, `validation_status='invalid'`, issue y checkpoint; estado `failed` no reanudable (verificado en tests y código). `RECORD_TOO_LARGE` no persiste el registro incompleto y deja checkpoint previo `in_progress` (T03).

No se detectó pérdida de bytes, normalización ni omisión de líneas vacías en los casos probados.

---

## H. Revisión de seguridad

### H.1 Rutas y almacenamiento

Pruebas T09/T13/T14 (siempre en `/tmp/opencode/audit3`):

- `store init` sobre FIFO: **no bloqueó**; devolvió exit 3 `STORE_IO_ERROR: cannot open store: disk I/O error`.
- `store init` sobre directorio: exit 3 `STORE_IO_ERROR`.
- Padre inexistente: exit 3 `STORE_IO_ERROR`.
- `store init` sobre fichero de dataset JSONL existente: exit 13 `STORE_CORRUPT: SQLite file is not a valid store: file is not a database`; el fichero **no se alteró**.
- Symlink a un almacén válido: `store verify` siguió el symlink (exit 0 `intact`). La ruta de almacén se considera explícitamente confiable; no hay resolución `openat2` para el fichero SQLite.
- `store init` sobre almacén existente con permisos `0444`: devolvió `OK store aegis.store/v1` (no necesitó escribir); un `ingest` posterior sobre almacén de solo lectura falló correctamente con exit 20 `STORE_WRITE_ERROR: attempt to write a readonly database`. Es una observación de usabilidad, no corrupción.
- **T14:** `store init data.jsonl` sobre una ruta de dataset inexistente crea allí el almacén; luego `ingest --store` con el mismo archivo como dataset lee los bytes de la propia base SQLite como JSONL, persiste un registro inválido de 118 bytes en esa misma base y devuelve exit 11; `verify` da `intact` (ingestión `failed`). No hay corrupción de esquema en la prueba, pero es una combinación de rutas confusas y evitable (AUDIT3-007).
- El dataset sigue abriéndose con `DatasetRoot::open_file` (`openat2`/fallback `O_NOFOLLOW` + `fstat` regular); no se encontró escape de raíz en las pruebas existentes ni en las de auditoría. La raíz y el almacén son rutas confiables del operador; hardlinks/mounts siguen fuera del modelo de amenazas.

### H.2 Dependencias y calidad

- Directas: `blake3 1.8.9` (default std), `clap 4.6.10` derive, `jsonschema 0.66.1` default-features=false, `rusqlite 0.44.0` default-features=false features `bundled` (SQLite embebido `libsqlite3-sys 0.41.0`), `rustix 1.1.6` fs, `serde 1.0.230`, `serde_json 1.0.157`, `thiserror 2.0.21`; dev `assert_cmd`, `predicates`, `tempfile`.
- `Cargo.lock`: **120 paquetes**; árbol normal Linux `x86_64-unknown-linux-gnu`: **84** entradas únicas. `cargo metadata --locked --format-version 1` confirmó las features anteriores.
- `cargo tree --duplicates --locked`: duplicados de proc-macro `syn` v2.0.119 y v3.0.10 por cadenas independientes (`jsonschema`/`strum_macros` y `clap_derive`/`serde_derive`). No entra runtime innecesario conocido; no hay Tokio/reqwest/hyper/OpenSSL/rustls en el árbol normal.
- Licencias del grafo revisadas en Fase 3: expresiones permisivas (MIT/Apache/BSD/Unlicense/Zlib/Unicode/CC0); alternativa LGPL de `r-efi` no entra en Linux. Esto es revisión de metadatos de licencia, no auditoría de vulnerabilidades.
- `cargo-audit`, `cargo-deny`, `gitleaks` y `trivy` **no están instalados**; no se ejecutaron ni instalaron. No se declara seguridad de dependencias por compilar.

### H.3 Modelo de amenazas y límites

- Confianza: código/binario, `--root`, `--store` y sistema local; no confiable: ruta relativa del dataset, bytes JSONL.
- Sin firma/MAC, sin cifrado en reposo, sin autenticación de usuarios, sin control de acceso más allá del SO, sin protección frente a un atacante que controle la base o el proceso.
- Sin detección de cambios concurrentes durante la lectura/reanudación; el descriptor abierto no congela el contenido del archivo.
- Sin aislamiento de mounts/hardlinks; raíz symlink confiable.

---

## I. Hallazgos

### I.1 Tabla resumen

| ID | Severidad | Confianza | Estado | Categoría | Título |
|---|---|---|---|---|---|
| AUDIT3-001 | MEDIUM | HIGH | CONFIRMED | Integridad/verificación | `verify` no vincula ni recalcula configuración e identidad de la ingestión |
| AUDIT3-002 | MEDIUM | HIGH | CONFIRMED | Integridad/verificación | `verify` acepta estados `complete`/`in_progress` incoherentes con el checkpoint |
| AUDIT3-003 | MEDIUM | HIGH | CONFIRMED | Checkpoints/reanudación | La reanudación no verifica la evidencia/checkpoint existentes y puede reparar silenciosamente `last_record_hash` |
| AUDIT3-004 | MEDIUM | HIGH | CONFIRMED | SQLite/integridad | `verify` ignora registros, líneas vacías y checkpoints huérfanos |
| AUDIT3-005 | LOW | HIGH | CONFIRMED | Identidad/ingesta | Rutas lógicas equivalentes (`./`) crean ingestas y evidencia duplicadas |
| AUDIT3-006 | LOW | HIGH | CONFIRMED | SQLite/inicialización | `store init` acepta un esquema estructuralmente malformado con nombres de tabla correctos |
| AUDIT3-007 | LOW | HIGH | CONFIRMED | Seguridad operacional | No se impide que `--store` coincida con el dataset abierto |
| AUDIT3-008 | INFO | HIGH | ACCEPTED LIMITATION | Reanudación | Un cambio de igual tamaño en sufijo no procesado mezcla versiones y `verify` lo acepta |
| AUDIT3-009 | INFO | HIGH | ACCEPTED LIMITATION | Criptografía | BLAKE3 sin clave permite sustitución coordinada de evidencia/hashes y `verify` intacto |

### I.2 Detalle de hallazgos

#### AUDIT3-001 — `verify` no vincula configuración e identidad de la ingestión

- **Severidad/confianza/estado:** MEDIUM / HIGH / CONFIRMED.
- **Categoría:** integridad de metadatos y verificación.
- **Archivos/funciones/líneas:** `src/store.rs`, `Store::verify` (~755-786), `verify_ingestion` (~1397-1745), `IngestionRow`, `load_meta` (~808-865); `src/hashing.rs` `config_fingerprint`/`ingestion_id` (~78-101). Las líneas son aproximadas sobre el archivo actual.
- **Descripción:** `verify` carga `dataset_path`, `max_file_bytes`, `max_record_bytes`, `max_records`, `initial_source_size` y `config_fingerprint`, pero solo compara `cp.config_fingerprint == ingestion.config_fingerprint` y `cp.hash_contract`/`schema_contract` con constantes. No recalcula `config_fingerprint` desde los límites almacenados ni `ingestion_id` desde `dataset_path` + fingerprint; no valida `initial_source_size`, `failure_message` ni los campos de configuración contra nada. Una edición de esas columnas en SQLite no produce ningún issue.
- **Precondiciones:** acceso de escritura a la base SQLite (corrupción/manipulación local); no se requiere acceso al archivo fuente.
- **Impacto:** `store verify` informa `intact` (exit 0) con metadatos de identidad/configuración manipulados; la evidencia y la reanudación pueden usar límites/identidad que no corresponden a la configuración que produjo la ingestión. No altera los bytes de evidencia, pero rompe la garantía de consistencia de metadatos.
- **Reproducción:** ingerir `data.jsonl` en un almacén temporal; con SQLite ejecutar `UPDATE ingestions SET max_record_bytes=1, dataset_path='renamed.jsonl', initial_source_size=999;` y ejecutar `aegis store verify store.db --format json`.
- **Evidencia observada (T02):** antes: `dataset_path=data.jsonl`, `max_record_bytes=1048576`, `initial_source_size=16`, `config_fingerprint=blake3:0c3d…`; después de la edición: `verify` devolvió `exit=0`, `{"status":"intact",...,"issues":[]}`.
- **Corrección recomendada:** guardar/derivar la configuración canónica y recalcular `config_fingerprint` en `verify`; recalcular `ingestion_id` desde ruta canónica + fingerprint; verificar `initial_source_size` frente al tamaño/offset esperado; si se guardan límites como columnas, comprobar que su combinación produce el fingerprint almacenado y que coincide con el de checkpoint. Alternativa: no duplicar configuración mutable en columnas o versionarla con hash de manifiesto.
- **Test regresión propuesto:** parametrizado para cada columna (`max_*`, `dataset_path`, `config_fingerprint`, `initial_source_size`, `failure_message`): tras `UPDATE`, `verify` debe devolver `metadata_inconsistent`/`corrupt` con issue específico y exit no-cero.

#### AUDIT3-002 — `verify` acepta estados de completitud incoherentes con el checkpoint

- **Severidad/confianza/estado:** MEDIUM / HIGH / CONFIRMED.
- **Categoría:** integridad de estado/checkpoint.
- **Archivos/funciones/líneas:** `src/store.rs`, `verify_ingestion` estado `IngestionState` (~1711-1745) y lectura de `initial_source_size` (~762); `validate_checkpoint_on_resume` (~996-1035).
- **Descripción:** el bloque de verificación de estado solo comprueba que `status`/`complete`/`failure_code`/`invalid_records` sean coherentes entre sí. No exige que una ingestión `complete` haya alcanzado `next_offset == initial_source_size` (o el EOF lógico) ni que `in_progress` no tenga ya el checkpoint final; tampoco comprueba que `complete` no tenga un checkpoint anterior al tamaño inicial. En T03, una ingestión `in_progress` con checkpoint en offset 3 sobre un archivo de 10 bytes se convirtió en `status='complete', complete=1` por SQL y `verify` la aceptó como intacta. En T10, cambiar `complete` a `in_progress` en un almacén completo también pasó como intacto.
- **Precondiciones:** corrupción/edición de las columnas de estado en SQLite o estado fabricado por una herramienta externa; no ocurre en el flujo normal de `process_batch` (que escribe estado y checkpoint en la misma transacción).
- **Impacto:** un almacén puede presentar una ingestión “completa” con evidencia truncada o un estado imposible según el contrato de transacción sin que `verify` lo denuncie. Riesgo de confiar en un dataset incompleto o de no detectar manipulación de estado.
- **Reproducción T03:** ingerir `{}\n123456\n` con `--max-record-bytes 4` (deja `in_progress` con checkpoint offset 3/1 registro); ejecutar `UPDATE ingestions SET status='complete', complete=1, failure_code=NULL, failure_message=NULL;` y `store verify --format json`.
- **Evidencia observada:** `verify` devolvió `exit=0`, `{"status":"intact","issues":[]}` con `initial_source_size=10` y checkpoint `next_offset=3`, `record_count=1`.
- **Corrección recomendada:** definir invariantes de estado en `verify`: `complete` exige `failure_code IS NULL`, sin registros inválidos, `checkpoint.next_offset == initial_source_size` (y idealmente hash de archivo completo/registro final coherente); `in_progress` no debe tener un checkpoint final salvo política explícita; `failed` debe tener consistencia entre `failure_code`, `failure_message` y el registro inválido. Documentar si `in_progress` con checkpoint al EOF es un estado recuperable legítimo; si lo es, no marcarlo como error pero exigir que el contrato lo diga.
- **Test regresión propuesto:** construir almacén parcial con `RECORD_TOO_LARGE`, forzar `complete=1` y afirmar `metadata_inconsistent`/`corrupt`; probar estado `in_progress` con checkpoint final y estado `failed` sin registro inválido.

#### AUDIT3-003 — La reanudación no valida checkpoint/evidencia existentes y repara silenciosamente `last_record_hash`

- **Severidad/confianza/estado:** MEDIUM / HIGH / CONFIRMED.
- **Categoría:** checkpoints, reanudación e integridad.
- **Archivos/funciones/líneas:** `src/store.rs`, `validate_checkpoint_on_resume` (~978-1036), `ingest_file_inner` resume (~551-594), `update_checkpoint` (~1281-1303).
- **Descripción:** la validación de reanudación comprueba fingerprint de checkpoint, contratos, rangos, que `record_count`/`empty_line_count` coinciden con el número de filas y que los límites no son menores. No verifica `last_record_hash` frente al último registro, ni recalcula los hashes de los registros/líneas vacías existentes, ni valida que la evidencia persistida y su checkpoint sean un prefijo íntegro. Al reanudar copia `last_record_hash` del checkpoint y, si procesa al menos un registro nuevo, `update_checkpoint` lo sobrescribe con el hash del último registro nuevo. Si no hay registros nuevos, conserva el hash corrupto pero marca `complete`.
- **Precondiciones:** almacén en estado `in_progress` con evidencia/checkpoint existentes; corrupción o manipulación de `checkpoints.last_record_hash` o de hashes de filas ya persistidas; archivo fuente con sufijo aún no procesado (o EOF) que pasa las comprobaciones de tamaño/prefijo.
- **Impacto:** se viola la garantía documentada de “rechazar checkpoint corrupto” y de que `verify` no repara nada: la reanudación puede convertir un almacén que `verify` habría considerado `checkpoint_invalid` en un almacén `complete` que `verify` declara `intact`, ocultando la manipulación previa del checkpoint. Si el daño está en la evidencia ya persistida, la ingesta devuelve éxito (exit 0/complete) sobre un almacén que seguirá siendo corrupto; el fallo solo se ve si el operador ejecuta `verify` después.
- **Reproducción T05:** generar almacén parcial con 1 registro y checkpoint consistente; `UPDATE checkpoints SET last_record_hash='blake3:000…';`; ejecutar `aegis ingest --root root --store B.db --format json data.jsonl` (archivo con 2 líneas); luego `store verify`.
- **Evidencia observada:** T05 ingesta `exit=0 status=complete resumed=true`, checkpoint final con `last_record_hash` recalculado y `verify` `exit=0 status=intact`. T05b con `records.payload_hash` corrupto: ingesta `exit=0 status=complete`, luego `verify` `exit=13 status=corrupt` con `RECORD_PAYLOAD_HASH_MISMATCH`.
- **Corrección recomendada:** antes de reanudar, verificar el estado persistido completo (reutilizar la lógica de `verify`/validación de prefijo o una comprobación específica de evidencia y checkpoint): comprobar `last_record_hash` contra el último registro, recalcular hashes de todas las filas existentes, validar offsets/índices/líneas/contadores y prefijo reconstruido; rechazar con `INTEGRITY_CHECKPOINT_INVALID`/`INTEGRITY_CORRUPT` sin escribir ni completar. No permitir que una reanudación sobrescriba un checkpoint corrupto.
- **Test regresión propuesto:** ampliar unitarias de reanudación: corromper `last_record_hash`, `payload_hash`, `record_hash`, `prefix_hash` y línea/offset de evidencia previa; cada caso debe rechazar la reanudación antes de cualquier `UPDATE` y dejar el estado/bytes intactos; repetir con EOF sin registros nuevos.

#### AUDIT3-004 — `verify` ignora filas huérfanas de evidencia/checkpoint

- **Severidad/confianza/estado:** MEDIUM / HIGH / CONFIRMED.
- **Categoría:** SQLite/integridad referencial.
- **Archivos/funciones/líneas:** `src/store.rs`, `Store::verify` (~755-786), `load_meta` (~853-863), DDL `FOREIGN KEY` (~34-130) y `apply_pragmas` (~789-806).
- **Descripción:** `verify` itera únicamente las filas de `ingestions` y para cada una consulta `records`, `empty_lines` y `checkpoints` con `WHERE ingestion_id = ?`. No ejecuta `PRAGMA foreign_key_check`, no cuenta filas totales por tabla ni detecta filas cuyo `ingestion_id` no existe. Las FK están declaradas y se activan por conexión, pero una base manipulada con `foreign_keys=OFF` o restaurada/corrupta puede contener huérfanos.
- **Precondiciones:** escritura en SQLite con FKs desactivadas o corrupción que respeta constraints; no ocurre a través de `Store` normal.
- **Impacto:** `store verify` puede declarar `intact` un almacén con evidencia extra invisible (registros, líneas vacías o checkpoints no asociados), y `records_checked` no refleja todas las filas. Es un bypass de detección de inconsistencias referenciales.
- **Reproducción T04:** sobre un almacén válido, `PRAGMA foreign_keys=OFF;` insertar en `records` una fila con `ingestion_id='ing_orphan_…'` y valores válidos, una fila en `empty_lines` y una en `checkpoints`; cerrar y ejecutar `store verify --format json`.
- **Evidencia observada:** `exit=0`, `{"status":"intact","ingestions_checked":1,"records_checked":1,"issues":[]}`; los tres huérfanos no se mencionan.
- **Corrección recomendada:** en `verify`, ejecutar `PRAGMA foreign_key_check` (o consultas `NOT EXISTS`/`LEFT JOIN` por tabla) y reportar `METADATA_INCONSISTENT`/`ORPHAN_*` con identificación de tabla/clave; además comprobar que no hay filas con `ingestion_id` nulo/ajeno en todas las tablas hijas. Considerar también `PRAGMA integrity_check`/`quick_check` para corrupción estructural de páginas si el coste es aceptable.
- **Test regresión propuesto:** insertar un huérfano en cada tabla con FKs desactivadas y comprobar que `verify` falla y lista los huérfanos; comprobar que una base sin huérfanos sigue intacta.

#### AUDIT3-005 — Rutas lógicas equivalentes duplican ingestas y evidencia

- **Severidad/confianza/estado:** LOW / HIGH / CONFIRMED.
- **Categoría:** identidad de dataset / normalización.
- **Archivos/funciones/líneas:** `src/store.rs` `ingest_file_inner` (~504-511), `validate_dataset_identifier` (~1311-1324), `src/hashing.rs` `ingestion_id` (~93-101), `src/safe_path.rs` `validate_relative_path` (~271-299).
- **Descripción:** `safe_path::validate_relative_path` permite un prefijo `.` inicial (`./input.jsonl`, `././dir/input.jsonl`). `Store` usa la cadena original `relative` como `dataset_path` y como entrada de `ingestion_id` sin canonicalizarla. Por tanto, el mismo archivo bajo la misma raíz puede registrarse como dos datasets lógicos distintos (`data.jsonl` y `./data.jsonl`), con dos `ingestion_id`, dos checkpoints y evidencia duplicada. `verify` lo considera válido.
- **Precondiciones:** operador invoca `aegis ingest` con dos representaciones equivalentes de la misma ruta relativa y el mismo almacén.
- **Impacto:** confusión de identidad, evidencia duplicada y posibilidad de saltarse la regla de unicidad/“ingestión completa duplicada” sin manipular la base. No corrompe bytes, pero invalida la afirmación de que `dataset_path` identifica un dataset lógico único.
- **Reproducción T07:** ingerir `data.jsonl` y luego `./data.jsonl` con el mismo `--root`/`--store` y configuración.
- **Evidencia observada:** ambas ingestas `exit=0 status=complete`; `SELECT ingestion_id,dataset_path FROM ingestions` mostró dos filas (`data.jsonl` y `./data.jsonl`) con IDs distintos; `records` total 2; `verify` `intact`, `ingestions_checked=2`.
- **Corrección recomendada:** normalizar la ruta lógica antes de calcular `ingestion_id` y de almacenar `dataset_path` (por ejemplo, eliminar componentes `.` iniciales y rechazar `.` no canónicos), o almacenar una columna `normalized_dataset_path UNIQUE` adicional. Mantener consistencia con `DatasetRoot::open_file`.
- **Test regresión propuesto:** ingerir la misma fuente con `data.jsonl` y `./data.jsonl`; la segunda debe ser rechazada como `INGESTION_ALREADY_COMPLETE` o por ruta duplicada, y nunca crear dos ingestas.

#### AUDIT3-006 — `store init` acepta un esquema estructuralmente malformado

- **Severidad/confianza/estado:** LOW / HIGH / CONFIRMED.
- **Categoría:** inicialización/versionado de esquema.
- **Archivos/funciones/líneas:** `src/store.rs` `load_meta` (~808-865), `Store::init` (~400-450).
- **Descripción:** `load_meta` valida el contenido de `schema_meta` y que existan cuatro tablas con los nombres esperados, pero no inspecciona columnas, tipos, PK, FK, `CHECK` ni SQL de creación. Un archivo SQLite con `schema_meta` correcta y tablas homónimas vacías/malformadas se acepta: `store init` imprime `OK store aegis.store/v1` y devuelve 0; `verify` posterior falla como `STORE_CORRUPT` al consultar columnas inexistentes.
- **Precondiciones:** archivo SQLite fabricado/corrupto o base de otro programa que reutilice los nombres de tabla; `store init` sobre ese archivo.
- **Impacto:** falso positivo de inicialización; el operador cree que el almacén es válido hasta la siguiente operación. No sobrescribe datos ni marca evidencia como intacta, y `verify` acaba detectando el fallo como corrupción, pero la validación de esquema no cumple “no marcar una base arbitraria como válida”.
- **Reproducción T01:** crear con `sqlite3` `schema_meta` válida y `CREATE TABLE ingestions(x TEXT); checkpoints(x); records(x); empty_lines(x);`; ejecutar `aegis store init bad.db`.
- **Evidencia observada:** `exit=0 stdout=OK store aegis.store/v1`; `store verify` posterior `exit=13 status=corrupt issue STORE_CORRUPT (no such column: ingestion_id)`.
- **Corrección recomendada:** almacenar en `schema_meta` una versión/DDL fingerprint y/o verificar `sqlite_master.sql`/columnas/PK/FK mediante `PRAGMA table_info`, `foreign_key_list`, `index_list` e `index_info`; rechazar con `STORE_CORRUPT`/`STORE_INCOMPATIBLE_VERSION` cualquier esquema que no coincida exactamente con `aegis.store/v1`.
- **Test regresión propuesto:** bases con tablas homónimas sin columnas, con columnas de más/menos, sin PK/FK o con constraints alteradas; todas deben fallar en `store init` y `store open`.

#### AUDIT3-007 — `--store` puede coincidir con el dataset abierto

- **Severidad/confianza/estado:** LOW / HIGH / CONFIRMED.
- **Categoría:** seguridad operacional / confusión de rutas confiables.
- **Archivos/funciones/líneas:** `src/cli.rs` `run_ingest_command` (apertura de dataset y `Store::open`), `src/store.rs` `Store::init`/`ingest_file`; no hay comprobación de que la ruta física del almacén difiera del archivo de dataset abierto.
- **Descripción:** si se ejecuta `store init` sobre una ruta de dataset inexistente y luego se ingiere esa misma ruta como dataset con `--store` igual, el lector JSONL lee los bytes de la propia base SQLite y el escritor abre la misma base para persistir la ingestión. En T14 esto produjo una ingestión `failed` con un registro inválido de 118 bytes (bytes del fichero SQLite) persistido en la misma base; `verify` reportó `intact` porque la ingestión fallida era internamente coherente. No se detectó corrupción de esquema en la prueba, pero el comportamiento es confuso y potencialmente peligroso con archivos más grandes o concurrencia de lectura/escritura.
- **Precondiciones:** usuario proporciona `--store` y `REL_PATH` que resuelven al mismo fichero; la ruta del almacén es explícitamente confiable, pero la coincidencia no está prohibida.
- **Impacto:** evidencia sin sentido (la base como dataset), consumo de bytes de la base en `records`, y posible interferencia lectura/escritura sobre el mismo fichero SQLite; no es una escalada de privilegios dentro del modelo de confianza, pero es un footgun de integridad.
- **Reproducción T14:** en temp dir: `aegis store init root/data.jsonl`; luego `aegis ingest --root root --store root/data.jsonl --format json data.jsonl`; `verify`.
- **Evidencia observada:** init `exit=0`; ingest `exit=11` con `RECORD_UTF8_INVALID payload_len=118`; `verify` `exit=0 status=intact`, `records_checked=1`.
- **Corrección recomendada:** al abrir dataset y almacén, comparar identidad física (`dev`/`ino` o `fstat` de descriptores) y rechazar si son el mismo fichero; documentar que `--store` debe estar fuera del dataset. No usar solo comparación de cadenas (symlinks/`..`).
- **Test regresión propuesto:** intentar ingerir con `--store` igual al archivo de dataset (directo y vía symlink) y exigir error explícito antes de leer/persistir; comprobar que la base no cambia.

#### AUDIT3-008 — Cambio de sufijo no procesado de igual tamaño mezcla versiones (ACCEPTED LIMITATION)

- **Severidad/confianza/estado:** INFO / HIGH / ACCEPTED LIMITATION (confirmado experimentalmente).
- **Categoría:** reanudación / consistencia de snapshot.
- **Archivos/funciones/líneas:** `src/store.rs` `ingest_file_inner` (~545-574), `validate_checkpoint_on_resume` (~1038-1058); documentación `docs/phase3/checkpoint-and-resume.md` §4.
- **Descripción:** la reanudación compara tamaño inicial y `prefix_hash` del prefijo ya procesado, pero no un hash del archivo completo ni una copia sellada. Un cambio en bytes del sufijo no procesado que conserve tamaño y prefijo es aceptado como continuación legítima. T06 cambió `{"b":2}\n` por `{"b":3}\n` en el sufijo de un archivo parcial; la reanudación completó con el registro nuevo y `verify` quedó intacto; el resultado combina bytes del prefijo antiguo con bytes del sufijo nuevo.
- **Precondiciones:** ingestión `in_progress`; modificación externa del sufijo no procesado antes de reanudar, mismo tamaño total y prefijo procesado idéntico.
- **Impacto:** la evidencia final no corresponde a una única versión del archivo fuente, sino a una mezcla; no se detecta. Está reconocido como limitación en la documentación (“cambio en el sufijo no procesado con igual tamaño y prefijo no detectable”), pero conviene explicitar el riesgo de mezcla y las alternativas.
- **Reproducción T06:** fabricar parcial con primera línea procesada y archivo de 16 bytes; cambiar la segunda línea `{"b":2}` a `{"b":3}` (mismo tamaño); reanudar; inspeccionar payloads en SQLite.
- **Evidencia observada:** `exit=0 status=complete resumed=true`; payloads almacenados `[(0,b'{"a":1}'),(8,b'{"b":3}')]`; `verify` `intact`.
- **Alternativas propuestas (no implementadas):** (a) calcular y guardar `full_source_hash` al abrir la fuente (coste de segunda lectura/hash por ingestión; detecta cualquier cambio de contenido, también de sufijo); (b) mantener un descriptor/snapshot estable o copia sellada temporal y verificar identidad/inodo/tamaño/hash antes de reanudar (coste de almacenamiento/gestión de snapshots; no protege cambios concurrentes si el FS modifica el inodo); (c) exigir fuente inmutable/control de concurrencia y registrar el riesgo operacional. La opción (a) es la más simple para el modelo local; ninguna se implementó en esta auditoría.

#### AUDIT3-009 — BLAKE3 sin clave permite sustitución coordinada (ACCEPTED LIMITATION)

- **Severidad/confianza/estado:** INFO / HIGH / ACCEPTED LIMITATION.
- **Categoría:** autenticidad criptográfica.
- **Archivos/funciones/líneas:** `src/hashing.rs` (todas las funciones), `src/store.rs` `verify`; documentación `docs/decisions/0017-persistent-evidence-store.md`, `docs/phase3/security-review.md`.
- **Descripción:** los hashes no usan clave ni firma. Quien pueda reescribir todas las filas de evidencia y los hashes/checkpoint de forma coordinada puede hacer que `verify` devuelva `intact`. T12 copió la evidencia y el checkpoint de un almacén A (`{"a":1}`, `{"b":2}`) sobre otro B del mismo tamaño/configuración (`{"a":9}`, `{"b":8}`); `verify` de la copia resultante devolvió `intact`.
- **Precondiciones:** acceso de escritura arbitrario a SQLite.
- **Impacto:** no hay autenticidad ni cadena de custodia frente a un atacante con control de la base; la detección es de corrupción/errores inconsistentes, no de fraude coordinado.
- **Reproducción T12:** crear A y B con mismo `dataset_path`/límites y distinto contenido del mismo tamaño; copiar `records` y campos de `checkpoints` de A a T (copia de B); `verify` T.
- **Evidencia observada:** `exit=0 status=intact`; payloads almacenados `{"a":1}`, `{"b":2}`.
- **Corrección futura (fuera de Fase 3):** MAC con clave gestionada fuera del almacén, firma asimétrica (por ejemplo, clave de firma separada) o anclaje externo append-only/transparencia; documentar que `intact` no equivale a autenticado. No es un bug de implementación; la documentación ya lo reconoce.

### I.3 Hipótesis investigadas no reproducidas / descartadas

- **Ambigüedad de concatenación en hashes:** descartada por inspección; hay dominios distintos, `u64be(len)` para payload/cadenas y código de terminador fijo.
- **Normalización/pérdida de bytes JSON:** no reproducida; T08 demostró bytes exactos, hashes distintos para formas JSON distintas y reconstrucción exacta.
- **Fallo de atomicidad normal en `process_batch`:** no reproducido por inspección; evidencia y checkpoint se escriben en la misma transacción y las pruebas existentes de interrupción tras commit pasan. No se probó corte eléctrico.
- **Bloqueo de `store init` en FIFO:** no reproducido; devolvió error 3 sin bloquear en <3 s. `store init` sobre directorio/padre inexistente también falla limpiamente.
- **Sobrescritura de dataset existente por `store init`:** no reproducida; un fichero JSONL existente fue rechazado como `STORE_CORRUPT` y permaneció intacto.
- **`verify` repara o reescribe bytes corruptos:** no reproducido; T10/T13 mantuvieron bytes alterados y fichero sin cambios.

---

## J. Matriz de pruebas adversariales

Todas las pruebas T se ejecutaron contra el binario release existente y bases/datasets temporales en `/tmp/opencode/audit3`; no se añadieron al repositorio. Las pruebas del proyecto se ejecutaron con `cargo test --locked` (143 en verde).

| ID | Objetivo | Preparación / operación | Esperado | Observado | Conclusión |
|---|---|---|---|---|---|
| T01 | Init con esquema malformado | SQLite con `schema_meta` válida y 4 tablas homónimas de una columna; `store init`, `verify` | Rechazar init o marcar incompatible | `init` exit 0 “OK store”; `verify` exit 13 `STORE_CORRUPT` por columna ausente | **Falla** (AUDIT3-006) |
| T02 | Tamper de configuración/identidad | Ingestión normal; `UPDATE ingestions SET max_record_bytes=1,dataset_path='renamed.jsonl',initial_source_size=999`; `verify` | `intact` no; issue de metadatos | `verify` exit 0 `intact`, 0 issues | **Falla** (AUDIT3-001) |
| T03 | `complete` con checkpoint incompleto | Ingestión con `RECORD_TOO_LARGE` deja offset 3/10; forzar `status='complete',complete=1`; `verify` | Detectar inconsistencia de completitud | `verify` exit 0 `intact`, 1 registro | **Falla** (AUDIT3-002) |
| T04 | Huérfanos ignorados | `PRAGMA foreign_keys=OFF`; insertar huérfanos en `records`, `empty_lines`, `checkpoints`; `verify` | Detectar huérfanos | `verify` exit 0 `intact`, `records_checked=1` | **Falla** (AUDIT3-004) |
| T05 | Reanudar con `last_record_hash` corrupto | Almacén parcial de 1 registro; `last_record_hash=blake3:000…`; reanudar archivo de 2 líneas; `verify` | Rechazar checkpoint corrupto; no sobrescribir | Ingesta exit 0 `complete resumed=true`; `verify` exit 0 `intact` con hash nuevo | **Falla** (AUDIT3-003) |
| T05b | Reanudar con `payload_hash` previo corrupto | Parcial; corromper `records.payload_hash` del registro 0; reanudar; `verify` | Rechazar reanudación o no devolver éxito | Ingesta exit 0 `complete`; `verify` posterior exit 13 `RECORD_PAYLOAD_HASH_MISMATCH` | **Falla** (AUDIT3-003) |
| T06 | Cambio de sufijo mismo tamaño | Parcial; cambiar `{"b":2}`→`{"b":3}`; reanudar; `verify`; leer payloads | Rechazar o advertir mezcla | Ingesta exit 0 complete; payloads mezclados `{"a":1}`,`{"b":3}`; `verify` intact | **Limitación aceptada** (AUDIT3-008) |
| T07 | Rutas equivalentes | Ingerir `data.jsonl` y luego `./data.jsonl` en el mismo store; consultar ingestas y `verify` | Una identidad lógica / rechazo duplicado | 2 ingestas/IDs, 2 registros, `verify` intact | **Falla** (AUDIT3-005) |
| T08 | Bytes exactos, hashes y reconstrucción | Dataset con LF/CRLF/NONE, vacía, espacios, `\u0061`, Unicode, repetido; ingerir; consultar BLOB/hashes; reconstruir | Bytes exactos, hashes distintos, reconstrucción exacta | 7 registros + 1 vacía; 5 hashes distintos en 5 formas; repetido mismo hash; reconstrucción 79/79 exacta; verify intact | **PASA** |
| T09 | Rutas de almacenamiento | FIFO (timeout 3 s), directorio, padre inexistente, fichero dataset existente, symlink, `store==dataset` | Fallo limpio sin bloquear/sobrescribir; symlink confiable documentado | FIFO exit 3 sin bloqueo; directorio/padre exit 3; dataset existente exit 13 intacto; symlink verify OK; `store==dataset` caso T14 | **PASA con observaciones** (AUDIT3-007/T14) |
| T10 | Matriz de manipulación SQLite | Copias con backup; alterar payload, hashes, offsets, contadores, línea, terminador, config, borrar registro/checkpoint, estado; `verify` | Detección estructurada, exit correcto, sin reparar | Payload/hash/record hash → 13; prefix/checkpoint → 15; offset/count/line/delete → 14/15; config/estado in_progress → **0 intact**; sin reparación | **PASA en su mayoría; fallos 001/002** |
| T11 | Manipular/eliminar `empty_lines` | Copia con dataset que incluye línea vacía; cambiar terminador LF→CRLF y borrar fila; `verify` | Detectar framing/falta de línea | Terminador: exit 15 `FRAME_OFFSET_MISMATCH`, `CHECKPOINT_PREFIX_HASH_MISMATCH`; borrado: exit 15 con `EMPTY_LINE_COUNT_MISMATCH` | **PASA** |
| T12 | Sustitución coordinada no autenticada | Dos stores mismo tamaño/config con contenidos distintos; copiar evidencia/checkpoint de A a copia de B; `verify` | `intact` esperado por BLAKE3 sin clave y documentado | Exit 0 `intact`, payloads de A | **Limitación aceptada** (AUDIT3-009) |
| T13 | Solo lectura / no mutación | Store 0444; `verify` y comparar bytes; `store init`; ingest nuevo dataset | Verify no altera; init/ingest fallan si no se puede escribir | Verify exit 0, bytes iguales; init exit 0 (sin escritura); ingest read-only exit 20 `STORE_WRITE_ERROR` | **PASA con observación** (init no comprueba permisos de escritura) |
| T14 | Store coincide con dataset | `store init root/data.jsonl`; luego `ingest --store root/data.jsonl data.jsonl`; `verify` | Rechazar combinación o comportamiento seguro | Ingesta exit 11, registro inválido de bytes SQLite persistido en la misma base; verify intact | **Falla operacional** (AUDIT3-007) |
| V01 | Validación oficial | `cargo fmt --check`, `clippy -D warnings`, `test --locked`, `build --release --locked` | Todo verde | 143 tests passed, clippy/fmt/build OK; `git diff --check` sin diff por árbol sin versionar | **PASA** |

---

## K. Recomendaciones

### MUST FIX BEFORE PHASE 4

1. **AUDIT3-001:** hacer que `verify` recalcule/vincule `config_fingerprint`, `dataset_path`/`ingestion_id`, límites y `initial_source_size`; añadir issues y tests de manipulación de cada campo.
2. **AUDIT3-002:** imponer invariantes de completitud (`complete` ⇔ checkpoint final/EOF y sin fallos; `in_progress` vs checkpoint final; `failed` coherente) o documentar explícitamente el estado recuperable y no presentarlo como inconsistente.
3. **AUDIT3-003:** validar la evidencia y el checkpoint existentes antes de reanudar (`last_record_hash`, hashes de filas, contadores/offsets/índices/prefijo); rechazar sin escribir y eliminar cualquier posibilidad de reparación silenciosa de checkpoint.
4. **AUDIT3-004:** detectar huérfanos en `records`, `empty_lines` y `checkpoints` mediante `PRAGMA foreign_key_check`/consultas explícitas y reportarlos en `verify`.

### SHOULD FIX

5. **AUDIT3-005:** canonicalizar la ruta lógica del dataset antes de `ingestion_id`/`dataset_path` (o añadir ruta normalizada única) y probar `./`/representaciones equivalentes.
6. **AUDIT3-006:** validar la estructura real del esquema (columnas/PK/FK/CHECK/DDL fingerprint), no solo nombres de tabla.
7. **AUDIT3-007:** rechazar que `--store` y el dataset resuelvan al mismo fichero (comparar `dev`/`ino` de descriptores); añadir test directo y por symlink.
8. **Observación T13:** decidir si `store init` debe comprobar permisos de escritura al abrir un almacén existente (hoy devuelve OK aunque luego `ingest` falle con 20); documentar o comprobar.
9. **`verify` realmente read-only:** considerar abrir en solo lectura (`SQLITE_OPEN_READ_ONLY`/`immutable`) para `verify`/`inspect` y no aplicar `journal_mode=WAL` en esas rutas; confirmar que no se modifican bytes/WAL.

### ACCEPTED

- **AUDIT3-008** (cambio de sufijo no procesado de igual tamaño): documentar explícitamente el riesgo de mezcla de versiones y mantener la decisión de limitación para el modelo local; considerar `full_source_hash` o snapshot en una fase posterior.
- **AUDIT3-009** (BLAKE3 sin clave): mantener la documentación clara de que `intact` no es autenticidad; no presentar `verify` como prueba frente a un atacante con control total de la base.
- Confianza de `--root`/`--store`, symlinks de raíz/almacén, mounts/hardlinks y ausencia de firma/cifrado: límites del modelo de amenazas declarado.

### FUTURE WORK

- MAC/firma asimétrica o anclaje append-only/transparencia para autenticidad; clave fuera del almacén.
- Hash del archivo completo o snapshot sellado para reanudación sin mezcla; detección de modificación concurrente (file watcher/lease/lock o aviso de inmutabilidad).
- `cargo-audit`/`cargo-deny`/`gitleaks`/`trivy` en CI cuando estén disponibles; fuzzing/proptest de parser JSONL/SQLite y benchmarks de lotes; pruebas de fallo real con inyección de errores de disco/SQLite.
- Validación de `PRAGMA integrity_check`/`quick_check` y verificación estructural de SQLite si se quiere cubrir corrupción de páginas.

---

## L. Decisión final

**GO WITH CONDITIONS.**

Fase 3 proporciona una base sólida para la conservación exacta de bytes, hashing versionado, transacciones y detección de corrupción directa; las 143 pruebas del proyecto pasan y T08/T10/T11 confirman las garantías principales. Sin embargo, **no debe comenzar Fase 4 sin corregir antes las condiciones MUST FIX**:

1. `verify` debe detectar manipulación de configuración/identidad (`AUDIT3-001`).
2. `verify` debe detectar estados `complete`/`in_progress` incoherentes con el checkpoint (`AUDIT3-002`).
3. La reanudación debe rechazar checkpoint/evidencia corruptos sin sobrescribirlos ni repararlos silenciosamente (`AUDIT3-003`).
4. `verify` debe detectar filas huérfanas (`AUDIT3-004`).

Las condiciones LOW (`AUDIT3-005`–`007`) y las observaciones de solo lectura/init deben abordarse antes de considerar Fase 3 lista para producción, pero no bloquean por sí solas una fase de replay si los cuatro MUST FIX están cerrados y probados. Las limitaciones `AUDIT3-008`/`009` son aceptadas y están documentadas.

**No se ha modificado la implementación ni ningún otro archivo en esta auditoría. Queda pendiente autorización explícita antes de aplicar correcciones.**

---

## M. Resolución Fase 3.1 (2026-12-15)

Se autorizó la corrección de los cuatro hallazgos obligatorios y la evaluación de los secundarios. El informe original anterior se conserva sin cambios; esta sección registra el estado tras Fase 3.1.

| ID | Estado Fase 3.1 | Corrección y evidencia |
|---|---|---|
| AUDIT3-001 | **FIXED** | `verify_ingestion` recalcula `config_fingerprint`, `ingestion_id`, valida `dataset_path`, `initial_source_size` y metadatos de fallo. T02 pasa de exit 0 `intact` a exit 14 `metadata_inconsistent`; tests `verify_detects_ingestion_metadata_tampering`, `verify_detects_tampered_ingestion_id_with_repointed_children` |
| AUDIT3-002 | **FIXED** | `complete` exige checkpoint en EOF (`COMPLETE_CHECKPOINT_NOT_AT_EOF`); `failed` exige un registro inválido y fallo coincidente (`FAILURE_METADATA_MISMATCH`); se documenta y prueba que `in_progress` con checkpoint al EOF es recuperable legítimo. T03 pasa a exit 14; tests `verify_detects_impossible_completion_and_failure_states`, `in_progress_with_final_checkpoint_is_recoverable_not_corrupt` |
| AUDIT3-003 | **FIXED** | La reanudación ejecuta verificación íntegra de la evidencia/checkpoint persistidos antes de escribir: T05 → exit 15 `INTEGRITY_CHECKPOINT_INVALID` conservando `last_record_hash`; T05b → exit 13 `STORE_CORRUPT` conservando `payload_hash`, estado `in_progress`. Tests unitarios `resume_rejects_corrupted_last_record_hash_without_rewriting_it`, `resume_rejects_corrupted_evidence_hashes_without_writing`, `resume_rejects_corrupted_record_offset_and_prefix_hash_without_repair` |
| AUDIT3-004 | **FIXED** | `verify_orphans` detecta huérfanos en `records`/`empty_lines`/`checkpoints` con `ORPHAN_*`. T04 pasa a exit 14 `metadata_inconsistent`; test `verify_detects_orphan_records_empty_lines_and_checkpoints`; no se borran filas |
| AUDIT3-005 | **FIXED** | `canonical_dataset_path` normaliza `.` iniciales; T07 devuelve exit 18 `INGESTION_ALREADY_COMPLETE` y una sola ingestión `data.jsonl`; test `equivalent_logical_paths_do_not_create_duplicate_ingestions` |
| AUDIT3-006 | **FIXED** | `validate_schema_structure` verifica columnas/PK/FK/índices/CHECK; T01 `store init` devuelve exit 13 `STORE_CORRUPT`; test `store_init_rejects_structurally_malformed_schema` |
| AUDIT3-007 | **FIXED** | CLI compara `dev`/`ino` entre dataset y almacén; T14 devuelve exit 3 `STORE_DATASET_CONFLICT`; test `cli_ingest_rejects_store_path_that_resolves_to_the_dataset` (ruta directa y hardlink) |
| AUDIT3-008 | **ACCEPTED LIMITATION** | Sin cambio de comportamiento (T06 sigue aceptando cambio de sufijo de igual tamaño); documentado explícitamente el riesgo de mezcla y diseñadas opciones `full_source_hash`/snapshot/lease en ADR-0018 §8; no implementadas |
| AUDIT3-009 | **ACCEPTED LIMITATION** | BLAKE3 sin clave sigue permitiendo sustitución coordinada; sin firma/MAC en Fase 3.1; documentado |

**Validación Fase 3.1:** `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, `cargo test --locked` (**154 passed, 0 failed**) y `cargo build --release --locked` OK. `cargo-audit`, `cargo-deny`, `gitleaks` y `trivy` no están instalados y no se ejecutaron. Detalle completo en `docs/phase3-1/report.md`, `docs/phase3/test-matrix.md` y `docs/decisions/0018-phase3-1-integrity-hardening.md`.

---

## N. Resolution Phase 3.2 (2026-12-15)

The original findings above remain preserved. Phase 3.2 implemented a source identity contract and resolved AUDIT3-008 for new and migrated stores:

| ID | Phase 3.2 status | Resolution and evidence |
|---|---|---|
| AUDIT3-008 | **FIXED** | New `source_identities` table stores `source_contract="aegis.source.v1"` and `full_source_hash = BLAKE3("aegis.raw.source.v1\0" || full source bytes)`. Initial ingestion streams the full source before creating any row; resume streams the full source and requires both checkpoint `prefix_hash` and `full_source_hash` to match; batch commits check descriptor metadata for early mutation detection; `complete` requires the processed-byte hash to equal the stored full source hash; `verify` recomputes source hash over reconstructed complete evidence. Same-size suffix mutation, atomic replacement, hardlink mutation, concurrent modification and verification-time mutation are rejected (exit 16) without overwriting evidence; see `docs/phase3-2/test-matrix.md` (tests T3.2-01…21). Legacy migrated in-progress ingestions without source identity are explicitly non-resumable (`SOURCE_IDENTITY_UNAVAILABLE`, 16); legacy complete evidence remains verifiable. Migration is additive, transactional, preserves evidence and has retry/partial-state tests. Limitations: detection/no-silent-completion, not an OS immutable snapshot; BLAKE3 collision assumptions; extra full read pass. |
| AUDIT3-009 | **ACCEPTED LIMITATION** | Remains unchanged: unkeyed BLAKE3 does not authenticate authorship; coordinated DB rewrite still passes verify. Documented separately in `docs/phase3-2/security-review.md` and ADR-0019. |

**Decision after Phase 3.2:** original MUST FIX conditions from Phase 3.1 were fixed; AUDIT3-008 is fixed under the documented threat model. Phase 4 remains not started. See `docs/phase3-2/report.md`, `docs/decisions/0019-source-identity-and-immutability.md`.
