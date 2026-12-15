# Análisis de originalidad

Fecha: **2026-12-14**. Este documento evalúa novedad **técnica y de producto**, no patentes ni originalidad legal. No se declara que AEGISRANGE sea única en el mundo: solo se afirma lo que las fuentes consultadas permiten sostener.

## 1. Pregunta

¿Existe una herramienta open-source que, en un flujo local, verifique la integridad de telemetría de seguridad de extremo a extremo, inyecte fallos semánticos reproducibles y localice con evidencia la primera etapa donde se pierde la detección?

## 2. Método y límites

- Búsquedas web y en GitHub sobre telemetry pipeline testing, detection replay, fault injection, data integrity, event replay, detection regression, telemetry integrity.
- Lectura de README/documentación y metadatos de los proyectos de [github-references.md](github-references.md).
- Consulta de issues concretos de OTel, Vector, Fluent Bit, Logstash, Chaos Mesh y pySigma.
- **No** se hizo una revisión sistemática de todo GitHub, ni una búsqueda de patentes, ni una auditoría de código de todos los proyectos.
- La ausencia de un resultado no prueba que no exista; prueba que no se encontró con esas fuentes y ese tiempo.

## 3. Prior art por componente

| Componente | Prior art claro | Nivel de novedad si se usa aislado |
|---|---|---|
| Modelo de evento con original + normalizado | OCSF, ECS, OTel, cualquier pipeline de logs | **Nulo**. Es una buena práctica. |
| Replay determinista | Detection-Replay-Lab, rsigma backtest, Jepsen (historia) | **Bajo**. Existe, aunque con distintos enfoques. |
| Inyección de fallos | Chaos Mesh, Chaos Monkey, Jepsen, Toxiproxy, Pumba | **Bajo** en infraestructura; **medio** en semántica de campos/tipos de telemetría. |
| Checks de integridad | Validación de datos (GX, Soda), tests de pipelines, hash chains | **Bajo/medio**. Pérdida/duplicado se detectan en muchas herramientas; la atribución E2E es menos común. |
| Diagnóstico de primera etapa | **DetectTrace** (muy directo), depuradores de pipelines | **Bajo**. Ya está conceptualizado y productizado en Python. |
| Evidence store reconstruible | Jepsen (historia), bundles de CI, hash chains | **Bajo/medio**. La combinación con fallos y diagnóstico es menos común. |
| Integración Sigma | Sigma, pySigma, rsigma, Hayabusa | **Nulo**. No se debe reinventar. |
| CLI local Rust sin servicios | Hayabusa, rsigma, Chainsaw, evtx | **Bajo**. Hay precedentes. |

## 4. La combinación

La novedad no está en las piezas, sino en el **flujo**:

```text
evento original
  → replay determinista
  → fallo semántico declarado y sembrado
  → checks de integridad por etapa
  → primera etapa fallida con evidencia
  → bundle verificable
```

En las fuentes consultadas **no se encontró** esa combinación completa. Lo más cercano:

- **DetectTrace** tiene el diagnóstico por etapa, pero no la inyección de fallos reproducible ni el store de integridad.
- **Detection-Replay-Lab** tiene replay y evidencia, pero no fallos ni integridad E2E.
- **rsigma** tiene Sigma y backtest, pero no el laboratorio de integridad.
- **Chaos Mesh/Jepsen** tienen fallos e historial, pero no telemetría de detección ni semántica de campos.

## 5. Veredicto

| Dimensión | Evaluación | Comentario |
|---|---|---|
| Novedad conceptual | **Baja** | “Depurar el pipeline de detección” ya existe (DetectTrace). |
| Novedad de combinación | **Media** | La intersección concreta no se encontró, pero es fácil de replicar. |
| Novedad de implementación | **Media-baja** | Rust local-first y evidence store son diferenciadores de ejecución, no de algoritmo. |
| Defendibilidad | **Media, frágil** | Depende de ejecución, evidencia y foco; un competidor puede añadir fault injection. |
| Confianza de la conclusión | **Media-baja** | Búsqueda no exhaustiva; no se auditó todo el código ni el roadmap de DetectTrace. |

## 6. Afirmaciones permitidas y prohibidas

### Permitidas

- “No encontramos una herramienta open-source que combine estas capacidades en las fuentes consultadas el 2026-12-14.”
- “La diferenciación es la composición, la conservación del original y la evidencia reproducible.”
- “DetectTrace y Detection-Replay-Lab son prior art directo y deben citarse.”
- “El proyecto no inventa Sigma, replay ni chaos engineering.”

### Prohibidas

- “AEGISRANGE es la primera/herramienta única del mercado.”
- “Nadie más verifica integridad de telemetría.”
- “DetectTrace no sirve” o “DRL no hace X” sin evidencia.
- “Nuestro diagnóstico es infalible.”
- “El hash demuestra autenticidad.”

## 7. Pruebas de falsación

Antes de escribir código de Fase 5/6, repetir:

1. Buscar en GitHub `telemetry integrity fault injection detection`, `detection pipeline first failing stage`, `semantic fault injection logs`, `event replay integrity`.
2. Revisar el roadmap/issues de DetectTrace y Detection-Replay-Lab por “fault”, “integrity”, “loss”, “diagnosis”.
3. Buscar crates Rust y proyectos académicos de “data provenance for telemetry” y “pipeline observability”.
4. Si aparece una herramienta que cubre la combinación, comparar y decidir: integrar, especializarse o detener.

## 8. Decisión

**Mantener la idea con alcance estrecho**, no como plataforma universal:

- producto: laboratorio de integridad + fallos + diagnóstico;
- usuario: detection engineer/DFIR con datos de laboratorio;
- promesa: evidencia reproducible de la primera etapa, no “detección perfecta”;
- no competir en SIEM, Sigma parser, collector ni dashboard.

La Fase 1 solo se recomienda si se acepta esta tesis y el riesgo de que el hueco se cierre. Ver [PHASE0-REPORT.md](../PHASE0-REPORT.md), sección 18.
