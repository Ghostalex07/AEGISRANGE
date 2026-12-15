# AEGISRANGE — Informe de Fase 1

**Fecha:** 2026-12-14
**Estado:** Fase 1 implementada y verificada localmente; endurecida por Fase 1.1; Fase 2 no iniciada.
**Alcance:** modelo de evento y experimento v0.1, JSON Schema, validador y CLI `aegis validate`.

> **Nota de actualización (Fase 1.1):** este informe conserva el registro de Fase 1. Las cifras y limitaciones vigentes están en [docs/phase1-1/report.md](../phase1-1/report.md). Cambios principales: detección de claves duplicadas (`DUPLICATE_KEY`/exit 9), límite de profundidad (`RESOURCE_LIMIT`/exit 10), CLI sin pánicos de escritura, SemVer 2.0.0, frontera `ValidDocument`, 67 tests, 107 paquetes en el lock y 73 entradas únicas en el árbol normal Linux. Los contratos de bytes y rutas están documentados en ADR-0011/0013, no implementados.

## 1. Estado y alcance

Se partió de la Fase 0 documentada (24 archivos Markdown, sin código) y de un directorio sin repositorio Git. Se inicializó Git en la rama `main` sin crear commits ni hacer push. Todo el contenido queda sin commitear, como trabajo local revisable.

La Fase 1 se limitó a lo acordado: definir el modelo mínimo, validarlo contra JSON Schema, exponer un CLI de validación con límites de tamaño y cubrirlo con tests. **No se implementó** ingestión de datasets, normalización, replay, hashing, SQLite, inyección de fallos, integridad, diagnóstico, Sigma, collector, eBPF, red, dashboard ni API.

No se modificó ningún documento de Fase 0. Las decisiones nuevas están en `docs/phase1/` y en el ADR-0010. La contradicción entre el `event_id` derivado por hash de Fase 0 y la ausencia de hashing en Fase 1 queda resuelta explícitamente por ese ADR.

## 2. Archivos creados y modificados

**Configuración y licencias**

- `Cargo.toml`, `Cargo.lock`
- `.gitignore`
- `LICENSE-MIT`, `LICENSE-APACHE` (licencia del proyecto `MIT OR Apache-2.0`)
- `AGENTS.md` (convenciones reales; se sustituyó el stub inicial sin convenciones)
- `README.md` (actualizado con el estado y enlaces de Fase 1)

**Código**

- `src/lib.rs`, `src/main.rs`
- `src/event.rs`, `src/experiment.rs`
- `src/validation.rs`, `src/cli.rs`

**Esquemas y fixtures**

- `schemas/event.schema.json`, `schemas/experiment.schema.json`
- `fixtures/valid/`: `event-minimal.json`, `event-derived.json`, `experiment-minimal.json`, `experiment-full.json`
- `fixtures/invalid/`: `syntax.json`, `event-missing-field.json`, `event-unknown-field.json`, `event-unsupported-version.json`, `event-self-parent.json`, `experiment-unknown-field.json`, `experiment-unsupported-version.json`, `experiment-path-traversal.json`

**Tests**

- `tests/validation_api.rs`
- `tests/cli_validate.rs`

**Documentación**

- `docs/phase1/architecture.md`
- `docs/phase1/event-model.md`
- `docs/phase1/experiment-model.md`
- `docs/phase1/cli.md`
- `docs/phase1/dependencies.md`
- `docs/phase1/report.md` (este informe)
- `docs/decisions/0010-phase1-identity-correction.md`

## 3. Modelo de evento `aegis.event/v0.1`

Implementado en `src/event.rs` y `schemas/event.schema.json`. Campos obligatorios: `schema_version`, `event_id`, `record_id`, `parent_record_id` (presente, nullable), `source` (`kind`, `name`, `sequence`, `sequence_origin`), `event_type` y `original` (`media_type`, `text`). Opcional: `interpreted`.

Garantías de esta fase:

