# Fase 2 — Diseño de ingestión JSONL

**Fecha:** 2026-12-14  
**Alcance:** lectura local de datasets JSONL, interpretación mínima y reporte determinista. No incluye persistencia, hashing, replay, fallos, diagnóstico, Sigma ni collector.

## 1. Flujo

```text
--root DIR + REL_PATH
        │
        ▼
DatasetRoot::open / open_file          (descriptor + fstat, sin symlinks)
        │ File
        ▼
JsonlReader<R: Read>                   (streaming acotado, bytes exactos)
        │ Frame::Record(RawRecord) | Frame::EmptyLine
        ▼
interpret_payload(&[u8])               (UTF-8/BOM → JSON único → envelope AEGIS)
        │ ParsedPayload::Validated(ValidDocument) | Json(Value)
        ▼
IngestReport                           (contadores, offsets, issues fail-fast)
        │
        ▼
CLI --format text | json               (resumen, sin volcar eventos)
```

La Fase 2 **no escribe** en disco, no crea IDs, no calcula hashes y no guarda los bytes tras finalizar el proceso. La evidencia duradera, el `record_id` derivado y BLAKE3 siguen siendo contrato de ADR-0011 para una fase posterior.

## 2. Lector JSONL (`src/jsonl.rs`)

### 2.1 Framing

- `LF` (`0x0A`) termina el registro y no pertenece al payload.
- Si el byte inmediatamente anterior al `LF` es `CR` (`0x0D`), el terminador es `CRLF` y ninguno de los dos bytes pertenece al payload.
- Un `CR` aislado (no seguido de `LF`) es payload; al final del fichero se emite `Terminator::None`.
- El último registro sin salto de línea se emite con `NONE`.
- EOF después de un terminador no crea un registro vacío.
- Una línea vacía (`payload_len == 0`) se emite como `Frame::EmptyLine`, se cuenta en `empty_lines` y no incrementa `record_index`.
- Una línea con espacios o con un `CR` aislado no es vacía: es payload y fallará el parseo JSON si no es un JSON válido.
- Un BOM UTF-8 al inicio del payload se rechaza (`RECORD_UTF8_INVALID`), no se elimina.

### 2.2 Coordenadas

| Campo | Base | Significado |
|---|---|---|
| `payload_start` | 0 | Offset del primer byte del payload en el fichero |
| `payload_len` | bytes | Longitud exacta del payload sin terminador |
| `payload_end` | 0 | `payload_start + payload_len` |
| `terminator_len` | bytes | 0, 1 o 2 |
| `next_offset` | 0 | Offset del siguiente byte tras el terminador |
| `line_number` | 1 | Línea física, incluyendo líneas vacías |
| `record_index` | 0 | Registro no vacío, sin contar líneas vacías |
| `reader_sequence` | 0 | Secuencia monótona de registros no vacíos del lector |

Los offsets son de bytes, no de caracteres Unicode. Un payload inválido conserva sus bytes en memoria y su ubicación en el issue.

### 2.3 Límites

`JsonlLimits` y sus valores por defecto:

| Límite | Default | Comprobación |
|---|---:|---|
| `max_file_bytes` | 268 435 456 (256 MiB) | Se comprueba sobre bytes consumidos reales; incluye terminadores y líneas vacías |
| `max_record_bytes` | 1 048 576 (1 MiB) | Payload sin terminador; se escanea de forma incremental sin cargar el resto de la línea excesiva |
| `max_records` | 100 000 | Solo registros no vacíos |
| `read_buffer_bytes` | 65 536 (64 KiB) | Buffer del `BufReader`; un valor 0 se normaliza a 1 |

Los límites de fichero y número de registros son errores fatales (`IngestError`), no aparecen en el reporte como issues. El exceso de tamaño de un registro se representa como issue `RECORD_TOO_LARGE` con `terminator: null`, `next_offset: null` y `bytes_processed` igual al offset de inicio de ese registro. El límite es exacto: un registro de exactamente `max_record_bytes` sin terminador cabe; con `CRLF` el terminador no cuenta para el payload.

## 3. Interpretación (`src/ingest.rs`)

`interpret_payload(payload: &[u8])` sigue este orden:

1. Rechaza BOM y UTF-8 inválido (`RECORD_UTF8_INVALID`) sin sustituir bytes.
2. Parsea con `parse_unique_json`:
   - clave duplicada en cualquier objeto → `RECORD_DUPLICATE_KEY` (exit 9);
   - límite de profundidad del parser → `RECORD_RESOURCE_LIMIT` (exit 10);
   - JSON inválido o truncado → `RECORD_JSON_INVALID` (exit 11).
3. Si el valor es un objeto con `schema_version` de tipo string que empieza por `aegis.event/` o `aegis.experiment/`, llama a `validate_value` y devuelve `ParsedPayload::Validated(ValidDocument)`. Un error de schema/semántica/versión se reporta como `RECORD_SCHEMA_INVALID` (exit 11).
4. Cualquier otro JSON válido se devuelve como `ParsedPayload::Json(Value)`. No se convierte en evento AEGIS ni se valida contra un esquema.

