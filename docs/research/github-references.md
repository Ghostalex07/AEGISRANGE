# Referencias GitHub estudiadas

Fecha de consulta: **2026-12-14**. Fuentes: GitHub REST API, README, `Cargo.toml`, documentación oficial, crates.io y, cuando se indica, issues concretos. Las estrellas y fechas son una foto del día; no son un ranking.

## Cómo leer este documento

- **Profundidad A:** metadatos + README + manifiesto/estructura + archivos concretos; no es una auditoría completa.
- **Profundidad B:** metadatos + README/documentación + issues seleccionados.
- **Profundidad C:** metadatos + README; suficiente para posicionamiento, no para reutilizar código.

No se afirma haber leído código que no se consultó. Ningún proyecto se copió. Las licencias se verificaron en el manifiesto o en el fichero de licencia cuando fue posible; las discrepancias se señalan.

---

## 1. Rust y sistemas

| Proyecto | URL | Licencia | Stars | Última actividad | Profundidad |
|---|---|---|---:|---|---|
| aya | https://github.com/aya-rs/aya | MIT OR Apache-2.0 | 4 959 | push 2026-12-14 | A |
| tokio | https://github.com/tokio-rs/tokio | MIT | 34 053 | push 2026-12-13 | A |
| serde | https://github.com/serde-rs/serde | MIT OR Apache-2.0 | 11 191 | push 2026-12-08 | A |
| BLAKE3 | https://github.com/BLAKE3-team/BLAKE3 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | 6 576 | push 2026-12-01 | A |
| sqlx | https://github.com/launchbadge/sqlx | MIT OR Apache-2.0 | 17 942 | push 2026-12-13 | A |
| rusqlite | https://github.com/rusqlite/rusqlite | MIT | 4 683 | push 2026-12-13 | A |
| clap | https://github.com/clap-rs/clap | MIT OR Apache-2.0 | 17 073 | push 2026-12-01 | A |
| proptest | https://github.com/proptest-rs/proptest | MIT OR Apache-2.0 | 2 329 | push 2026-10-10 | A |
| criterion.rs | https://github.com/criterion-rs/criterion.rs | Apache-2.0 OR MIT | 515 | push 2026-12-07 | A |

### aya

- **Propósito:** eBPF en Rust puro, sin libbpf/bcc; workspace con crates de usuario y de kernel (`aya-ebpf`).
- **Aprendizaje:** separación estricta user-space/kernel-space, build con `xtask`, parseo ELF con `object`, soporte BTF/CO-RE.
- **Limitación:** Linux-only, MSRV 1.98.0 (incompatible con el host 1.91.1), 214 issues abiertos; requiere privilegios para cargar programas.
- **Uso en AEGISRANGE:** **ninguno en Fase 1**. Se reevalúa en Fase 8 si se añade captura eBPF y el toolchain lo permite.

### tokio

- **Propósito:** runtime async, scheduler, I/O, timers, canales.
- **Aprendizaje:** features granulares, `test-util`, loom/Miri en CI, separación de drivers.
- **Limitación:** 478 issues; complejidad innecesaria para una CLI local.
- **Uso:** **no** en Fase 1–6; posible crate de borde si aparece una API/collector.

### serde

- **Propósito:** serialización/deserialización; separación `serde`, `serde_core`, `serde_derive`.
- **Aprendizaje:** trait core mínimo, derive separado, compatibilidad SemVer 1.x, `no_std`.
- **Uso:** sí, con `serde_json`; `deny_unknown_fields` en manifiestos, tolerancia en `raw`.

### BLAKE3

- **Propósito:** hash criptográfico rápido con implementación Rust/C/asm y dispatch SIMD.
- **Aprendizaje:** implementación de referencia para verificación cruzada, features explícitas, `traits-preview` inestable.
- **Limitación:** no declara MSRV; el `unsafe` está en SIMD/FFI, no en la API de alto nivel (parcial).
- **Uso:** sí, para hashes de contenido; **no** para firma/autenticación.

### sqlx

- **Propósito:** toolkit SQL async con queries verificadas en compilación y migraciones.
- **Aprendizaje:** modo offline, macros, `sqlx-test`, `#![forbid(unsafe_code)]` en core.
- **Limitación:** MSRV 1.94.0 (> host), 813 issues, SQLite sigue siendo FFI; pensado para Postgres/MySQL.
- **Uso:** **no** en Fase 1; se reevalúa solo si hay requisito async/Postgres.

### rusqlite

- **Propósito:** bindings síncronos y ergonómicos a SQLite.
- **Aprendizaje:** feature `bundled`, cache de prepared statements, workspace con `libsqlite3-sys`, matriz de features explícita.
- **Limitación:** API sync; 174 issues; FFI (44 ocurrencias de `unsafe` en `src/lib.rs`, no auditoría).
- **Uso:** **sí**, con `bundled`; decisión en ADR-0002.

