# AEGISRANGE — Informe de Fase 2 (ingestión JSONL segura)

**Fecha:** 2026-12-14  
**Estado:** Fase 2 implementada y verificada en su alcance; **Fase 3 no iniciada ni autorizada automáticamente**.  
**Alcance:** lectura local de datasets JSONL, interpretación mínima con la frontera de validación existente, resolución segura de rutas y CLI `aegis ingest`. Sin SQLite, BLAKE3, hashes, persistencia, normalización, replay, inyección de fallos, diagnóstico, Sigma, eBPF ni Tokio.

## 1. Resumen ejecutivo

La Fase 2 implementa la primera parte operativa de la ingesta: abrir un dataset JSONL dentro de una raíz explícita sin seguir symlinks, leerlo de forma acotada conservando los bytes exactos de cada payload y reportar de forma determinista qué registros son válidos y cuáles fallan, con su ubicación exacta.

- Lector streaming `JsonlReader<R: Read>` con framing LF/CRLF/NONE, offsets en bytes, líneas vacías contabilizadas y límites exactos de fichero, registro, número de registros y buffer.
- Interpretación de cada registro: BOM/UTF-8 inválido, claves duplicadas, profundidad JSON, JSON inválido, y validación de envelopes AEGIS mediante `ValidDocument`; el resto de JSON válido se devuelve como `Json(Value)`.
- Política fail-fast: el primer problema de registro se reporta y detiene la ingesta; los errores de lectura o límites globales son fatales.
- Apertura segura con `openat2` + `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS|RESOLVE_NO_MAGICLINKS`, fallback por componentes con `openat` + `O_NOFOLLOW`, y verificación `fstat` de fichero regular, usando `rustix` (sin `unsafe` propio).
- Nuevo subcomando `aegis ingest --root <DIR> <REL_PATH>` con salida `text` o `json` determinista.
- Suite total: **98 tests en verde** (20 unitarios, 7 CLI ingest, 20 CLI validate, 19 API ingest, 32 API validate). `cargo fmt` y `cargo clippy -D warnings` limpios; `cargo build --release --locked` correcto.

**No se implementó** almacenamiento, hashing, identidad derivada, normalización, replay, fault injection, diagnosis ni Sigma. Los bytes leídos viven solo en memoria durante la ejecución.

## 2. Objetivo y criterios de aceptación

Objetivo: disponer de una ingestión JSONL local, segura y determinista que sirva de base a fases posteriores sin comprometer los contratos de bytes, límites y rutas fijados en ADR-0011/0013/0014.

Criterios de aceptación aplicados:

1. Leer JSONL en streaming con límites acotados y offsets exactos, preservando bytes de payload.
2. Rechazar BOM, UTF-8 inválido, JSON inválido, claves duplicadas y exceso de profundidad con códigos distintos y estables.
3. Reutilizar `ValidDocument` para envelopes AEGIS, sin duplicar validación.
4. Abrir ficheros solo bajo una raíz explícita, sin symlinks ni escapes, rechazando no-regulares.
5. CLI sin pánicos con la política de escritura de Fase 1.1.
6. Mantener los 67 tests anteriores en verde y añadir tests adversariales nuevos.
7. No añadir funcionalidades fuera de alcance (persistencia, hashing, replay, motores, async).

Todos los criterios se cumplen dentro de las limitaciones documentadas en la sección 16.

## 3. Estado inicial y restricciones

- Repositorio en `main` sin commits; todo el árbol sin versionar. No se hicieron commits ni push.
- Rust/Cargo 1.91.1, edition 2024, `#![forbid(unsafe_code)]`, ejecución síncrona sin Tokio.
- Fase 1.1 cerrada con 67 tests y contratos ADR-0011..0014; `Cargo.lock` con 107 paquetes y `rustix 1.1.6` ya presente como transitiva de `tempfile`.
- Documentación de Fase 0 bajo `docs/architecture/`, `docs/research/`, `docs/PHASE0-REPORT.md` y ADR-0001..0010 considerada histórica e inmutable.
- `cargo-audit`, `cargo-deny`, `gitleaks` y `trivy` no están instalados; no se instalaron ni ejecutaron.

## 4. Archivos creados y modificados

**Nuevos**

