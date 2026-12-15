# Análisis competitivo

Fecha: **2026-12-14**. Alcance: herramientas open-source y proyectos adyacentes consultados. No es un análisis de mercado exhaustivo ni un ranking; las capacidades se basan en README/documentación y, cuando se indica, issues.

## 1. Categorías relevantes

AEGISRANGE no compite frontalmente con un SIEM ni con un motor de detección. Su espacio está en la intersección de cuatro categorías:

1. **Replay/regresión de detección:** evaluar reglas contra datos históricos o sintéticos.
2. **Ingeniería del caos:** inyectar fallos controlados y observar el sistema.
3. **Integridad de datos/telemetría:** detectar pérdida, duplicados, desorden y cambios de esquema.
4. **Diagnóstico de pipelines:** atribuir un fallo a la primera etapa que lo causa.

La mayoría de proyectos cubre bien una o dos; ninguno de los consultados cubre la combinación completa con evidencia local.

## 2. Matriz de capacidades

Leyenda: **Sí** = documentado y central; **Parcial** = existe pero limitado/acoplado; **No** = no documentado; **—** = no aplica.

| Proyecto | Replay determinista | Fallos semánticos | Integridad E2E | Primera etapa | Evidencia | Local-first | Sigma | Licencia |
|---|---|---|---|---|---|---|---|---|
| **AEGISRANGE (objetivo)** | Sí (F3) | Sí (F5) | Sí (F4) | Sí (F6) | Sí | Sí, Rust | Fase 7 | MIT/Apache (propuesta) |
| DetectTrace | Parcial (offline JSON/Elastic) | No | Parcial (schema/campos) | **Sí** | Sí | Parcial (Python; Elastic opcional) | No (DSL propia) | Apache-2.0 |
| Detection-Replay-Lab | **Sí** | No | No | No | Sí (JSON/JUnit/SARIF) | Sí (Python) | Sigma-style | MIT |
| rsigma | **Sí** (backtest) | No | No | No | Sí (JSON/JUnit) | Sí (Rust) | **Sí** | MIT |
| sigma-regression-testing | Parcial (regresión) | No | No | No | Tests | No (Splunk) | Sí | MIT (README) |
| sigma-test | Parcial | No | No | No | Tests | Sí (Go) | Sí | No verificada |
| Expanso audit | No | **Parcial** | Parcial (loss/dup) | No | Auditoría | No (producto) | No | No verificada |
| OTel Collector | No (buffer, no replay) | No | No | No | Métricas | Servicio Go | No | Apache-2.0 |
| Chaos Mesh | No | **Sí** (infra) | No | No | CRD/status | No (K8s) | No | Apache-2.0 |
| Jepsen | Historia, no replay | **Sí** (infra) | No | No | **Sí** (historia) | Parcial (JVM) | No | EPL-1.0 |
| Hayabusa | No | No | No | No | Timeline | Sí (Rust) | Sí | RPL-1.5 |
| Wazuh | No | No | No | No | Alertas | Servicio | No | GPL/AGPL |

> “Fallos semánticos” significa mutar campos, tipos, timestamps, duplicados o pérdida de eventos de telemetría. Chaos Mesh/Jepsen inyectan fallos de infraestructura, no semánticos.

## 3. Competidores cercanos

### 3.1 DetectTrace — el solapamiento más incómodo

- **Qué es:** herramienta Python (Apache-2.0) de detection engineering que modela el pipeline `test behaviour → telemetry → ingestion → normalization/schema → rule evaluation → rule execution → alert generation`.
- **Qué hace bien:** estados `PASS/FAIL/BLOCKED/UNKNOWN/SKIPPED`, **first-failing-stage**, códigos estables (`SCHEMA_DRIFT`, `REQUIRED_FIELD_MISSING`, `INGESTION_FAILURE`, `ALERT_TIMEOUT`), linaje de campos, evidencia y salida JSON/JUnit. Tiene backend Elastic y modo offline JSON/JSONL.
- **Qué no hace (según su documentación):** no inyecta fallos; su caso “roto” es un fixture preparado, no una mutación reproducible. No tiene replay determinista genérico ni un evidence store reconstruible con hashes.
- **Riesgo:** es el competidor que más se acerca al **diagnóstico de primera etapa**. Si añade fault injection, la diferenciación se reduce mucho.
- **Respuesta:** no competir en “decir la primera etapa” como concepto; competir en **cómo se produce el fallo, cómo se conserva el original y cómo se prueba la atribución**.

### 3.2 Detection-Replay-Lab — replay y evaluación

- **Qué es:** workbench Python (MIT, 1★, creado en julio de 2026) para replay offline determinista contra reglas Sigma-style, con correlación, precision/recall/F1, cobertura ATT&CK y salidas JSON/JUnit/SARIF.
- **Qué hace bien:** orden UTC+ID, reloj opcional, escenarios sintéticos, explicación de fallos.
- **Qué no hace:** no inyecta fallos, no verifica pérdida/duplicados/tipos ni localiza la etapa; no es un evidence store de integridad.
- **Riesgo:** bajo a corto plazo por madurez; alto si evoluciona hacia un estándar de replay.

