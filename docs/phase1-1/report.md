# AEGISRANGE — Informe de Fase 1.1 (hardening e integridad)

**Fecha:** 2026-12-14  
**Estado:** Fase 1.1 completada para su alcance; **Fase 2 no iniciada y no autorizada automáticamente**.  
**Alcance:** cerrar AUDIT-001..009 sin implementar ingestión, SQLite, BLAKE3, Tokio, replay, fallos, diagnóstico, Sigma ni eBPF.

## 1. Resumen ejecutivo

La Fase 1.1 endurece el validador y la CLI de Fase 1 y deja contratos implementables para la futura ingestión:

- La validación **rechaza claves JSON duplicadas en cualquier objeto del envelope**, a cualquier profundidad, antes de que `serde_json::Value` pueda perder información.
- El límite de profundidad de `serde_json` se conserva y se clasifica como límite de recursos, no como error de sintaxis.
- La CLI **no entra en pánico** ante stdout/stderr roto o lleno; tiene una política explícita de BrokenPipe y errores de escritura.
- SemVer se alinea con SemVer 2.0.0.
- `ValidDocument` se convierte en la frontera de confianza: solo se obtiene tras validar completamente.
- Se documentan los contratos de bytes originales, framing JSONL, hashing/identidad, reanudación, errores y resolución segura de rutas.
- La suite pasa de 47 a **67 tests**, con casos adversariales.

**No se ha implementado** ingestión, lectura de datasets, almacenamiento de bytes, SQLite, BLAKE3, resolución de rutas, replay, fault injection, diagnóstico ni Sigma. Los contratos están **aprobados documentalmente, no implementados**.

## 2. Archivos modificados y creados

**Código y esquema**

- Modificados: `src/validation.rs`, `src/cli.rs`, `schemas/experiment.schema.json`.
- No se modificaron `src/event.rs`, `src/experiment.rs`, `Cargo.toml` ni `Cargo.lock` (sin dependencias nuevas).

**Tests**

- Modificados: `tests/validation_api.rs`, `tests/cli_validate.rs`.
- No se añadieron fixtures nuevos: los casos usan valores construidos y archivos temporales.

**Documentación nueva**

- `docs/phase1-1/report.md` (este informe)
- `docs/phase1-1/hardening.md`
- `docs/phase1-1/integrity-contract.md`
- `docs/phase1-1/test-matrix.md`
- `docs/decisions/0011-original-bytes-and-jsonl-contract.md`
- `docs/decisions/0012-duplicate-keys-and-json-depth.md`
- `docs/decisions/0013-safe-dataset-path-resolution.md`
- `docs/decisions/0014-validation-boundary.md`

**Documentación actualizada**

- `docs/phase1/architecture.md`, `docs/phase1/cli.md`, `docs/phase1/event-model.md`, `docs/phase1/experiment-model.md`, `docs/phase1/dependencies.md`, `docs/phase1/report.md`.
- `docs/audits/PHASE1-TECHNICAL-AUDIT.md` (solo se añadió el estado de resolución; no se borró evidencia).
- `README.md`, `AGENTS.md`.

**No modificado:** ningún archivo de Fase 0 bajo `docs/architecture/`, `docs/research/`, `docs/decisions/0001..0010` ni `docs/PHASE0-REPORT.md`. No hay commits ni push.

## 3. Hallazgos resueltos

