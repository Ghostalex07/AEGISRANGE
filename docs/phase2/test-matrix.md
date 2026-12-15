# Fase 2 — Matriz de pruebas

**Fecha:** 2026-12-14  
**Comando de referencia:** `cargo test --locked`  
**Resultado:** **98 passed, 0 failed, 0 ignored** (20 unitarios de librería, 7 integración CLI `ingest`, 20 integración CLI `validate`, 19 integración API `ingest`, 32 integración API `validate`, 0 doc-tests).

La suite de Fase 1.1 (67 tests) se mantiene intacta y en verde. La Fase 2 añade 31 tests: 5 unitarios de módulos nuevos (`jsonl` 3, `safe_path` 2), 19 de API de ingestión y 7 de CLI.

## 1. API de ingestión (`tests/ingest_api.rs`, 19 tests)

| Test | Comportamiento verificado |
|---|---|
| `preserves_exact_payload_bytes_offsets_and_terminators` | Payload exacto (incluidos espacios/UTF-8), offsets, terminador y `next_offset` |
| `handles_lf_crlf_and_missing_final_terminator` | `LF`, `CRLF`, `NONE`; el terminador no entra en el payload |
| `counts_consecutive_empty_lines_with_offsets_and_keeps_them_out_of_records` | Líneas vacías consecutivas: offsets, contador y no incremento de `record_index` |
| `empty_file_is_complete_with_zero_records` | Fichero vacío: completo, 0 registros |
| `isolated_cr_is_payload_not_terminator` | `CR` aislado es payload, no terminador |
| `record_limit_is_exact_and_crlf_does_not_count_as_payload` | Límite de registro exacto; `CRLF` no consume cuota de payload |
| `record_too_large_becomes_a_visible_issue` | `RECORD_TOO_LARGE` como issue, sin `terminator`/`next_offset`, `bytes_processed` al inicio del registro |
| `dataset_size_limit_is_fatal_and_exact_at_boundary` | `DATASET_TOO_LARGE` exacto y fatal; el terminador cuenta para el fichero |
| `record_count_limit_is_checked_and_empty_lines_do_not_count` | `DATASET_TOO_MANY_RECORDS`; las líneas vacías no cuentan |
| `partial_reads_produce_identical_frames` | Lecturas parciales (1 byte) producen los mismos frames y offsets |
| `io_error_is_not_confused_with_clean_eof` | Error de E/S real devuelve `READ_IO_ERROR`, no éxito |
| `interprets_plain_json_and_validates_aegis_envelope_through_existing_boundary` | JSON corriente → `Json`; envelope AEGIS → `ValidDocument` |
| `invalid_utf8_and_bom_are_reported_without_losing_bytes` | UTF-8 inválido/truncado y BOM → `RECORD_UTF8_INVALID`, bytes localizables |
| `malformed_json_and_invalid_aegis_envelopes_keep_their_issue_codes` | JSON truncado → `RECORD_JSON_INVALID`; envelope inválido → `RECORD_SCHEMA_INVALID` |
| `duplicate_keys_are_rejected_in_root_nested_arrays_and_escaped_forms` | Duplicados en raíz, anidados, arrays y claves escapadas → `RECORD_DUPLICATE_KEY` |
| `json_depth_limit_is_enforced_during_ingestion` | Profundidad excesiva en ingestión → `RECORD_RESOURCE_LIMIT` |
| `fail_fast_stops_at_the_first_bad_record_and_reports_location` | Se detiene en el primer malo; contadores, offsets y `status: failed` |
| `ingestion_is_deterministic_across_runs` | Dos ejecuciones producen el mismo reporte |
| `ingestion_offsets_are_bytes_not_unicode_scalar_values` | Offsets en bytes con UTF-8 multibyte |

## 2. CLI de ingestión (`tests/cli_ingest.rs`, 7 tests)