- `src/jsonl.rs` — lector JSONL streaming, frames, límites y errores de framing.
- `src/ingest.rs` — interpretación de payload, issues, reporte y política fail-fast.
- `src/safe_path.rs` — raíz explícita, validación léxica, `openat2`/fallback, `fstat`.
- `tests/ingest_api.rs` — 19 tests de API de ingestión.
- `tests/cli_ingest.rs` — 7 tests de CLI de ingestión.
- `fixtures/ingest/sample.jsonl` — fixture de 53 bytes con LF, línea vacía, CRLF, NONE y UTF-8.
- `docs/decisions/0015-jsonl-ingestion-and-safe-open.md` — ADR de la fase.
- `docs/phase2/report.md` (este informe), `ingestion-design.md`, `test-matrix.md`, `security-review.md`.

**Modificados**

- `Cargo.toml` — añadida dependencia normal `rustix = { version = "1.1.6", features = ["fs"] }`.
- `Cargo.lock` — solo se añadió `"rustix"` a las dependencias del paquete raíz; no entraron paquetes nuevos.
- `src/lib.rs` — módulos `ingest`, `jsonl`, `safe_path`.
- `src/validation.rs` — `parse_unique_json` pasa a `pub(crate)`; se extrae `pub(crate) validate_value(Value)` reutilizado por `validate_bytes` e ingestión.
- `src/cli.rs` — subcomando `Ingest`, `OutputFormat`, `run_ingest_command`, `write_ingest_report`.
- `README.md` y `AGENTS.md` — estado y convenciones de Fase 2.

**No modificados:** código de evento/experimento/schema, fixtures de Fase 1, `tests/validation_api.rs`, `tests/cli_validate.rs`, documentación de Fase 0, ADR-0001..0014, auditoría de Fase 1.

## 5. Arquitectura implementada

```text
DatasetRoot::open(root) -> descriptor de directorio + fstat
DatasetRoot::open_file(relative) -> File regular (openat2 o fallback)
        │
        ▼
JsonlReader<File> ──► Frame::Record(RawRecord { payload: Vec<u8>, offsets, terminador, línea, índice })
        │             └► Frame::EmptyLine { offset, terminador, línea }
        ▼
interpret_payload(payload) ──► ParsedPayload::Validated(ValidDocument) | Json(Value)
        │                      └► RecordProblem { code, message }
        ▼
IngestReport { status, records_found, records_valid, records_invalid, empty_lines, bytes_processed, issues }
        │
        ▼
CLI text/json
```

Módulos y responsabilidades:

- `jsonl`: framing, contabilidad de bytes y límites; no conoce JSON ni validación.
- `ingest`: interpretación, clasificación de problemas y reporte; no conoce rutas ni CLI.
- `safe_path`: apertura segura; no lee contenido.
- `validation`: frontera única de validación de envelopes AEGIS.
- `cli`: composición y política de salida.

## 6. Lector JSONL y bytes

### 6.1 Framing

- `LF` termina registro; `CRLF` cuando el byte previo al `LF` es `CR`; ninguno de los dos pertenece al payload.
- `CR` aislado es payload; el último registro sin salto usa `NONE`.
- EOF tras terminador no crea registro; las líneas vacías (`payload_len == 0`) no son registros y no avanzan `record_index`.
- Una línea con espacios o `CR` aislado es payload y fallará JSON si no es JSON válido.
- BOM UTF-8 se rechaza con `RECORD_UTF8_INVALID`; no se elimina.

### 6.2 Coordenadas y exactitud

- `RawRecord` guarda el payload en `Vec<u8>` exactamente como apareció (sin decodificación UTF-8 ni normalización).
- Offsets en bytes: `payload_start` (0-based), `payload_len`, `payload_end`, `next_offset`, `terminator_len`; `line_number` 1-based; `record_index` 0-based sin líneas vacías; `reader_sequence` monótono.
- `bytes_processed` refleja los bytes consumidos hasta el último frame procesado.
- El lector usa `BufReader::fill_buf`/`consume`, reintenta `Interrupted` y normaliza un buffer 0 a 1.

## 7. Límites

| Límite | Default | Tipo de fallo |
|---|---:|---|
| `max_file_bytes` | 256 MiB (268 435 456) | Fatal `DATASET_TOO_LARGE`, exit 4 |
| `max_record_bytes` | 1 MiB (1 048 576) | Issue `RECORD_TOO_LARGE`, exit 4 |
| `max_records` | 100 000 no vacíos | Fatal `DATASET_TOO_MANY_RECORDS`, exit 4 |
| `read_buffer_bytes` | 64 KiB | Interno; mínimo 1 |
| Profundidad JSON | Límite de `serde_json` (128) | Issue `RECORD_RESOURCE_LIMIT`, exit 10 |

