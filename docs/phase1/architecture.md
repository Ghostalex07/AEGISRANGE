# Fase 1 — Arquitectura del modelo y validador

- **Estado:** implementado y verificado localmente (2026-12-14).
- **Alcance:** tipos de evento y experimento, JSON Schema v0.1, validador y CLI `aegis validate`.
- **Fuera de alcance:** ingestion de datasets, normalización, replay, hashing, almacenamiento, inyección de fallos, integridad, diagnóstico y Sigma.

## Decisión de estructura

Un único paquete Cargo (`aegisrange`) con librería y binario `aegis`. No se crean crates vacíos para `events`, `ingest`, `replay`, etc. Esos límites se reflejan en módulos y en la documentación hasta que exista código real que justifique separarlos.

```text
Cargo.toml
src/
  lib.rs         # #![forbid(unsafe_code)]; expone cli, event, experiment, validation
  main.rs        # convierte run_from(args) en ExitCode
  event.rs       # Event, EventId, RecordId, Source, OriginalContent
  experiment.rs  # Experiment, ExperimentId, Dataset
  validation.rs  # carga limitada, parseo, esquema, semántica, errores
  cli.rs         # clap: aegis validate <FILE> [--max-bytes N]
schemas/
  event.schema.json
  experiment.schema.json
fixtures/
  valid/
  invalid/
tests/
  validation_api.rs
  cli_validate.rs
```

## Flujo de validación

```text
ruta del archivo
  │
  ├─ open + metadata (si es archivo regular, rechaza tamaño > límite)
  ├─ read con take(max_bytes + 1)
  ├─ comprobar tamaño real
  ├─ UniqueValue (visitor Serde recursivo) -> Value
  │    ├─ clave duplicada -> DUPLICATE_KEY (9)
  │    ├─ recursion limit exceeded -> RESOURCE_LIMIT (10)
  │    └─ otro error de parseo -> SYNTAX_ERROR (5)
  ├─ clasificar por schema_version
  │    ├─ desconocida/no string/raíz no objeto -> SCHEMA_ERROR (7)
  │    ├─ aegis.event/* o aegis.experiment/* no soportada -> UNSUPPORTED_VERSION (6)
  │    └─ versión exacta -> Event | Experiment
  ├─ JSON Schema (Draft 2020-12, embebido, compilado una vez con OnceLock)
  │    └─ error -> SCHEMA_ERROR (7)
  ├─ reglas semánticas locales
  │    ├─ evento: parent_record_id != record_id
  │    └─ experimento: dataset.path relativa y segura
  │         └─ error -> SEMANTIC_ERROR (8)
  └─ construir Event/Experiment desde el Value validado y devolver ValidDocument
```

La validación es **síncrona y sin red**. Los esquemas se embeben con `include_str!`; `jsonschema` se compila con `default-features = false`, por lo que no se habilitan resolución HTTP/TLS. El orden de comprobaciones es deliberado: un archivo demasiado grande se rechaza antes de parsear; una versión futura se reporta como no soportada antes de errores estructurales de la versión actual.

## Módulos e interfaces

| Módulo | Responsabilidad | Interfaz principal |
|---|---|---|
| `event` | Modelo tipado y validación de IDs de evento | `Event`, `EventId::parse`, `RecordId::parse` |
| `experiment` | Manifiesto mínimo de experimento | `Experiment`, `ExperimentId::parse` |
| `validation` | Cargar, parsear, validar y clasificar documentos | `validate_bytes`, `validate_file`, `ValidDocument`, `ValidationError`, `ErrorKind` |
| `cli` | Adaptar argumentos y salida de proceso | `run_from(args) -> u8` |
| `main` | Punto de entrada | `ExitCode` |

`validate_bytes` permite validar contenido ya en memoria y facilita tests y futuras integraciones. `validate_file` añade la política de tamaño y E/S. No hay estado global mutable: los validadores de esquema se inicializan una vez de forma segura con `OnceLock`.

## Errores y códigos de salida

