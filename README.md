# AEGISRANGE

**Laboratorio local-first para verificar la integridad de telemetría de seguridad, inyectar fallos controlados y localizar la primera etapa donde se pierde la capacidad de observación o detección.**

> Estado: **Fases 0, 1, 1.1, 2, 2.1, 3 y 3.1 implementadas** — modelo de evento/experimento v0.1, JSON Schema, CLI `aegis validate`, ingestión JSONL segura `aegis ingest`, evidencia persistente SQLite con BLAKE3 y reanudación verificada (`aegis store init|verify|inspect`) (154 tests). No hay replay, collector, inyección de fallos, diagnóstico ni motor de detección. La Fase 4 no está iniciada.

## Fase 3 y Fase 3.1 (implementadas)

- [Informe de Fase 3.1](docs/phase3-1/report.md)
- [ADR-0018: endurecimiento de integridad Fase 3.1](docs/decisions/0018-phase3-1-integrity-hardening.md)
- [Auditoría independiente Fase 3 y resolución](docs/audits/PHASE3-INDEPENDENT-AUDIT.md)

- [Informe de Fase 3](docs/phase3/report.md)
- [Diseño](docs/phase3/design.md)
- [Contrato de integridad y hashing](docs/phase3/integrity-contract.md)
- [Esquema SQLite](docs/phase3/persistence-schema.md)
- [Checkpoints y reanudación](docs/phase3/checkpoint-and-resume.md)
- [Matriz de pruebas](docs/phase3/test-matrix.md)
- [Revisión de seguridad](docs/phase3/security-review.md)
- [ADR-0017: evidencia persistente, hashing y checkpoints](docs/decisions/0017-persistent-evidence-store.md)

```console
$ cargo run -- store init /tmp/aegis.db
$ cargo run -- ingest --root fixtures/ingest --store /tmp/aegis.db --format json sample.jsonl
$ cargo run -- store verify /tmp/aegis.db --format json
$ cargo run -- store inspect /tmp/aegis.db --format json
```

Conserva los bytes exactos de cada registro, separa terminador (`LF`/`CRLF`/`NONE`) y payload, persiste líneas vacías y registros inválidos como evidencia, encadena hashes BLAKE3 versionados (`aegis.raw.v1`) y confirma evidencia + checkpoint en la misma transacción SQLite. `store verify` detecta corrupción, metadatos/estados incoherentes, checkpoint inválido, huérfanos, versión incompatible o error de acceso sin reparar la base; la reanudación verifica la evidencia previa antes de escribir. BLAKE3 sin clave no autentica autoría; un cambio de sufijo no procesado de igual tamaño/prefijo sigue siendo limitación documentada. Códigos nuevos: 12 incompatible, 13 corrupto, 14 metadatos inconsistentes, 15 checkpoint inválido, 16 fuente cambiada, 17 configuración distinta, 18 ingestión completa duplicada, 19 ingestión fallida, 20 error de escritura del almacén, `STORE_DATASET_CONFLICT` (3).

## Fase 2 y Fase 2.1 (implementadas)

- [Informe de Fase 2](docs/phase2/report.md)
- [Diseño de ingestión JSONL](docs/phase2/ingestion-design.md)
- [Matriz de pruebas de Fase 2](docs/phase2/test-matrix.md)
- [Revisión de seguridad de Fase 2](docs/phase2/security-review.md)
- [Informe de Fase 2.1](docs/phase2-1/report.md)
- [Seguridad de Fase 2.1](docs/phase2-1/security-review.md)
- [Matriz de pruebas de Fase 2.1](docs/phase2-1/test-matrix.md)
- [ADR-0015: ingestión JSONL y apertura segura](docs/decisions/0015-jsonl-ingestion-and-safe-open.md)
- [ADR-0016: endurecimiento de ingestión](docs/decisions/0016-phase2-1-ingestion-hardening.md)

```console
$ cargo run -- ingest --root fixtures ingest/sample.jsonl
$ cargo run -- ingest --root fixtures --format json ingest/sample.jsonl
```