- El límite de fichero cuenta todos los bytes, incluidos terminadores y líneas vacías, y se comprueba sobre bytes consumidos, no sobre `metadata().len()`.
- El límite de registro excluye terminadores; con `CRLF` se deja margen para 2 bytes y se reevalúa tras quitar el `CR`.
- Un registro demasiado grande se reporta con `terminator: null`, `next_offset: null`, `payload_len` igual a los bytes vistos y `bytes_processed` igual al offset de inicio del registro; el lector no lee el resto de la línea.
- Los límites son configurables por CLI en cada invocación; no se guardan entre ejecuciones (no hay persistencia).

## 8. Interpretación y frontera de validación

Orden de `interpret_payload`:

1. BOM (`EF BB BF`) → `RECORD_UTF8_INVALID`.
2. `std::str::from_utf8` falla → `RECORD_UTF8_INVALID`; no se usa `from_utf8_lossy`.
3. `parse_unique_json`:
   - `DUPLICATE_KEY` → `RECORD_DUPLICATE_KEY` (exit 9);
   - `RESOURCE_LIMIT` → `RECORD_RESOURCE_LIMIT` (exit 10);
   - sintaxis/trailing garbage/truncado → `RECORD_JSON_INVALID` (exit 11).
4. Si el valor es objeto con `schema_version` string que empieza por `aegis.event/` o `aegis.experiment/`, se llama a `validate_value` y se devuelve `ParsedPayload::Validated(ValidDocument)`. Cualquier error de validación se clasifica como `RECORD_SCHEMA_INVALID` (exit 11), incluida una versión no soportada.
5. Otro JSON válido se devuelve como `ParsedPayload::Json(Value)`.

Notas:

- Un JSON corriente no se convierte en evento AEGIS ni se valida contra los schemas de evento/experimento.
- `parse_unique_json` y `validate_value` son `pub(crate)`: la API pública de validación no cambia.
- Las claves duplicadas dentro de una cadena (`original.text`) son payload opaco y no se inspeccionan en este nivel.
- `records_valid` significa “interpretado sin problema”, no “persistido”.

## 9. Resolución segura de rutas

- La raíz se abre como descriptor de directorio y se verifica con `fstat` (`ROOT_NOT_DIRECTORY` si no es directorio).
- Validación léxica previa: rechaza vacío, `.` aislado, absolutas y `..` (`PATH_ESCAPE`), y `\`, `:`, NUL, controles, componentes vacíos, `.` no inicial, `/` final (`PATH_INVALID`); permite `.` solo como prefijo.
- Apertura con `rustix::fs::openat2` relativo al descriptor de raíz, con `O_RDONLY|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK` y `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS|RESOLVE_NO_MAGICLINKS`.
- Si `openat2` devuelve `ENOSYS`, `EINVAL` o `EPERM`, fallback por componentes: `openat` con `O_NOFOLLOW` (y `O_DIRECTORY` en intermedios).
- `fstat` sobre el descriptor final: solo fichero regular; directorios, FIFOs, sockets o dispositivos → `NOT_REGULAR_FILE`.
- Errores `LOOP` → `SYMLINK_REJECTED`; `XDEV` de `openat2` → `PATH_ESCAPE`; resto → `OPEN_IO_ERROR`.
- Los mensajes incluyen la ruta relativa escapada/truncada a 160 caracteres y, en el fallback, el componente fallido; nunca la raíz absoluta.
- Sin `unsafe` propio; toda la interfaz POSIX pasa por `rustix` 1.1.6.

## 10. CLI

```text
aegis ingest --root <DIR> <REL_PATH>
             [--max-file-bytes BYTES] [--max-record-bytes BYTES]
             [--max-records N] [--format text|json]