| `ErrorKind` | Código | Exit | Cuándo |
|---|---|---|---|
| `FileNotFound` | `FILE_NOT_FOUND` | 3 | La ruta no existe |
| `Io` | `IO_ERROR` | 3 | Otro error de apertura/lectura |
| `FileTooLarge` | `FILE_TOO_LARGE` | 4 | Supera `--max-bytes` (por defecto 1 048 576) |
| `Syntax` | `SYNTAX_ERROR` | 5 | JSON mal formado |
| `UnsupportedVersion` | `UNSUPPORTED_VERSION` | 6 | `schema_version` de la familia `aegis.event/*` o `aegis.experiment/*` distinta de v0.1 |
| `Schema` | `SCHEMA_ERROR` | 7 | Raíz no objeto, versión ausente/desconocida, campo obligatorio/desconocido, tipo/patrón inválido |
| `Semantic` | `SEMANTIC_ERROR` | 8 | Auto-padre o `dataset.path` no segura |
| `DuplicateKey` | `DUPLICATE_KEY` | 9 | Clave repetida en cualquier objeto JSON del envelope |
| `ResourceLimit` | `RESOURCE_LIMIT` | 10 | Documento supera el límite de profundidad del parser (128) |
| — (clap) | — | 2 | Uso incorrecto, subcomando o opción desconocidos |
| — | — | 0 | Éxito o `--help`/`--version` |

La salida de éxito es `OK <event|experiment> <schema_version>` por stdout. Los errores van a stderr con el formato `error[CODIGO]: mensaje`. El proceso no entra en pánico por entradas de usuario ni por fallos de stdout/stderr: la escritura se controla con `Write`/`writeln!` (ver [cli.md](cli.md)). Los únicos `expect` están respaldados por invariantes de esquemas embebidos o por validación previa.

`ValidDocument` tiene campos privados y solo se obtiene de `validate_bytes`/`validate_file`; expone `kind()`, `schema_version()`, `event()` y `experiment()`. Los modelos crudos `Event`/`Experiment` no sustituyen a esa frontera (ADR-0014). El parseo usa `UniqueValue` para rechazar duplicados antes de `serde_json::Value` (ADR-0012).

## Seguridad y límites

- `#![forbid(unsafe_code)]` en librería y binario.
- No se ejecutan comandos ni se interpretan campos como rutas de ejecución.
- No hay acceso a red en dependencias resueltas para Linux (verificado con `cargo tree`).
- El tamaño se comprueba antes de leer cuando es un archivo regular y también durante la lectura con `take(limit + 1)`.
- Los campos desconocidos se rechazan en el envelope y en los objetos anidados; `interpreted` admite un objeto JSON libre porque es una vista derivada y no se usa para validar el original.
- `dataset.path` no se resuelve ni se abre en Fase 1; solo se comprueba que sea relativa y sin `..`, `\`, NUL ni raíz. **Esta validación léxica no autoriza ninguna apertura**; la resolución segura (raíz explícita, `openat`/`O_NOFOLLOW`/`openat2`, symlinks, TOCTOU) está especificada en [ADR-0013](../decisions/0013-safe-dataset-path-resolution.md) para Fase 2.
- El parseo rechaza claves duplicadas en cualquier objeto del envelope con `UniqueValue` y clasifica la profundidad excesiva como límite de recursos; el contrato de bytes/framing/hash está en [ADR-0011](../decisions/0011-original-bytes-and-jsonl-contract.md) y [integrity-contract.md](../phase1-1/integrity-contract.md), no implementado en Fase 1.1.
- No se registran secretos ni se incluye telemetría real en fixtures.

## Qué NO demuestra esta fase

- Que un `event_id` sea único o se haya derivado correctamente.
- Que `original.text` sea byte a byte el flujo de la fuente (es texto UTF-8 exacto; el envelope JSON puede escapar o reordenar).
- Que `interpreted` coincida semánticamente con `original`.
- Que un experimento tenga un dataset existente, sea ejecutable o contenga fallos.
- Integridad criptográfica, autenticidad o resistencia a manipulación del almacenamiento.

## Extensiones previstas (no implementadas)

| Fase | Dónde encaja |
|---|---|
| 2 — Ingestion | Leer JSONL, asignar `sequence`/`sequence_origin`, conservar bytes exactos, generar IDs y hashes con un componente separado |
| 3 — Replay | Orden total determinista y reloj lógico |
| 4 — Integrity | Checks por etapa y comparación con originales |
| 5 — Faults | Catálogo declarativo de mutaciones |
| 6 — Diagnosis | Primera etapa fallida y evidencia |
| 7 — Sigma | Adaptador, no parser propio |
