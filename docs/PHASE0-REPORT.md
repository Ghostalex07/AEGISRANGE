# AEGISRANGE — Informe final de Fase 0

**Fecha:** 2026-12-14  
**Estado:** entregado para revisión humana. **Fase 0 no se declara cerrada** hasta revisar este informe y aceptar sus reservas.  
**Implementación:** ninguna. No hay código de producción, `Cargo.toml`, tests del proyecto, commits ni repositorio Git.  
**Decisión recomendada:** **GO condicionado** a Fase 1 (modelo de eventos + CLI), no a un producto completo.

> Advertencia de honestidad: la investigación no es exhaustiva. No se auditó el código completo de los proyectos citados, no se ejecutaron benchmarks, no se consultaron CVEs/RUSTSEC y la búsqueda de originalidad no cubre todo GitHub. Lo verificado y lo pendiente se separan en cada sección.

---

## 1. Estado inicial del repositorio

Inspección de solo lectura antes de crear nada:

| Comprobación | Resultado real |
|---|---|
| Directorio | `<repo>` |
| Contenido inicial | **Vacío** (`ls -la` solo `.` y `..`; `find` sin archivos) |
| Repositorio Git | **No**. `git status`, `git log` y `git remote` fallan con “not a git repository” |
| Ramas / commits | No existen |
| Trabajo sin commit | No existe |
| `AGENTS.md` propio | No existe |
| `AGENTS.md` cercanos | Solo en proyectos hermanos (`../phishing-domain-detection`, `../Portfolio`, `../YouMuDow`); no se usaron |
| Archivos previos que preservar | Ninguno |

No se hizo `git init`, no se hicieron commits y no se sobrescribió nada.

## 2. Información real del portátil

| Elemento | Valor verificado |
|---|---|
| SO | **Linux Mint 22.3 (Zena)**, base Ubuntu noble; el encargo mencionaba 21.3 |
| Kernel | 6.8.0-155-generic, x86_64 |
| Hostname | `<redacted>` |
| Equipo | Lenovo 21C6S2J100 |
| CPU | AMD Ryzen 5 PRO 5675U, 6 núcleos / 12 hilos |
| RAM | 31 617 716 kB (~30.15 GiB), swap 2 GiB |
| Disco `/home` | 628 GB totales, 379 GB disponibles |
| Rust | rustc 1.91.1 (2025-11-07), cargo 1.91.1, toolchain stable-x86_64-unknown-linux-gnu |
| Calidad | rustfmt 1.8.0-stable, clippy 0.1.91 |
| Ausentes | cargo-audit, cargo-deny, gitleaks, trivy |
| Otros | Docker 29.10.2, Compose 5.8.1, sqlite3 3.50.6, git 2.43.0 |
| Usuario | usuario local, uid 1000 |

Docker está instalado pero **no se usa** en Fase 0/1. No se requiere root para compilar ni procesar.

## 3. Investigación realizada

### Completada

- Búsqueda de mercado/prior art sobre telemetry pipeline testing, detection replay, fault injection, data integrity y event replay.
- Revisión de metadatos, README, manifiestos y documentación de más de 25 proyectos (Rust, seguridad, observabilidad, caos).
- Consulta de crates.io para versiones, licencias y MSRV de las dependencias candidatas.
- Consulta de issues reales de OTel Collector, Vector, Fluent Bit, Logstash, Chaos Mesh y pySigma.
- Verificación de licencias y detección de conflictos (Hayabusa RPL-1.5, Wazuh GPL/AGPL, Chainsaw GPL-3.0, Soda Elastic-2.0, Sigma DRL-1.1, Security-Datasets MIT/GPL).
- Arquitectura, modelo de eventos, formato de experimentos, estrategia de pruebas, roadmap, riesgos y 9 ADRs.

### Parcial o no realizada

- Búsqueda de originalidad **no sistemática** en todo GitHub; no se revisó el roadmap de DetectTrace/DRL en detalle.
- **No** se auditó el código completo de ningún proyecto; solo README/manifiestos/archivos concretos.
- **No** se ejecutaron benchmarks ni tests de terceros.
- **No** se consultaron RUSTSEC/CVEs.
- **No** se resolvió el árbol transitivo de dependencias (`cargo tree`).
- **No** se compiló un prototipo con Rust 1.91.1.
- **No** se validó con datos reales de producción ni con una revisión externa.
- **No** se contrastó el rendimiento de SQLite/rusqlite en este equipo.

