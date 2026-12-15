# Fase 1.1 — Hardening de validación, CLI y API

- **Fecha:** 2026-12-14
- **Alcance:** cerrar los problemas de Fase 1 resolubles sin implementar ingestión.
- **No incluye:** lectura JSONL, almacenamiento de bytes, SQLite, BLAKE3, replay, fallos, diagnóstico, Sigma, Tokio, eBPF.
- **Referencias:** [ADR-0011](../decisions/0011-original-bytes-and-jsonl-contract.md), [ADR-0012](../decisions/0012-duplicate-keys-and-json-depth.md), [ADR-0013](../decisions/0013-safe-dataset-path-resolution.md), [ADR-0014](../decisions/0014-validation-boundary.md).

## 1. Claves JSON duplicadas en cualquier profundidad

`validate_bytes` ya no deserializa directamente a `serde_json::Value`. Usa un tipo interno `UniqueValue` con un `Visitor` de Serde (`src/validation.rs`) que:

1. Recorre objetos, arrays y primitivas con `deserialize_any`.
2. Mantiene un `BTreeSet<String>` por objeto con las claves ya vistas.
3. Rechaza una clave repetida antes de insertar su valor.
4. Compara claves por su valor decodificado: `"a"` y `"\u0061"` colisionan.
5. Se aplica en la raíz, `source`, `original`, `dataset`, `interpreted`, objetos dentro de arrays y cualquier objeto futuro del envelope.

No se añadió parser ni dependencia. El error de Serde lleva el prefijo estable `duplicate JSON object key: ` y se clasifica como:

- `ErrorKind::DuplicateKey`
- código `DUPLICATE_KEY`
- exit **9**

La clave se muestra truncada a 80 caracteres y escapada; no se imprime el documento. Una clave duplicada dentro de una cadena (`original.text` que contiene JSON) no se inspecciona: es payload opaco y le corresponde al futuro parser de payload.

## 2. Límite de profundidad JSON

`serde_json` mantiene su límite de recursión de 128 niveles; no se desactiva. La medición con el validador actual es:

| Caso | Resultado |
|---|---|
| 125 arrays anidados dentro de `interpreted` | Válido (exit 0) |
| 126 arrays anidados | `ErrorKind::ResourceLimit`, código `RESOURCE_LIMIT`, exit **10** |

El mensaje de Serde que contiene `recursion limit exceeded` se clasifica como recurso, no como sintaxis. El resto de errores de parseo sigue siendo `ErrorKind::Syntax` / `SYNTAX_ERROR` / exit 5. No se aceptan documentos arbitrariamente profundos.

## 3. CLI sin pánicos de salida

`src/cli.rs` ya no usa `println!` ni `eprintln!`. `run_from` delega en `run_from_with_io` con writers genéricos y aplica esta política:

| Situación | Resultado |
|---|---|
| Validación correcta, stdout escribible | `OK ...`, exit 0 |
| stdout roto (`BrokenPipe`) en éxito | exit 0, sin pánico |
| Otro error de escritura de stdout (p. ej. `/dev/full`) | intenta escribir `error[IO_ERROR]` en stderr y devuelve exit 3 |
| Error de validación, stderr escribible | `error[CODIGO]...`, exit de validación (3–10) |
| Error de validación, stderr roto | se preserva el exit de validación; no se oculta con 0 o 3 |
| `--help`/`--version`, stdout escribible | salida de clap, exit 0 |
| `--help`/`--version`, stdout roto | exit 0 |
| `--help`/`--version`, otro error de escritura | exit 3 |
| Error de uso de clap | exit 2; un fallo de escritura no lo convierte en éxito |

No se usa `catch_unwind`. Los errores de salida se manejan con `Result` de `Write`/`writeln!` y `flush`. Los tests usan writers unitarios, `/dev/full` en Linux y un `UnixStream` convertido a `OwnedFd`/`Stdio` para simular un pipe roto real.

## 4. SemVer 2.0.0

La expresión regular de `schemas/experiment.schema.json` se corrigió para que los identificadores numéricos de prerelease no acepten ceros iniciales. La metadata de build sí puede llevarlos.

| Versión | Resultado |
|---|---|
| `1.0.0` | Válida |
| `1.0.0-alpha` | Válida |
| `1.0.0-alpha.1` | Válida |
| `1.0.0+build.01` | Válida |
| `1.0.0-01` | Rechazada |
| `1.0.0-alpha.01` | Rechazada |
| `01.0.0` | Rechazada |
| `1.0.0-` | Rechazada |
| `1.0.0+` | Rechazada |

No se añadió dependencia SemVer.

## 5. Frontera de la API

- `Event` y `Experiment` siguen siendo modelos crudos con campos públicos. Su deserialización Serde garantiza forma, tipos, campos obligatorios/desconocidos, formato de IDs y presencia de `parent_record_id`, pero **no** todo el contrato (patrones, rangos, `schema_version` constante, auto-padre, ruta).
- `ValidDocument` tiene campos privados y no tiene constructor público. Solo se obtiene por `validate_bytes` o `validate_file` tras pasar todas las comprobaciones. Expone `kind()`, `schema_version()`, `event() -> Option<&Event>` y `experiment() -> Option<&Experiment>`.
- El valor tipado se construye desde el mismo `Value` ya validado; no se vuelve a parsear el texto.
- La regla para fases futuras es que la persistencia/ingestión reciba `&ValidDocument`, no un `Event` crudo. Ver ADR-0014.

Esto no cambia los modelos de Fase 1 ni rompe la serialización; cambia la forma de consumir el resultado de validar.

## 6. Rutas y bytes originales

La validación léxica de `dataset.path` se mantiene como comprobación de forma. **No es una autorización de apertura**: no comprueba existencia, symlinks, tipo de archivo ni confinamiento. La resolución segura para Fase 2 está especificada en ADR-0013 (raíz explícita, `openat`/`O_NOFOLLOW` o `openat2`, `fstat` de fichero regular, sin ventana TOCTOU).

La conservación de bytes originales tampoco se implementa en Fase 1.1. El contrato de tres capas (bytes crudos, envelope, derivado), framing JSONL, límites, hashes, reanudación y errores está en ADR-0011 y resumido en [integrity-contract.md](integrity-contract.md). `original.text` sigue siendo texto UTF-8 exacto, no evidencia de bytes.

## 7. Dependencias y documentación

No se añadieron ni eliminaron dependencias. Se recalcularon las cifras con `cargo metadata --locked`, `cargo tree --locked` y `Cargo.lock`; están en [dependencies.md](../phase1/dependencies.md) y en el [informe](report.md). `cargo-audit`, `cargo-deny`, Gitleaks y Trivy siguen sin ejecutarse porque no están instalados; no se instalaron.

## 8. Cobertura adversarial añadida

La suite creció de 47 a **67 tests**:

- duplicados en raíz, `source`, `original`, `dataset`, `interpreted`, anidamiento, arrays y claves escapadas;
- duplicado que intenta ocultar un valor inválido;
- profundidad 125/126;
- UTF-8 inválido, UTF-8 truncado, BOM, vacío, truncado y trailing garbage;
- límite exacto de tamaño y un byte menos;
- directorio como entrada;
- SemVer válido e inválido;
- estados inválidos de la API cruda frente a `validate_bytes`;
- stdout/stderr llenos o rotos, incluido `BrokenPipe` real.

El detalle está en [test-matrix.md](test-matrix.md).