### clap

- **Propósito:** parser de argumentos; fachada + builder + derive + lex.
- **Aprendizaje:** snapshot tests de ayuda/errores con `snapbox`, `forbid(unsafe_code)`, features por defecto sensatas.
- **Limitación:** 469 issues; coste de compilación por features.
- **Uso:** sí, `derive`, para la CLI.

### proptest

- **Propósito:** property testing con shrinking por valor; workspace con `proptest-state-machine`.
- **Aprendizaje:** shrinking composicional, state machines, regresión de casos.
- **Limitación:** **mantenimiento pasivo** declarado; MSRV 1.88; 158 issues.
- **Uso:** sí, con propiedades acotadas; plan de sustitución.

### criterion.rs

- **Propósito:** benchmarks estadísticos con intervalos de confianza y comparación contra baseline.
- **Aprendizaje:** `harness = false`, separación del harness, detección de cambios en lugar de promedios.
- **Limitación:** 36 issues; requiere gnuplot para gráficas.
- **Uso:** sí, dev-dependency; no bloquea el build normal.

---

## 2. Ciberseguridad y telemetría

| Proyecto | URL | Licencia | Stars | Última actividad | Profundidad |
|---|---|---|---:|---|---|
| Hayabusa | https://github.com/Yamato-Security/hayabusa | RPL-1.5; reglas DRL-1.1 | 3 565 | push 2026-12-14 | B |
| SigmaHQ/sigma | https://github.com/SigmaHQ/sigma | reglas DRL-1.1; spec pública | 11 710 | push 2026-12-14 | B |
| Wazuh | https://github.com/wazuh/wazuh | GPL-2.0 / AGPL-3.0 | 18 213 | push 2026-12-14 | C |
| Falco | https://github.com/falcosecurity/falco | Apache-2.0 | 9 694 | push 2026-12-14 | C |
| Tracee | https://github.com/aquasecurity/tracee | Apache-2.0 | 4 703 | push 2026-12-01 | C |
| Tetragon | https://github.com/cilium/tetragon | Apache-2.0 | 5 292 | push 2026-12-14 | C |
| Security-Datasets | https://github.com/OTRF/Security-Datasets | **discrepancia MIT/GPL-3.0** | 1 866 | push 2024-03-20 | C |
| Atomic Red Team | https://github.com/redcanaryco/atomic-red-team | MIT | 13 004 | push 2026-12-14 | B |
| Chainsaw | https://github.com/WithSecureLabs/chainsaw | GPL-3.0 | 3 781 | push 2026-12-12 | C |
| evtx | https://github.com/omerbenamram/evtx | Apache-2.0 | 985 | push 2026-12-12 | C |
| rsigma | https://github.com/timescale/rsigma | MIT | 206 | push 2026-12-12 | B |
| Detection-Replay-Lab | https://github.com/carterlasalle/Detection-Replay-Lab | MIT | 1 | creado 2026-07 | B |

### Hayabusa

- **Propósito:** timeline forense y threat hunting sobre EVTX de Windows, con reglas Sigma-like y correlación Sigma v2.
- **Aprendizaje:** UX de timeline/perfiles/pivots, reglas con agregadores propios, salida CSV/JSONL para Elastic/Timesketch.
- **Limitación:** Windows/EVTX; **RPL-1.5** no es permisiva; no es replay genérico.
- **Uso:** referencia de UX y corpus; **no copiar código**. Las reglas tienen su propia licencia DRL-1.1.

### SigmaHQ/sigma

- **Propósito:** repositorio comunitario de reglas agnósticas de SIEM en YAML (3 163 reglas verificadas).
- **Aprendizaje:** spec v2.1, separación reglas/spec/backends, pipelines, tests de reglas, ecosistema `pySigma`/`sigma-cli`.
- **Limitación:** reglas **DRL-1.1** (atribución también al mostrar matches); el motor canónico es Python; no hay motor Rust oficial.
- **Uso:** formato de interoperabilidad en Fase 7; no parser propio.

### Wazuh

- **Propósito:** agente + manager + indexer XDR/SIEM (FIM, vulnerabilidades, compliance, active response).
- **Aprendizaje:** arquitectura agente/manager, decoders/reglas, modelo de respuesta.
- **Limitación:** GPL/AGPL; stack C++ pesado; no es un laboratorio de integridad.
- **Uso:** fuente de telemetría/ideas; **no copiar**.

### Falco / Tracee / Tetragon

- **Propósito:** runtime security y observabilidad eBPF/K8s.
- **Aprendizaje:** reglas de runtime, enriquecimiento K8s, políticas declarativas (TracingPolicy), eventos de proceso.
- **Limitación:** kernel/K8s, privilegios, motores propios; no verifican pipelines de detección.
- **Uso:** fuentes futuras; no reimplementar hooks.