- El envelope rechaza campos desconocidos; `interpreted` es la única vista libre y es opcional.
- `original.text` se conserva literalmente como texto UTF-8 y nunca se deriva de `interpreted`.
- Una representación derivada tiene `record_id` nuevo y `parent_record_id` distinto de sí mismo; comparte `event_id` con su original.
- Omitir `parent_record_id` falla, tanto en JSON Schema como en la deserialización tipada (`Option` con `deserialize_with`).
- `event_id` es lógico y estable; `record_id` identifica una representación. Un duplicado o una vista derivada pueden compartir `event_id`.

Decisión importante: **Fase 1 no genera ni deriva IDs y no calcula hashes**. Los IDs son opacos con forma `evt_`/`rec_` + 32 hex. La derivación prevista con BLAKE3 y el hash de bytes exactos se posponen a una fase con ingestion/evidence store real; el detalle está en el ADR-0010.

Timestamps, normalización, procedencia, fallos, etiquetas y hash quedan fuera de v0.1 de forma deliberada. En Fase 1.1 las claves JSON duplicadas se rechazan en cualquier profundidad (`DUPLICATE_KEY`/exit 9) y la profundidad excesiva se reporta como `RESOURCE_LIMIT`/exit 10. Siguen vigentes: `original.text` no es el flujo de bytes crudo (contrato en ADR-0011) y `interpreted` no se contrasta con `original`.

## 4. Modelo de experimento `aegis.experiment/v0.1`

Implementado en `src/experiment.rs` y `schemas/experiment.schema.json`. Campos: `schema_version`, `id` (`EXP-...`), `version` SemVer, `title`, `description` opcional, `seed` y `dataset` (`path`, `format: "jsonl"`). Rechaza campos desconocidos.

`dataset.path` se valida semánticamente como ruta relativa y segura: rechaza vacío, `/`, `..`, `\` y NUL; la ruta no se abre ni se resuelve en esta fase. `seed` se conserva para el futuro pero no se usa. `pipeline`, `faults`, `assertions`, `expected`, `limits` y el hash del dataset quedan diferidos.

## 5. Identidad y corrección respecto a Fase 0

El ADR-0010 supersede la parte de generación de identidades del ADR-0004. Motivo: el envelope de Fase 1 contiene `String` UTF-8, no los bytes originales; derivar hashes dentro del validador daría una garantía falsa. La Fase 1 valida forma y relaciones locales (`parent_record_id != record_id`), pero no puede demostrar que un ID se haya derivado bien, que sea único ni que dos eventos con el mismo `event_id` sean el mismo evento lógico. No se añadió un trait `ContentHasher` vacío; se documentó el contrato futuro y se implementará cuando exista un consumidor real.

## 6. Validación y CLI `aegis validate`

El flujo es: límite de tamaño → parseo con `UniqueValue` (rechaza claves duplicadas en cualquier objeto; `DUPLICATE_KEY`/9) → clasificación por `schema_version` → JSON Schema embebido (Draft 2020-12) → reglas semánticas → `ValidDocument`. `jsonschema` usa `default-features = false`; los esquemas se compilan una vez con `OnceLock`. La profundidad máxima del parser (128) se clasifica como `RESOURCE_LIMIT`/10; el resto de errores de parseo es `SYNTAX_ERROR`/5.

```console
$ ./target/release/aegis validate fixtures/valid/event-minimal.json
OK event aegis.event/v0.1

$ ./target/release/aegis validate fixtures/valid/experiment-full.json
OK experiment aegis.experiment/v0.1

