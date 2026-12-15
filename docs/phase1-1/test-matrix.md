# Fase 1.1 — Matriz de pruebas adversariales

- **Comando:** `cargo test --locked`
- **Resultado:** **67 passed, 0 failed, 0 ignored** (15 unitarios de librería, 20 integración CLI, 32 integración API; 0 doc-tests).
- **Enfoque:** tests deterministas; no se añadió `proptest` ni fuzzing en esta fase.
- **Fecha:** 2026-12-14.

## Resumen por suite

| Suite | Tests | Cubre |
|---|---:|---|
| Unitarios de librería | 15 | IDs, presencia de `parent_record_id`, versión, claves duplicadas, límites, SemVer, salida CLI, rutas léxicas, esquemas embebidos |
| Integración CLI (`tests/cli_validate.rs`) | 20 | Exit codes 0, 2–10, mensajes, archivos, pipes, `/dev/full`, ayuda |
| Integración API (`tests/validation_api.rs`) | 32 | Validación, duplicados, profundidad, bytes inválidos, bordes de tamaño, SemVer, frontera API, directorio |

## Matriz requisito → pruebas

| Requisito / hallazgo | Pruebas representativas | Resultado |
|---|---|---|
| Duplicados en raíz, `source`, `original`, `dataset`, `interpreted`, anidados, arrays y clave escapada (`a` / `\u0061`) | `rejects_duplicate_keys_at_every_checked_level`, `cli_reports_duplicate_key_with_exit_code_9` | `DUPLICATE_KEY`, exit 9 |
| Un duplicado no puede ocultar un valor inválido (versión, tipo, path) | `duplicate_key_cannot_hide_an_invalid_value` | Rechazado antes de schema/semántica |
| Profundidad JSON: 125 arrays OK; 126 rechazado | `depth_limit_is_reported_as_a_resource_limit` | `RESOURCE_LIMIT`, exit 10 |
| JSON sintácticamente inválido, truncado, vacío, trailing garbage | `rejects_json_syntax_error`, `rejects_empty_and_trailing_garbage`, `cli_reports_syntax_error_with_exit_code_5` | `SYNTAX_ERROR`, exit 5 |
| UTF-8 inválido, multibyte truncado y BOM | `rejects_invalid_utf8_and_bom` | `SYNTAX_ERROR`, sin pánico |
| Límite exacto de bytes | `enforces_the_exact_size_boundary`, `rejects_document_over_size_limit_before_parsing` | Exacto OK; uno menos `FILE_TOO_LARGE` |
| Límite por defecto 1 MiB | `cli_rejects_file_over_default_limit`, `cli_accepts_default_size_limit_for_normal_fixture` | Exit 4 / 0 |
| Directorio como entrada | `directory_input_is_an_io_error`, `cli_reports_directory_input_as_io_error` | `IO_ERROR`, exit 3 |
| Archivo inexistente | `cli_reports_missing_file_with_exit_code_3` | `FILE_NOT_FOUND`, exit 3 |
| SemVer 2.0.0: válidos con prerelease/build; rechazo de ceros iniciales, vacíos, `01.0.0` | `semver_accepts_valid_prerelease_and_build_metadata`, `semver_rejects_leading_zero_prerelease_and_empty_identifiers`, `rejects_invalid_experiment_semver_as_schema_error` | Válido / `SCHEMA_ERROR` |
| CLI: stdout lleno (`/dev/full`) | `cli_reports_write_failure_on_stdout_without_panicking` | Exit 3 + `IO_ERROR`, sin pánico |
| CLI: stderr lleno en error de validación | `cli_preserves_validation_exit_when_stderr_is_full` | Preserva exit 5 |
| CLI: `--help` con stdout lleno | `cli_help_write_failure_is_io_error` | Exit 3 |
| CLI: broken pipe real en stdout | `cli_survives_a_broken_stdout_pipe` | Exit 0, sin stderr |
| CLI: broken pipe real en stderr | `cli_preserves_validation_exit_on_broken_stderr_pipe` | Preserva exit 5 |
| Writers unitarios: BrokenPipe, error de éxito y error de stderr | `success_writer_broken_pipe_is_not_an_error`, `success_writer_failure_reports_io_error`, `stderr_failure_preserves_validation_exit_code` | Política de salida |
| Códigos de uso y ayuda | `cli_reports_usage_error_with_exit_code_2`, `cli_rejects_unknown_subcommand_with_exit_code_2`, `cli_help_exits_zero` | 2 / 2 / 0 |
| Todos los exit codes de automatización distintos | `error_kinds_have_distinct_automation_exit_codes` | Códigos únicos |
| Frontera API cruda vs validada | `raw_typed_models_can_represent_unvalidated_states`, roundtrips tipados, tests de `ValidDocument::{event,experiment}` | `Event` crudo puede ser inválido; `validate_bytes` lo rechaza; `ValidDocument` solo por validación |
| Campos desconocidos / obligatorios / versión / IDs | `rejects_unknown_event_field`, `rejects_missing_required_event_field`, `rejects_unsupported_*`, `rejects_invalid_event_id_shape_as_schema_error`, `typed_event_requires_parent_field_presence` | `SCHEMA_ERROR` / `UNSUPPORTED_VERSION` |
| Semántica local | `rejects_event_whose_parent_is_itself_as_semantic_error`, `rejects_experiment_dataset_path_traversal_as_semantic_error`, `rejects_absolute_experiment_dataset_path_as_semantic_error`, unitarios de rutas (incluido NUL) | `SEMANTIC_ERROR` |
| Salida de error comprensible | `cli_reports_*` con `stderr` que contiene código y mensaje | Verificado |

## Pruebas no añadidas (explícito)

- No hay tests de permisos denegados (dependen del usuario/CI) ni de archivos especiales bloqueantes.
- No se prueba el contenido de `original.text` con claves duplicadas internas: es payload opaco y no se parsea en Fase 1.1.
- No hay property-based tests, fuzzing, benchmarks ni fixtures de telemetría real.
- No se prueba resolución de symlinks, TOCTOU ni `openat2`: corresponden a Fase 2 y están especificados en ADR-0013, no implementados.
- `cargo-audit`, `cargo-deny`, Gitleaks y Trivy no se ejecutaron (no instalados).
