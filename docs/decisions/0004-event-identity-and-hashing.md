# ADR-0004 — Identidad de evento y BLAKE3 para integridad

- **Estado:** aceptada para Fase 1
- **Fecha:** 2026-12-14

## Contexto

La inyección de fallos duplica, reordena y muta eventos. Necesitamos una identidad lógica que sobreviva a esas mutaciones, una identidad de representación para distinguir copias, y un hash para detectar cambios. El encargo exige distinguir hash de autenticación/firma.

## Decisión

- `event_id = "evt_" + 128 bits hex de BLAKE3(kind, name, sequence, raw_hash)`.
- `record_id = "rec_" + 128 bits hex de BLAKE3(event_id, stage, revision_kind, ordinal, content_hash)`.
- El original se hashea sobre sus **bytes exactos**; lo normalizado, sobre una serialización JSON canónica propia: claves ordenadas, UTF-8, sin espacios, números finitos y sin `NaN`.
- Se usa **BLAKE3 1.8.9**. No se firma ni se autentica nada en Fase 0/1.
- El hash se representa como `blake3:<hex>`; no se mezclan algoritmos en un mismo campo.

## Alternativas consideradas

| Alternativa | Evaluación |
|---|---|
| SHA-256 (`sha2`) | Estándar y ubicuo; más lento en volúmenes grandes. Útil para exportar a terceros, no necesario para el store local. |
| UUID v4/v7 | Identifica, pero no liga al contenido; un duplicado y un evento distinto son indistinguibles. UUID v7 aporta orden temporal, que ya tenemos. |
| Hash sin truncar (256 bits) | Más conservador, IDs de 64 hex menos legibles. La identidad no es un secreto; 128 bits bastan para el volumen objetivo. |
| Hash + firma (Ed25519) | Resuelve autenticidad, no solo integridad; añade gestión de claves y no es un objetivo de Fase 1. |

## Consecuencias

- Duplicar un evento produce dos `record_id` con el mismo `event_id`: la integridad puede contarlo.
- Mutar un campo produce un `record_id` nuevo y conserva el original.
- Cambiar la versión del algoritmo de identidad exige migración y subir la versión del esquema.
- Un hash correcto solo prueba que el contenido coincide con el hash registrado; si un atacante controla el store y el manifiesto, puede reescribir ambos. **No es tamper-proof.**
- BLAKE3 no declara MSRV; la Fase 1 debe compilarlo y fijarlo en CI antes de adoptarlo definitivamente.

## Evidencia

BLAKE3 1.8.9 (2026-12-01), licencia `CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception`; API de alto nivel sin `unsafe` en `src/lib.rs` (consulta parcial). No se usó `traits-preview`, marcada inestable. La distinción hash/firma está documentada en [event-model.md](../architecture/event-model.md).
