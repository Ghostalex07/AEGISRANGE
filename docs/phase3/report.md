# Fase 3 — Informe: evidencia persistente e integridad

**Fecha:** 2026-12-15  
**Estado:** implementada y verificada; endurecida en Fase 3.1 (2026-12-15). Fase 4 no iniciada.

> **Actualización Fase 3.1:** ver [docs/phase3-1/report.md](../phase3-1/report.md) y ADR-0018. `verify` y la reanudación se endurecieron frente a AUDIT3-001…007: vinculación de metadatos, invariantes de estado/checkpoint, verificación previa a reanudar, detección de huérfanos, rutas canónicas, validación estructural del esquema y conflicto almacén–dataset. Total actual de pruebas: **154**.

## 1. Resumen ejecutivo

Se ingiere JSONL conservando los bytes exactos de cada registro, con hashes BLAKE3 versionados y dominios separados, en un almacén SQLite local con esquema `aegis.store/v1`. Cada lote confirma evidencia y checkpoint en una transacción. La reanudación verifica configuración, tamaño, contadores, evidencia y `prefix_hash` antes de continuar; la verificación detecta corrupción, metadatos/estados inconsistentes y huérfanos sin reparar ni sobrescribir. CLI: `store init`, `ingest --store`, `store verify`, `store inspect`.

## 2. Objetivo y criterios

| Criterio | Resultado |
|---|---|
| Bytes exactos por registro, sin reserializar | Cumplido (`payload BLOB` + `CHECK(length) `, pruebas con espacios/orden/escapes/Unicode/CRLF/LF/EOF) |
| Terminador separado del payload y distinguido en hashes | Cumplido (`LF`/`CRLF`/`NONE`, código 1/2/0) |
| Reconstrucción del archivo sin ambigüedad | Cumplido con `records` + `empty_lines` + offsets + terminadores; verificada por `prefix_hash` |
| BLAKE3 versionado, dominios separados, sin concatenación ambigua | Cumplido (payload, evidencia, prefijo, config, ingestion id; longitudes u64be) |
| Persistencia SQLite local, esquema versionado, constraints/índices | Cumplido |
| Checkpoint atómico con evidencia | Cumplido (transacción por lote; prueba de interrupción) |
| Reanudación rechaza fuente/config/checkpoint inválidos | Cumplido (códigos 15/16/17, pruebas deterministas) |
| Verificación detecta corrupción y no repara | Cumplido (estados 13/14/15, pruebas de tampering) |
| CLI coherente, códigos estables, sin falsos éxitos | Cumplido |
| Sin replay/fault/diagnosis/Sigma/eBPF/Tokio/REST/firma | Cumplido |

## 3. Cambios en el repositorio

- `Cargo.toml`: nuevas dependencias directas `blake3 1.8.9`, `rusqlite 0.44.0` (`default-features=false`, `bundled`); lock actualizado a 120 paquetes.
- `src/hashing.rs`: contrato y funciones de hash/fingerprint/ingestion id.
- `src/store.rs`: esquema SQLite, `Store`, ingestión persistente, verificación, inspección, errores y pruebas unitarias de reanudación.
- `src/jsonl.rs`: `JsonlReader::with_start`, `Terminator::{as_bytes,code,from_code}`.
- `src/ingest.rs`: helpers `pub(crate)` para report/issues; sin cambio de comportamiento.
- `src/cli.rs`: `ingest --store`, `store init|verify|inspect`, render de reportes y pruebas unitarias.
- `src/validation.rs`: constantes de exits 12–20.
- `src/lib.rs`: módulos `hashing` y `store`.
- Tests nuevos: `tests/hashing_api.rs` (7), `tests/store_api.rs` (8), `tests/cli_store.rs` (6), 3 unitarias en `src/store.rs` = **24 nuevos**.
- Docs nuevas: ADR-0016/0017, `docs/phase2-1/`, `docs/phase3/`; README y AGENTS actualizados.

## 4. Modelo de bytes y evidencia

El payload exacto excluye terminador; el terminador se guarda como metadato (`LF`/`CRLF`/`NONE`). Las líneas vacías se guardan en `empty_lines` para reconstruir el prefijo. Los registros inválidos se conservan como evidencia `invalid` con bytes exactos y código/mensaje; la ingestión queda `failed` y no es reanudable. `RECORD_TOO_LARGE` no se persiste y deja checkpoint previo `in_progress`.

## 5. Hashing e identidad

Ver [integrity-contract.md](integrity-contract.md) y ADR-0017. Resumen: `payload_hash`, `record_hash`, `prefix_hash`, `config_fingerprint` e `ingestion_id` usan dominios `aegis.*.v1\0` y longitudes explícitas. `ingestion_id` es determinista de ruta lógica + configuración; `initial_source_size` es metadato, no identidad. Sin timestamps. BLAKE3 sin clave no autentica autoría.