Consecuencias:

- El envelope AEGIS se valida con la misma frontera de la Fase 1.1; no hay duplicación de schemas ni de reglas semánticas.
- Un objeto AEGIS con versión no soportada (`aegis.event/v9.9`) se clasifica como `RECORD_SCHEMA_INVALID`, porque la ingesta solo tiene códigos de issue propios.
- Las claves duplicadas dentro de `original.text` (una cadena) no se inspeccionan en este nivel; son payload opaco.
- El estado `records_valid` significa “interpretado sin problema”, no “persistido” ni “evento AEGIS”.

## 4. Política fail-fast

- Se procesan frames en orden hasta el primer problema de registro.
- Un problema de registro incrementa `records_invalid`, añade un `IngestIssue`, cambia `status` a `failed` y **detiene** el procesamiento; no se inspeccionan registros posteriores.
- `bytes_processed` avanza con cada frame consumido correctamente (incluidas líneas vacías) y queda en `next_offset` del último frame procesado. En un issue de interpretación coincide con `next_offset` del registro ofensivo.
- Un fallo de lectura (`READ_IO_ERROR`) o un límite global (`DATASET_TOO_LARGE`, `DATASET_TOO_MANY_RECORDS`) devuelve `Err(IngestError)`: el CLI imprime `error[CODE]: ...` en stderr y no emite reporte de éxito.
- Un dataset vacío es válido: `status: complete`, todos los contadores a 0.

## 5. Apertura segura (`src/safe_path.rs`)

- `DatasetRoot::open(root)` abre la raíz y verifica con `fstat` que es un directorio (`ROOT_NOT_DIRECTORY` si no).
- `DatasetRoot::open_file(relative)`:
  1. Valida léxicamente el path relativo: no vacío, no `.`; rechaza absolutos y `..` (`PATH_ESCAPE`), y `\`, `:`, NUL, controles, componentes vacíos, `.` no inicial o `/` final (`PATH_INVALID`). Permite `.` solo como prefijo.
  2. Intenta `openat2` relativo al descriptor de raíz con `O_RDONLY|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK` y `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS|RESOLVE_NO_MAGICLINKS`.
  3. Si `openat2` no está disponible (`ENOSYS`, `EINVAL`, `EPERM`), abre por componentes con `openat`: directorios intermedios con `O_DIRECTORY|O_NOFOLLOW`, último componente con `O_NOFOLLOW`.
  4. Verifica el descriptor final con `fstat`: solo fichero regular (`NOT_REGULAR_FILE` para directorios, FIFOs, sockets o dispositivos).
- Errores: `ROOT_NOT_DIRECTORY`, `PATH_INVALID`, `PATH_ESCAPE`, `SYMLINK_REJECTED`, `NOT_REGULAR_FILE`, `OPEN_IO_ERROR`; exit 3.
- Los mensajes incluyen la ruta relativa escapada/truncada (máximo 160 caracteres) y, en el fallback, el componente que falló. Nunca incluyen la ruta absoluta de la raíz.
- Quedan fuera del modelo de amenaza los hardlinks y montajes dentro de la raíz, y los cambios maliciosos de la raíz por otro proceso; no hay `openat2` para garantizarlos si el kernel no lo soporta.
- No se usa `unsafe` propio; las llamadas pasan por `rustix`.

## 6. CLI

```text
aegis ingest --root <DIR> <REL_PATH>
             [--max-file-bytes BYTES] [--max-record-bytes BYTES]
             [--max-records N] [--format text|json]
```

- `--root` es obligatorio y explícito; `REL_PATH` es relativo a esa raíz.
- `--format text` (default) imprime un resumen estable línea a línea; no vuelca eventos ni mensajes de error con contenido de payload.
- `--format json` imprime una línea JSON con `IngestReport` (`serde_json`), determinista y sin timestamps de reloj.
- La política de escritura es la de Fase 1.1: `BrokenPipe` en stdout con éxito devuelve 0; en un fallo de ingesta conserva el código de fallo; otro error de stdout se reporta como `IO_ERROR` en stderr y devuelve 3; un stderr roto no cambia el código de error.
- `--help` y errores de uso usan clap (códigos 0 y 2).

## 7. Determinismo

Para la misma entrada, misma raíz lógica, mismos límites y misma versión del binario, el reporte es idéntico byte a byte: no hay reloj, aleatoriedad, entorno, red ni ordenación dependiente de hash maps. Depende del entorno la disponibilidad de `openat2` y los mensajes de error del sistema operativo (`EACCES`, `ENOENT`, etc.), que pueden variar entre kernels; la clasificación de código es estable.

## 8. Lo que no implementa

- No escribe evidencia ni reporte en disco; solo stdout/stderr.
- No calcula hashes, no deriva `event_id`/`record_id`, no usa BLAKE3 ni SQLite.
- No lee stdin, no sigue symlinks, no admite formatos distintos de JSONL.
- No normaliza, no hace replay, no inyecta fallos, no diagnostica ni integra Sigma.
- No paraleliza ni usa Tokio.
