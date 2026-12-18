# AEGISRANGE

[English](README.md) | **Español**

[![Rust](https://img.shields.io/badge/Rust-1.91%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Licencia: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](LICENSE-MIT)
[![CI](https://github.com/Ghostalex07/AEGISRANGE/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Ghostalex07/AEGISRANGE/actions/workflows/ci.yml)
[![Repositorio](https://img.shields.io/badge/GitHub-Ghostalex07%2FAEGISRANGE-181717?logo=github)](https://github.com/Ghostalex07/AEGISRANGE)

> Laboratorio local-first de integridad de telemetría e ingeniería de detección: conserva los bytes exactos de la evidencia, verifica lo que el pipeline observó realmente y localiza la primera etapa donde se rompe la observabilidad o la detección.

**Estado:** Fases 0–4 implementadas, incluida la remediación de auditoría Fase 4.1. **457 tests en verde en local.** La Fase 4 añade reconstrucción exacta de bytes, replay determinista exacto con manifiestos canónicos, publicación manifest-last y `verify-replay` independiente: ver [informe P4-8](docs/phase4/p4-8-report.md), [P4.1.1](docs/phase4/p4-1-1-report.md), [P4.1.2](docs/phase4/p4-1-2-report.md), [P4.1.3](docs/phase4/p4-1-3-report.md) y [ADR-0021](docs/decisions/0021-reconstruction-and-deterministic-replay.md). **Las decisiones de arquitectura de la Fase 5.0.1 están cerradas; la Fase 5.1 implementa el validador estricto `aegis.experiment/v0.2` (`aegis experiment validate`) y la identidad determinista; la Fase 5.2 implementa infraestructura de motor/writer; la Fase 5.3 implementa las nueve semánticas de operaciones v1; la Fase 5.4 implementa `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>` sobre evidencia de solo lectura, manifiestos canónicos `aegis.experiment.manifest.v1` y publicación manifest-last; la Fase 5.5 implementa verificación independiente `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`; la Fase 5.6 implementa comparación observacional de solo lectura `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` con compuerta de integridad, comparación streaming de bytes/framing/registros/JSON Pointer y atribución conservadora.** Phase 5.7 completa el hardening, las pruebas deterministas de propiedades/adversariales, los benchmarks de release reproducibles y el cierre formal de la Fase 5; ver [informe de diseño Fase 5](docs/phase5/report.md), [informe Fase 5.1](docs/phase5/phase5-1-report.md), [informe Fase 5.2](docs/phase5/phase5-2-report.md), [informe Fase 5.3](docs/phase5/phase5-3-report.md), [informe Fase 5.4](docs/phase5/phase5-4-report.md), [informe Fase 5.5](docs/phase5/phase5-5-report.md), [informe Fase 5.6](docs/phase5/phase5-6-report.md), [informe Fase 5.7](docs/phase5/phase5-7-report.md), [resultados de benchmarks Fase 5](docs/phase5/benchmark-results.json), [ADR-0022 (aceptado para diseño)](docs/decisions/0022-declarative-fault-experiment-contract.md) y [ADR-0023 (aceptado en el cierre)](docs/decisions/0023-experiment-provenance-verification-and-comparison.md). **La Fase 6.1 implementa el piloto de comparación de dos etapas (`aegis capture validate|compare <BUNDLE> [--format text|json]`)** con bundle/contrato verificados en solo lectura, correspondencia explícita uno-a-uno mediante claves opacas, ambigüedad y estados conservadores, informes deterministas y pruebas adversariales; ver [informe Fase 6.1](docs/phase6/phase6-1-report.md), [formato de bundle](docs/phase6/capture-bundle-format.md), [guía CLI](docs/phase6/cli-capture.md), [confianza/límites](docs/phase6/capture-trust-and-limitations.md), [benchmarks](docs/phase6/benchmark-results.json) y [ADR-0024](docs/decisions/0024-capture-bundle-two-stage-comparison.md). La Fase 6.2 implementa el diagnóstico estricto de 3–16 etapas lineales (`aegis capture diagnose <BUNDLE> [--format text|json]`, bundles v2) con correspondencia explícita entre etapas, contratos por frontera, primera divergencia observada, observaciones de restauración, informes deterministas y manejo conservador de ambigüedad/duplicación; ver [informe Fase 6.2](docs/phase6/phase6-2-report.md), [formato de bundle de pipeline](docs/phase6/pipeline-bundle-format.md), [semántica de diagnóstico](docs/phase6/pipeline-diagnosis-semantics.md), [guía CLI](docs/phase6/cli-capture-pipeline.md), [confianza/límites](docs/phase6/pipeline-trust-and-limitations.md), [benchmarks](docs/phase6/pipeline-benchmark-results.json) y [ADR-0025](docs/decisions/0025-multi-stage-linear-capture-diagnosis.md). La Fase 6.3 implementa la evaluación de backend local Zircolite v4.11.0 y correlación de resultados (`aegis detection validate|run|compare`, ADR-0026; CONDITIONAL GO), con contratos de experimento/resultado, adaptador, dataset sintético, benchmarks y limitaciones de confianza; ver [informe Fase 6.3](docs/phase6/phase6-3-report.md) y [evaluación de backend](docs/phase6/detection-backend-evaluation.md). La integración Sigma nativa como motor y el análisis de impacto en producción siguen fuera de alcance.

---

## Índice

1. [Introducción](#introducción)
2. [El problema](#el-problema)
3. [Por qué importa la integridad de la telemetría](#por-qué-importa-la-integridad-de-la-telemetría)
4. [Características clave](#características-clave)
5. [Cómo funciona](#cómo-funciona)
6. [Arquitectura](#arquitectura)
7. [Modelo de integridad de datos y evidencia](#modelo-de-integridad-de-datos-y-evidencia)
8. [Estado actual](#estado-actual)
9. [Tecnologías](#tecnologías)
10. [Instalación y requisitos](#instalación-y-requisitos)
11. [Compilación](#compilación)
12. [Ejemplos de uso](#ejemplos-de-uso)
13. [Flujos CLI](#flujos-cli)
14. [Tests](#tests)
15. [Índice de documentación](#índice-de-documentación)
16. [Roadmap](#roadmap)
17. [Seguridad y limitaciones](#seguridad-y-limitaciones)
18. [Contribución](#contribución)
19. [Licencia](#licencia)
20. [Autoría y atribución](#autoría-y-atribución)

---

## Introducción

AEGISRANGE es un laboratorio local y determinista en Rust para la **integridad de telemetría de seguridad**. Ingiere datasets JSONL bajo una raíz explícita confiable, conserva los bytes originales exactos de cada registro, almacena evidencia duradera en SQLite, calcula hashes BLAKE3 con dominios versionados y verifica que evidencia, checkpoints e identidad de fuente sigan siendo consistentes entre ejecuciones, interrupciones y reanudaciones.

Es deliberadamente pequeño y auditable: un crate Rust síncrono, un binario, una base SQLite local, sin nube ni servicios.

### Qué NO es AEGISRANGE

AEGISRANGE **no** es:

- un SIEM ni un lago de logs;
- un motor de detección general ni un runtime Sigma completo;
- un sustituto de plataformas de telemetría existentes (Wazuh, Falco, colectores OpenTelemetry, etc.);
- un servicio cloud ni un dashboard alojado;
- una plataforma de simulación de ataques;
- un appliance forense inmutable ni una cadena de custodia firmada.

Su foco es más estrecho: **evidencia de bytes exactos, ingesta reproducible, verificación de integridad, escenarios de fallo controlados y diagnóstico basado en evidencia** para experimentos de detection engineering.

## El problema

Una regla de detección puede fallar aunque la regla sea correcta. El evento puede no haberse generado, perderse en la recolección, alterarse o reordenarse al parsear/normalizar, duplicarse en un reintento, truncarse por un límite o indexarse distinto en el backend. Cuando algo se rompe, a menudo falta una forma reproducible de preguntar: *¿en qué etapa la telemetría dejó de corresponder a lo que ocurrió, y qué bytes exactos lo demuestran?*

AEGISRANGE trata la telemetría como un pipeline y produce evidencia verificable de cada etapa en lugar de asumir que el pipeline conservó el evento original.

## Por qué importa la integridad de la telemetría

- **Detection engineering:** un test de reglas solo es válido si el evento de entrada no se normalizó o perdió silenciosamente antes de evaluarse.
- **Respuesta a incidentes y forense:** bytes originales exactos y transformaciones explícitas hacen que los hallazgos sean reproducibles y revisables.
- **QA y reproducibilidad:** semillas, fingerprints de configuración, hashes, offsets y checkpoints permiten comparar ejecuciones en vez de suponer.
- **Laboratorios locales:** los analistas pueden experimentar con fallos sin enviar telemetría sensible a terceros.

## Características clave

| Capacidad | Implementado |
|---|---|
| Validación de eventos/experimentos | JSON Schema Draft 2020-12 (`aegis.event/v0.1`, `aegis.experiment/v0.1`), rechazo de claves duplicadas en cualquier profundidad, límite de profundidad JSON (127 contenedores), sintaxis JSON estricta, escritura CLI controlada |
| Ingesta JSONL acotada | Lector streaming con framing LF/CRLF/EOF, offsets/línea/índice exactos, bytes exactos de payload, líneas vacías, límites configurables de fichero/registro/cantidad, interpretación fail-fast |
| Apertura segura de datasets | Raíz explícita confiable, validación de ruta relativa, `openat2` con `RESOLVE_BENEATH|NO_SYMLINKS|NO_MAGICLINKS` más fallback `openat` + `O_NOFOLLOW`, `fstat` de fichero regular, raíz de directorio no bloqueante |
| Evidencia duradera | SQLite (`rusqlite` bundled, síncrono, WAL, `synchronous=FULL`), esquema `aegis.store/v1`, evidencia + checkpoint en transacciones |
| Hashing versionado | BLAKE3-256 con dominios separados (`aegis.raw.payload.v1`, `aegis.raw.evidence.v1`, `aegis.raw.prefix.v1`, `aegis.config.v1`, `aegis.ingestion.v1`, `aegis.raw.source.v1`) |
| Identidad de fuente (Fases 3.2 / 3.2.1) | `full_source_hash` (`aegis.source.v1`) establecido antes de ingerir, verificado antes de cada reanudación y al completar (incluidos estados `in_progress`/`failed` que cubren EOF en `verify`); comprobaciones de metadatos para detectar mutaciones concurrentes temprano; detección de huérfanos en las cinco tablas hijas; `store migrate` explícito para almacenes legacy (`STORE_MIGRATION_REQUIRED`, salida 21) |
| Verificación de integridad | `store verify` detecta corrupción de payload/evidencia/hashes, manipulación de metadatos, estados/checkpoints imposibles, filas huérfanas, manipulación de identidad de fuente y versiones incompatibles — sin auto-reparación |
| Reconstrucción y replay exactos (Fase 4) | Snapshots SQLite de solo lectura reconstruyen bytes exactos (`store reconstruct`); replay exacto con revalidación semántica vía `interpret_payload` (`store replay`); manifiesto canónico con `manifest_hash`/`replay_id`; niveles `modern_source_verified` y `legacy_migrated_internal_only`; nunca se promociona legacy |
| Publicación y verificación de replay | Temporales exclusivos en el mismo directorio, publicación no-replace, manifiesto como marcador de commit final con `--output` + `--manifest` (salida 26 si publicación incompleta); `store verify-replay` recalcula evidencia/manifiesto y reporta el primer byte distinto en texto/JSON sin mutar entradas |
| Identidad determinista | Ruta lógica canónica del dataset + fingerprint de configuración semántica → `ing_` + 128 bits hex; sin timestamps en la identidad |
| Privacidad local | Sin red, nube ni ejecución de contenido; no requiere privilegios elevados para procesar; `#![forbid(unsafe_code)]` en este crate |

> Alcance: la Fase 4 implementa reconstrucción y replay exactos (no ejecución de detecciones). La Fase 5.1 implementa validación de definiciones/identidad determinista; la Fase 5.2 implementa infraestructura de motor/writer/selector/spool; la Fase 5.3 implementa las nueve semánticas de operaciones v1; la Fase 5.4 implementa `aegis experiment run` sobre evidencia de solo lectura con manifiestos canónicos y publicación manifest-last; la Fase 5.5 implementa verificación independiente de solo lectura `aegis experiment verify`; la Fase 5.6 implementa comparación observacional de solo lectura `aegis experiment compare` con la compuerta del verificador, diffs streaming de bytes/framing/registros/JSON Pointer, emparejamiento por procedencia y atribución conservadora (sin PASS/FAIL de detección ni diagnóstico). La Fase 5.7 completa el hardening, las pruebas de propiedades/adversariales, los benchmarks locales y el cierre formal de la Fase 5 (ADR-0023 aceptado); la derivación de eventos normalizados, el motor de diagnóstico e integración Sigma **aún no están implementados**. La investigación/diseño de la Fase 6.0 está completa ([informe final](docs/phase6/research/phase6-0-final-report.md), GO CONDICIONAL); la Fase 6.1 implementa el piloto acotado de comparación de dos etapas ([informe](docs/phase6/phase6-1-report.md)) con capturas verificadas en solo lectura, enlaces opacos explícitos, contratos cerrados e informes deterministas, rechazando identidad por contenido, scripts arbitrarios y colectores en vivo. La Fase 6.2 implementa diagnóstico lineal de 3–16 etapas ([informe](docs/phase6/phase6-2-report.md), [semántica](docs/phase6/pipeline-diagnosis-semantics.md)) sobre bundles v2 con correspondencia explícita multi-etapa, primera divergencia observada y observaciones conservadoras de restauración, rechazando identidad por contenido, enlaces no verificados, scripts arbitrarios, colectores en vivo y DAG generales. El análisis de impacto de detección de Fase 6.3 está implementado como integración local condicional con Zircolite ([informe](docs/phase6/phase6-3-report.md)); la derivación de eventos normalizados, el motor de diagnóstico nativo y la integración Sigma como motor siguen **sin implementarse**. AEGISRANGE no es hoy un motor de detección completo.

## Cómo funciona

### Ciclo de identidad de fuente y reanudación (implementado)

```mermaid
flowchart LR
    A[Ruta del dataset] --> B[DatasetRoot::open_file]
    B --> C[Leer fuente completa: full_source_hash]
    C --> D[Crear ingestión + checkpoint inicial + identidad de fuente en una transacción]
    D --> E[Procesar frames en lotes]
    E --> F[Comprobar metadatos del descriptor antes del commit]
    F -->|cambiado| X[RESUME_SOURCE_CHANGED exit 16; rollback del lote]
    F -->|estable| G[Insertar bytes exactos + hashes + avanzar checkpoint]
    G --> H{¿EOF?}
    H -->|no| E
    H -->|sí| I{¿hash procesado == full hash guardado?}
    I -->|no| X
    I -->|sí| J[Marcar complete]
    J --> K[store verify: recalcular hashes e identidad de fuente]
```

```mermaid
flowchart TD
    S[Iniciar ingest] --> Q{¿dataset_path canónico existente?}
    Q -->|no| N[Hashear toda la fuente antes de escribir<br/>Insertar identidad de fuente]
    Q -->|sí| V[Verificar evidencia + checkpoint persistidos]
    V -->|corrupta| ERR1[STORE_CORRUPT exit 13]
    V -->|checkpoint inválido| ERR2[INTEGRITY_CHECKPOINT_INVALID exit 15]
    V -->|parcial legacy| ERR3[SOURCE_IDENTITY_UNAVAILABLE exit 16]
    V -->|íntegra| H[Leer fuente completa:<br/>prefix_hash + full_source_hash]
    H -->|no coincide| ERR4[RESUME_SOURCE_CHANGED exit 16]
    H -->|coincide| R[Buscar next_offset y continuar lotes]
    N --> R
    R --> DONE[Completar solo si hash procesado == full hash guardado]
```

## Arquitectura

```mermaid
flowchart LR
    DS[Dataset JSONL] --> ING[Motor de ingesta<br/>lector acotado + rutas seguras]
    ING --> VAL[Validación<br/>UTF-8, JSON único, profundidad, esquemas]
    ING --> HASH[Hashing BLAKE3 versionado]
    VAL --> STORE[(Almacén SQLite)]
    HASH --> STORE
    STORE --> VER[store verify]
    STORE --> INS[store inspect]
    STORE --> REC[store reconstruct / replay]
    REC --> MAN[Manifiesto canónico]
    STORE --> VRF[store verify-replay]
    MAN --> VRF
    VER --> OUT[Estado JSON/texto estructurado]
    INS --> OUT
```

| Módulo | Responsabilidad |
|---|---|
| `src/jsonl.rs` | Framing JSONL a nivel de bytes, offsets, terminadores, límites; sin interpretar JSON |
| `src/ingest.rs` | Interpretación de registros, reporte fail-fast, códigos de issue |
| `src/safe_path.rs` | Apertura segura con raíz explícita (`openat2`/fallback `openat`, `fstat`, `O_NOFOLLOW`) |
| `src/validation.rs` | Clasificación de versión/esquema, rechazo de duplicados, profundidad JSON, semántica, frontera `ValidDocument` |
| `src/hashing.rs` | Dominios versionados para payload, evidencia, prefijo, fuente, configuración e ingestion id |
| `src/store.rs` | Esquema/migraciones SQLite, transacciones, checkpoints, verificación de reanudación, `verify`, `inspect` y apertura de solo lectura |
| `src/reconstruct.rs` | Snapshot de solo lectura, validación ordenada de frames, elegibilidad/niveles de verificación y reconstrucción exacta |
| `src/replay_manifest.rs` | Códec/parser/esquema estricto de manifiesto canónico, `manifest_hash` y `replay_id` |
| `src/replay.rs` | `ReplaySource`, replay con revalidación semántica, comparación streaming y verificación independiente |
| `src/publication.rs` | Temporales exclusivos, publicación no-replace, protocolo manifest-last y limpieza de publicación incompleta |
| `src/cli.rs` | `aegis validate`, `aegis ingest`, `aegis store init|reconstruct|replay|verify-replay|migrate|verify|inspect`; política controlada de stdout/stderr |

## Modelo de integridad de datos y evidencia

- **Los bytes originales mandan:** cada payload se guarda como BLOB exacto con el terminador separado (`LF`, `CRLF` o `NONE`). El JSON nunca se reserializa para almacenar ni hashear.
- **Reconstrucción:** `records` + `empty_lines` + offsets + terminadores reconstruyen el prefijo procesado byte a byte.
- **Hashes:** `payload_hash`, `record_hash`, `prefix_hash`, `full_source_hash`, `config_fingerprint` e `ingestion_id` con dominios separados y versión.
- **Checkpoints atómicos:** cada lote confirma evidencia y checkpoint en una transacción SQLite; `complete` solo se marca tras verificar EOF.
- **Verificación fail-closed:** `store verify` nunca repara ni sobrescribe evidencia. Estados: `intact` (0), `incompatible_version` (12), `corrupt` (13), `metadata_inconsistent` (14), `checkpoint_invalid` (15), `storage_access_error` (3).
- **AUDIT3-008:** corregido para almacenes nuevos/migrados; la reanudación valida hash completo y prefijo; escrituras concurrentes causan fallo explícito, no mezcla silenciosa. Es detección, **no** un snapshot inmutable del SO. BLAKE3 sin clave no prueba autoría (AUDIT3-009).

Contratos: [contrato de integridad](docs/phase3/integrity-contract.md), [esquema de persistencia](docs/phase3/persistence-schema.md), [checkpoints y reanudación](docs/phase3/checkpoint-and-resume.md), [diseño de identidad de fuente](docs/phase3-2/source-identity-design.md).

## Estado actual

| Fase | Estado | Resumen |
|---|---|---|
| 0 | Completada | Investigación, análisis competitivo/originalidad, ADRs, arquitectura, riesgos y roadmap |
| 1 / 1.1 | Completada | Modelo evento/experimento v0.1, JSON Schema, `aegis validate`, hardening de duplicados/profundidad/CLI |
| 2 / 2.1 | Completada | Ingesta JSONL segura y acotada, raíz FIFO-safe, fallback determinista |
| 3 | Completada | Almacén SQLite persistente, contrato BLAKE3, checkpoints, resume, `store verify|inspect` |
| 3.1 | Completada | Hardening de integridad: metadatos, estados/checkpoints, pre-verificación de reanudación, huérfanos, rutas canónicas y esquema |
| 3.2 / 3.2.1 | Completada | Identidad de fuente (`full_source_hash`, `aegis.source.v1`); Fase 3.2.1: verificación de hash completo en EOF para todos los estados, detección de huérfanos en todas las tablas, `store migrate` explícito y modelo de confianza documentado |
| 4 | Completada | Reconstrucción exacta de bytes, replay determinista exacto con validación semántica, manifiestos canónicos, publicación manifest-last, verificación independiente (`verify-replay`) y hardening Fase 4.1 |
| 5 | Completada / cerrada (Fases 5.1–5.7 implementadas, endurecidas, auditadas, benchmarkeadas y documentadas); implementación de Fase 6 no iniciada | Contrato/validador `aegis.experiment/v0.2`, `aegis experiment validate`, las nueve operaciones, `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>`, manifiesto canónico `aegis.experiment.manifest.v1`/hash/run ID, temporales 0600, publicación manifest-last/salida 31, `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]`, `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` observacional con compuerta de integridad, diffs streaming bytes/framing/registros/RFC6901, emparejamiento por procedencia, informes acotados y atribución conservadora, hardening, pruebas de propiedades, remediación de auditoría estática independiente, benchmarks de release reproducibles y cierre (sin detección/diagnóstico) |
| 6+ | No iniciada | Diagnóstico, interoperabilidad Sigma, colector Linux y calidad/release |

**Tests:** 457 en verde en local (`cargo test --locked`). Hay pruebas deterministas de propiedades/adversariales, la suite adversarial de captura/correspondencia/contrato/comparación Fase 6.1 y la suite de grafos/correspondencia/diagnóstico/restauración/límites Fase 6.2; benchmarks locales de release en [docs/phase5/benchmark-results.json](docs/phase5/benchmark-results.json), [docs/phase6/benchmark-results.json](docs/phase6/benchmark-results.json) y [docs/phase6/pipeline-benchmark-results.json](docs/phase6/pipeline-benchmark-results.json); no se afirma fuzzing externo, verificación formal, porcentaje de cobertura ni certificación de estrés de producción.

## Tecnologías

Rust 1.91.1, edition 2024, MSRV 1.91, síncrono, `#![forbid(unsafe_code)]`. Dependencias directas: `clap` 4.6 (derive), `serde` 1.0, `serde_json` 1.0, `jsonschema` 0.66 (Draft 2020-12, features por defecto desactivadas), `rusqlite` 0.44 (`bundled`, sin features por defecto), `blake3` 1.8, `rustix` 1.1 (`fs`), `thiserror` 2.0; dev: `assert_cmd`, `predicates`, `tempfile`. `Cargo.lock` fija 120 paquetes; 84 paquetes únicos en el árbol normal Linux. `cargo-audit`, `cargo-deny`, `gitleaks` y `trivy` no están instalados en el entorno local y no se ejecutaron.

## Instalación y requisitos

Linux (x86_64 probado), Rust 1.91.1 o stable compatible con edition 2024, `git` para clonar. Sin Docker, servidor de BD, cuenta cloud ni root para validar/ingerir.

```console
git clone https://github.com/Ghostalex07/AEGISRANGE.git
cd AEGISRANGE
rustc --version
cargo --version
```

## Compilación

```console
cargo build --release --locked
./target/release/aegis --help
```

Binario: `target/release/aegis`. `Cargo.lock` está versionado y los comandos de validación usan `--locked`.

## Ejemplos de uso

```console
cargo run --locked -- validate fixtures/valid/event-minimal.json
cargo run --locked -- ingest --root fixtures/ingest sample.jsonl
cargo run --locked -- store init /tmp/aegis.db
cargo run --locked -- ingest --root fixtures/ingest --store /tmp/aegis.db --format json sample.jsonl
cargo run --locked -- store verify /tmp/aegis.db --format json
cargo run --locked -- store inspect /tmp/aegis.db --format json

# Fase 4: reconstruir/reproducir desde la evidencia (snapshot SQLite de solo lectura)
# Usar el ingestion_id (ing_...) devuelto por ingest
cargo run --locked -- store reconstruct /tmp/aegis.db <INGESTION_ID>
cargo run --locked -- store replay /tmp/aegis.db <INGESTION_ID> --output /tmp/replayed.jsonl --manifest /tmp/replay-manifest.json
cargo run --locked -- store verify-replay /tmp/aegis.db /tmp/replay-manifest.json --output /tmp/replayed.jsonl --format json

# Fase 5.1: validar una definición de experimento sin ejecutarla (sin acceso al almacén)
cargo run --locked -- experiment validate <EXPERIMENT.json> --format json

# Fase 5.4: ejecutar un experimento sobre evidencia de solo lectura y publicar salida + manifiesto
cargo run --locked -- experiment run <EXPERIMENT.json> --store /tmp/aegis.db --output /tmp/derived.jsonl --manifest /tmp/experiment-manifest.json --format json

# Fase 5.5: verificar independientemente manifiesto + output real (añadir --store para procedencia/reejecución)
cargo run --locked -- experiment verify /tmp/experiment-manifest.json --output /tmp/derived.jsonl --store /tmp/aegis.db --format json

# Fase 5.6: comparar evidencia original verificada con la salida derivada recalculada (solo lectura; diferencias salen 0)
cargo run --locked -- experiment compare /tmp/aegis.db /tmp/experiment-manifest.json --format json

# Fase 5.7: benchmarks de release reproducibles (manual; requiere /usr/bin/time)
cargo build --release --locked --example bench_phase5_engine
python3 scripts/benchmark_phase5.py --output docs/phase5/benchmark-results.json

# Fase 6.1: validación/comparación de capturas de dos etapas (solo lectura, local)
cargo run --locked -- capture validate /tmp/capture-bundle.json --format json
cargo run --locked -- capture compare /tmp/capture-bundle.json --format text

# Fase 6.2: diagnóstico lineal de 3-16 etapas (solo lectura, local)
cargo run --locked -- capture validate /tmp/pipeline-bundle.json --format json
cargo run --locked -- capture diagnose /tmp/pipeline-bundle.json --format text

# Fase 6.1/6.2: benchmarks de captura reproducibles (manual; requiere /usr/bin/time)
cargo build --release --locked --example capture_bundle_seal
cargo build --release --locked --example capture_pipeline_bundle_seal
python3 scripts/benchmark_phase6.py --output docs/phase6/benchmark-results.json
python3 scripts/benchmark_phase6_pipeline.py --output docs/phase6/pipeline-benchmark-results.json

# Los almacenes legacy requieren migración explícita; verify/inspect nunca migran solos:
cargo run --locked -- store verify /tmp/legacy-aegis.db --format json
# salida 21: {"status":"migration_required",...,"issues":[{"code":"STORE_MIGRATION_REQUIRED",...}]}
cargo run --locked -- store migrate /tmp/legacy-aegis.db
# OK store migrated aegis.store/v1
cargo run --locked -- store verify /tmp/legacy-aegis.db --format json
```

### Códigos de salida

| Código | Significado |
|---:|---|
| 0 | Éxito / `intact` |
| 2 | Error de uso CLI |
| 3 | Error de E/S o ruta (`OPEN_IO_ERROR`, `SYMLINK_REJECTED`, `STORE_DATASET_CONFLICT`, …) |
| 4 | Límite de tamaño/registros o configuración de almacén inválida |
| 5–8 | Validación: sintaxis, versión no soportada, schema, semántica |
| 9 | Clave JSON duplicada |
| 10 | Límite de recursos/profundidad JSON |
| 11 | Problema de interpretación de registro (UTF-8/JSON/schema) |
| 12 | Versión de esquema/contrato del almacén incompatible |
| 13 | Evidencia o base SQLite corrupta |
| 14 | Inconsistencia de metadatos/estado/huérfanos |
| 15 | Checkpoint inválido |
| 16 | Fuente cambiada o no disponible al reanudar |
| 17 | Configuración de ingestión distinta |
| 18 | Ingestión ya completada |
| 19 | Ingestión fallida previa no reanudable |
| 20 | Error de escritura del almacén |
| 21 | Migración de almacén legacy requerida (`store verify`/`inspect`/`init` no migran solos; ejecutar `store migrate`) |
| 22 | Ingestion ID no encontrado |
| 23 | Ingestión no completa/elegible (parcial, fallida o legacy parcial) |
| 24 | Manifiesto de replay inválido (sintaxis, esquema, contratos o valores prohibidos) |
| 25 | Verificación de replay fallida (hash/id/campo/nivel/output no coinciden) |
| 26 | Publicación de replay incompleta (fallo manifest-last tras publicar output o fallo stdout+manifest; limpieza/estado informados) |
| 27 | Definición de experimento inválida (`experiment validate`/`run`; esquema/contratos/campos/pointers/IDs/límites) |
| 28 | Transformación fallida (target/tipo/orden/timestamp/JSON/profundidad/límite de salida o framing; sin publicar objetivos) |
| 29 | Manifiesto de experimento inválido (sintaxis/esquema/contratos/definición embebida/campos/límites canónicos; verify) |
| 30 | Verificación de experimento fallida (identidad/hash/paso/procedencia/output no coinciden; verify) |
| 31 | Publicación de experimento incompleta (fallo manifest-last tras publicar output; limpieza/estado informados) |

## Flujos CLI

```console
# Validar fixtures
cargo run --locked -- validate fixtures/valid/experiment-minimal.json
# Evidencia persistente
aegis store init ./lab.db
aegis ingest --root ./datasets --store ./lab.db --format json sample.jsonl
aegis store verify ./lab.db --format json
aegis store inspect ./lab.db --format json
```

Una ingestión parcial queda `in_progress` solo si la fuente no cambió y es verificable. Repetir el mismo comando con la misma ruta y límites reanuda tras validar evidencia y `full_source_hash`; cambios de prefijo/sufijo/tamaño/configuración devuelven error no-cero y nunca completan silenciosamente.

### Migración explícita de almacenes legacy

Un almacén legacy es el creado antes de las tablas de identidad de fuente (`source_identities`, `legacy_source_ingestions`). `store verify`, `store inspect` y `store init` nunca migran implícitamente: devuelven `migration_required` / `STORE_MIGRATION_REQUIRED` con **código de salida 21** y no escriben nada, incluso en ficheros de solo lectura. La migración es explícita, aditiva, transaccional e idempotente; las ingestas legacy `in_progress` siguen sin ser reanudables y la evidencia existente se conserva:

```console
# verify/inspect sobre almacén legacy indican migración requerida (sin escrituras)
aegis store verify ./legacy.db --format json
# salida 21; estado JSON "migration_required", issue STORE_MIGRATION_REQUIRED

# Migración explícita (requiere escritura; solo lectura falla con error de escritura 20)
aegis store migrate ./legacy.db
# OK store migrated aegis.store/v1

# Verificación e inspección normales tras migrar
aegis store verify ./legacy.db --format json
aegis store inspect ./legacy.db --format json
```

### Reconstruir, reproducir y verificar evidencia Fase 4

`store reconstruct` recupera los bytes originales exactos sin parsear JSON. `store replay` revalida semánticamente cada registro mediante `interpret_payload` y emite los mismos bytes exactos; con `--manifest` escribe un manifiesto canónico de procedencia. Los destinos deben ser ficheros nuevos; la publicación combinada usa el manifiesto como marcador de commit final (no es atomicidad de dos ficheros). `store verify-replay` recalcula todo desde el almacén y puede comparar un fichero de salida byte a byte, reportando el primer offset distinto (base 0).

```console
# Reconstrucción exacta a stdout o fichero nuevo
aegis store reconstruct ./lab.db <INGESTION_ID> --output ./reconstructed.jsonl
# Replay exacto con manifiesto canónico como marcador de commit
aegis store replay ./lab.db <INGESTION_ID> --output ./replayed.jsonl --manifest ./replay.json
# Verificación independiente (informe texto o JSON; nunca muta entradas)
aegis store verify-replay ./lab.db ./replay.json --output ./replayed.jsonl --format json
```

Tras cachear dependencias puede usarse `--offline`.

## Tests

```console
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked
```

Grupos (457 en total): unitarios lib (102), CLI experiment (9), CLI experiment compare (4), CLI experiment run (3), CLI experiment verify (3), CLI capture (4), CLI capture pipeline (2), CLI detection (1), CLI ingest (11), CLI reconstruct (6), CLI replay (9), CLI store (10), CLI validate (20), CLI verify-replay (9), capture API (24), capture pipeline API (11), detection API (11), experiment compare API (24), experiment contract (15), experiment manifest (2), experiment run API (4), experiment verify API (11), hashing API (8), ingest API (22), endurecimiento Fase 4 (4), integridad Fase 4.1 (4), endurecimiento Fase 4.1 (3), reconstruct API (4), replay API (5), replay manifest (10), store API (23), transform API (10), transform operations (18), validation API (32), Phase 5 hardening (8), phase6_4 isolation (11). Los tests crean bases/datasets temporales fuera del repositorio. El entorno y resultados de benchmarks de Fases 4, 5 y 6 están en [docs/phase4/p4-8-report.md](docs/phase4/p4-8-report.md), `scripts/benchmark_phase4.py`/[docs/phase4/benchmark-results.json](docs/phase4/benchmark-results.json), `scripts/benchmark_phase5.py`/[docs/phase5/benchmark-results.json](docs/phase5/benchmark-results.json) `scripts/benchmark_phase6.py`/[docs/phase6/benchmark-results.json](docs/phase6/benchmark-results.json) y `scripts/benchmark_phase6_pipeline.py`/[docs/phase6/pipeline-benchmark-results.json](docs/phase6/pipeline-benchmark-results.json) `scripts/benchmark_phase6_3.py`/[docs/phase6/detection-benchmark-results.json](docs/phase6/detection-benchmark-results.json) y `scripts/benchmark_phase6_4.py`/[docs/phase6/isolation-benchmark-results.json](docs/phase6/isolation-benchmark-results.json) (ver [P4.1.3](docs/phase4/p4-1-3-report.md), [phase5-7-report.md](docs/phase5/phase5-7-report.md), [phase6-1-report.md](docs/phase6/phase6-1-report.md), [phase6-2-report.md](docs/phase6/phase6-2-report.md) y [phase6-6-report.md](docs/phase6/phase6-6-report.md)).

## Índice de documentación

Índice central en inglés: [docs/README.md](docs/README.md). Accesos principales:

- **Arquitectura:** [overview](docs/architecture/overview.md), [Phase 3 design](docs/phase3/design.md), [source identity design](docs/phase3-2/source-identity-design.md)
- **Investigación:** [docs/research/](docs/research/), [competitive analysis](docs/research/competitive-analysis.md), [originality analysis](docs/research/originality-analysis.md), [research log](docs/research/research-log.md)
- **ADRs:** [docs/decisions/](docs/decisions/) (ADR-0001…0023), incluidos [ADR-0017](docs/decisions/0017-persistent-evidence-store.md), [ADR-0018](docs/decisions/0018-phase3-1-integrity-hardening.md), [ADR-0019](docs/decisions/0019-source-identity-and-immutability.md), [ADR-0020](docs/decisions/0020-explicit-legacy-migration-and-verification-hardening.md), [ADR-0021](docs/decisions/0021-reconstruction-and-deterministic-replay.md), [ADR-0022 (aceptado para diseño; validación Fase 5.1 implementada)](docs/decisions/0022-declarative-fault-experiment-contract.md), [ADR-0023 (aceptado en el cierre Fase 5.7)](docs/decisions/0023-experiment-provenance-verification-and-comparison.md)
- **Diseño Fase 5, validación de contrato, motor, operaciones, run/publicación y verificación:** [informe de diseño Fase 5.0](docs/phase5/report.md), [informe de implementación Fase 5.1](docs/phase5/phase5-1-report.md), [informe de implementación Fase 5.2](docs/phase5/phase5-2-report.md), [informe de implementación Fase 5.3](docs/phase5/phase5-3-report.md), [informe de implementación Fase 5.4](docs/phase5/phase5-4-report.md), [informe de implementación Fase 5.5](docs/phase5/phase5-5-report.md), [investigación](docs/phase5/research.md), [contrato de experimento](docs/phase5/experiment-contract.md), [modelo de transformaciones](docs/phase5/transformation-model.md), [procedencia](docs/phase5/provenance-and-integrity.md), [seguridad](docs/phase5/security-review.md), [plan de implementación](docs/phase5/implementation-plan.md)
- **Replay y reconstrucción Fase 4:** [informe](docs/phase4/report.md), [arquitectura](docs/phase4/architecture.md), [contrato de reconstrucción](docs/phase4/reconstruction-contract.md), [contrato de replay](docs/phase4/replay-contract.md), [seguridad](docs/phase4/security-review.md), [matriz de tests](docs/phase4/test-matrix.md), [cierre P4-8 y benchmarks](docs/phase4/p4-8-report.md), [remediación de integridad P4.1.1](docs/phase4/p4-1-1-report.md), [hardening de manifiesto/esquema P4.1.2](docs/phase4/p4-1-2-report.md), [docs y benchmarks reproducibles P4.1.3](docs/phase4/p4-1-3-report.md), [cierre de reauditoría P4.1.4](docs/phase4/p4-1-4-report.md), [auditoría independiente Fase 4](docs/audits/phase4-independent-audit.md), [reauditoría Fase 4.1](docs/audits/phase4-1-independent-reaudit.md), [informes de implementación](docs/phase4/p4-0-report.md)
- **Hardening Fase 3.2.1:** [informe](docs/phase3-2-1/report.md), [verificación](docs/phase3-2-1/verification-hardening.md), [contrato de migración](docs/phase3-2-1/migration-contract.md), [seguridad](docs/phase3-2-1/security-review.md), [matriz de tests](docs/phase3-2-1/test-matrix.md)
- **Ingesta:** [Phase 2 design](docs/phase2/ingestion-design.md), [Phase 2.1](docs/phase2-1/report.md)
- **Persistencia e integridad:** [integrity contract](docs/phase3/integrity-contract.md), [persistence schema](docs/phase3/persistence-schema.md), [checkpoint and resume](docs/phase3/checkpoint-and-resume.md), [Phase 3 report](docs/phase3/report.md), [Phase 3.1 report](docs/phase3-1/report.md)
- **Seguridad:** [Fase 4](docs/phase4/security-review.md), [Fase 3](docs/phase3/security-review.md), [Fase 3.1](docs/phase3-1/report.md), [Fase 3.2](docs/phase3-2/security-review.md), [Fase 3.2.1](docs/phase3-2-1/security-review.md), [Fase 2](docs/phase2/security-review.md)
- **Auditorías:** [Fase 1](docs/audits/PHASE1-TECHNICAL-AUDIT.md), [Fase 3 y resoluciones](docs/audits/PHASE3-INDEPENDENT-AUDIT.md), [Fase 3.2 y remediación Fase 3.2.1](docs/audits/PHASE32-INDEPENDENT-AUDIT.md), [Fase 4](docs/audits/phase4-independent-audit.md), [reauditoría Fase 4.1](docs/audits/phase4-1-independent-reaudit.md)
- **Tests:** [Fase 4 test matrix](docs/phase4/test-matrix.md), [Fase 4 benchmarks y hardening](docs/phase4/p4-8-report.md), [resultados reproducibles P4.1.3](docs/phase4/p4-1-3-report.md), [Fase 3.2.1 test matrix](docs/phase3-2-1/test-matrix.md), [Fase 3.2 test matrix](docs/phase3-2/test-matrix.md), [Fase 3](docs/phase3/test-matrix.md), [Fase 2.1](docs/phase2-1/test-matrix.md), [testing strategy](docs/architecture/testing-strategy.md)
- **Roadmap/riesgos:** [roadmap](docs/architecture/roadmap.md), [risks](docs/architecture/risks.md)

La documentación histórica de Fases 0–3.1 está mayoritariamente en español y se conserva para trazabilidad; la documentación nueva está en inglés. El [informe Fase 3.2.1](docs/phase3-2-1/report.md) resume el estado actual en inglés; el [informe Fase 3.2](docs/phase3-2/report.md) es histórico de la Fase 3.2.

## Roadmap

| Fase | Foco | Estado |
|---|---|---|
| 0 | Investigación, originalidad, arquitectura, ADRs | Hecha |
| 1 / 1.1 | Modelo evento/experimento, CLI de validación, hardening | Hecha |
| 2 / 2.1 | Ingesta JSONL segura y hardening | Hecha |
| 3 / 3.1 / 3.2 / 3.2.1 | Evidencia persistente, hashing, checkpoints, hardening, identidad de fuente, migración explícita | Hecha |
| 4 | Reconstrucción/replay determinista exacto, manifiestos canónicos, publicación y verify-replay | Hecha |
| 5 | Inyección controlada de fallos | Completada / cerrada (Fases 5.1–5.7 implementadas, endurecidas, auditadas, benchmarkeadas y documentadas); implementación Fase 6 iniciada en Fases 6.1–6.2 |
| 6 | Diagnóstico basado en reglas y evidencia | Investigación 6.0, comparación 6.1 y diagnóstico lineal 6.2 de 3–16 etapas implementados (`aegis capture validate|compare|diagnose`, ADR-0024/0025); [informe Fase 6.2](docs/phase6/phase6-2-report.md); impacto de detección local Zircolite 6.3 implementado (CONDITIONAL GO, ADR-0026); aislamiento opcional Bubblewrap/prlimit 6.4 implementado para el backend local (ADR-0027, [informe](docs/phase6/phase6-6-report.md)); Sigma nativo no iniciado |
| 7 | Interoperabilidad Sigma (diferida) | No iniciada |
| 8 | Colector Linux / auditd / eBPF (avanzado, diferido) | No iniciada |
| 9 | Calidad, release y endurecimiento CI | No iniciada |

No existe todavía release, servicio alojado ni dashboard.

## Seguridad y limitaciones

- **No es un sistema de autenticación:** BLAKE3 sin clave detecta corrupción/inconsistencia, no autoría. Un atacante con escritura en SQLite puede reescribir evidencia y hashes coherentemente (AUDIT3-009); MAC/firma/anclaje externo es trabajo futuro.
- **Límites de verificación Fase 4:** reconstrucción/replay/verify-replay abren SQLite en solo lectura y nunca reparan evidencia ni confían solo en columnas hash o valores del manifiesto. Aplican validación compartida de esquema/DDL, filas huérfanas (las cinco tablas hijas) y metadatos de la ingestión seleccionada antes de emitir; la entrada del manifiesto está acotada a 64 KiB y se exige fichero regular. La evidencia legacy completa permanece `legacy_migrated_internal_only` con `source_contract`/`full_source_hash` nulos y nunca se promociona; BLAKE3 sin clave sigue sin aportar autenticidad frente a un escritor que reescriba toda la evidencia y los hashes (AUDIT3-009).
- **La publicación no es atomicidad de dos ficheros:** `--output` + `--manifest` usa el manifiesto como marcador de commit final. Si falla la publicación del manifiesto tras publicar el output, se intenta limpiar el output recién publicado y la salida 26 `REPLAY_PUBLICATION_INCOMPLETE` informa de la limitación; una caída entre renombrados puede dejar output sin manifiesto (no confirmado) y temporales residuales. `stdout` no se puede revertir; con `--manifest`, un fallo/pipe roto en stdout no publica manifiesto (salida 26 para pipe roto, 3 para E/S no-pipe). Los objetivos de publicación (`--output`/`--manifest`) existentes y symlinks nunca se sobrescriben ni se siguen; las entradas de solo lectura (`verify-replay` manifiesto/output y rutas SQLite) pueden seguir symlinks, exigen ficheros regulares cuando corresponde y nunca se mutan. `verify-replay` asume directorios padre confiables del operador y solo detecta modificaciones posteriores del output cuando se invoca con `--output`.
- **Identidad de fuente es detección, no snapshot:** el hash completo y los metadatos impiden completar silenciosamente con contenido cambiado, pero no hay snapshot/lease del SO; escrituras concurrentes pueden causar fallo explícito (`RESUME_SOURCE_CHANGED`, 16). Ingestas legacy v1 `in_progress` sin identidad de fuente no se reanudan (`SOURCE_IDENTITY_UNAVAILABLE`, 16). Los almacenes legacy solo se migran con `store migrate` explícito; `verify`/`inspect` devuelven `STORE_MIGRATION_REQUIRED` (21) sin escribir (incluidos ficheros de solo lectura). Los marcadores legacy son metadatos de compatibilidad sin autenticación, no un ancla de confianza frente a un escritor de la base de datos (AUDIT3-009).
- **Modelo de confianza:** `--root` y `--store` son rutas explícitas confiables del operador; el contenido del dataset y la ruta relativa son no confiables y están acotados. Hardlinks/montajes dentro de la raíz siguen siendo límites del modelo.
- **Sin confidencialidad en reposo:** SQLite/WAL están en claro; usar permisos del SO/cifrado de disco si se necesita.
- **Límites de validación de definiciones Fase 5.1:** `aegis experiment validate` solo lee un fichero de definición regular y acotado (límite 65.536 bytes, profundidad 127), rechaza campos duplicados/desconocidos y números no soportados, y nunca abre SQLite ni ejecuta transformaciones. Los enteros exactos no pasan por `f64`; los no enteros usan semántica binaria IEEE-754 finita (no precisión decimal arbitraria), rechazando desbordamientos/subdesbordamientos. Los hashes/IDs de definición usan dominios BLAKE3 versionados sin clave y no son firmas.
- **Límites de transformación Fase 5.2/5.3:** `src/transform.rs` conserva bytes/terminadores exactos sin normalizar, escribe salida derivada de forma incremental con límites precomprobados (cargas/registros/bytes con adición comprobada, terminadores incluidos en bytes), marca el writer como fallido tras errores de escritura/límite, usa ranking determinista BLAKE3 para selección y ficheros spool exclusivos (0600 en Unix) en un directorio confiable indicado por el llamador con limpieza best-effort (posible residuo en claro tras caída; sin garantía de borrado seguro). La Fase 5.3 implementa las nueve operaciones v1 (add/remove/rename/replace de campos, truncado UTF-8 por límite de bytes, desplazamiento temporal RFC 3339 entero, drop/duplicate/reorder). Los hashes de selector/stream son identidades de consistencia sin clave, no firmas.
- **Límites run/publicación Fase 5.4:** `aegis experiment run <EXPERIMENT> --store <STORE> --output <OUTPUT> --manifest <MANIFEST>` abre SQLite en solo lectura y verifica elegibilidad de evidencia antes de emitir; nunca modifica evidencia ni lee la ruta del dataset original. Los objetivos deben ser rutas nuevas distintas (sin symlinks/objetivos existentes/alias con store o definición); los temporales son ficheros ocultos exclusivos `0600` sincronizados antes de publicar output y luego manifest sin reemplazo; un fallo de manifiesto tras publicar output intenta limpiar solo el output recién publicado y devuelve salida 31 informando explícitamente del output no comprometido si la limpieza falla. Sin atomicidad de dos ficheros, sin sobrescribir/borrar ficheros ajenos y con residuo potencial en claro tras caída; los manifiestos no son firmas.
- **Límites de verificación Fase 5.5:** `aegis experiment verify <MANIFEST> --output <OUTPUT> [--store <STORE>]` es de solo lectura sobre manifiesto/output/store y nunca repara ni muta artefactos. Un manifiesto inválido/acotado/duplicado/profundo/desconocido/incompatible moderno-legacy falla con salida 29; un manifiesto válido con identidad/hash/paso/procedencia/output incoherente falla con 30; conflictos/accesos salen con 3 y errores de evidencia propagan 12/13/14/15/21/22/23. Sin `--store`, el alcance es `self_contained`: se comprueban internamente selectores/contadores afectados/cardinalidad, pero no se demuestran procedencia de fuente original, recuentos/hash de entrada ni reejecución; con `--store`, verifica elegibilidad/vínculo SQLite en solo lectura y reejecuta deterministamente con las primitivas compartidas de Fase 5.3 en un pipeline aislado no publicador (directorio privado 0700 por ejecución en tmp del sistema con ficheros spool 0600 exclusivos, limpieza best-effort; posible residuo en claro/confianza TMPDIR) comparando bytes exactos y resúmenes de pasos. BLAKE3 sin clave aporta integridad/consistencia, no autenticidad; TOCTOU de directorios padre confiables quedan fuera.
- **Límites de comparación Fase 5.6:** `aegis experiment compare <STORE> <MANIFEST> [--format text|json]` es de solo lectura/observacional: sin argumento de salida externa, sin mutar store/manifiesto/output ni leer el dataset original. Reutiliza el verificador Fase 5.5 como compuerta de integridad sobre una salida derivada recalculada en directorio temporal privado `0700` con ficheros `0600` exclusivos (posible residuo en claro; confianza TMPDIR). Manifiesto inválido sale 29; fallo de verificación/compuerta sale 30 con informe `status:"failed"`/`verified:false` sin métricas de comparación; errores heredados de evidencia conservan 12/13/14/15/21/22/23; conflictos de ruta salen 3; las diferencias salen 0 con `status:"compared"`. La comparación streaming usa offsets 0-based y clasifica payload/terminator/framing/position/truncation/extension; los registros se emparejan solo por `(source_record_index, copy_ordinal)`, nunca por contenido JSON; los diffs de campos usan RFC 6901 determinista y solo resúmenes de tipo/longitud/forma (sin valores sensibles) con topes de 100 detalles de registro y 100 de campo. La atribución distingue primera divergencia observada, primera transformación responsable única/probada y última transformación que afectó, o `unknown`; en detalles de campo la última transformación se dirige al puntero, mientras que en registro/bytes es de alcance de registro; no se persisten valores intermedios por paso/campo y las copias duplicadas no se comparan campo a campo. La memoria mantiene metadatos O(registros) acotados por límites del experimento más un payload máximo y buffers fijos; BLAKE3 sin clave, legacy solo interno sin promoción y reejecución con primitivas compartidas siguen siendo límites aceptados. El hardening/cierre Fase 5.7 rechaza rutas de store/definición no regulares/FIFO/dispositivo antes de bloquear, aplica topes de tamaño de definición canónica, rechaza payloads CR/LF brutos en writer/spool, escapa diagnósticos de puntero/control, valida invariantes semánticos del manifiesto antes de publicar y usa nombres temporales/spool aleatorizados; **la Fase 5 está cerrada (ADR-0023 aceptado)**.
- **Sin red ni ejecución de comandos:** validación, ingesta, reconstrucción, replay y verificación no ejecutan contenido ni reglas de detección; `--store` no puede resolver al mismo fichero que el dataset (`STORE_DATASET_CONFLICT`, 3).
- **Sin afirmación de producción:** proyecto de laboratorio; existen pruebas deterministas de propiedades/adversariales y benchmarks locales de release (ver [phase5-7-report.md](docs/phase5/phase5-7-report.md) y [docs/phase5/benchmark-results.json](docs/phase5/benchmark-results.json)), pero no se ha completado una campaña externa de fuzzing, verificación formal, certificación de estrés de producción, certificación de seguridad externa ni escaneo de vulnerabilidades de dependencias. La auditoría estática independiente se realizó con shell denegado y las compuertas de ejecución fueran repetidas por el operador. Las herramientas de seguridad no estaban disponibles localmente.

Reporta problemas de seguridad en privado mediante [GitHub Security Advisories](https://github.com/Ghostalex07/AEGISRANGE/security/advisories/new) — ver [SECURITY.md](SECURITY.md).

## Contribución

Lee [CONTRIBUTING.md](CONTRIBUTING.md) y [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) antes de abrir un pull request. Mantén los cambios pequeños, probados y coherentes con las restricciones: Rust síncrono, sin `unsafe`, sin dependencias innecesarias, conservación exacta de bytes, tests deterministas y ningún éxito silencioso ante evidencia corrupta.

## Licencia

Licencia **MIT OR Apache-2.0** a elección (ver [LICENSE-MIT](LICENSE-MIT) y [LICENSE-APACHE](LICENSE-APACHE)). Reglas de terceros (por ejemplo reglas Sigma en fases futuras) conservan su licencia y atribución; el repositorio no copia código de proyectos con licencias incompatibles.

## Autoría y atribución

AEGISRANGE está mantenido por **Ghostalex07** y colaboradores. Las referencias de investigación y prior art se atribuyen en [docs/research/github-references.md](docs/research/github-references.md) y [docs/research/competitive-analysis.md](docs/research/competitive-analysis.md).
