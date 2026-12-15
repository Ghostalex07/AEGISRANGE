# Fase 1 — Modelo de evento `aegis.event/v0.1`

Schema: [`schemas/event.schema.json`](../../schemas/event.schema.json). Implementación: [`src/event.rs`](../../src/event.rs). Decisión de identidad: [ADR-0010](../decisions/0010-phase1-identity-correction.md).

## Campos

| Campo | Tipo | Obligatorio | Regla |
|---|---|---:|---|
| `schema_version` | string | sí | Constante `aegis.event/v0.1` |
| `event_id` | string | sí | `^evt_[0-9a-f]{32}$` (128 bits en hex minúscula) |
| `record_id` | string | sí | `^rec_[0-9a-f]{32}$` |
| `parent_record_id` | string \| null | sí (debe estar presente) | `null` para representación original; si no, `^rec_[0-9a-f]{32}$` distinto de `record_id` |
| `source.kind` | enum | sí | `fixture`, `jsonl`, `log`, `auditd`, `export` |
| `source.name` | string | sí | 1–128 caracteres; `^[A-Za-z0-9._:-]+$` |
| `source.sequence` | entero | sí | 0–9 007 199 254 740 991 (JSON seguro) |
| `source.sequence_origin` | enum | sí | `source` si la secuencia la declara la fuente; `reader` si la asigna el lector |
| `event_type` | string | sí | 1–128 caracteres; `^[a-z][a-z0-9_.-]*$` |
| `original.media_type` | enum | sí | `application/json` o `text/plain` |
| `original.text` | string | sí | Texto UTF-8 no vacío; límite efectivo por tamaño del documento |
| `interpreted` | objeto JSON | no | Vista derivada opcional; sin restricciones internas |

No se permiten campos desconocidos en la raíz, en `source` ni en `original`. `interpreted` admite cualquier objeto JSON porque representa una interpretación derivada y no se usa como fuente de verdad. El límite global del documento es 1 048 576 bytes por defecto (`--max-bytes`).

La ruta normativa de validación es `validate_bytes`/`validate_file` y el CLI. Deserializar directamente `Event` con serde comprueba la forma de `EventId`/`RecordId`, campos desconocidos y presencia de `parent_record_id`, pero no sustituye la validación completa de `schema_version`, rangos y reglas semánticas. `ValidDocument` es la única prueba de validación completa; los flujos que persistan documentos deben aceptar `&ValidDocument`, no un `Event` crudo ([ADR-0014](../decisions/0014-validation-boundary.md)).

## Ejemplo mínimo

```json
{
  "schema_version": "aegis.event/v0.1",
  "event_id": "evt_0123456789abcdef0123456789abcdef",
  "record_id": "rec_11111111111111111111111111111111",
  "parent_record_id": null,
  "source": {
    "kind": "fixture",
    "name": "auth-lab",
    "sequence": 42,
    "sequence_origin": "source"
  },
  "event_type": "process_start",
  "original": {
    "media_type": "application/json",
    "text": "{\"ts\":\"2026-12-14T10:00:00Z\",\"event\":\"process_start\",\"user\":\"alice\"}"
  }
}
```

`interpreted` es opcional:

```json
{
  "ts": "2026-12-14T10:00:00Z",
  "event": "process_start",
  "user": "alice"
}
```

## Original frente a derivado

- `original.text` es la representación recibida y se conserva tal cual como valor `String`. No se regenera a partir de `interpreted`.
- `interpreted` es una vista opcional del significado. Puede faltar, contener campos parciales o no coincidir con el texto original: el validador no lo comprueba semánticamente.
- Una representación derivada debe tener un `record_id` nuevo y `parent_record_id` apuntando a la representación padre. Comparte `event_id` con su original.
- El validador no conoce todavía el contenido de la fuente: no puede garantizar que `original.text` sea el flujo de bytes exacto del archivo o socket original. Es texto UTF-8 exacto dentro del envelope. Un futuro ingestion engine deberá conservar y hashear los bytes antes de decodificarlos si necesita esa garantía; el contrato de bytes crudos, framing, límites, hashing y reanudación está en [ADR-0011](../decisions/0011-original-bytes-and-jsonl-contract.md) y [integrity-contract.md](../phase1-1/integrity-contract.md) (no implementado en Fase 1.1).

## Identidad, duplicados y mutaciones

- `event_id` es la identidad lógica. Debe sobrevivir a normalización, duplicación y mutación.
- `record_id` identifica una representación concreta. Un duplicado intencional o una vista derivada comparten `event_id` pero tienen `record_id` distinto.
- `parent_record_id` enlaza una representación derivada con su padre. Para un original es `null`; el campo debe existir, de modo que omitirlo no pase como "original".
- No se puede tener `parent_record_id == record_id` (`SEMANTIC_ERROR`).
- **No hay generación ni verificación de IDs en Fase 1.** Los IDs son opacos y los aporta el productor. El validador no comprueba que un `event_id` se derive de la fuente, que sea único ni que dos eventos con el mismo `event_id` sean equivalentes. Esa responsabilidad queda para el ingestion/integrity engine.
- No hay hashing criptográfico todavía. BLAKE3 se pospone hasta que exista un consumidor real y bytes exactos que hashear (ADR-0010).

## Secuencias

`source.sequence` junto con `source.sequence_origin` permite distinguir un orden declarado por la fuente de uno asignado al leer. La asignación por lector debe ser determinista (por ejemplo, índice de línea) y documentarse en el futuro ingestion engine. En Fase 1 la secuencia solo se valida como entero positivo o cero dentro del rango seguro de JSON.

## Qué falta deliberadamente en v0.1

| Capacidad | Estado | Motivo |
|---|---|---|
| Timestamps originales y de ingesta | No incluidos | Se definirán con la semántica de replay y precisión; no se quiere fijar un formato prematuro |
| Normalización y transformaciones | No incluidas | Fase 2/3; hoy `interpreted` no es un contrato de normalización |
| Procedencia, fallos y etiquetas | No incluidos | Fases 4–6 |
| Hash de contenido y firma | No incluidos | ADR-0010; primero bytes exactos y consumidor real |
| Eventos binarios | No soportados | Solo texto UTF-8 en v0.1; se evaluará base64/streaming con casos reales |
| Claves JSON duplicadas en el envelope | Rechazadas en cualquier profundidad | `UniqueValue` con `BTreeSet` detecta duplicados antes de `serde_json::Value`; `DUPLICATE_KEY`/exit 9 ([ADR-0012](../decisions/0012-duplicate-keys-and-json-depth.md)). No se inspeccionan claves duplicadas dentro de una cadena como `original.text` |
| Profundidad JSON excesiva | Rechazada | Límite del parser (128); 125 arrays OK, 126 → `RESOURCE_LIMIT`/exit 10 |

## Compatibilidad y versionado

- Cambiar la forma o el significado de un campo obligatorio exige una nueva `schema_version` (`v0.2`), no una modificación silenciosa de v0.1.
- Una versión de la familia `aegis.event/*` distinta de v0.1 produce `UNSUPPORTED_VERSION`, no un error de esquema genérico.
- Los campos desconocidos se rechazan para detectar documentos escritos para otra versión.
- Los fixtures de `fixtures/valid/` y `fixtures/invalid/` son ejemplos normativos para el validador actual.
