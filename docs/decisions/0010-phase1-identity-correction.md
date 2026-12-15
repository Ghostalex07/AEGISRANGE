# ADR-0010 — Corrección de identidad para Fase 1: IDs opacos, sin derivación ni hash todavía

- **Estado:** aceptada para Fase 1; supersede la parte de generación de identidades de [ADR-0004](0004-event-identity-and-hashing.md), no la necesidad futura de hashing.
- **Fecha:** 2026-12-14

## Contexto

La Fase 0 propuso que `event_id` y `record_id` se derivaran con BLAKE3 de la fuente y del contenido (`ADR-0004`). La Fase 1 tiene un alcance más estrecho: definir el modelo de evento y experimento, su JSON Schema y un CLI de validación. En esta fase no hay ingestion, no hay lectura de datasets, no hay almacén de evidencias y no se ha añadido BLAKE3 como dependencia.

Además, el envelope de Fase 1 guarda `original.text` como `String` UTF-8. Ese texto es exacto como valor UTF-8, pero no es necesariamente el flujo de bytes original: el envelope JSON puede escapar caracteres, reordenar claves o usar otro espaciado. Un hash calculado sobre el texto del envelope no sería un hash de los bytes originales. Derivar identidades en el validador daría una falsa sensación de verificación criptográfica.

## Decisión

1. **Fase 1 no genera ni deriva identidades.** `event_id` y `record_id` son identificadores opacos de 128 bits en hexadecimal minúscula:
   - `event_id`: `evt_` + 32 caracteres `[0-9a-f]`.
   - `record_id`: `rec_` + 32 caracteres `[0-9a-f]`.
   - `parent_record_id`: `null` para una representación original o `rec_...` para una representación derivada. El campo debe estar presente; la ausencia es un error de esquema.
2. **El validador solo comprueba forma y relaciones locales.** Comprueba longitudes, prefijos, hexadecimal, campos obligatorios, ausencia de campos desconocidos y que `parent_record_id != record_id`. No puede comprobar que un ID haya sido derivado correctamente, que sea único globalmente ni que dos eventos con el mismo `event_id` sean realmente el mismo evento lógico: eso depende del productor y del futuro ingestion engine.
3. **Se mantiene la semántica lógica/representación de Fase 0:**
   - `event_id` es la identidad lógica que debe sobrevivir a normalización, duplicación y mutación.
   - `record_id` identifica una representación concreta (original, derivada, duplicada, fallada).
   - Varios `record_id` pueden compartir `event_id` (duplicado intencional o vista derivada). `parent_record_id` enlaza una representación con su padre.
4. **No se añade hashing criptográfico en Fase 1.** BLAKE3 sigue siendo la elección prevista para integridad en una fase posterior, pero no se incluye en el modelo ni en el CLI hasta que exista un consumidor real (ingestion/evidence store) y se pueda hashear el flujo de bytes exacto.
5. **No se crea un trait `ContentHasher` vacío.** El contrato futuro queda documentado aquí y se implementará cuando exista un caso de uso probado. El contrato mínimo previsto es:
   - recibir bytes exactos de la fuente antes de decodificar o reinterpretar;
   - devolver `blake3:<hex>` sin truncar cuando se use como evidencia;
   - distinguir hash de integridad de firma/autenticación;
   - no mezclar algoritmos en el mismo campo.
6. **La derivación futura de IDs deberá definirse antes de ingerir datos reales.** Como mínimo, `event_id` se calculará a partir de una tupla estable de fuente y posición más el hash de los bytes originales, no a partir de `interpreted`. Cuando la fuente no declare secuencia, el reader deberá fijar un índice determinista y registrar `sequence_origin: "reader"`.

## Alternativas consideradas

| Alternativa | Resultado |
|---|---|
| Mantener la derivación BLAKE3 de ADR-0004 dentro del validador | Rechazada en Fase 1: exige hashing, decidir canonicalización y disponer de bytes originales; el envelope ya contiene un `String` UTF-8. Además, un validador no debería inventar identidades ausentes. |
| Exigir que el envelope incluya `raw_hash` y recalcularlo | Rechazada: el texto del envelope no son los bytes originales y añade un campo que Fase 1 no necesita. |
| Usar UUID v4/v7 | Rechazada: no captura la diferencia entre identidad lógica y representación ni permite razonar sobre duplicados/mutaciones. Los 128 bits hexadecimales con prefijo cumplen la misma función de forma explícita. |
| Dejar los IDs como texto libre | Rechazada: los prefijos y la longitud fija permiten detectar errores de tipo y facilitan la validación, sin afirmar nada sobre su origen. |

## Consecuencias

- Los ejemplos de Fase 0 que muestran `blake3:...` o IDs derivados de hash son **diseño futuro**, no comportamiento implementado en Fase 1. El esquema v0.1 no contiene campo `hash`.
- Los fixtures usan IDs fijos y válidos; no se calculan. Los tests verifican forma y relaciones, no derivación.
- Un productor puede reutilizar un `event_id` por error; el validador no lo detecta. La detección de colisiones y duplicados corresponderá al ingestion/integrity engine.
- El modelo no pierde el original: `original.text` se conserva literalmente como UTF-8 y `interpreted` es una vista opcional que nunca lo sustituye. La limitación sobre bytes exactos queda explícita.
- Si en Fase 2 se decide derivar IDs, deberá documentarse en un ADR nuevo y subir la versión del esquema si cambia el significado de los campos.
- La decisión no debilita el objetivo de integridad: separa "validar un documento" de "hashear bytes y generar identidad", que son responsabilidades distintas.

## Evidencia en el código

- `src/event.rs`: newtypes `EventId` y `RecordId` con `parse`; `Event.parent_record_id` con `deserialize_with` para exigir presencia; `Event` con `deny_unknown_fields`.
- `src/validation.rs`: `validate_event_semantics` solo rechaza `parent_record_id == record_id`.
- `schemas/event.schema.json`: patrones de ID y `oneOf` para el padre; no hay propiedades de hash.
- `tests/validation_api.rs`: IDs inválidos, padre ausente en deserialización tipada y auto-padre rechazado.