| Hallazgo | Estado | Resolución verificada |
|---|---|---|
| AUDIT-002 (MEDIUM) claves duplicadas | **FIXED** | `UniqueValue` + `BTreeSet` en `src/validation.rs`; `DUPLICATE_KEY`/exit 9; tests en raíz, `source`, `original`, `dataset`, `interpreted`, anidados, arrays y clave escapada |
| AUDIT-003 (LOW) pánico de CLI | **FIXED** | Escritura con `Write`/`writeln!`; BrokenPipe y errores de stdout/stderr tratados; tests unitarios, `/dev/full` y pipe real |
| AUDIT-004 (LOW) SemVer | **FIXED** | Regex de `schemas/experiment.schema.json` corregida; prerelease numérico sin ceros iniciales; build sí los permite; tests |
| AUDIT-005 (LOW) API cruda inválida | **FIXED** (frontera) | `ValidDocument` privado, sin constructor público, obtenido solo por validación; getters `kind()`, `schema_version()`, `event()`, `experiment()`; ADR-0014 |
| AUDIT-007 (LOW) cifras de dependencias | **FIXED** | Cifras recalculadas: 107 paquetes lock, 73 entradas únicas en árbol normal Linux; docs Fase 1 corregidas |
| AUDIT-008 (INFO) profundidad JSON | **FIXED** | `RESOURCE_LIMIT`/exit 10 para `recursion limit exceeded`; 125 arrays OK, 126 rechazado; test |
| AUDIT-009 (LOW) tests adversariales | **FIXED** | Suite de 67 tests; ver [test-matrix.md](test-matrix.md). Fuzz/property/CI siguen fuera de esta fase por alcance |

## 4. Hallazgos documentados

| Hallazgo | Estado | Documento |
|---|---|---|
| AUDIT-001 (MEDIUM) conservación de bytes/framing | **DOCUMENTED** | ADR-0011 e [integrity-contract.md](integrity-contract.md): tres capas, framing LF/CRLF/NONE, límites, hashes, reanudación y errores. No implementado |
| AUDIT-006 (LOW) resolución de rutas | **DOCUMENTED** | ADR-0013 e [integrity-contract.md](integrity-contract.md): raíz explícita, `openat`/`O_NOFOLLOW`/`openat2`, `fstat`, TOCTOU, symlinks, hardlinks/montajes. No implementado |

## 5. Hallazgos aplazados

No queda ningún hallazgo AUDIT-001..009 sin tratar. Quedan aplazadas a fases posteriores las **implementaciones** derivadas de los contratos documentados:

- Lector JSONL streaming y almacén de bytes (Fase 2).
- Resolvedor seguro de `dataset.path` (Fase 2).
- Compilación/medición de BLAKE3 y derivación de IDs (Fase 2).
- `cargo-audit`, `cargo-deny`, Gitleaks, Trivy, CI, fuzzing/property tests (fase de calidad/CI; no instalados).

## 6. Decisiones arquitectónicas

1. El envelope JSON se parsea con un visitor recursivo que rechaza duplicados; no se añade otro parser.
2. La profundidad máxima sigue siendo la de `serde_json` (128); no se desactiva.
3. Los códigos existentes 0 y 2–8 no cambian; se añaden 9 (`DUPLICATE_KEY`) y 10 (`RESOURCE_LIMIT`).
4. La salida de la CLI se escribe explícitamente y nunca convierte un error de validación en éxito; BrokenPipe en éxito es salida limpia (0).
5. `Event`/`Experiment` son DTO crudos; `ValidDocument` es la única prueba de validación completa.
6. La validación léxica de `dataset.path` no autoriza apertura; la resolución segura se implementará en Fase 2 con descriptores.
7. `original.text` no es evidencia de bytes; la evidencia canónica futura son bytes crudos con offsets y hash.
8. BLAKE3 se mantiene como elección para Fase 2, condicionada a compilar y medir en Rust 1.91.1; no se añadió todavía.

## 7. ADR nuevos

| ADR | Decisión |
|---|---|
| [ADR-0011](../decisions/0011-original-bytes-and-jsonl-contract.md) | Contrato de bytes originales, framing JSONL, límites, hashing/identidad, reanudación y errores |
| [ADR-0012](../decisions/0012-duplicate-keys-and-json-depth.md) | Rechazo recursivo de claves duplicadas y clasificación del límite de profundidad |
| [ADR-0013](../decisions/0013-safe-dataset-path-resolution.md) | Resolución segura de rutas de dataset en Fase 2; la validación léxica no autoriza |
| [ADR-0014](../decisions/0014-validation-boundary.md) | Frontera de confianza entre modelos crudos y `ValidDocument` |

