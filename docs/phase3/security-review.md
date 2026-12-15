# Fase 3 — Revisión de seguridad

**Fecha:** 2026-12-15  
**Alcance:** hashing BLAKE3, almacén SQLite, checkpoints/reanudación, verificación y CLI `store`/`ingest --store`. Sin firma, red, autenticación ni ejecución de entradas.

## 1. Activos y modelo de confianza

| Activo | Confianza |
|---|---|
| Código/binario `aegis` | Confiable |
| `--root` y `--store` | Explícitos y confiables para el operador local |
| Ruta relativa del dataset | No confiable; validada por `DatasetRoot::open_file` (Fase 2.1) |
| Bytes JSONL | No confiables; UTF-8/JSON validados, límites acotados, nunca ejecutados |
| Fichero SQLite | Confiable localmente; puede corromperse o ser manipulado; sin firma |
| stdout/stderr | Pueden fallar; política de exits sin pánico |

## 2. Garantías implementadas

- **Bytes exactos:** payload almacenado como `BLOB` sin reserialización; `CHECK(length(payload)=payload_len)`; terminador como metadato separado con `CHECK` de coherencia.
- **Hashes versionados:** dominios separados y longitud explícita para payload, evidencia y prefijo; hex `blake3:`; vectores dorados en pruebas; cambiar contrato exige versión nueva.
- **Integridad detectada:** modificación de payload, de hash, de terminador, de offsets/líneas/índices, de contadores o de checkpoint produce issue estructurado sin reparación automática.
- **Transacciones:** evidencia y checkpoint se confirman juntos; un fallo SQLite revierte el lote; no se marca `complete` si no se alcanzó EOF.
- **Reanudación:** verifica tamaño inicial, contadores contra filas y `prefix_hash` del prefijo antes de continuar; rechaza configuración distinta, fuente cambiada/truncada, checkpoint ausente/incoherente, duplicados y fallidas.
- **Sin pánicos por escritura:** render completo + `write_all`/`flush`; `BrokenPipe` en éxito 0, en fallo conserva exit; otros fallos de stdout → `error[IO_ERROR]` y 3; stderr roto no oculta error.
- **Aislamiento de rutas:** el almacén se abre como ruta explícita del operador (`Connection::open`), sin interpretar el contenido como rutas del sistema ni ejecutar comandos.
- **`#![forbid(unsafe_code)]`** en el crate; SQLite embebido compilado por `libsqlite3-sys` (FFI de dependencia, no `unsafe` propio).

## 3. Amenazas cubiertas

- Corrupción accidental de bytes o metadatos en SQLite.
- Edición parcial de payload/hash/checkpoint sin coherencia.
- Ingestión duplicada, configuración cambiada, archivo truncado/extendido o prefijo alterado entre ejecuciones.
- Ingestión interrumpida entre transacciones.
- Base ausente, corrupta o con esquema/hash incompatibles.
- Escritura de reporte a stdout/stderr con fallos de pipe o disco lleno.

## 4. Amenazas NO cubiertas

- **Autenticidad:** BLAKE3 sin clave no es firma/MAC; un atacante con escritura en la base puede reescribir bytes, hashes, checkpoints y prefijo de forma consistente. No hay cadena de custodia criptográfica.
- **Confidencialidad:** payloads se almacenan en claro en el archivo SQLite y sus WAL/SHM; no hay cifrado en reposo ni control de permisos más allá del sistema de archivos.
- **Cambios en sufijo no procesado:** mismo tamaño y mismo prefijo que el checkpoint no son detectables (ver `checkpoint-and-resume.md`).
- **Root/hardlinks/mounts:** límites de confianza de Fase 2 (ADR-0013/0016) sin cambios.
- **Aislamiento de procesos/DoS:** sin límites de CPU/tiempo; los límites de bytes/registros/profundidad sí están acotados. SQLite puede consumir espacio hasta el disco disponible.
- **Auditoría de dependencias/fuzzing:** `cargo-audit`, `cargo-deny`, `gitleaks` y `trivy` no están instalados; no se ejecutaron. Sin proptest/fuzz (pruebas adversariales deterministas).

