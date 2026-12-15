# Fase 1 — CLI `aegis validate`

Implementación: [`src/cli.rs`](../../src/cli.rs). El binario se construye con `cargo build --release` y queda en `target/release/aegis`.

## Uso

```text
AEGISRANGE local validation CLI

Usage: aegis <COMMAND>

Commands:
  validate  Validate an event or experiment JSON document
  help      Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

```text
Usage: aegis validate [OPTIONS] <FILE>

Arguments:
  <FILE>  Path to the JSON document

Options:
      --max-bytes <BYTES>  Maximum accepted file size in bytes [default: 1048576]
  -h, --help               Print help
```

## Ejemplos reales

```console
$ ./target/release/aegis validate fixtures/valid/event-minimal.json
OK event aegis.event/v0.1

$ ./target/release/aegis validate fixtures/valid/experiment-full.json
OK experiment aegis.experiment/v0.1

$ ./target/release/aegis validate fixtures/invalid/event-self-parent.json
error[SEMANTIC_ERROR]: semantic validation failed: parent_record_id must not equal record_id
```

## Salida y códigos de salida

- Éxito: stdout `OK <event|experiment> <schema_version>`, exit 0.
- Error de validación: stderr `error[CODIGO]: mensaje`, exit distinto de 0.
- `--help` y `--version`: exit 0.
- Uso incorrecto (subcomando/opción ausente o desconocida): mensaje de clap, exit 2.

| Código | Exit | Significado |
|---|---:|---|
| `FILE_NOT_FOUND` | 3 | La ruta no existe |
| `IO_ERROR` | 3 | Error de E/S distinto de "no encontrado" |
| `FILE_TOO_LARGE` | 4 | El archivo supera `--max-bytes` |
| `SYNTAX_ERROR` | 5 | JSON inválido |
| `UNSUPPORTED_VERSION` | 6 | Versión `aegis.event/*` o `aegis.experiment/*` no soportada |
| `SCHEMA_ERROR` | 7 | Estructura/tipo/patrón/campo inválido o versión desconocida |
| `SEMANTIC_ERROR` | 8 | Regla semántica local incumplida |
| `DUPLICATE_KEY` | 9 | Clave repetida en cualquier objeto JSON del envelope |
| `RESOURCE_LIMIT` | 10 | Documento supera el límite de profundidad del parser (128) |
| — | 0 | Éxito |
| — | 2 | Error de uso de clap |

Los códigos 2–10 son estables para automatización; el texto del mensaje puede mejorar sin cambiar el código.

### Escritura de stdout/stderr

La CLI escribe con `Write`/`writeln!` y aplica esta política (implementada en `src/cli.rs`):

- Éxito con stdout roto (`BrokenPipe`): exit **0**, sin pánico ni mensaje.
- Otro error al escribir stdout (p. ej. `/dev/full`): intenta `error[IO_ERROR]` en stderr y devuelve **3**.
- Error de validación con stderr roto o lleno: se preserva el exit de validación (3–10); no se oculta.
- `--help`/`--version`: BrokenPipe mantiene **0**; otro error de escritura devuelve **3**.
- Error de uso de clap: se conserva **2** aunque falle la escritura del mensaje.

## Orden de comprobaciones

1. Parseo de argumentos (clap; exit 2 si falla).
2. Apertura del archivo (`FILE_NOT_FOUND` / `IO_ERROR`).
3. Comprobación de tamaño por metadata si es archivo regular, y lectura limitada con `take(max_bytes + 1)`; luego comprobación del tamaño real (`FILE_TOO_LARGE`).
4. Parseo JSON con `UniqueValue`:
   - clave duplicada en cualquier objeto → `DUPLICATE_KEY` (9);
   - `recursion limit exceeded` → `RESOURCE_LIMIT` (10);
   - otro error → `SYNTAX_ERROR` (5).
5. Clasificación por `schema_version`:
   - raíz no objeto, `schema_version` ausente/no string o versión desconocida → `SCHEMA_ERROR`;
   - `aegis.event/*` o `aegis.experiment/*` distinta de v0.1 → `UNSUPPORTED_VERSION`;
   - versión exacta → evento o experimento.
6. JSON Schema (`SCHEMA_ERROR`).
7. Semántica local (`SEMANTIC_ERROR`).

Un archivo demasiado grande nunca se parsea. Una versión futura se reporta antes que un error de campos de la versión actual. Un documento con claves duplicadas se rechaza antes de cualquier regla de esquema o semántica.

## Límite de tamaño

- Por defecto: **1 048 576 bytes** (1 MiB) por documento.
- `--max-bytes N` acepta un entero `u64` de bytes; `--max-bytes 0` rechaza cualquier documento no vacío y no es un modo especial.
- La comprobación temprana por metadata es una optimización; la garantía está en la lectura limitada y en la comprobación posterior del tamaño. Funciona también con archivos especiales o cuyo tamaño cambia durante la lectura.
- El límite se aplica al **documento JSON completo**, no solo a `original.text`.

## Seguridad operativa

- El CLI solo lee el archivo indicado y escribe en stdout/stderr; no crea archivos, no abre red, no ejecuta comandos y no necesita privilegios.
- No se sigue ni resuelve `dataset.path` en esta fase.
- `#![forbid(unsafe_code)]` en el binario y la librería.
- Las entradas maliciosas y los fallos de salida deben fallar o terminar con código gestionado, no con pánico. Las 67 pruebas cubren JSON inválido, claves duplicadas, profundidad excesiva, UTF-8 inválido/BOM, trailing garbage, campos desconocidos, versión futura, auto-padre, path traversal, tamaño exacto/excesivo, directorios, argumentos incorrectos, `/dev/full` y broken pipes reales en stdout/stderr. Detalle en [test-matrix.md](../phase1-1/test-matrix.md).