`aegis ingest` lee JSONL bajo una raíz explícita sin seguir symlinks, conserva los bytes exactos de cada payload en memoria, aplica límites acotados y reporta el primer registro inválido con offsets. Profundidad JSON: máximo 127 contenedores totales contando la raíz; 128 produce `RESOURCE_LIMIT`/`RECORD_RESOURCE_LIMIT` (10). Códigos de issues: `RECORD_DUPLICATE_KEY` (9), `RECORD_RESOURCE_LIMIT` (10), `RECORD_UTF8_INVALID`/`RECORD_JSON_INVALID`/`RECORD_SCHEMA_INVALID` (11), `RECORD_TOO_LARGE` y límites de dataset (4), errores de ruta/E/S (3). Sin `--store`, `ingest` no persiste ni hashea; con `--store` usa el almacén de Fase 3.

## Fase 1 y Fase 1.1 (implementadas)

- [Informe de Fase 1.1](docs/phase1-1/report.md)
- [Hardening de validación, CLI y API](docs/phase1-1/hardening.md)
- [Contrato de integridad para Fase 2](docs/phase1-1/integrity-contract.md)
- [Matriz de pruebas adversariales](docs/phase1-1/test-matrix.md)
- [Informe de Fase 1](docs/phase1/report.md)
- [Arquitectura y validación](docs/phase1/architecture.md)
- [Modelo de evento v0.1](docs/phase1/event-model.md)
- [Modelo de experimento v0.1](docs/phase1/experiment-model.md)
- [CLI `aegis validate`](docs/phase1/cli.md)
- [Dependencias y licencias](docs/phase1/dependencies.md)
- [ADR-0010: corrección de identidad](docs/decisions/0010-phase1-identity-correction.md)
- ADRs de Fase 1.1: [0011 bytes/JSONL](docs/decisions/0011-original-bytes-and-jsonl-contract.md), [0012 duplicados/profundidad](docs/decisions/0012-duplicate-keys-and-json-depth.md), [0013 rutas](docs/decisions/0013-safe-dataset-path-resolution.md), [0014 frontera API](docs/decisions/0014-validation-boundary.md)

Códigos de salida de `aegis validate`: 0 éxito, 2 uso, 3 E/S, 4 tamaño, 5 sintaxis, 6 versión no soportada, 7 schema, 8 semántica, 9 `DUPLICATE_KEY`, 10 `RESOURCE_LIMIT`. La frontera de confianza es `ValidDocument`; ver ADR-0014.

```console
$ cargo test --locked
$ cargo run -- validate fixtures/valid/event-minimal.json
OK event aegis.event/v0.1
```

## Qué problema ataca

Una detección puede fallar aunque la regla sea correcta: el evento no se generó, se perdió al ingerir, cambió un campo al normalizar, se duplicó, llegó fuera de orden o el backend lo indexó de otra forma. AEGISRANGE trata la detección como un *pipeline* y produce evidencia reproducible de dónde se rompió.

No es un SIEM, ni un motor Sigma completo, ni una plataforma de simulación de ataques, ni un dashboard. Es un banco de experimentos para responders y detection engineers.

## Documentación de Fase 0

- [Informe final de Fase 0](docs/PHASE0-REPORT.md) — 18 secciones, estado real y recomendación.
- [Arquitectura](docs/architecture/overview.md)
- [Modelo de eventos](docs/architecture/event-model.md)
- [Formato de experimentos](docs/architecture/experiment-format.md)
- [Estrategia de pruebas](docs/architecture/testing-strategy.md)
- [Instalación local](docs/architecture/local-install.md)
- [Roadmap](docs/architecture/roadmap.md)
- [Riesgos](docs/architecture/risks.md)
- [Investigación](docs/research/)
- [ADRs](docs/decisions/)

## Principios

1. **Nunca perder el original.** Todo evento conserva su representación de entrada; lo normalizado es derivado y auditable.
2. **Reproducible antes que rápido.** Semilla, orden, configuración y versión forman parte del resultado.
3. **Sin IA obligatoria.** El diagnóstico es determinista, basado en reglas y evidencia.
4. **Local-first y 0 €.** Un binario Rust, SQLite y datos de laboratorio; sin nube ni servicios pesados.
5. **Seguridad por defecto.** No se ejecutan entradas, no se atacan sistemas externos y no se requieren privilegios para procesar datos.
6. **No reinventar.** Sigma se integra con herramientas existentes; no se implementa un parser propio.

## Licencia

Código bajo `MIT OR Apache-2.0` (ver `LICENSE-MIT` y `LICENSE-APACHE`). Las reglas Sigma de terceros conservarán su licencia `DRL-1.1` y su atribución. Este repositorio no reutiliza código de Hayabusa (RPL-1.5) ni de otros proyectos con licencias incompatibles.
