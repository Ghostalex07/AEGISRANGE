# ADR-0015 — Ingestión JSONL streaming y apertura segura con `rustix`

- **Estado:** aceptada para Fase 2
- **Fecha:** 2026-12-14
- **Relacionados:** ADR-0011 (bytes/framing), ADR-0013 (rutas), ADR-0014 (frontera de validación)

## Contexto

La Fase 1.1 dejó contrato documental para bytes originales, framing JSONL, límites, hashing y resolución segura de rutas, pero no implementó ingestión. La Fase 2 debe leer un dataset JSONL local sin perder los bytes del payload, detectar registros inválidos con offsets exactos, aplicar límites acotados y abrir el fichero sin seguir symlinks fuera de una raíz explícita.

Restricciones vigentes: Rust 1.91.1, síncrono, sin SQLite, sin BLAKE3, sin Tokio, sin `unsafe` propio, sin persistencia, sin replay ni fallos. La ingesta no debe confundir un documento JSON corriente con un envelope AEGIS ni duplicar la validación existente.

## Decisión

### Lector y representación

- `JsonlReader<R: Read>` en `src/jsonl.rs` lee de forma incremental con `BufReader::fill_buf`/`consume` y un buffer acotado (`DEFAULT_READ_BUFFER_BYTES = 64 KiB`).
- Cada frame es `Record(RawRecord)` o `EmptyLine(EmptyLine)`. `RawRecord` conserva en memoria los **bytes exactos del payload**, sin decodificar UTF-8, junto con `payload_start`, `payload_len`, `terminator`, `line_number`, `record_index` y `reader_sequence`.
- Framing: `LF` termina el registro; si el byte previo es `CR`, ambos forman el terminador `CRLF`; un `CR` aislado antes de EOF es payload; el último registro sin salto usa `NONE`; EOF después de un terminador no crea un registro; las líneas vacías se cuentan pero no son registros.
- Límites por defecto: 256 MiB por fichero, 1 MiB por registro (sin terminador), 100 000 registros no vacíos, 64 KiB de buffer. Son configurables en la invocación y se registran en el reporte; no se cambian silenciosamente.
- `JsonlReader` comprueba el límite de fichero sobre bytes consumidos, no confiando en metadatos; el límite de registro se comprueba durante el escaneo con margen para `CRLF`, sin cargar el resto de una línea excesiva.

### Interpretación y reporte

- `src/ingest.rs` consume frames fail-fast. Los problemas de un registro se reportan en `IngestReport` (`status`, contadores, `bytes_processed`, `issues` con ubicación exacta); los fallos de lectura o de límites globales son `IngestError` fatales.
- `interpret_payload` comprueba primero BOM y UTF-8 (sin `from_utf8_lossy`), después llama a `parse_unique_json` (duplicados y profundidad) y, si el valor tiene `schema_version` con prefijo `aegis.event/` o `aegis.experiment/`, lo valida con `validate_value` y devuelve `ValidDocument`. Cualquier otro JSON válido se devuelve como `serde_json::Value`.
- Un fallo de registro detiene la ingesta en ese registro (`status: failed`, `issues` con un elemento); no se procesan ni diagnostican registros posteriores.

### Apertura segura

- `src/safe_path.rs` usa `rustix` 1.1.6 con la feature `fs` para `openat2`, `openat` y `fstat`; no se usa `unsafe` propio ni `libc` directo.
- La raíz se abre como descriptor de directorio (`DatasetRoot::open`) y se verifica con `fstat`. El path relativo se valida léxicamente (sin absolutos, `..`, `\`, `:`, NUL, controles, componentes vacíos, `.` no inicial ni `/` final).
- Se intenta `openat2` con `O_RDONLY|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK` y `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS|RESOLVE_NO_MAGICLINKS`. Si el kernel no lo soporta (`ENOSYS`/`EINVAL`/`EPERM`), se abre componente a componente con `openat` y `O_NOFOLLOW` (directorios intermedios con `O_DIRECTORY`). El descriptor final se verifica con `fstat` como fichero regular; nunca se reabre por nombre.
- Los mensajes de error incluyen la ruta relativa escapada/truncada, nunca la raíz absoluta, y en el fallback indican el componente que falló.

### CLI

Nuevo subcomando:

```text
aegis ingest --root <DIR> <REL_PATH>
             [--max-file-bytes N] [--max-record-bytes N] [--max-records N]
             [--format text|json]
```

La salida `text` es un resumen estable sin volcar eventos; `json` serializa `IngestReport` con `serde_json`. La escritura usa `Write`/`writeln!` con la política de la Fase 1.1: `BrokenPipe` en éxito devuelve 0, otros fallos de stdout devuelven 3, y un fallo de stderr no oculta el código de validación/ingesta.

## Alternativas consideradas

| Alternativa | Motivo de rechazo |
|---|---|
| `read_to_string` + `lines()` | Decodifica UTF-8 de forma global, normaliza terminadores, pierde offsets exactos y no acota una línea antes de leerla. |
| `BufRead::read_line` | Asigna un `String` y no sirve para UTF-8 inválido ni para conservar bytes; el límite de línea llega tarde. |
| Parser JSON streaming para delimitar registros | JSON no delimita registros de forma fiable sin conocer el framing; JSONL se delimita por línea y luego se parsea el payload. |
| Crate adicional de JSONL | La lógica de framing es pequeña y necesita control exacto de offsets/terminadores; una dependencia no aporta ventaja clara. |
| Resolver rutas con `std::fs::canonicalize` + `open` | Tiene ventana TOCTOU y sigue symlinks; no garantiza confinamiento. |
| `libc` directo | Obliga a `unsafe` propio; `rustix` ya estaba en el lock como transitiva de `tempfile` y ofrece API segura. |
| Guardar ya bytes/hashes en SQLite | Fuera de alcance: requiere BLAKE3, almacenamiento y decisiones de Fase 3/4. |

## Consecuencias

- Los bytes del payload están disponibles durante la ejecución y se pierden al terminar: **no hay persistencia ni evidencia duradera todavía**.
- No se calcula hash ni identidad de evento; `event_id`/`record_id` siguen siendo opacos. La ingesta no crea eventos AEGIS nuevos a partir de JSON corriente.
- El coste de memoria está acotado por `max_record_bytes + buffer + overhead`, no por el tamaño del dataset.
- `rustix` pasa a ser dependencia directa normal; no se añadieron paquetes nuevos al lock (ya estaba presente como transitiva). Su licencia es permisiva (`Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`).
- La reanudación, el hashing, el `record_id` derivado y la persistencia quedan para fases posteriores; el contrato de ADR-0011 sigue vigente para ellas.
- Limitación conocida: en Linux, `openat2` puede no estar disponible en kernels antiguos o bajo seccomp; el fallback por componentes mantiene `O_NOFOLLOW` y la verificación con `fstat`, pero no promete resistencia frente a un atacante que controle la raíz o monte sistemas de archivos dentro de ella.

## Evidencia

- `cargo test --locked`: 98 tests en verde (20 unitarios de librería, 7 CLI ingest, 20 CLI validate, 19 API ingest, 32 API validate).
- `cargo fmt --all -- --check` y `cargo clippy --all-targets --all-features -- -D warnings`: OK.
- `cargo build --release --locked`: binario `target/release/aegis` de 8 531 632 bytes.
- `cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal` entradas únicas: 76; `Cargo.lock`: 107 paquetes.
- Detalle de diseño en [ingestion-design.md](../phase2/ingestion-design.md) y de pruebas en [test-matrix.md](../phase2/test-matrix.md).
