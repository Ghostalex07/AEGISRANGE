# ADR-0016 — Endurecimiento de la ingestión (Fase 2.1)

- **Fecha:** 2026-12-15
- **Estado:** aceptado
- **Cierra:** P2-SEC-004, P2-SEC-005; aclara ADR-0012 y el contrato de profundidad de ADR-0011.

## Contexto

La revisión de Fase 2 y la revisión de aceptación de Fase 2.1 detectaron cinco puntos a demostrar antes de persistir evidencia:

1. `DatasetRoot::open` usaba `File::open` (bloqueante para un FIFO y no basado en las primitivas ya usadas por el proyecto).
2. El fallback de `openat2` solo estaba justificado por código, no por pruebas deterministas de `ENOSYS`/`EINVAL`/`EPERM`.
3. Los errores de escritura de `aegis ingest` no tenían cobertura unitaria propia y el reporte de texto se escribía línea a línea.
4. La documentación de Fase 1.1 decía “125 arrays OK / 126 rechazados” mientras Fase 2 decía “126/127” con objeto raíz; medían contextos distintos del mismo límite.
5. Faltaba revisar y fijar con pruebas los bordes de offsets, terminadores y límites.

## Decisión

### 1. Apertura de la raíz sin bloqueo

`DatasetRoot::open` usa `rustix::fs::open` con `O_RDONLY | O_CLOEXEC | O_DIRECTORY | O_NONBLOCK` y `Mode::empty()`, seguido de `fstat` defensivo y comprobación `is_dir`. `ENOTDIR` se clasifica como `ROOT_NOT_DIRECTORY`; otros errores de apertura son `OPEN_IO_ERROR` (exit 3). Un FIFO, un fichero regular o un dispositivo no bloquean ni se aceptan como raíz. La raíz sigue siendo explícitamente confiable y un symlink de raíz se sigue (límite ya documentado en ADR-0013).

### 2. Fallback `openat` con inyección interna

`DatasetRoot::open_file_with` es privado y recibe la operación `openat2`; `open_file` le pasa la llamada real. Esta abstracción permite probar de forma determinista:

- éxito de `openat2` y rechazo de symlink sin fallback;
- `NOSYS`, `INVAL` y `PERM` activan el fallback;
- otros errores (`ENOENT`, etc.) no lo activan;
- el fallback recorre componentes relativos al descriptor de raíz con `O_NOFOLLOW|O_CLOEXEC|O_RDONLY|O_NONBLOCK`, añade `O_DIRECTORY` en intermedios, y verifica el final con `fstat` (`is_file`);
- un symlink final o intermedio se rechaza con `SYMLINK_REJECTED`; en intermedios Linux devuelve `ENOTDIR` con `O_DIRECTORY|O_NOFOLLOW`, por lo que se consulta `fstatat(AT_SYMLINK_NOFOLLOW)` solo para clasificar el error (si es symlink → `SYMLINK_REJECTED`; si no → `OPEN_IO_ERROR`);
- las rutas léxicamente inválidas (`..`, absolutas, `\`, `:`, controles) nunca llaman a `openat2` ni al fallback.

**Diferencia exacta del fallback:** no pasa los flags `RESOLVE_BENEATH`, `RESOLVE_NO_SYMLINKS` ni `RESOLVE_NO_MAGICLINKS` de `openat2`. La confinación se obtiene de aceptar solo componentes normales sin `/`, abrir cada nombre de forma relativa al descriptor actual y aplicar `O_NOFOLLOW` en todos los componentes; el destino final se comprueba por descriptor. No se añade protección frente a hardlinks ni montajes dentro de la raíz (igual que con `openat2`). La variante `XDEV` solo la produce `openat2`; el fallback no la necesita porque nunca resuelve una ruta con `/` ni `..` de una sola llamada.

### 3. Salida de `aegis ingest`

El reporte (texto o JSON) se renderiza completo en memoria antes de escribirlo. `write_ingest_report` hace un único `write_all` y `flush`; una escritura parcial o fallida nunca se presenta como éxito:

- `BrokenPipe` en stdout con éxito → exit 0;
- `BrokenPipe` con reporte fallido → conserva el exit del issue (4, 9, 10 u 11);
- otro error de stdout → intenta `error[IO_ERROR]` en stderr y devuelve 3;
- stderr roto no oculta el exit de ruta, lectura o validación.

Se prueba con writers privados (`BrokenPipe`, `StorageFull`, escritor acotado que no acepta el reporte completo, stderr roto) y con `/dev/full` y sockets Unix reales en integración.

### 4. Contrato único de profundidad JSON

El parser es `serde_json` con su límite de recursión de 128. La semántica efectiva, medida y ahora documentada sin ambigüedad, es:

> Se aceptan como máximo **127 contenedores JSON anidados en total**, contando el contenedor raíz (objeto o array) y todos los objetos/arrays internos. El contenedor número 128 produce `RESOURCE_LIMIT`/`RECORD_RESOURCE_LIMIT` (exit 10).

Consecuencias en los dos contextos:

| Contexto | Estructura | Contenedores | Resultado |
|---|---|---:|---|
| Validación de evento | raíz + `interpreted` + 125 arrays `deep` | 127 | Válido |
| Validación de evento | raíz + `interpreted` + 126 arrays `deep` | 128 | `RESOURCE_LIMIT` (10) |
| Ingestión JSONL | objeto raíz + 126 arrays `deep` | 127 | Válido |
| Ingestión JSONL | objeto raíz + 127 arrays `deep` | 128 | `RECORD_RESOURCE_LIMIT` (10) |

No se cambia el parser ni los códigos: ambas rutas comparten `parse_unique_json`; las cifras anteriores de Fase 1.1 y Fase 2 eran ambas correctas para sus respectivos niveles de envoltura. Se añaden pruebas explícitas en `tests/validation_api.rs` e `tests/ingest_api.rs`.

### 5. Límites y offsets

La revisión no encontró desviaciones en `src/jsonl.rs`/`src/ingest.rs`. Se fijan con regresiones: `RECORD_TOO_LARGE` después de frames válidos conserva `bytes_processed` en el offset anterior y la posición del registro ofensivo; líneas vacías finales tras el último registro permitido se siguen contando; buffer de un byte con CRLF y límite exacto de payload; `payload_len` nunca incluye terminador; `bytes_processed` coincide con `next_offset` del último frame procesado.

## Consecuencias

- La raíz FIFO ya no puede colgar el proceso y el fallback queda cubierto por pruebas deterministas.
- La salida de ingestión no emite líneas de éxito parciales ante fallo del writer.
- El límite de profundidad queda expresado en contenedores totales; cualquier cambio futuro de parser exige actualizar la prueba y el contrato.
- Los límites de confianza de raíz, hardlinks y montajes no cambian.

## Evidencia

`src/safe_path.rs` (pruebas unitarias nuevas), `src/cli.rs` (pruebas unitarias de ingestión y render), `tests/cli_ingest.rs`, `tests/ingest_api.rs`, `tests/validation_api.rs`, `docs/phase2-1/{report,security-review,test-matrix}.md`.
