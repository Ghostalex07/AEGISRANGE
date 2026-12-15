# Fase 2.1 — Matriz de pruebas

**Fecha:** 2026-12-15  
**Regresión obligatoria:** 98 pruebas de Fases 1/1.1/2 se mantienen en verde. Fase 2.1 añadió **21** pruebas (total 119 al cerrar el gate); Fase 3 añadió 24 más (total 143).

## 1. Pruebas nuevas de Fase 2.1 (21)

### API / integración de ingestión (`tests/ingest_api.rs`, 3 nuevas; total 22)

| Prueba | Contrato |
|---|---|
| `oversized_record_after_previous_frames_preserves_processed_offset` | `bytes_processed` queda en el offset del frame anterior; issue con línea/registro/offset correctos; no se procesa el siguiente |
| `trailing_empty_lines_after_the_last_allowed_record_are_still_framed` | Líneas vacías finales no cuentan para `max_records` y se contabilizan |
| `one_byte_buffer_handles_crlf_boundaries_and_exact_record_limit` | Buffer de 1 byte con LF/CRLF/EOF y payload exacto en el límite |

### CLI de ingestión (`tests/cli_ingest.rs`, 4 nuevas; total 11)

| Prueba | Contrato |
|---|---|
| `cli_ingest_stdout_full_returns_io_error` | `/dev/full` en stdout → exit 3, `IO_ERROR` en stderr |
| `cli_ingest_failure_exit_is_preserved_when_stderr_is_full` | Reporte fallido con stderr `/dev/full` conserva exit 9 |
| `cli_ingest_survives_a_broken_stdout_pipe` | Socket stdout roto con éxito → exit 0, stderr vacío |
| `cli_ingest_path_error_exit_is_preserved_on_broken_stderr_pipe` | Socket stderr roto en error de ruta conserva exit 3 |

### Unitarias de `safe_path` (`src/safe_path.rs`, 9 nuevas; total 11)

| Prueba | Contrato |
|---|---|
| `root_open_accepts_directory_and_rejects_regular_file_and_missing_paths` | Directorio OK; fichero regular `ROOT_NOT_DIRECTORY`; ausente `OPEN_IO_ERROR`; apertura relativa funcional |
| `root_open_does_not_block_on_a_fifo` | FIFO se rechaza como raíz sin bloquear (hilo + timeout 2 s) |
| `openat2_success_is_used_before_fallback` | Operación `openat2` inyectada se llama una vez y abre el fichero |
| `openat2_unsupported_errors_fall_back_to_component_walk` | `NOSYS`, `INVAL`, `PERM` activan fallback y leen fichero anidado |
| `openat2_other_errors_are_reported_without_fallback` | `ENOENT` no se interpreta como falta de soporte; mensaje con ruta relativa |
| `fallback_rejects_symlinks_at_final_and_intermediate_components` | Symlink final e intermedio → `SYMLINK_REJECTED` |
| `fallback_reports_regular_file_as_invalid_intermediate_component` | Fichero como directorio intermedio → `OPEN_IO_ERROR` con componente y ruta |
| `fallback_is_never_entered_for_lexically_rejected_paths` | `..`, absoluta, backslash → rechazo léxico sin invocar `openat2` |
| `openat2_success_rejects_symlinks_without_fallback` | `openat2` real rechaza symlink sin entrar al fallback |

### Unitarias de CLI (`src/cli.rs`, 5 nuevas; total 8)

| Prueba | Contrato |
|---|---|
| `ingest_success_broken_pipe_is_exit_zero` | BrokenPipe en éxito → 0 sin stderr |
| `ingest_storage_full_reports_io_error_and_no_success_output` | StorageFull → 3, `IO_ERROR`, sin mensaje de éxito |
| `ingest_failure_exit_is_preserved_when_stdout_is_broken` | BrokenPipe con duplicado conserva exit 9 |
| `ingest_stderr_failure_preserves_path_error_exit` | stderr BrokenPipe conserva exit 3 |
| `ingest_report_is_rendered_before_a_single_write_attempt` | Writer acotado que no acepta el reporte no deja salida parcial; exit 3 + `IO_ERROR` |

## 2. Contrato de profundidad (regresión existente, aclarada)

| Contexto | Prueba | Límite aceptado | +1 rechazado |
|---|---|---|---|
| Validación | `tests/validation_api.rs::depth_limit_is_reported_as_a_resource_limit` | 125 arrays bajo `interpreted` = 127 contenedores | 126 arrays = 128 contenedores → `RESOURCE_LIMIT` 10 |
| Ingestión | `tests/ingest_api.rs::json_depth_limit_is_enforced_during_ingestion` | objeto raíz + 126 arrays = 127 contenedores | 127 arrays = 128 contenedores → `RECORD_RESOURCE_LIMIT` 10 |

## 3. Cobertura de requisitos

| Requisito | Evidencia |
|---|---|
| Raíz sin bloqueo FIFO | `root_open_does_not_block_on_a_fifo` + revisión de código `O_DIRECTORY|NONBLOCK` |
| Fallback probado deterministamente | 6 unitarias con inyección de `openat2` |
| Diferencias fallback/`openat2` documentadas | ADR-0016, `security-review.md` |
| stdout/stderr ingest cubiertos | 5 unitarias + 4 integración |
| Profundidad inequívoca | Tabla anterior + ADR-0016 + ADR-0012 aclarado |
| Límites/offsets revisados | 3 regresiones nuevas + pruebas previas de Fase 2 |
| Tests previos conservados | 98/98 en verde; 119/119 al cerrar 2.1 |

## 4. Limitaciones de pruebas

- El FIFO se prueba con hilo y timeout; no se usa `unsafe` ni `libc`.
- Los errores de writer se simulan con writers privados además de `/dev/full`/sockets reales en Linux.
- No hay proptest/fuzzing/benchmarks; no se ejecutaron `cargo-audit`, `cargo-deny`, `gitleaks` ni `trivy` (no instalados).