### Security-Datasets / Atomic Red Team

- **Security-Datasets:** corpus etiquetado para replay; **licencia en conflicto** (API MIT, README GPL-3.0) y proyecto estancado desde 2024. No usar hasta resolver licencia.
- **Atomic Red Team:** tests atómicos MIT, muy activos; generan telemetría etiquetada para validar detecciones. Buen corpus, no runner de AEGISRANGE.

### Chainsaw / evtx

- **Chainsaw:** hunting forense rápido, Sigma, **GPL-3.0**; referencia, no dependencia.
- **evtx:** parser EVTX Apache-2.0 en Rust; candidato real si se añade soporte EVTX, no en Fase 1.

### rsigma

- **Propósito:** toolkit Rust completo: parser Sigma → AST, matcher, correlación, pipelines, ingesta JSON/syslog/CEF/EVTX/OTLP, backtest con JUnit/JSON, linter, LSP.
- **Aprendizaje:** AST tipado, compilación de matchers, correlación en proceso, backtest como producto.
- **Limitación:** `rsigma` 0.31.0 exige rustc 1.97.1; el host tiene 1.91.1. v0.20.0 exige 1.88.0.
- **Uso:** candidato para Fase 7, no ahora; no reinventar Sigma.

### Detection-Replay-Lab

- **Propósito:** workbench offline de replay determinista, reglas Sigma-style, correlación, precision/recall/F1, cobertura ATT&CK, salidas JSON/JUnit/SARIF.
- **Aprendizaje:** orden UTC+ID, reloj opcional, escenarios sintéticos, explicación de fallos.
- **Limitación:** prototipo de 1★ y actividad de días; **no** inyecta fallos ni verifica integridad E2E.
- **Uso:** competidor adyacente y referencia de UX; no dependencia.

---

## 3. Observabilidad, caos y datos

| Proyecto | URL | Licencia | Stars | Última actividad | Profundidad |
|---|---|---|---:|---|---|
| OpenTelemetry Collector | https://github.com/open-telemetry/opentelemetry-collector | Apache-2.0 | 7 874 | push 2026-12-14 | B |
| Chaos Mesh | https://github.com/chaos-mesh/chaos-mesh | Apache-2.0 | 8 018 | push 2026-12-14 | B |
| Netflix Chaos Monkey | https://github.com/Netflix/chaosmonkey | Apache-2.0 | 17 317 | commit 2024-10-03 | C |
| Jepsen | https://github.com/jepsen-io/jepsen | EPL-1.0 | 7 620 | commit 2026-12-10 | B |
| Toxiproxy | https://github.com/Shopify/toxiproxy | MIT | 12 597 | push 2026-11-24 | B |
| Pumba | https://github.com/alexei-led/pumba | Apache-2.0 | 3 191 | commit 2026-11-30 | C |
| Great Expectations | https://github.com/fivetran/great_expectations | Apache-2.0 | 11 989 | push 2026-12-09 | C |
| Soda Core | https://github.com/sodadata/soda-core | **Elastic-2.0** | 2 473 | push 2026-12-14 | C |
| Vector | https://github.com/vectordotdev/vector | MPL-2.0 | 23 168 | push 2026-12-14 | B |
| Fluent Bit | https://github.com/fluent/fluent-bit | Apache-2.0 | 8 241 | push 2026-12-14 | B |
| Logstash | https://github.com/elastic/logstash | Apache-2.0 + Elastic License | 14 988 | push 2026-12-14 | C |

### OpenTelemetry Collector

