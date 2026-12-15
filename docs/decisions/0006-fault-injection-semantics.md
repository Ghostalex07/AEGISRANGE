# ADR-0006 — Inyección de fallos semánticos, declarativa y reversible por conservación

- **Estado:** aceptada para Fase 5
- **Fecha:** 2026-12-14

## Contexto

El valor diferencial frente a un simple replayer es introducir fallos que se parecen a los que rompen la detección real: campos que desaparecen, tipos que cambian, duplicados, desorden, timestamps alterados y pérdida de eventos. Los fallos deben ser reproducibles y no deben destruir la evidencia original.

## Decisión

- Los fallos se declaran en el manifiesto (`faults[]`) y se aplican en fronteras de etapa (`after_ingest`, `after_normalize`, `after_replay`).
- Cada fallo tiene `fault_id`, `op`, `target`, `params`, `count` y `ordinal`; se ejecuta en el orden declarado.
- La selección de objetivos es determinista: ID explícito, predicado declarativo limitado o muestra sembrada con orden total.
- **Nunca se muta el original.** Se crea una representación derivada con nuevo `record_id`; el original queda enlazado.
- Se registran `before_hash`, `after_hash`, `preserved_original_record_id` y la semilla.
- Los fallos solo operan sobre datos de laboratorio; no hay ejecución de comandos, red, ni cambios del sistema.
- Si un objetivo no existe, el run falla con `FAULT_TARGET_NOT_FOUND`; no se ignora.

## Catálogo inicial

`drop_event`, `duplicate_event`, `reorder_events`, `drop_field`, `rename_field`, `replace_value`, `change_type`, `truncate_value`, `null_field`, `shift_timestamp`, `drop_normalized_field`, `corrupt_schema_version`.

## Alternativas consideradas

1. **Mutación in-place con backup.** Menos filas, pero fácil de corromper y difícil de auditar; un fallo de proceso puede dejar el original a medias.
2. **Fault injection a nivel de red (Toxiproxy/Pumba).** Útil para latencia/pérdida de transporte, pero no para campos, tipos o semántica de detección; además exige otro proceso. Se reserva para una fase de integración.
3. **Fallos aleatorios sin registro.** No reproducibles y no permiten atribuir el diagnóstico; rechazado.

## Consecuencias

- El store crece porque conserva original, derivados y hashes; es el precio de la evidencia.
- La semántica de cada operación debe versionarse; cambiar el PRNG o el orden invalida comparaciones.
- El diagnóstico puede distinguir “el evento nunca existió” de “existió y se perdió al normalizar”.
- No se promete cubrir fallos de kernel, red o disco en Fase 5; el catálogo es semántico.

## Evidencia

Chaos Mesh y Jepsen aportan el patrón de fallo controlado con historial; ninguno cubre mutaciones de campos de telemetría. Toxiproxy se limita a red. Ver [competitive-analysis.md](../research/competitive-analysis.md).