```

- `text` (default): líneas estables `status`, contadores y, si hay issue, una línea `issue: CODE record= line= payload_start= payload_len= terminator= terminator_len= next_offset= message=`. No imprime eventos ni payloads.
- `json`: una línea con el objeto `IngestReport` serializado; sin timestamps ni campos dependientes del entorno.
- Ejemplo real con el fixture:

```console
$ target/release/aegis ingest --root fixtures --format json ingest/sample.jsonl
{"status":"complete","records_found":3,"records_valid":3,"records_invalid":0,"empty_lines":1,"bytes_processed":53,"issues":[]}
```

- La política de escritura es la de Fase 1.1: `BrokenPipe` en éxito → 0; `BrokenPipe` con fallo de ingesta conserva el código de fallo; otro error de stdout → intenta `error[IO_ERROR]` en stderr y devuelve 3; stderr roto no oculta el código de error.
- `validate` conserva su contrato y sus 20 tests de integración + 32 de API.

## 11. Errores y códigos de salida

| Código | Exit | Contexto |
|---|---|---:|
| `ROOT_NOT_DIRECTORY` | 3 | `--root` no es directorio o no se puede abrir/inspeccionar |
| `PATH_INVALID` | 3 | Ruta relativa con caracteres/componentes inválidos |
| `PATH_ESCAPE` | 3 | Absoluta, `..` o escape de raíz (`XDEV`) |
| `SYMLINK_REJECTED` | 3 | Symlink en la ruta relativa |
| `NOT_REGULAR_FILE` | 3 | Directorio, FIFO, socket o dispositivo |
| `OPEN_IO_ERROR` | 3 | Error de apertura/inspección no clasificado |
| `READ_IO_ERROR` | 3 | Error de lectura del dataset |
| `RECORD_TOO_LARGE` | 4 | Registro por encima de `--max-record-bytes` |
| `RECORD_DUPLICATE_KEY` | 9 | Clave duplicada en el JSON del registro |
| `RECORD_RESOURCE_LIMIT` | 10 | Profundidad JSON excesiva |
| `RECORD_UTF8_INVALID` | 11 | BOM o UTF-8 inválido |
| `RECORD_JSON_INVALID` | 11 | JSON inválido/truncado/trailing garbage |
| `RECORD_SCHEMA_INVALID` | 11 | Envelope AEGIS inválido o versión no soportada |
| `DATASET_TOO_LARGE` | 4 | Fichero por encima de `--max-file-bytes` |
| `DATASET_TOO_MANY_RECORDS` | 4 | Más de `--max-records` registros no vacíos |

- `status: complete` y exit 0 si no hay issues; `status: failed` con un issue y el exit de su código si falla un registro.
- Un issue de registro se imprime en el reporte (stdout) y no como `error[...]` en stderr; los errores fatales de ruta/lectura/límites globales se imprimen en stderr como `error[CODE]: mensaje`.
- Los códigos de `validate` (0, 2–10) no cambian; los errores de uso de clap siguen devolviendo 2.

## 12. Dependencias y licencias

- Dependencia directa nueva: `rustix 1.1.6`, feature `fs`, licencia `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`, MSRV 1.65. Ya estaba en `Cargo.lock` como transitiva de `tempfile`; el diff del lock solo añadió `"rustix"` a las dependencias de `aegisrange`.
- Sin dependencias nuevas de runtime o dev más allá de esa promoción. No hay Tokio, red, TLS ni SQLite.
- `Cargo.lock`: 107 paquetes (raíz + 106, incluidas otras plataformas y dev).
- Árbol normal Linux (`cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal`, entradas únicas): 76.
- Licencias del grafo según Fase 1.1: todas con alternativa permisiva; sin GPL/AGPL obligatoria en Linux. `cargo-audit` y `cargo-deny` no están instalados, por lo que no se ejecutó análisis de vulnerabilidades ni validación automática de licencias en esta fase.

## 13. Pruebas ejecutadas y resultados reales

Comandos y resultados finales:

```console
$ cargo fmt --all -- --check
# sin salida (OK)

$ cargo clippy --all-targets --all-features -- -D warnings
# Finished, sin warnings

$ cargo test --locked
# 20 passed (lib unit)
# 0 passed (bin)
# 7 passed (cli_ingest)
# 20 passed (cli_validate)
# 19 passed (ingest_api)
# 32 passed (validation_api)
# 0 doc-tests
# Total: 98 passed, 0 failed, 0 ignored

$ cargo build --release --locked
# Finished release profile
```

- TDD: se escribieron primero los tests de API/CLI y los unitarios; el primer ciclo rojo fue por módulos inexistentes y después por expectativas de test mal calculadas (límite de fichero, offsets de fail-fast, profundidad con objeto raíz, envelope pretty-printed); se corrigieron los tests antes de continuar. No se implementó código de producción antes de tener tests fallando.
- Detalle por test en [test-matrix.md](test-matrix.md).
- No se ejecutaron `cargo-audit`, `cargo-deny`, Gitleaks, Trivy, fuzz, `proptest` ni benchmarks.

## 14. Rendimiento y consumo medidos

Medición puntual con `/usr/bin/time` sobre el binario release y el fixture de 53 bytes (no es un benchmark de throughput):

```console
$ /usr/bin/time -f 'elapsed=%e user=%U sys=%S maxrss_kb=%M' \
    target/release/aegis ingest --root fixtures --format json ingest/sample.jsonl