- **Propósito:** pipeline vendor-neutral receptor→procesador→exportador para métricas, logs y trazas.
- **Aprendizaje:** etapas explícitas, colas/WAL, backpressure, contadores de descarte, separación agente/gateway.
- **Limitación:** no garantiza orden con varios consumidores (#15475); el shutdown no drena la cola persistente (#5902); batching tuvo bugs de pérdida (#16061); no es exactly-once.
- **Uso:** referencia de vocabulario y métricas; **no** runtime en Fase 1.

### Chaos Mesh / Chaos Monkey

- **Chaos Mesh:** catálogo de fallos K8s (Pod, red, DNS, IO, tiempo, kernel), CRDs y DaemonSet privilegiado. Útil como catálogo, incompatible con local-first.
- **Chaos Monkey:** terminación aleatoria de instancias vía Spinnaker; actividad baja; sin semilla ni evidencia. Referencia histórica, no dependencia.
- **Issues de Chaos Mesh:** particiones que dejan pasar conexiones establecidas (#1662) y dirección from/to ambigua (#4477). Lección: un fallo declarado no siempre se comporta como se cree; hay que verificar el efecto.

### Jepsen

- **Propósito:** verificación de sistemas distribuidos con historial de operaciones, nemesis y checker.
- **Aprendizaje:** historia + fallo controlado + invariante + evidencia; separación generador/checker.
- **Limitación:** Clojure/JVM, bases de datos, coste alto.
- **Uso:** modelo conceptual para el diagnóstico y la evidencia; no runtime.

### Toxiproxy / Pumba

- **Toxiproxy:** proxy TCP determinista para latencia, corte, duplicación; MIT; útil si se inyectan fallos de red. No cubre campos/tipos.
- **Pumba:** caos para contenedores (kill, netem, stress); Apache-2.0; requiere Docker/privilegios. Fuera de Fase 1.

### Great Expectations / Soda Core

- **GX:** expectativas declarativas sobre datos; Apache-2.0; inspiración para invariantes, pero Python/pesado.
- **Soda:** contratos YAML y checks SQL; **Elastic-2.0**, no OSI; no usar como dependencia. Solo referencia de UX.

### Vector / Fluent Bit / Logstash

- **Vector:** pipeline Rust con acks end-to-end, buffers en disco, fuentes/transformaciones/sinks; MPL-2.0. Referencia arquitectónica, no incrustar.
- **Fluent Bit:** buffering memoria/filesystem, descarte explícito, backpressure; Apache-2.0.
- **Logstash:** JVM, persistent queues, at-least-once, sin orden; licencia mixta. No usar.
- **Lección común:** los buffers son reintento hacia delante, **no replay histórico**; la pérdida/duplicado aparece en bordes (overflow, shutdown, rotación).

---

## 4. Issues reales consultados

| Proyecto | Issue | Lección |
|---|---|---|
| OTel Collector | [#15475](https://github.com/open-telemetry/opentelemetry-collector/issues/15475) | La cola de envío no garantiza orden con varios consumidores. |
| OTel Collector | [#16061](https://github.com/open-telemetry/opentelemetry-collector/issues/16061) | Batching puede perder/contar mal; la corrección es difícil. |
| OTel Collector | [#5902](https://github.com/open-telemetry/opentelemetry-collector/issues/5902) | Shutdown no drena la cola persistente. |
| OTel Collector | [#16628](https://github.com/open-telemetry/opentelemetry-collector/issues/16628) | `memory_limiter` puede provocar descarte si el error se trata como permanente. |
| Vector | [#23076](https://github.com/vectordotdev/vector/issues/23076) | Pérdida tras rotación de logs. |
| Vector | [#23619](https://github.com/vectordotdev/vector/issues/23619) | Duplicados al truncar/reescribir un fichero sin rotación. |
| Fluent Bit | [#12780](https://github.com/fluent/fluent-bit/issues/12780) | Falsa rotación en macOS produce duplicados. |
| Logstash | [#9022](https://github.com/elastic/logstash/issues/9022) | Salida de archivos fuera de orden. |
| Chaos Mesh | [#1662](https://github.com/chaos-mesh/chaos-mesh/issues/1662) | Una partición no corta conexiones ya establecidas. |
| Chaos Mesh | [#4477](https://github.com/chaos-mesh/chaos-mesh/issues/4477) | La dirección del fallo puede ser ambigua. |
| pySigma | [#393](https://github.com/SigmaHQ/pySigma/issues/393) | No hay soporte oficial de motor Rust; cerrado sin implementación. |

Estos issues no se usaron para exagerar fallos: se citan como evidencia de que pérdida, duplicado y desorden son problemas de primera clase en pipelines maduros.

---

## 5. Qué aprender y qué no copiar

### Patrones que sí se adoptan

- Etapas explícitas y contadores por etapa (OTel).
- Historia de operaciones y checker determinista (Jepsen).
- Fallo controlado con semilla y evidencia antes/después (Chaos Mesh/Jepsen, adaptado a semántica).
- Separación original/derivado y hash de contenido (ideas de integridad, no código).
- Contratos declarativos (GX) sin su runtime.
- CLI con snapshot tests (clap).

### Lo que no se copia

- Código de Hayabusa (RPL), Wazuh (GPL/AGPL), Chainsaw (GPL), Soda (Elastic), Logstash (mixta).
- Reglas Sigma sin atribución DRL-1.1.
- Parser Sigma, EVTX o eBPF propios.
- Promesas de exactly-once u orden global.

## 6. Limitaciones de esta revisión

- No se auditó el código completo de ningún proyecto; se leyó lo indicado.
- No se ejecutaron benchmarks ni tests de terceros.
- No se consultaron CVEs/RUSTSEC; queda para la fase de dependencias.
- Las estrellas/fechas son una foto y no miden calidad.
- Los datos de DetectTrace y Expanso provienen de su documentación/README, no de una ejecución independiente.