ADR-0011 sustituye en parte ADR-0004/ADR-0010 en lo relativo a evidencia de bytes; ADR-0012 implementa la política de duplicados; ADR-0014 concreta la frontera de la API.

## 8. Estrategia de detección de claves duplicadas

`validate_bytes` deserializa a `UniqueValue`, un tipo interno con `Deserialize` manual mediante `serde::de::Visitor`:

- `visit_map` guarda las claves ya vistas en un `BTreeSet<String>`; si la clave se repite, devuelve error **antes** de insertar el siguiente valor.
- `visit_seq` desciende recursivamente en arrays; las primitivas se convierten a `serde_json::Value`.
- La comprobación cubre el objeto raíz, cualquier objeto anidado y cualquier objeto dentro de arrays, incluido `interpreted`.
- Las claves se comparan por su valor decodificado, por lo que `"a"` y `"\u0061"` colisionan.
- El error se clasifica por el prefijo estable `duplicate JSON object key: ` como `DUPLICATE_KEY`/exit 9. La clave mostrada se trunca a 80 caracteres y se escapa.
- No se añadió dependencia ni parser externo; `serde` ya estaba presente. Complejidad O(n) en bytes y O(k log k) en claves por objeto, acotada por el límite de 1 MiB.
- Las claves duplicadas dentro de una cadena (`original.text`) no se inspeccionan: son payload opaco, no parte del envelope. Se abordará con el parser de payload en Fase 2+.

## 9. Contrato de bytes originales

Resumen de ADR-0011 (completo en [integrity-contract.md](integrity-contract.md)):

- **Bytes originales** (`raw_payload_bytes`): evidencia canónica, sin decodificar ni normalizar.
- **Envelope AEGIS**: metadatos y, en v0.1, `original.text` como vista UTF-8; no sustituye a los bytes.
- **Derivado**: interpretación normalizada con `record_id` propio y referencia al original.
- Prohibido `String::from_utf8_lossy` para evidencia original. UTF-8 inválido conserva bytes y falla la ingestión JSONL (`RECORD_UTF8_INVALID`); no se sustituye por `U+FFFD`.
- Binarios y charsets no UTF-8 no se adivinan; un formato futuro deberá declararlos.
- `original.text` actual es texto UTF-8 exacto, pero no bytes crudos: el envelope puede reordenar claves, normalizar escapes o perder framing.

## 10. Contrato JSONL

- Separador `LF`; si el byte anterior es `CR`, el par `CRLF` es el terminador. Ningún byte del terminador pertenece al payload.
- `NONE` para el último registro sin salto; EOF tras terminador no crea registro vacío.
- Offsets `payload_start`, `payload_len`, `payload_end`, `next_offset`; `line_number` 1-based; `record_index` 0-based sin contar líneas vacías; `reader_sequence` monótona.
- Líneas vacías se contabilizan pero no son registros; una línea con espacios/CR es payload y fallará JSON.
- Registro final con JSON incompleto es `RECORD_JSON_INVALID`; `DATASET_TRUNCATED` solo si un tamaño/hash declarado no coincide.
- BOM se rechaza, no se elimina.
- Límites iniciales: 1 MiB por registro, 256 MiB por dataset, 100 000 registros, buffer de lectura de 64 KiB, profundidad JSON de 128. Configurables y registrados en el manifiesto; no se cambian entre reintentos del mismo run.
- Lectura acotada a `max_record_bytes + terminador + 1`; se emite `RECORD_TOO_LARGE` sin cargar el resto.
- Política fail-closed/fail-fast; errores tipificados (`RECORD_JSON_INVALID`, `RECORD_UTF8_INVALID`, `RECORD_TOO_LARGE`, `DATASET_TOO_LARGE`, `DATASET_TOO_MANY_RECORDS`, `READ_IO_ERROR`, `DATASET_TRUNCATED`, `DATASET_HASH_MISMATCH`) con offset, línea y longitud, sin volcar el contenido.

## 11. Política de hashing e identidad