Documentos: [competitive-analysis.md](research/competitive-analysis.md), [originality-analysis.md](research/originality-analysis.md), [technology-evaluation.md](research/technology-evaluation.md), [github-references.md](research/github-references.md), [rust-ecosystem.md](research/rust-ecosystem.md), [research-log.md](research/research-log.md).

## 4. Herramientas similares

| Herramienta | Qué hace | Solapamiento | Qué no cubre |
|---|---|---|---|
| **DetectTrace** | Modela el pipeline de detección y diagnostica la primera etapa; código Apache-2.0; Python | **Alto** en diagnóstico por etapa | No inyecta fallos; su caso roto es un fixture; no es un store de integridad |
| **Detection-Replay-Lab** | Replay offline determinista, reglas Sigma-style, métricas, cobertura ATT&CK; MIT | **Alto** en replay/evaluación | No inyecta fallos, no verifica integridad E2E, no localiza etapa |
| **rsigma** | Toolkit Sigma en Rust: parser, evaluación, correlación, backtest, EVTX/OTLP; MIT | Medio en Sigma/replay | No es laboratorio de integridad; MSRV 1.97.1 |
| **sigma-regression-testing** | Regresión de reglas Sigma acoplada a Splunk/Atomic | Medio en regresión | Depende de Splunk/WinRM |
| **Hayabusa** | Timeline forense EVTX + Sigma; Rust; RPL-1.5 | Bajo/medio en reglas | Windows/EVTX; no replay de integridad; licencia no permisiva |
| **Wazuh / Falco / Tracee / Tetragon** | SIEM/runtime security/telemetría | Bajo | Motores y plataformas, no laboratorio de integridad |
| **OTel Collector / Vector / Fluent Bit** | Mueven telemetría con buffers/reintentos | Bajo/medio | No dan replay histórico ni veredicto de integridad de detección |
| **Chaos Mesh / Jepsen / Toxiproxy** | Inyectan fallos y/o verifican consistencia | Medio en metodología de fallos | No mutan campos/tipos de telemetría ni diagnostican detección |
| **Hash-chain / tamper-evident logs** | Detectan alteración de logs | Bajo | No diagnostican un pipeline de detección |

Las fichas y fuentes están en [github-references.md](research/github-references.md). No se ejecutaron estas herramientas; las capacidades provienen de su documentación.

## 5. Nivel de diferenciación

- **Novedad conceptual:** baja. “Depurar el pipeline de detección” ya existe (DetectTrace).
- **Novedad de combinación:** media. En las fuentes consultadas el 2026-12-14 **no se encontró** una herramienta open-source que combine replay determinista + fallos semánticos + integridad E2E + primera etapa + evidence store.
- **Defendibilidad:** **media-frágil**. Depende de ejecutar bien la inyección de fallos, conservar el original y producir evidencia; no de un algoritmo nuevo.
- **Competidor más cercano:** DetectTrace. Si añade inyección de fallos, la diferenciación se reduce mucho.
- **Segundo más cercano:** Detection-Replay-Lab (replay y evidencia, sin integridad/fallos); es un prototipo joven.

**No se afirma** originalidad absoluta ni que “nadie más lo hace”. La formulación defendible es: “no encontramos esta combinación en las fuentes consultadas”. La diferenciación debe validarse de nuevo antes de Fase 5/6.

## 6. Tecnologías seleccionadas y descartadas

### Seleccionadas para Fase 1

| Tecnología | Versión / MSRV | Licencia | Estado |
|---|---|---|---|
| Rust | 1.91.1, edition 2024, `rust-version = 1.91` | — | Entorno real |
| clap | 4.6.10 / 1.85 | MIT OR Apache-2.0 | Seleccionada |
| serde + serde_json | 1.0.230 / 1.0.157 / 1.71 | MIT OR Apache-2.0 | Seleccionadas |
| jsonschema | 0.66.1 / 1.85 | MIT | Seleccionada para manifiestos |
| rusqlite (`bundled`) | 0.44.0 / 1.89 | MIT | Seleccionada (Fase 2) |
| BLAKE3 | 1.8.9 / sin MSRV declarado | CC0 OR Apache-2.0 OR LLVM-exception | Seleccionada; compilar antes de fijar |
| time | 0.3.55 / 1.88 | MIT OR Apache-2.0 | Provisional; solo UTC |
| rand_chacha | 0.10.0 / 1.85 | MIT OR Apache-2.0 | Seleccionada |
| thiserror + anyhow | 2.0.21 / 1.0.105 | MIT OR Apache-2.0 | Seleccionadas |
| proptest, criterion, assert_cmd, predicates, tempfile | ver `technology-evaluation.md` | permisivas | Dev-dependencies |