## 6. Almacén SQLite

Ver [persistence-schema.md](persistence-schema.md). Tablas `schema_meta`, `ingestions`, `checkpoints`, `records`, `empty_lines`; `foreign_keys=ON`, WAL, `synchronous=FULL`, `busy_timeout=5s`. Esquema `aegis.store/v1`. Índices `(ingestion_id, payload_start)` justificados para verificación/inspección. Transacciones por lote de 256 frames.

## 7. Checkpoints y reanudación

Ver [checkpoint-and-resume.md](checkpoint-and-resume.md). Rechaza estado `complete`/`failed`, configuración distinta (17), tamaño/prefijo cambiados (16), checkpoint ausente/incoherente (15) y evidencia corrupta antes de reanudar (13) sin sobrescribir hashes. Prueba determinista: interrupción tras commit del primer frame, reanudación completa 3 registros + 1 línea vacía sin duplicados/omisiones. Límite: cambio de sufijo no procesado con igual tamaño/prefijo no es detectable (AUDIT3-008).

## 8. Verificación e inspección

`Store::verify` recalcula todos los hashes y la coherencia de offsets/líneas/índices/contadores/checkpoint/estado, valida `dataset_path` canónico, `config_fingerprint`, `ingestion_id`, `initial_source_size`, metadatos de fallo e invariantes de completitud, y detecta huérfanos en tablas hijas sin escribir. Estados: `intact` 0, `corrupt` 13, `metadata_inconsistent` 14, `checkpoint_invalid` 15, `incompatible_version` 12, `storage_access_error` 3. `Store::inspect` resume metadatos y checkpoints sin payloads. Un estado `in_progress` con checkpoint al EOF es recuperable legítimo y no se considera corrupción; `complete` exige checkpoint en EOF.

## 9. CLI

```console
aegis store init <STORE>
aegis ingest --root fixtures/ingest --store /tmp/aegis.db --format json sample.jsonl
aegis store verify /tmp/aegis.db --format json
aegis store inspect /tmp/aegis.db --format json
```

Salida JSON de ingest con campos superiores `ingestion_id`, `resumed`, `status`, `records_found`, `records_valid`, `records_invalid`, `empty_lines`, `bytes_processed`, `issues`, `checkpoint`. Sin `--store` el comportamiento de Fase 2 es idéntico.

Ejemplo real (fixture de 53 bytes):

```json
{"ingestion_id":"ing_e84a63932055076bbc4f52a640ebe814","resumed":false,"status":"complete","records_found":3,"records_valid":3,"records_invalid":0,"empty_lines":1,"bytes_processed":53,"issues":[],"checkpoint":{"next_offset":53,"next_line_number":4,"record_count":3,"empty_line_count":1,"prefix_hash":"blake3:4ceeedaea11b8832ca9546ceb82727f126babc60761f027db4da5f21720d2127","last_record_hash":"blake3:b8ab15103c98671ad8fb2b091c4e7bc089272f24381bd1d39d72feb4caa92981","complete":true}}
```

## 10. Errores y códigos

| Código | Exit | Uso |
|---|---:|---|
| `STORE_NOT_INITIALIZED` / `STORE_IO_ERROR` | 3 | Almacén ausente, apertura/lectura |
| `RECORD_TOO_LARGE` / `DATASET_*` | 4 | Límites de ingestión |
| `RECORD_DUPLICATE_KEY` | 9 | Duplicado JSON |
| `RECORD_RESOURCE_LIMIT` | 10 | Profundidad >127 contenedores |
| `RECORD_UTF8_INVALID` / `RECORD_JSON_INVALID` / `RECORD_SCHEMA_INVALID` | 11 | Interpretación |
| `STORE_INCOMPATIBLE_VERSION` | 12 | `schema_meta` o hash contract no soportados |
| `STORE_CORRUPT` | 13 | SQLite corrupto / base no válida |
| `INTEGRITY_*` / `RECORD_*_MISMATCH` (verify) | 13/14/15 | Corrupción, metadatos, checkpoint |
| `RESUME_SOURCE_CHANGED` | 16 | Fuente cambiada/truncada/extendida |
| `INGESTION_CONFIG_MISMATCH` | 17 | Configuración semántica distinta |
| `INGESTION_ALREADY_COMPLETE` | 18 | Duplicado completo |
| `INGESTION_PREVIOUSLY_FAILED` | 19 | Ingestión fallida no reanudable |
| `STORE_WRITE_ERROR` | 20 | Error de escritura SQLite/transacción |
| `STORE_CONFIG_INVALID` | 4 | Límite/path lógico inválido para el almacén |
| `STORE_DATASET_CONFLICT` | 3 | La ruta del almacén resuelve al mismo fichero que el dataset |
| `INGESTION_*` / `COMPLETE_CHECKPOINT_NOT_AT_EOF` / `FAILURE_METADATA_MISMATCH` / `ORPHAN_*` | 14/15 | Metadatos, estados, fallo o relaciones huérfanas inconsistentes en `verify` |

