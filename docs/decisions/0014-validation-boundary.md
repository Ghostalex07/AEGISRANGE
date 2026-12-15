# ADR-0014 — Frontera de confianza: modelos crudos frente a `ValidDocument`

- **Estado:** aceptada e implementada en Fase 1.1
- **Fecha:** 2026-12-14
- **Cierra:** AUDIT-005

## Contexto

`Event` y `Experiment` son tipos Serde con campos públicos. La auditoría comprobó que se puede deserializar un `Event` con `event_type = "BAD TYPE"`, un `Experiment` con `seed` fuera de rango o un evento con `parent_record_id == record_id`, porque la deserialización tipada solo comprueba forma, tipos, IDs y campos desconocidos. Eso está bien para un DTO, pero un flujo futuro podría persistir un `Event` crudo creyendo que ya está validado.

## Decisión

Hay **dos niveles** con garantías distintas:

### 1. Modelos crudos (`aegisrange::event::Event`, `aegisrange::experiment::Experiment`)

Representan la forma tipada y son útiles para leer/escribir documentos. Su `Deserialize` garantiza solo:

- campos obligatorios y rechazo de campos desconocidos;
- tipos, enums y forma de `EventId`/`RecordId`/`ExperimentId`;
- presencia de `parent_record_id` (nullable) y que un `event_id`/`record_id` tenga el formato documentado.

**No garantizan** el contrato completo: `schema_version` es un `String` sin `const`, `event_type`, `source.name`, `title`, `description` y `version` no tienen aquí sus patrones/longitudes, `seed`/`sequence` pueden superar el máximo del esquema, `dataset.path` no se valida, el auto-padre no se comprueba, e `interpreted: null` se deserializa como ausencia aunque el esquema no lo acepte. Sus campos siguen siendo públicos para no romper la API de Fase 1.

### 2. Frontera validada (`aegisrange::validation::ValidDocument`)

`ValidDocument` es la única prueba de que un documento pasó el contrato completo de Fase 1:

- campos privados (`kind`, `schema_version`, `document`);
- sin constructor público ni `From<Event>`/`From<Experiment>`;
- solo se obtiene como `Ok` de `validate_bytes` o `validate_file`, después de límite de tamaño, JSON único sin duplicados, clasificación, JSON Schema y semántica;
- expone `kind()`, `schema_version()`, `event() -> Option<&Event>`, `experiment() -> Option<&Experiment>`; exactamente uno de los dos es `Some`;
- el valor tipado se construye a partir del mismo `Value` ya validado, sin volver a parsear el texto original.

`ValidDocument` prueba validez **del envelope en el momento de la validación**; no prueba autenticidad, no es un hash y no garantiza que el fichero no cambie después. `Clone` está permitido porque copia el valor ya validado.

## Regla para flujos futuros

Ningún flujo de ingestión, normalización o persistencia debe aceptar directamente un `Event` o `Experiment` crudo como dato validado. Debe recibir `&ValidDocument` (o el resultado de un validador específico de la fase) y, si necesita los tipos, obtenerlos con `event()`/`experiment()`. Si en el futuro se persiste un envelope, la API de escritura deberá tomar `&ValidDocument`, no `&Event`. La evidencia de bytes originales se almacena por el contrato de ADR-0011, no a través de `ValidDocument`.

## Alternativas consideradas

1. **Campos privados y constructores validados en `Event`/`Experiment`.** Rompe la API de Fase 1 y mezcla DTO con validación de envelope; se pospone.
2. **Validar dentro de `Deserialize`.** Obligaría a conocer el esquema completo en Serde, duplicaría reglas y confundiría forma con contrato; rechazado.
3. **No hacer nada y confiar en la documentación.** La auditoría lo señaló como riesgo predecible; se elige una frontera mínima con `ValidDocument`.

## Consecuencias

- Los tests de roundtrip de tipos crudos siguen siendo válidos, pero el test adversarial demuestra que un crudo inválido no puede convertirse en `ValidDocument`.
- Cambiar el contrato de validación cambia la construcción de `ValidDocument`, no la API cruda.
- No se añaden traits genéricos ni constructores que no tengan un consumidor real.

## Evidencia

`src/validation.rs` (`ValidDocument`, getters, `validate_bytes`); `tests/validation_api.rs` (`raw_typed_models_can_represent_unvalidated_states`, tests de getters); auditoría AUDIT-005.