$ ./target/release/aegis validate fixtures/invalid/event-self-parent.json
error[SEMANTIC_ERROR]: semantic validation failed: parent_record_id must not equal record_id
```

Códigos de salida: 0 éxito; 2 uso incorrecto (clap); 3 `FILE_NOT_FOUND`/`IO_ERROR`; 4 `FILE_TOO_LARGE`; 5 `SYNTAX_ERROR`; 6 `UNSUPPORTED_VERSION`; 7 `SCHEMA_ERROR`; 8 `SEMANTIC_ERROR`; 9 `DUPLICATE_KEY`; 10 `RESOURCE_LIMIT`. El límite por defecto es 1 048 576 bytes; se comprueba con metadata (si es archivo regular) y con lectura limitada `take(limit + 1)`. La CLI escribe con `Write`/`writeln!` y no entra en pánico si stdout/stderr fallan; la política está en [cli.md](cli.md).

## 7. Seguridad y límites

- `#![forbid(unsafe_code)]` en librería y binario.
- Sin red, sin ejecución de comandos, sin escritura de archivos, sin privilegios.
- Entradas no confiables acotadas por tamaño; errores gestionados con `thiserror`; sin pánicos esperados por datos de usuario.
- Campos desconocidos rechazados; versión futura reportada como `UNSUPPORTED_VERSION`; rutas de dataset relativas y sin traversal sintáctico.
- No se resuelven symlinks ni se comprueba la existencia del dataset: se hará en ingestion.
- No hay telemetría real ni secretos en fixtures.

## 8. Pruebas ejecutadas y resultados reales

Se trabajó con TDD: los tests de API/CLI se escribieron antes de que existieran la librería y el binario; la primera ejecución falló con `E0433` (crate `aegisrange` no resuelto). Después de implementar, `cargo test --locked` pasa:

| Suite | Tests | Resultado |
|---|---:|---|
| Unitarios de librería (`src/*.rs`) | 15 | 15 passed |
| Integración CLI (`tests/cli_validate.rs`) | 20 | 20 passed |
| Integración API (`tests/validation_api.rs`) | 32 | 32 passed |
| Doc-tests / binario | 0 | 0 passed |
| **Total** | **67** | **67 passed, 0 failed, 0 ignored** |

Cubren evento mínimo/derivado/`interpreted`, roundtrip de tipos, todos los códigos de exit 2–10, tamaño por defecto y personalizado, versión futura, campos desconocidos, IDs inválidos, SemVer, auto-padre, path traversal/absoluto, JSON inválido, raíz no objeto, claves duplicadas, profundidad, UTF-8 inválido/BOM, trailing garbage, directorios, fallos de escritura y broken pipes, y ayuda. Detalle en [test-matrix.md](../phase1-1/test-matrix.md). No hay tests de rendimiento, propiedades, fuzzing ni datos reales.

## 9. Formato, lint y build

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | Correcto, sin diffs |
| `cargo clippy --all-targets --all-features -- -D warnings` | Correcto, sin warnings |
| `cargo build --release --locked` | Correcto en Fase 1.1; compilación release 33,80 s |
| `cargo test --locked` | 67/67 en verde tras Fase 1.1 |

Se corrigieron un `unused_mut` en `validation.rs` y un `useless_vec` en un test antes de considerar la fase verde. En Fase 1.1 se corrigió además el orden de un import de test detectado por `cargo fmt --check`.

## 10. Dependencias, red y licencias

- Directas: `clap` 4.6.10, `serde` 1.0.230, `serde_json` 1.0.157, `jsonschema` 0.66.1 (`default-features = false`), `thiserror` 2.0.21; desarrollo: `assert_cmd` 2.2.2, `predicates` 3.1.4, `tempfile` 3.27.0.
- `Cargo.lock`: **107 paquetes** (raíz + 106 dependencias, incluidas otras plataformas y dev). Árbol normal Linux: **73 entradas únicas** `name version` (raíz + 72 externas), calculadas con `cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal --format '{p}' --prefix none | sed 's/ (\*)$//' | sort -u | wc -l`. Las cifras 106/84 de la primera versión del informe eran incorrectas.
- `cargo tree -e features` no muestra `tokio`, `reqwest`, `hyper`, TLS ni cliente HTTP. Los esquemas están embebidos.
- Licencias de todo el grafo revisadas desde `cargo metadata`: todas las alternativas usadas son permisivas (MIT, Apache-2.0, BSD-2-Clause, MIT-0, Unlicense, Zlib, Unicode-3.0, LLVM-exception). `r-efi` aparece en el lock con triple licencia (MIT/Apache/LGPL) pero no entra en Linux. No hay GPL/AGPL obligatoria en el árbol Linux. Detalle completo en `docs/phase1/dependencies.md`.
- **No ejecutados:** `cargo audit`, `cargo deny`, `gitleaks`, `trivy` porque no están instalados. No se afirma que pasaran. No se auditó el uso de `unsafe` dentro de dependencias.