## 5. Hallazgos de revisión

No se identificaron vulnerabilidades críticas o altas en el alcance. Observaciones aceptadas o diferidas:

| ID | Severidad | Observación | Estado |
|---|---|---|---|
| P3-SEC-001 | Info | Hashes sin clave no autentican autoría | **ACCEPTED** por alcance; firma fuera de Fase 3 |
| P3-SEC-002 | Baja | SQLite en claro; permisos dependen del SO | **ACCEPTED**; local-first, sin usuarios/cifrado |
| P3-SEC-003 | Info | Ingestión `failed` no reanudable; requiere almacén nuevo | **ACCEPTED** para no ocultar evidencia inválida |
| P3-SEC-004 | Info | Cambio en sufijo no procesado de igual tamaño/prefijo no detectable | **ACCEPTED** y documentado |
| P3-SEC-005 | Info | Herramientas de auditoría ausentes | **DEFERRED** a calidad/CI |
| P3-SEC-006 | Info | Sin fuzzing/proptest | **ACCEPTED** por alcance |
| P3-SEC-007 | Info | `verify` no corrige ni reescribe; un almacén corrupto puede seguir siéndolo | **VERIFIED** por diseño y pruebas |

## 6. Pruebas de seguridad destacadas

- Golden vectors BLAKE3 y separación de dominios (payload/evidencia/prefijo) con cambio de 1 byte, espacio y terminador.
- Tampering de payload, payload hash, record hash, contador de checkpoint, prefix hash y checkpoint ausente; verificación no repara.
- Incompatibilidad de esquema, base corrupta, base ausente, permisos/errores de apertura.
- Reanudación tras interrupción determinista; rechazo de prefijo alterado, truncado, extendido, configuración distinta y checkpoint corrupto.
- stdout `/dev/full`, pipes rotos reales y writers acotados en CLI de ingestión/store.

## 7. Endurecimiento Fase 3.1 (2026-12-15)

La auditoría independiente de Fase 3 (`docs/audits/PHASE3-INDEPENDENT-AUDIT.md`) confirmó cuatro gaps MEDIUM y tres LOW; todos fueron corregidos en Fase 3.1 y verificados con regresiones:

- **AUDIT3-001:** `verify` recalcula `config_fingerprint`/`ingestion_id`, valida `dataset_path` canónico, `initial_source_size` y metadatos de fallo.
- **AUDIT3-002:** `complete` exige checkpoint en EOF; `failed` exige un registro inválido y fallo coincidente; `in_progress` al EOF se documenta como recuperable legítimo.
- **AUDIT3-003:** la reanudación verifica toda la evidencia/checkpoint persistidos antes de escribir; evidencia corrupta → 13, checkpoint inválido → 15, sin sobrescribir hashes.
- **AUDIT3-004:** `verify` detecta huérfanos en `records`, `empty_lines` y `checkpoints` (`ORPHAN_*`, 14).
- **AUDIT3-005/006/007:** rutas lógicas canónicas, validación estructural real del esquema y rechazo de almacén igual al dataset (`STORE_DATASET_CONFLICT`, 3).

Siguen vigentes como límites aceptados: BLAKE3 sin clave no autentica autoría (AUDIT3-009), el cambio de sufijo no procesado de igual tamaño/prefijo puede mezclar versiones (AUDIT3-008; diseño `full_source_hash`/snapshot en ADR-0018, no implementado), mounts/hardlinks y el modelo de confianza local. `cargo-audit`, `cargo-deny`, `gitleaks` y `trivy` no están instalados; no se ejecutaron.

## 8. Conclusión

Fase 3/3.1 ofrece detección de integridad local reproducible, verificación de metadatos/estados/relaciones y reanudación verificada sin reparación silenciosa, adecuada a un laboratorio local-first. No promete autenticidad ni resistencia a un atacante con control total del almacén; esos límites quedan explícitos y deben considerarse antes de usar la evidencia fuera de un entorno confiable.
