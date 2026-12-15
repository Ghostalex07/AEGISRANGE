# Fase 2.1 — Informe de endurecimiento de la ingestión

**Fecha:** 2026-12-15  
**Alcance:** cerrar los puntos abiertos de Fase 2 antes de persistir evidencia; no inicia por sí solo Fase 3.

## 1. Resultado

**PASS del gate de Fase 2.1.** La raíz se abre sin bloqueo con `O_DIRECTORY|O_NONBLOCK`; el fallback de `openat2` queda probado de forma determinista (`ENOSYS`, `EINVAL`, `EPERM`); la salida de `aegis ingest` está cubierta con writers y con `/dev/full`/sockets; el límite de profundidad queda definido como **127 contenedores JSON totales** (128 rechazado); y los límites/offsets se revisaron y fijaron con regresiones.

## 2. Hallazgos P2.1

| ID | Problema | Archivos | Solución | Pruebas | Resultado | Limitación |
|---|---|---|---|---|---|---|
| P2.1-01 | `DatasetRoot::open` con `File::open` podía bloquear en FIFO | `src/safe_path.rs` | `rustix::fs::open` con `O_RDONLY|O_CLOEXEC|O_DIRECTORY|O_NONBLOCK`; `ENOTDIR` → `ROOT_NOT_DIRECTORY`; `fstat` defensivo | `root_open_accepts_directory_and_rejects_regular_file_and_missing_paths`, `root_open_does_not_block_on_a_fifo` | **FIXED** | La raíz sigue siendo confiable; symlink de raíz se sigue |
| P2.1-02 | Fallback de `openat2` sin pruebas deterministas | `src/safe_path.rs` | `open_file_with` privado con operación `openat2` inyectable; clasificación de intermedio symlink con `fstatat(NOFOLLOW)` | 6 unitarios: éxito `openat2`, `NOSYS`/`INVAL`/`PERM`, `ENOENT`, symlinks final/intermedio, intermedio regular, rechazo léxico | **FIXED** | El fallback no usa `RESOLVE_BENEATH/NO_MAGICLINKS`; confina por componentes relativos + `O_NOFOLLOW`; mounts/hardlinks fuera del modelo |
| P2.1-03 | Poca cobertura y escritura línea a línea de `aegis ingest` | `src/cli.rs`, `tests/cli_ingest.rs` | Reporte renderizado completo en `String` y un `write_all`+`flush`; política BrokenPipe/ENOSPC/stderr preservada | 5 unitarios de ingest (escritor acotado, BrokenPipe éxito/fallo, StorageFull, stderr roto) + 4 integración (`/dev/full`, socket stdout/stderr) | **FIXED** | Un fallo tras una escritura parcial del kernel puede dejar prefijo truncado en stdout, pero el exit es no-cero |
| P2.1-04 | Discrepancia documental 125/126 vs 126/127 en profundidad JSON | `src/validation.rs` (sin cambio), docs, ADR-0012/0016 | Contrato único: máximo 127 contenedores totales contando raíz; 128 → `RESOURCE_LIMIT`/`RECORD_RESOURCE_LIMIT` 10 | `depth_limit_is_reported_as_a_resource_limit` (125/126 arrays = 127/128 contenedores), `json_depth_limit_is_enforced_during_ingestion` (126/127 arrays = 127/128) | **FIXED** (documentación); comportamiento **VERIFIED** | El límite es el de `serde_json`; no se añade parser propio |
| P2.1-05 | Revisión de límites/offsets sin regresiones específicas | `tests/ingest_api.rs`, `src/jsonl.rs` | Verificado y fijado: `bytes_processed` tras `RECORD_TOO_LARGE`, líneas vacías finales, buffer de 1 byte con CRLF y límite exacto | 3 pruebas nuevas (`oversized_record_after_previous_frames_preserves_processed_offset`, `trailing_empty_lines_after_the_last_allowed_record_are_still_framed`, `one_byte_buffer_handles_crlf_boundaries_and_exact_record_limit`) | **VERIFIED** | Sin cambios de contrato; el lector no carga el resto de una línea excesiva |

## 3. Hallazgos originales de Fase 2

| Hallazgo | Clasificación | Evidencia |
|---|---|---|
| P2-SEC-001 sin persistencia/hash | **VERIFIED / cubierto en Fase 3** | Fase 3 implementa SQLite + BLAKE3 + verificación; ver `docs/phase3/report.md` |
| P2-SEC-002 raíz confiable, symlink de raíz seguido | **ACCEPTED** | Modelo de confianza explícito (ADR-0013/0016) |
| P2-SEC-003 hardlinks/montajes no detectados | **ACCEPTED** | Límite de confianza documentado (ADR-0013) |
| P2-SEC-004 fallback no probado | **FIXED** | Pruebas deterministas de `NOSYS`/`INVAL`/`PERM`; diferencias documentadas (ADR-0016) |
| P2-SEC-005 `File::open` en FIFO | **FIXED** | `rustix::fs::open` con `O_DIRECTORY|O_NONBLOCK` + test con hilo y timeout |
| P2-SEC-006 herramientas de auditoría ausentes | **DEFERRED** | `cargo-audit`, `cargo-deny`, `gitleaks`, `trivy` no instalados; no ejecutados |
| P2-SEC-007 sin proptest/fuzz | **ACCEPTED** | Pruebas adversariales deterministas; fuzzing pendiente de fase de calidad |

## 4. Decisiones y documentos

- [ADR-0016](../decisions/0016-phase2-1-ingestion-hardening.md) — endurecimiento, fallback, salida y contrato de profundidad.
- [security-review.md](security-review.md) — revisión de seguridad y riesgos residuales.
- [test-matrix.md](test-matrix.md) — pruebas nuevas y regresión.

## 5. Verificación

- `cargo fmt --all -- --check`: OK.
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: OK.
- `cargo test --locked`: 143 tests en verde tras Fase 3; en el gate de Fase 2.1 fueron 119 (98 previos + 21 nuevos): 34 unitarios lib, 11 CLI ingest, 20 CLI validate, 22 ingest API, 32 validation API.
- `cargo build --release --locked`: OK.
- Seguridad: no se ejecutaron `cargo-audit`, `cargo-deny`, `gitleaks` ni `trivy` (no instalados).

## 6. Conclusión

El gate de Fase 2.1 se cumple sin fallos críticos. Se autoriza continuar a Fase 3 en la misma sesión, manteniendo los límites de confianza documentados.