- **BLAKE3** para Fase 2, no implementado en Fase 1.1; condicionado a compilarlo y medirlo en Rust 1.91.1.
- `payload_hash`: `BLAKE3("aegis.raw.payload.v1\0" || raw_payload_bytes)`; no incluye terminador ni posición.
- `dataset_hash`: `BLAKE3("aegis.raw.file.v1\0" || bytes completos del fichero, con terminadores)`.
- Hash de representación con dominio propio (`aegis.repr.v1\0`), nunca presentado como hash del original.
- `event_id`: 128 bits de `BLAKE3("aegis.event-id.v1\0" || source_key || u64be(sequence) || payload_hash)`. El mismo contenido en posiciones distintas comparte `payload_hash` pero no `event_id`.
- `record_id`: 128 bits según etapa/revisión/ordinal/hash de representación; opaco para el validador.
- Dominios versionados; cambiar campos/orden exige `v2`.
- **Integridad ≠ autenticidad:** sin firma, clave ni anclaje externo, quien controle store y manifiesto puede reescribir ambos.
- Reanudación: checkpoint con `next_offset`, `record_index`, `reader_sequence`, `prefix_hash`, `config_fingerprint`, `dataset_hash` al completar; se verifica el prefijo y se persiste en la misma transacción que la evidencia.

## 12. Política de rutas