| Test | Comportamiento verificado |
|---|---|
| `cli_ingests_fixture_as_deterministic_json_summary` | `sample.jsonl` con `--format json`: 3 registros, 1 línea vacía, 53 bytes, sin issues; JSON estable |
| `cli_text_output_is_stable_and_does_not_dump_events` | Salida de texto estable y sin volcar eventos |
| `cli_reports_duplicate_keys_with_exit_9_and_offsets` | Duplicado → `RECORD_DUPLICATE_KEY`, exit 9, offsets en el issue |
| `cli_distinguishes_interpretation_codes_and_exit_codes` | UTF-8 (11), JSON inválido (11), schema (11), duplicado (9), profundidad (10) |
| `cli_dataset_limits_are_fatal_errors_on_stderr` | Límites de fichero/registros y `RECORD_TOO_LARGE`: stderr y códigos 4/11 según el caso |
| `cli_rejects_unsafe_paths_and_non_regular_files` | `..`, absoluto, `\`, `:`, symlink, directorio, inexistente: exit 3, código de ruta, ruta relativa en stderr y raíz absoluta ausente |
| `cli_help_lists_ingest_and_json_format` | `--help` lista `ingest` y `--format`; exit 0 |

## 3. Unitarios nuevos de módulos (5 tests)

| Módulo | Test | Comportamiento |
|---|---|---|
| `src/jsonl.rs` | `io_error_has_read_code_and_offset` | Error de E/S con offset y código `READ_IO_ERROR` |
| `src/jsonl.rs` | `interrupted_reads_are_retried` | `ErrorKind::Interrupted` se reintenta sin perder bytes |
| `src/jsonl.rs` | `zero_buffer_capacity_is_safe` | `read_buffer_bytes = 0` no rompe el lector |
| `src/safe_path.rs` | `accepts_safe_relative_paths` | Acepta rutas relativas normales y prefijo `./` |
| `src/safe_path.rs` | `rejects_escape_and_invalid_components` | Rechaza escape, absolutas, caracteres prohibidos y componentes inválidos |

## 4. Regresión de fases anteriores

- `tests/validation_api.rs` (32) y `tests/cli_validate.rs` (20): sin cambios; siguen cubriendo validación, duplicados, profundidad, SemVer, límites, E/S de stdout/stderr y pipes.
- Unitarios previos (15): `cli` (3), `event` (5), `experiment` (2), `validation` (5).

## 5. Cobertura funcional por requisito

| Requisito | Evidencia |
|---|---|
| Conservar bytes exactos del payload | `preserves_exact_payload_bytes_offsets_and_terminators`, `partial_reads_produce_identical_frames`, `ingestion_offsets_are_bytes_not_unicode_scalar_values` |
| Framing LF/CRLF/NONE y líneas vacías | Tests 2–5 de API |
| Límites exactos y acotados | Tests de límite de registro, fichero y número de registros + unitarios de buffer/lecturas |
| UTF-8/BOM sin pérdida | `invalid_utf8_and_bom_are_reported_without_losing_bytes` |
| Duplicados y profundidad en ingestión | Tests de duplicados/profundidad + CLI de códigos |
| Frontera `ValidDocument` reutilizada | `interprets_plain_json_and_validates_aegis_envelope_through_existing_boundary` |
| Fail-fast y determinismo | `fail_fast_stops_at_the_first_bad_record_and_reports_location`, `ingestion_is_deterministic_across_runs` |
| Rutas seguras sin symlinks | `cli_rejects_unsafe_paths_and_non_regular_files` + unitarios de `safe_path` |
| CLI con salida controlada | Tests CLI de ingestión + política de escritura de Fase 1.1 |
| Sin pánicos por entradas | Suite completa + tests de pipes/escritura de `cli_validate` |

## 6. Fuera de alcance

No se añadieron `proptest`, fuzzing, benchmarks, CI ni pruebas de concurrencia. No hay tests de enlaces duros, montajes, ni de kernel sin `openat2` (fallback cubierto por código, no por inyección de errno en test).
