# ADR-0008 — No implementar Sigma; integrar en Fase 7

- **Estado:** aceptada para Fase 0/1; integración pendiente de evaluación
- **Fecha:** 2026-12-14

## Contexto

Sigma es el formato interoperable de reglas de detección. Implementar un parser/evaluador propio sería un proyecto dentro del proyecto, con riesgo de divergir de la spec y de duplicar un ecosistema ya maduro. A la vez, el entorno tiene Rust 1.91.1 y `rsigma` 0.31.0 exige 1.97.1.

## Decisión

- AEGISRANGE **no implementa** un parser Sigma propio.
- Sigma se adopta como formato de entrada en la **Fase 7**, usando una implementación existente (preferentemente `rsigma`, MIT) o una integración con `pySigma`/`sigma-cli` fuera del núcleo.
- El núcleo de Fase 1–6 usa un `Detector`/`detect` stub declarativo; no se simula una evaluación Sigma completa.
- Si `rsigma` sigue exigiendo un MSRV superior, se evalúan: actualizar el toolchain del proyecto, usar una versión anterior compatible, o integrar `pySigma` como herramienta externa (no como dependencia Rust).
- Las reglas Sigma conservan **DRL-1.1** y su atribución; no se copian al código.

## Alternativas consideradas

| Alternativa | Evaluación |
|---|---|
| Parser propio | Duplica spec, tests y mantenimiento; rechazado. |
| `rsigma` 0.31 | Toolkit completo (parser, eval, correlación, backtest), MIT; bloqueado por MSRV 1.97.1. |
| `sigma-rust` (jopohl) | Apache-2.0, más pequeño; madurez y cobertura no verificadas a fondo. |
| `pySigma`/`sigma-cli` | Ecosistema canónico, pero Python y proceso externo; aceptable como herramienta de validación, no como dependencia del binario. |

## Consecuencias

- La Fase 1 no se bloquea por Sigma.
- El modelo de eventos debe poder representar campos que una regla Sigma necesite (campos normalizados y originales), pero no se acopla a una regla concreta.
- La Fase 7 empieza con una evaluación de MSRV, licencia, cobertura de correlación y formato de evidencia.
- No se promete compatibilidad Sigma total hasta que exista un conjunto de pruebas contra reglas reales.

## Evidencia

SigmaHQ: 3.163 reglas YAML verificadas; reglas DRL-1.1; `pySigma` 2.4.0 activo. `rsigma` 0.31.0 MIT, MSRV 1.97.1; `rsigma` 0.20.0 MSRV 1.88. Issue `pySigma#393` (soporte Rust) cerrado sin motor oficial. Consulta 2026-12-14.