**Runtime:** síncrono, sin Tokio. **Formato:** JSON. **Store:** SQLite. **Sigma:** Fase 7, sin parser propio.

### Descartadas o diferidas

| Tecnología | Motivo |
|---|---|
| Tokio | No hay requisito async; complejidad innecesaria. |
| sqlx | MSRV 1.94 (> 1.91.1), async y drivers no usados. |
| aya | MSRV 1.98; eBPF fuera de Fase 1. |
| rsigma 0.31 | MSRV 1.97.1; se evalúa en Fase 7. |
| serde_yaml / serde_yaml_ng / serde_yml | Deprecado o joven; JSON canónico. |
| redb / DuckDB | Sin SQL o demasiado pesado. |
| sha2 | BLAKE3 cubre la necesidad local; interoperabilidad futura. |
| tracing | Diferido; no hay instrumentación estructurada todavía. |
| argh / lexopt | clap cubre la CLI con menos código. |

No se ha integrado ninguna dependencia: la tabla es una decisión de diseño.

## 7. Justificación de Rust

- **Seguridad de memoria** en un procesador de datos no confiables, con `#![forbid(unsafe_code)]` en el crate propio.
- **Binario único y local-first**, sin runtime Python/JVM ni servicios.
- **Rendimiento predecible** para hashing, parseo y SQLite; se medirá antes de optimizar.
- **Ecosistema adecuado** para CLI (clap), serialización (serde), SQLite (rusqlite), hashing (BLAKE3) y testing (proptest/criterion).
- **Mantenibilidad:** tipos fuertes, errores explícitos, sin `async` innecesario.

**Costes:** MSRV de crates (sqlx/rsigma/aya incompatibles), tiempo de compilación, `proptest` en mantenimiento pasivo, FFI de SQLite. Alternativas (Python/Go/C++) no encajan mejor con el encargo y el runtime local; Python se reserva como herramienta externa para Sigma.

## 8. Licencias y costes

| Elemento | Licencia / coste |
|---|---|
| Código AEGISRANGE | **Propuesta:** `MIT OR Apache-2.0`; pendiente de confirmación. No se crearon ficheros `LICENSE` todavía. |
| Dependencias seleccionadas | MIT, Apache-2.0, CC0, LLVM-exception; todas permisivas. |
| Reglas Sigma | **DRL-1.1**, con atribución; no son MIT. |
| Hayabusa | RPL-1.5; **no copiar código**. |
| Wazuh | GPL-2.0/AGPL-3.0; **no copiar**. |
| Chainsaw | GPL-3.0; **no copiar**. |
| Soda Core | Elastic-2.0; **no usar como dependencia**. |
| Security-Datasets | MIT (API) vs GPL-3.0 (README); **resolver antes de usar**. |
| Economic cost | **0 €**: hardware propio, software libre, sin cloud ni servicios. |
| GitHub Actions | Previsto para repo público; verificar límites del plan gratuito. |
| Mantenimiento | 10 dependencias directas de runtime + 5 de desarrollo; `cargo-deny` en CI. |

## 9. Arquitectura propuesta

Monolito modular en un paquete Rust (`lib` + `bin`), sin crates vacíos. Detalle en [overview.md](architecture/overview.md).

```text
JSONL/log/fixture
   → ingest → normalize → replay → (detect, F7) → integrity → diagnosis
                   │           │            │
                   └─ fault injection (fronteras declaradas)
   → evidence store (SQLite: originales, derivados, fallos, checks, diagnóstico, hashes)
   → bundle export/verify
```

