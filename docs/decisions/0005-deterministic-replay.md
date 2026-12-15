# ADR-0005 — Replay determinista con orden total explícito

- **Estado:** aceptada para Fase 3
- **Fecha:** 2026-12-14

## Contexto

Un replay que dependa del reloj de pared, del orden de un `HashMap` o del orden de filas de SQLite no es reproducible. El encargo exige misma entrada + misma configuración ⇒ mismo resultado, y documentar qué depende del entorno.

## Decisión

La clave de orden es, en este orden:

1. `timestamps.event.unix_nanos` (ascendente).
2. `source.sequence` (ascendente).
3. `event_id` (lexicográfico).

Los eventos sin timestamp válido no se ordenan por el de ingesta: se agrupan al final, en orden de `source.sequence`/`event_id`, y el check correspondiente falla. La configuración declara la clave; no se permite una ordenación implícita.

El replay:

- lee de una vista inmutable del store, no del fichero original en cada pasada;
- no usa `now()`, aleatoriedad no sembrada ni estado global;
- materializa cada evento con un `replay_index` monótono;
- calcula un `logical_result_hash` sobre la secuencia, los checks y el diagnóstico, **excluyendo** rutas absolutas, timestamps de ingesta y versión del host;
- si hay fallos, aplica la misma semilla y el mismo orden de operaciones.

## Qué es determinista y qué no

| Determinista | No determinista / dependiente del entorno |
|---|---|
| Orden lógico, IDs, hashes de contenido. | `ingest_time`, duración, uso de memoria. |
| Resultado de checks y diagnóstico para la misma versión. | Mensajes de error del sistema operativo. |
| Salida JSON canónica del bundle. | Orden de ficheros si la fuente es un directorio no ordenado. |
| Secuencia de fallos sembrada. | Versión de SQLite compilada, aunque se fija con `bundled`. |

## Alternativas consideradas

1. **Ordenar por timestamp de ingesta.** Fácil, pero destruye el replay histórico y oculta el desorden original.
2. **Replay en tiempo real con sleeps.** No es determinista y ralentiza los tests; se pospone a una fase de simulación visual.
3. **Ordenar solo por `event_id`.** Estable, pero ignora la semántica temporal y no reproduce una secuencia realista.

## Consecuencias

- Un evento sin timestamp es un fallo visible, no un caso silencioso.
- El resultado puede compararse entre ejecuciones con un hash lógico.
- La reproducción exacta de una ejecución futura requiere conservar la versión del binario y el esquema; el bundle lo registra.
- El replay no promete exactly-once ni orden global de un sistema distribuido: es un laboratorio de un solo proceso.

## Evidencia

El patrón “historia + fallo controlado + checker” se estudió en Jepsen; el patrón de etapas y contadores, en OpenTelemetry Collector. Ninguno se adopta como runtime. Ver [github-references.md](../research/github-references.md).