### 3.3 rsigma — motor Sigma en Rust

- **Qué es:** toolkit MIT con parser/eval/correlación/backtest, ingesta JSON/syslog/CEF/EVTX/OTLP, linter y LSP.
- **Qué hace bien:** Sigma real, AST tipado, correlación, backtest con JUnit/JSON.
- **Qué no hace:** no verifica integridad del pipeline ni inyecta fallos semánticos; su foco es la regla y el corpus.
- **Riesgo/uso:** no es competidor directo, es **proveedor potencial** de la Fase 7. Bloqueo actual: MSRV 1.97.1 frente a 1.91.1.

### 3.4 Expanso audit output — inyección y auditoría en streaming

- **Qué es:** documentación de un pipeline de streaming con `failure_injection` por semilla y auditoría de pérdida/duplicados.
- **Qué hace bien:** acerca de la idea de auditar pérdida/duplicados y sembrar fallos.
- **Qué no hace:** es un producto general de streaming, no un laboratorio de detección; no se verificó su código ni su licencia. No se usa como referencia de implementación, solo como señal de que la idea está en el aire.

### 3.5 OTel Collector / Vector / Fluent Bit

- **Qué hacen:** mover telemetría con buffers, reintentos, backpressure y contadores.
- **Qué no hacen:** no ofrecen replay histórico reproducible ni un veredicto de integridad de detección. Sus issues muestran pérdida/duplicados reales (#15475, #16061, #5902, #16628, #23076, #23619).
- **Uso:** vocabulario y lecciones de diseño; no runtime.

### 3.6 Chaos Mesh / Jepsen / Toxiproxy

- **Qué hacen:** inyectar fallos de infraestructura y verificar invariantes (Jepsen) o red (Toxiproxy).
- **Qué no hacen:** no mutan campos/tipos/timestamps de telemetría ni diagnostican una etapa de detección.
- **Uso:** modelo de fallo controlado + historia/checker; no dependencia.

## 4. Hueco y posicionamiento

### Hueco observado

En las fuentes consultadas **no se encontró** una herramienta open-source que combine, en un solo flujo local:

1. replay determinista de telemetría,
2. inyección de fallos semánticos reproducibles,
3. checks de integridad E2E,
4. localización de la primera etapa,
5. evidence store reconstruible.

Es un hueco de **composición y flujo de trabajo**, no de algoritmos nuevos. La categoría está poblada y el hueco es estrecho.

### Posicionamiento propuesto

> **AEGISRANGE es un laboratorio de integridad de telemetría de detección: parte de un evento original, lo hace pasar por un pipeline, introduce un fallo semántico reproducible y demuestra con evidencia en qué etapa se perdió la capacidad de detectar.**

No es:

- “el primer debugger de detección” (DetectTrace ya lo hace en parte);
- “el primer replay de reglas” (DRL/rsigma ya lo hacen);
- “el primer inyector de fallos” (Chaos Mesh/Jepsen existen);
- “un SIEM” ni “un motor Sigma”.

### Diferenciación defendible

1. **Fault-injection-first:** el fallo es una entrada de primera clase, no un fixture roto a mano.
2. **Conservación del original + trazabilidad antes/después:** se puede probar qué cambió y qué no.
3. **Diagnóstico por etapa con estados conservadores:** `BLOCKED`/`UNKNOWN` evitan falsos aprobados.
4. **Local-first en Rust:** un binario, SQLite, sin Elastic/Docker/cloud.
5. **Bundle de evidencia verificable:** reproducible y revisable fuera del host.

## 5. Riesgos competitivos

| Riesgo | Señal | Respuesta |
|---|---|---|
| DetectTrace añade inyección de fallos | Su pipeline ya tiene etapas y códigos; es el siguiente paso natural | Publicar comparación honesta; enfatizar original/derivado, semilla y bundle; considerar integración en vez de competir. |
| DRL madura y añade integridad | Ya tiene replay y evidencia | Moverse rápido en el vertical slice de Fase 5–6; no perder tiempo en dashboard. |
| rsigma baja su MSRV o se adopta masivamente | Ecosistema Sigma en Rust | Integrarlo como motor, no competir en parser. |
| Un proyecto grande (OTel/Wazuh) añade “pipeline testing” | Tienen distribución | Ser el laboratorio especializado y ligero; no intentar sustituirlos. |
| La idea se percibe como “solo tests” | Categoría difusa | Demostrar un caso real de pérdida/duplicado con evidencia, no solo una CLI. |

## 6. Conclusión

La investigación **no permite afirmar originalidad absoluta**. Permite afirmar que, en las fuentes consultadas el 2026-12-14, no se encontró la combinación propuesta. La diferenciación es **media y frágil**: depende de ejecutar bien la inyección semántica, la conservación del original y el diagnóstico conservador. El proyecto debe mantener un alcance estrecho y evitar convertirse en una plataforma genérica.