- **Invariantes:** original inmutable; `event_id` lógico vs `record_id` de representación; procedencia explícita; replay sin reloj de pared; hashes sin firma; `PASS/FAIL/BLOCKED/UNKNOWN/SKIPPED`.
- **Diagnóstico:** determinista, sin IA; gana el primer fallo probado; lo posterior se bloquea; sin evidencia ⇒ `UNKNOWN`.
- **Seguridad:** sin ejecutar datos, sin red, sin root, límites de tamaño, SQL parametrizado, sin extensiones SQLite.
- **Persistencia:** SQLite con `rusqlite` bundled, WAL, `synchronous=FULL`, un escritor, migraciones versionadas.
- **Evidencia:** originales + derivados + hashes + manifiesto; bundle verificable, **no firmado**.

## 10. Estructura del repositorio

### Estado actual (solo documentación)

```text
AEGISRANGE/
├── README.md
└── docs/
    ├── PHASE0-REPORT.md
    ├── architecture/
    │   ├── event-model.md
    │   ├── experiment-format.md
    │   ├── local-install.md
    │   ├── overview.md
    │   ├── risks.md
    │   ├── roadmap.md
    │   └── testing-strategy.md
    ├── decisions/
    │   ├── 0001-rust-modular-monolith.md
    │   ├── 0002-sqlite-rusqlite.md
    │   ├── 0003-json-experiment-format.md
    │   ├── 0004-event-identity-and-hashing.md
    │   ├── 0005-deterministic-replay.md
    │   ├── 0006-fault-injection-semantics.md
    │   ├── 0007-no-async-tokio-phase1.md
    │   ├── 0008-sigma-integration-deferred.md
    │   └── 0009-evidence-store.md
    └── research/
        ├── competitive-analysis.md
        ├── github-references.md
        ├── originality-analysis.md
        ├── research-log.md
        ├── rust-ecosystem.md
        └── technology-evaluation.md
```

No hay `src/`, `Cargo.toml`, `tests/`, `fixtures/` ni `schemas/`.

### Estructura prevista para Fase 1 (no creada)

```text
Cargo.toml
src/{lib.rs, main.rs, model.rs, experiment.rs, cli.rs, error.rs}
schemas/{event-v0.1.schema.json, experiment-v0.1.schema.json}
fixtures/experiments/EXP-000/{experiment.json, input.jsonl}
tests/{cli_validate.rs, model_props.rs}
docs/...
```

Los módulos de ingesta/normalización/replay/fallos/integridad/diagnóstico se añadirán en sus fases, no como archivos vacíos.

## 11. Modelo de eventos

Detalle en [event-model.md](architecture/event-model.md). Resumen:

- `event_id`: BLAKE3 truncado a 128 bits de `source.kind`, `source.name`, `source.sequence` y hash del raw; estable ante mutaciones.
- `record_id`: identidad de la representación (original, normalizada, duplicada, mutada, replay); permite contar duplicados sin perder el evento lógico.
- `raw.payload`: original íntegro; `normalized`: mapa plano derivado con transformaciones y `loss`; `provenance`: padre, etapa, `fault_ids`.
- Timestamps: texto original + UTC + `unix_nanos` i64 (rango 1677–2262) + precisión; ingesta separada y **no** usada para ordenar; ausencia = fallo, no se inventa.
- Límites propuestos: 1 MiB/evento, 100 000 eventos / 256 MiB por experimento, profundidad JSON 32, claves 1 024.
- Códigos de integridad v0.1: `INGEST_COUNT_MISMATCH`, `EVENT_MISSING`, `EVENT_DUPLICATED`, `ORDER_VIOLATION`, `SCHEMA_INVALID`, `REQUIRED_FIELD_MISSING`, `TYPE_CHANGED`, `VALUE_CHANGED`, `TIMESTAMP_INVALID`, `TIMESTAMP_SHIFTED`, `NORMALIZATION_LOSS`, `HASH_MISMATCH`, `LIMIT_EXCEEDED`, `UNKNOWN`.
- Fallos en registro separado (`faults`) con `before_hash`, `after_hash` y `preserved_original_record_id`.

El modelo no está implementado; los ejemplos JSON son contratos propuestos.

## 12. Experimentos iniciales

Formato en [experiment-format.md](architecture/experiment-format.md). **Ninguno se ha ejecutado.** Batería propuesta para Fase 4–6:

