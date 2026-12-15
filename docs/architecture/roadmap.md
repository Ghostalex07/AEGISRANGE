# Roadmap por fases

Estado: **Fase 0 documental**. Ninguna fase de implementación ha comenzado. El paso a Fase 1 requiere revisión explícita del [informe](../PHASE0-REPORT.md).

## Resumen

| Fase | Objetivo | Entregable verificable | Estado |
|---|---|---|---|
| 0 | Investigación, arquitectura, ADRs, riesgos | Este conjunto documental + informe de 18 secciones | Completada con reservas |
| 1 | Modelo de eventos + CLI | Paquete Rust, tipos, IDs, validación de manifiesto, `aegis validate`, tests | No iniciada |
| 2 | Ingestión | JSONL/fixture → original en SQLite, límites, procedencia | No iniciada |
| 3 | Normalización + replay | Esquema canónico, transformaciones, orden determinista | No iniciada |
| 4 | Integridad | Checks por etapa, baseline/diff, evidencia | No iniciada |
| 5 | Fallos | Catálogo semántico, semilla, antes/después | No iniciada |
| 6 | Diagnóstico + evidencia | Primera etapa fallida, bundle, verify | No iniciada |
| 7 | Sigma | Integración con motor existente, reglas de prueba | No iniciada |
| 8 | Colector Linux | auditd/JSON local, separación privilegiada | No iniciada |
| 9 | Calidad y release | CI completa, benchmarks, documentación, binario | No iniciada |

## Fase 1 — Modelo y CLI (siguiente, si se autoriza)

**Dentro**

- Un paquete Cargo con `lib` + `bin`, sin crates vacíos.
- Tipos `Event`, `RawEvent`, `NormalizedEvent`, `ExperimentManifest`, `FaultSpec`, `Assertion`.
- `event_id`/`record_id` y hash BLAKE3 con tests de vectores.
- Validación de manifiesto JSON (esquema, IDs únicos, límites, hash de dataset).
- Subcomando `aegis validate`; salida de error tipada y exit codes.
- Esquemas JSON en `schemas/` y fixtures mínimos.
- Tests unitarios/propiedades de identidad, timestamps y validación.

**Fuera**

- Base de datos, ingestión masiva, normalización, replay, fallos, diagnóstico, Sigma, collector.
- Cualquier promesa de rendimiento o de compatibilidad Sigma.

**Criterio de salida**

1. `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` pasan.
2. Los IDs son estables entre ejecuciones y procesos.
3. Un manifiesto inválido falla con código y mensaje claros, sin panic.
4. No hay `unsafe` nuevo sin justificación documentada.
5. Se revisa el alcance antes de abrir Fase 2.

## Fase 2 — Ingestión

- Lector JSONL por streaming, límites y UTF-8.
- Original inmutable en SQLite; `ingest_seq` monótona.
- Hash de fichero y de evento; recuento y errores.
- Tests de corrupción, truncamiento, eventos grandes y rutas.
- **No** normalización todavía.

## Fase 3 — Normalización y replay

- Esquema canónico v0.1; transformaciones y `loss`.
- Orden total; `replay_index`; `logical_result_hash`.
- Baseline sin fallos; comparación de dos runs.
- Tests de timezone, timestamps inválidos y orden.

## Fase 4 — Integridad

- Checks de conteo, duplicado, orden, esquema, campos, tipos, timestamps, hash y pérdida.
- Evidencia por check; estados `PASS/FAIL/BLOCKED/UNKNOWN/SKIPPED`.
- Diff baseline→run.
- No diagnóstico todavía.

## Fase 5 — Fallos

- Catálogo completo, selección determinista, límites.
- Original intacto; trazas antes/después.
- Matriz de cada operación con su check esperado.
- Solo datos de laboratorio; sin red ni ejecución.

## Fase 6 — Diagnóstico y evidencia

- Reglas deterministas, primera etapa fallida, prioridad y bloqueo.
- Bundle export/verify; `run_manifest`.
- Informe CLI texto/JSON.
- Tests de hipótesis incorrecta y evidencia insuficiente.

## Fase 7 — Sigma

- Evaluar `rsigma` con el MSRV real; si no, `pySigma` como herramienta externa.
- Adaptador de eventos, no parser propio.
- Corpus de reglas con licencia DRL-1.1 y atribución.
- Medir precisión/recall solo con ground truth explícito.

## Fase 8 — Colector Linux

- auditd/JSON local, sin root para procesar.
- Separación captura/procesamiento; permisos mínimos.
- eBPF/Aya solo si hay una necesidad medida y el MSRV lo permite; no es un objetivo de esta fase.

## Fase 9 — Calidad y release

- CI completa, `cargo-deny`, gitleaks, benchmarks reproducibles.
- Documentación de usuario, ejemplos, changelog, versión 0.1.
- Empaquetado local; Docker solo si se justifica.

## Puertas de decisión

- **Gate 0→1:** revisión del informe; aceptar el riesgo de solapamiento y el alcance estrecho.
- **Gate 3→4:** el replay debe ser determinista en dos procesos y dos timezones.
- **Gate 5→6:** cada fallo debe tener evidencia antes/después y un check asociado.
- **Gate 6→7:** el diagnóstico debe ser reproducible y no depender de Sigma.
- **Gate 7→8:** Sigma no debe introducir un MSRV inasumible ni una licencia incompatible.