elapsed=0.00 user=0.00 sys=0.00 maxrss_kb=3840
```

- Salida texto: `maxrss_kb=3712`.
- Binario release: `target/release/aegis`, **8 531 632 bytes**, SHA-256 `dc5d15c34cd4f1fa63e5791be37ca9b1c637632fee5f11b388e9f53284c076b6`.
- La memoria está acotada por registro (`max_record_bytes` + buffer + overhead), no por el tamaño del dataset; el coste de tiempo es lineal en bytes leídos.
- No se optimizó nada antes de medir; no hay datos de datasets grandes.

## 15. Seguridad

Resumen de [security-review.md](security-review.md):

- Bytes acotados, sin `from_utf8_lossy`, sin ejecución de entradas, sin red, sin escritura en disco, sin privilegios.
- Parser único con rechazo de duplicados y límite de profundidad; frontera `ValidDocument` reutilizada.
- Apertura relativa a descriptor con `O_NOFOLLOW`, `openat2` con `RESOLVE_BENEATH|NO_SYMLINKS|NO_MAGICLINKS`, fallback por componentes y `fstat` final; `O_NONBLOCK` evita bloqueo en FIFOs.
- Mensajes de error sin ruta absoluta de raíz y con ruta relativa escapada/truncada.
- Límites de confianza documentados: raíz explícita confiable, hardlinks/montajes dentro de la raíz, fallback sin `RESOLVE_BENEATH`, y ausencia de auditoría automática de dependencias en este entorno.
- No se identificaron hallazgos críticos o altos en el alcance implementado.

## 16. Limitaciones y deuda técnica

- **Sin persistencia ni hashing:** los bytes no se guardan, no se calcula BLAKE3, no se derivan `event_id`/`record_id`; no hay cadena de custodia ni reanudación. Contrato pendiente en ADR-0011.
- **Sin evidencia duradera:** el reporte solo se imprime en stdout; no hay fichero de evidencia ni SQLite.
- **Sin normalización, replay, fallos ni diagnóstico:** fases posteriores.
- **Fallback de `openat2`:** no está probado con un kernel/errno simulado; se revisó por código.
- **Raíz confiable:** `DatasetRoot::open` sigue symlinks de la raíz y usa `File::open`; una raíz FIFO podría bloquear. Es una ruta explícita del operador, no una entrada no confiable.
- **Hardlinks/montajes:** no se detectan dentro de la raíz.
- **Duplicados en payload opaco:** las claves duplicadas dentro de `original.text` no se inspeccionan.
- **Profundidad:** el límite efectivo depende del parser `serde_json` (128); con objeto raíz se aceptan 126 arrays anidados y se rechaza 127.
- **Calidad pendiente:** sin CI, sin `cargo-audit`/`cargo-deny`/Gitleaks/Trivy instalados, sin fuzz/`proptest`, sin benchmarks representativos, sin tests de concurrencia (no aplica al diseño síncrono).
- **Git:** sin commits; todo el árbol sigue sin versionar por instrucción del usuario.

## 17. Decisiones y ADR

- [ADR-0015](../decisions/0015-jsonl-ingestion-and-safe-open.md): lector streaming basado en bytes, framing y límites, interpretación con códigos propios, `rustix`/`openat2`/fallback/fstat, CLI `ingest`, alternativas descartadas y consecuencias.
- Se respetan ADR-0011 (bytes/framing/hash futuro), ADR-0013 (rutas) y ADR-0014 (frontera `ValidDocument`), sin reabrir sus decisiones.
- No se modifica ningún ADR de Fase 0; ADR-0015 es una decisión nueva de Fase 2.

## 18. Recomendación para Fase 3

**Recomendación: GO condicionado a una Fase 3 estrecha de almacenamiento/evidencia mínima**, no a replay ni fallos todavía:

1. Persistir los bytes originales y el reporte de ingesta en un almacén reconstruible con hashes BLAKE3 versionados (ADR-0011), verificando primero que BLAKE3 compila y se mide en Rust 1.91.1.
2. Definir y probar la transacción/checkpoint de reanudación (`next_offset`, `prefix_hash`, `config_fingerprint`) antes de introducir replay.
3. Mantener `ValidDocument` como frontera de persistencia y no aceptar `Event`/`Experiment` crudos.
4. Añadir CI ligera y auditoría de dependencias cuando el entorno lo permita; no bloquear la evolución funcional en herramientas no instaladas.
5. No iniciar replay, inyección de fallos, diagnóstico ni Sigma hasta que la evidencia persistida y sus hashes estén verificados con tests de fallo (corrupción, truncado, reanudación).

La Fase 2 queda entregada para revisión humana; la Fase 3 no está iniciada ni autorizada por este informe.