| ID | Entrada / fallo | Primera etapa esperada | Código esperado | Evidencia |
|---|---|---|---|---|
| EXP-000 | Baseline sin fallos | — | — | Todos los checks `PASS`; `logical_result_hash` reproducible |
| EXP-001 | `drop_field` de `process.command_line` tras ingest | `normalize` | `REQUIRED_FIELD_MISSING` | Original con campo; derivado sin él; `after_hash` distinto |
| EXP-002 | `duplicate_event` tras ingest | `ingest`/`replay` | `EVENT_DUPLICATED` | Dos `record_id`, un `event_id`; original intacto |
| EXP-003 | `shift_timestamp` +5000 ms tras normalize | `replay` | `TIMESTAMP_SHIFTED` | Delta exacto; original con timestamp correcto |
| EXP-004 | `change_type` de `process.pid` (int→string) | `normalize` | `TYPE_CHANGED` | Tipo original y derivado registrados |
| EXP-005 | `drop_event` tras ingest | `replay` | `EVENT_MISSING` | `event_id` esperado ausente en replay; original presente |
| EXP-006 | `reorder_events` tras ingest | `replay` | `ORDER_VIOLATION` | Orden esperado vs observado; índice de replay |
| EXP-007 | `drop_normalized_field` en normalize | `normalize` | `NORMALIZATION_LOSS` | Transformación con `loss: true` |
| EXP-008 | Baseline vs EXP-001 | `normalize` | `REQUIRED_FIELD_MISSING` | `first_divergence` con evento, campo y hashes |

Cada experimento debe declarar `seed`, límites y `expected`; el diagnóstico se calcula sin mirar `expected` y luego se compara. Un fallo aguas arriba marca `BLOCKED` lo posterior.

## 13. Riesgos técnicos

Detalle en [risks.md](architecture/risks.md). Principales:

| Riesgo | Mitigación |
|---|---|
| Solapamiento con DetectTrace/DRL y erosión de originalidad | No reclamar novedad absoluta; foco en fault injection + integridad + evidencia; revisión antes de Fase 5/6. |
| Determinismo falso (HashMap, reloj, orden SQLite) | Orden total explícito, `BTreeMap`, `logical_result_hash`, tests en dos procesos/timezones. |
| Confundir hash con firma | Lenguaje y documentación explícitos; firma fuera de alcance. |
| Licencias incompatibles | Clean-room; allowlist permisiva; `cargo-deny`; atribución DRL-1.1. |
| MSRV incompatible | No adoptar sqlx/rsigma/aya; fijar 1.91; CI. |
| Rendimiento no medido | Benchmarks antes de optimizar; límites; no publicar cifras sin ficha. |
| Sobreajuste a fixtures | Múltiples formatos/casos negativos; datos reales sanitizados después. |
| Fase 0 incompleta | Declararlo; revisión humana antes de Fase 1. |

## 14. Consumo de recursos esperado

Estimaciones, **no mediciones**:

| Escenario | Disco | RAM pico esperada |
|---|---|---|
| Build + toolchain + SQLite | ~1–2 GB en `target/` | — |
| 1 000 eventos | < 20 MB | < 50 MB |
| 100 000 eventos (~500 B) | 50–250 MB | 100–300 MB |
| 1 000 000 eventos | 0.5–2.5 GB | 0.3–1 GB (fuera del objetivo inicial) |

El binario incluirá SQLite compilado; el tamaño exacto no se midió. No hay consumo de red, cloud ni servicios. Se registrará CPU, RAM, SO, kernel, Rust, dataset, eventos, tiempo y memoria en cada benchmark.

## 15. Archivos creados y modificados

**Creados: 24.** **Archivos preexistentes modificados: 0.** No se borró nada. No hay archivos de código. Los archivos creados se editaron después solo para corregir cifras/coherencia documental.