## 11. Dependencias y licencias

- `blake3 1.8.9`: `CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception`; sin MSRV declarado, compila en 1.91.1; añade `arrayref`, `arrayvec`, `cfg-if`, `constant_time_eq`, `cpufeatures` (según plataforma).
- `rusqlite 0.44.0`: MIT, MSRV 1.89; `default-features=false` evita `ffi-sqlite-wasm-rs`/`hashlink`; `bundled` compila SQLite con `libsqlite3-sys 0.41.0` (MIT) mediante `cc` (MIT/Apache), `pkg-config`, `vcpkg`, `shlex`, `find-msvc-tools` como build-deps.
- `Cargo.lock`: 120 paquetes; árbol normal Linux `x86_64-unknown-linux-gnu`: **84** entradas únicas. Expresiones de licencia del grafo son permisivas (MIT, Apache-2.0, BSD, Unlicense, Zlib, Unicode-3.0, CC0); la alternativa LGPL de `r-efi` no entra en Linux.
- `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy`: **no instalados**, no ejecutados.

## 12. Pruebas y validación

- `cargo fmt --all -- --check`: OK.
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: OK.
- `cargo test --locked`: **154 passed, 0 failed** — 40 lib unit, 11 cli_ingest, 7 cli_store, 20 cli_validate, 7 hashing_api, 22 ingest_api, 15 store_api, 32 validation_api (incluye las 11 pruebas de regresión de Fase 3.1).
- `cargo build --release --locked`: OK.
- Binario release `target/release/aegis`: **11 071 568 bytes**, SHA-256 `c072fa8dc9df58d4eb957be2ae6fad313783c6b1b9f6348c1a20fcfa1a5296ae` (Fase 3.1).
- Medición `/usr/bin/time` sobre fixture 53 B: init 0,01 s / 6272 KB RSS; ingest con store 0,01 s / 6528 KB; verify <0,01 s / 6272 KB; inspect <0,01 s / 6144 KB. No es benchmark de throughput.
- Detalle en [test-matrix.md](test-matrix.md).

## 13. Seguridad

Ver [security-review.md](security-review.md) y [Fase 3.1](../phase3-1/report.md). Garantiza detección de corrupción/inconsistencia local y de metadatos/estados/huérfanos, transacciones atómicas y reanudación verificada sin reparación silenciosa. No garantiza autenticidad (BLAKE3 sin clave), confidencialidad (SQLite en claro), resistencia a control total de la base, ni detección de cambios en sufijo no procesado con igual tamaño/prefijo.

## 14. Limitaciones y deuda

- Sin firma/MAC ni cadena de custodia criptográfica.
- Sin cifrado en reposo ni gestión de permisos más allá del SO.
- Sin hash del archivo completo al inicio; cambio de sufijo no procesado con igual tamaño/prefijo no detectable (diseño en ADR-0018 §8; no implementado).
- Sin prueba de disco lleno real de SQLite (se prueba `/dev/full` en stdout y mapeo de errores de escritura).
- Sin fuzzing/proptest/benchmarks; sin herramientas de auditoría instaladas.
- No hay compactación, borrado, exportación ni migración de esquema.
- `verify`/`inspect` abren SQLite en lectura/escritura; `store init` no comprueba permisos de escritura de un almacén existente de solo lectura.

## 15. Archivos nuevos/modificados (Fase 3)

Nuevos: `src/hashing.rs`, `src/store.rs`, `tests/hashing_api.rs`, `tests/store_api.rs`, `tests/cli_store.rs`, `docs/decisions/0017-persistent-evidence-store.md`, `docs/phase3/{design,integrity-contract,persistence-schema,checkpoint-and-resume,test-matrix,security-review,report}.md`.  
Fase 2.1: `docs/decisions/0016-phase2-1-ingestion-hardening.md`, `docs/phase2-1/{report,security-review,test-matrix}.md`.  
Modificados: `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/jsonl.rs`, `src/ingest.rs`, `src/cli.rs`, `src/safe_path.rs`, `src/validation.rs`, `tests/ingest_api.rs`, `tests/cli_ingest.rs`, `README.md`, `AGENTS.md`.

## 16. Estado Git

Rama `main`, **sin commits** (`No commits yet on main`), todo el árbol sin versionar; no se hizo commit ni push. Documentación de Fase 0 sin modificar.

## 17. Recomendación

Continuar con la siguiente fase de replay determinista sobre la evidencia persistida (orden total y resultado reproducible), o alternativamente reforzar calidad/CI (auditoría de dependencias, fuzzing y benchmark de SQLite) antes de ampliar funcionalidad. No se inicia ninguna de ellas en esta entrega.