## 11. Rendimiento y consumo medido

Medición real con `/usr/bin/time` sobre el binario release y los fixtures incluidos (equipo de Fase 0: Linux Mint 22.3, Ryzen 5 PRO 5675U, 30,15 GiB RAM, Rust 1.91.1):

- Fase 1 inicial: validar `event-minimal.json` y `experiment-full.json` daba RSS máximo 6 656 KB y 7 168 KB; 100 ejecuciones de `event-minimal.json`: 0,50 s wall, 0,18 s user, 0,31 s sys, RSS máximo 6 784 KB; binario release 8 301 576 bytes.
- Fase 1.1 (medición final): 100 ejecuciones consecutivas de `aegis validate event-minimal.json`: **0,25 s wall**, 0,11 s user, 0,14 s sys, RSS máximo **6 912 KB** (~2,5 ms por invocación). Binario release: **8 438 264 bytes**; SHA-256 `0d35eb0c3cbc2190509da40eeba3f50de7d6a2c3477ac576e865a097eb88a665`.

Las cifras varían ligeramente entre ejecuciones; son mediciones de arranque + validación de documentos diminutos, no un benchmark de throughput ni de datasets grandes. No se optimizó nada.

## 12. Limitaciones y problemas pendientes

1. Sin generación de IDs ni hashing de contenido; el contrato de bytes/IDs está documentado en ADR-0011 para Fase 2, no implementado.
2. Claves duplicadas **rechazadas** en el envelope (Fase 1.1); las duplicadas dentro de `original.text` como payload opaco quedan para el parser de payload.
3. `original.text` es texto UTF-8 exacto, no bytes crudos garantizados; contrato en ADR-0011.
4. `interpreted` no se valida semánticamente contra `original`.
5. Sin comprobación de existencia, formato o confinamiento real (symlinks) del dataset; contrato en ADR-0013, no implementado.
6. Sin timestamps, normalización, replay, fallos, integridad, diagnóstico, SQLite ni Sigma.
7. Sin `cargo audit`, `cargo deny`, CI ni escaneo de secretos ejecutado.
8. Sin tests de propiedades, fuzz, benchmarks ni fixtures procedentes de logs reales.
9. Los documentos de Fase 0 siguen describiendo el diseño aspiracional de hashing/IDs; el ADR-0010 es la referencia vigente para Fase 1.
10. No hay commits; todo el árbol está sin versionar en Git.

## 13. Criterios de aceptación y recomendación para Fase 2

**Criterios de Fase 1**

- [x] Modelo de evento v0.1 con original separado de interpretado, IDs válidos y relación padre/hijo.
- [x] Modelo de experimento v0.1 con ID estable, versión, semilla y dataset relativo.
- [x] JSON Schema embebido, estricto y sin red.
- [x] CLI `aegis validate` con códigos de salida estables y límite de tamaño.
- [x] Tests automatizados en verde (67 tras Fase 1.1) y corrección TDD documentada.
- [x] Formato, clippy y build release correctos.
- [x] Documentación de arquitectura, modelos, CLI, dependencias, licencias y corrección de identidad.
- [x] Fase 1.1: hardening y contratos de integridad cerrados documentalmente; ver [docs/phase1-1/report.md](../phase1-1/report.md).
- [x] Sin implementar funcionalidades de fases posteriores.

**Recomendación:** Fase 1 **aprobada para su alcance** y Fase 1.1 **aprobada para su alcance**; la Fase 2 no está autorizada automáticamente. Si el responsable revisa y acepta ADR-0011 (bytes/framing/hash) y ADR-0013 (rutas), la Fase 2 debería ser un vertical slice pequeño de ingestion JSONL: lector de bytes acotado, conservación de bytes originales antes de decodificar, secuencia de lector cuando falte, resolvedor seguro bajo raíz explícita y tests adversariales. No introducir Tokio, SQLite, replay, fallos ni Sigma hasta que ese slice tenga tests y mediciones. **No se inicia la Fase 2 en este encargo.**