- `README.md`
- `docs/PHASE0-REPORT.md`
- `docs/architecture/`: `event-model.md`, `experiment-format.md`, `local-install.md`, `overview.md`, `risks.md`, `roadmap.md`, `testing-strategy.md`
- `docs/decisions/`: `0001-rust-modular-monolith.md`, `0002-sqlite-rusqlite.md`, `0003-json-experiment-format.md`, `0004-event-identity-and-hashing.md`, `0005-deterministic-replay.md`, `0006-fault-injection-semantics.md`, `0007-no-async-tokio-phase1.md`, `0008-sigma-integration-deferred.md`, `0009-evidence-store.md`
- `docs/research/`: `competitive-analysis.md`, `github-references.md`, `originality-analysis.md`, `research-log.md`, `rust-ecosystem.md`, `technology-evaluation.md`

## 16. Tests ejecutados y resultados reales

**No se ejecutó `cargo test`, `cargo build` ni benchmarks:** no hay código ni `Cargo.toml`. No se ejecutaron tests de terceros ni de Sigma.

Comprobaciones reales de Fase 0:

| Comprobación | Resultado |
|---|---|
| `ls -la` / `find` inicial | Directorio vacío, confirmado. |
| `git status` / `git log` / `git remote` | No es repositorio Git, confirmado. |
| Versiones de rustc/cargo/rustfmt/clippy | 1.91.1 / 1.91.1 / 1.8.0 / 0.1.91. |
| Ausencia de cargo-audit/deny/gitleaks/trivy | Confirmada. |
| Validación de bloques JSON de la documentación | **4/4 válidos** (verificado con `json.loads`). |
| Comprobación de enlaces relativos | **31 enlaces, 0 rotos** (se ejecutó tras crear este informe). |
| Número de archivos | 24, todos Markdown. |
| `cargo fmt` / `cargo clippy` / `cargo test` | **No aplica / no ejecutado**. |

_Nota: la comprobación de enlaces, JSON, número de archivos y las 18 secciones del informe se repitió al cerrar la Fase 0. Cualquier cifra de rendimiento queda pendiente._

## 17. Problemas pendientes

### Antes de cerrar Fase 0

1. Revisión humana de este informe y aceptación del riesgo de originalidad.
2. Confirmar licencia del proyecto (`MIT OR Apache-2.0` propuesta).
3. Revisar que el alcance de Fase 1 sea solo modelo + CLI.
4. Decidir si se inicializa Git en Fase 1 (no se hizo).

### Deuda de investigación (no bloquea Fase 1, sí fases posteriores)

- RUSTSEC/CVEs y árbol transitivo real de dependencias.
- Compilación real de `blake3`, `time` y `jsonschema` con Rust 1.91.1.
- Revisar roadmap/issues de DetectTrace y DRL por si añaden fault injection.
- Resolver la licencia de OTRF/Security-Datasets.
- Evaluar `rsigma` compatible o actualizar toolchain en Fase 7.
- Benchmarks y tamaño de binario.
- Validación con telemetría real sanitizada y revisión externa.
- Detectar y documentar cualquier limitación de `proptest` en la práctica.

### No implementado (explícito)

eBPF/Aya, collector Linux, motor Sigma, dashboard, API REST, cloud, SIEM, VMs, Docker, ingestión, normalización, replay, fallos, integridad, diagnóstico, storage y evidence store.

## 18. Recomendación para Fase 1

**GO condicionado** para una Fase 1 **estrecha**: modelo de eventos + CLI de validación. No autorizar Fase 2 ni prometer producto completo.

Condiciones:

1. Aceptar que la diferenciación es media-frágil y que DetectTrace/DRL son prior art.
2. Confirmar licencia y alcance.
3. Crear el paquete Rust con `rust-version = "1.91"`, `edition = "2024"`, `#![forbid(unsafe_code)]`.
4. Implementar solo: tipos de evento/manifiesto, `event_id`/`record_id`, hash BLAKE3, validación JSON Schema, `aegis validate`, tests unitarios/propiedades y fixtures mínimos.
5. Ejecutar `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `cargo deny check` antes de declarar Fase 1 terminada.

**No hacer en Fase 1:** SQLite, ingesta masiva, replay, fallos, diagnóstico, Sigma, collector, dashboard, Tokio.

**Criterio de salida de Fase 1:** los tests pasan, los IDs son estables, un manifiesto inválido falla con error tipado y no hay `unsafe` propio. Solo entonces se abre la Fase 2.

La Fase 0 queda **entregada para revisión**, no cerrada formalmente. Si la revisión acepta las reservas, el siguiente paso es escribir el plan de Fase 1 y ejecutarlo.