- `dataset.path` sigue siendo validación léxica: relativa, sin `..`, `\`, NUL, raíz; no prueba existencia, tipo, symlinks ni confinamiento.
- Fase 2 deberá usar una **raíz explícita** de confianza, abrir por componentes con `openat`/`O_NOFOLLOW` (o `openat2` con `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS`), verificar con `fstat` que es fichero regular y no reabrir por nombre (sin ventana TOCTOU).
- Rechaza symlinks, directorios, FIFOs, sockets, dispositivos, componentes de control y prefijos de unidad; hardlinks/montajes quedan dentro del límite de confianza de la raíz.
- Solo Linux en la implementación inicial; llamadas POSIX mediante dependencia auditada, sin `unsafe` propio.
- Códigos futuros: `ROOT_NOT_DIRECTORY`, `PATH_INVALID`, `PATH_ESCAPE`, `SYMLINK_REJECTED`, `NOT_REGULAR_FILE`, `OPEN_IO_ERROR`.

## 13. Cambios en el manejo de errores

- Nuevos `ErrorKind`: `DuplicateKey` (`DUPLICATE_KEY`, exit 9) y `ResourceLimit` (`RESOURCE_LIMIT`, exit 10). Los códigos 0, 2–8 no cambian.
- `ValidationError` añade `DuplicateKey { message }` y `ResourceLimit { message }`.
- `validate_bytes` ordena: tamaño → parseo con `UniqueValue` (duplicados / profundidad / sintaxis) → clasificación → JSON Schema → semántica → construcción tipada.
- `ValidDocument` ya no expone campos públicos; los consumidores usan getters.
- CLI: stdout BrokenPipe en éxito → 0; otro fallo de stdout → intenta `error[IO_ERROR]` en stderr y devuelve 3; fallo de stderr en validación fallida preserva el exit original; fallo de impresión de ayuda/versión → 3 salvo BrokenPipe; errores de uso de clap conservan 2.
- No se usa `catch_unwind`.

## 14. Nuevos tests y cobertura

- Total: **67 passed** (15 unitarios de librería, 20 integración CLI, 32 integración API, 0 doc-tests, 0 fallidos, 0 ignorados).
- 20 tests nuevos respecto a Fase 1: duplicados en todas las ubicaciones y clave escapada, duplicado que oculta valor inválido, profundidad 125/126, UTF-8 inválido/truncado/BOM, vacío/trailing garbage, límite exacto, directorio, SemVer válido/inválido, API cruda inválida, códigos 9/10, `/dev/full`, pipes rotos reales y writers unitarios.
- Detalle en [test-matrix.md](test-matrix.md). No se añadieron `proptest`, fuzz ni benchmarks.

## 15. Dependencias añadidas o eliminadas

- **Ninguna.** `Cargo.toml` y `Cargo.lock` no cambiaron.
- Runtime: `clap` 4.6.10, `serde` 1.0.230, `serde_json` 1.0.157, `jsonschema` 0.66.1 (`default-features = false`), `thiserror` 2.0.21. Dev: `assert_cmd` 2.2.2, `predicates` 3.1.4, `tempfile` 3.27.0.
- `Cargo.lock`: **107 paquetes** (raíz `aegisrange` + 106 dependencias, incluidas otras plataformas y dev).
- Árbol normal Linux (`cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal`, entradas únicas): **73** (raíz + 72 externas).
- Licencias: 13 expresiones, todas con alternativa permisiva; `r-efi` (LGPL entre tres alternativas) no entra en Linux. Detalle reproducible en [dependencies.md](../phase1/dependencies.md).

## 16. Resultados de todos los comandos ejecutados

Verificación final tras los últimos cambios:

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | **OK** (se aplicó `cargo fmt --all` para ordenar un import de test antes de la comprobación final) |
| `cargo clippy --all-targets --all-features -- -D warnings` | **OK**, sin warnings |
| `cargo test --locked` | **OK**: 67 passed, 0 failed, 0 ignored |
| `cargo build --release --locked` | **OK** (compilación 33,80 s) |
| `cargo tree --locked` | **OK**; 73 entradas únicas en el árbol normal Linux |
| Tamaño de `target/release/aegis` | **8 438 264 bytes** |
| SHA-256 del binario | `0d35eb0c3cbc2190509da40eeba3f50de7d6a2c3477ac576e865a097eb88a665` |
| 100 × `aegis validate fixtures/valid/event-minimal.json` | wall 0,25 s; user 0,11 s; sys 0,14 s; RSS máx. **6 912 KB** (~2,5 ms/invocación) |
| `command -v cargo-audit cargo-deny gitleaks trivy` | Ninguno encontrado; **no ejecutados**, no instalados |
| `cargo metadata --locked` / análisis de licencias | Ejecutado; 107 paquetes, 13 expresiones, alternativas permisivas |

Medición de rendimiento de arranque + validación de un fixture diminuto, no un benchmark de throughput. No se optimizó nada.

## 17. Limitaciones pendientes

1. Los contratos de bytes/JSONL, hashing/IDs y rutas están documentados, **no implementados**.
2. No hay lector JSONL, almacén de bytes, SQLite, BLAKE3, replay, fault injection ni diagnóstico.
3. `original.text` no es evidencia byte a byte; `interpreted` no se contrasta con `original`; no se detectan duplicados dentro del JSON embebido en `original.text`.
4. La API pública sigue permitiendo construir `Event`/`Experiment` crudos inválidos; la frontera es `ValidDocument`. Un futuro flujo debe aceptar `&ValidDocument`.
5. SemVer se valida por regex en el esquema; no se comprueba unicidad de `(id, version)` ni orden de versiones.
6. `dataset.path` no se resuelve ni se comprueba en disco.
7. Sin `cargo-audit`/RUSTSEC, `cargo-deny`, Gitleaks, Trivy, CI ni fuzzing; no se auditó `unsafe` de dependencias.
8. Sin commits ni hash Git; todo el árbol sigue sin versionar.
9. `cargo-audit`/`cargo-deny` y la revisión humana del contrato de bytes siguen siendo recomendables antes de abrir Fase 2.

## 18. Evaluación final

# APPROVED

**Fase 1.1 aprobada para su alcance** (hardening del validador/CLI y contratos documentales): los 10 criterios de aceptación de la fase se cumplen y los comandos disponibles pasan.

Esta aprobación **no autoriza la Fase 2**. Antes de implementar ingestión, el responsable debe revisar y aceptar ADR-0011 (bytes/framing/hash) y ADR-0013 (rutas), y decidir el siguiente slice. Los hallazgos AUDIT-001 y AUDIT-006 quedan cerrados como **DOCUMENTED**, no como implementados. No se hicieron commits ni push.
