# Modelo de eventos — v0.1

Estado: **contrato propuesto**, no implementado. El objetivo es que un evento pueda atravesar ingestión, normalización, replay, inyección de fallos, integridad y diagnóstico sin perder su origen ni su significado.

## 1. Principios

1. El **original** se conserva byte a byte (o como texto UTF-8) y nunca se reescribe.
2. La **identidad lógica** (`event_id`) no cambia cuando el evento se normaliza, duplica o muta.
3. La **representación** (`record_id`) sí cambia: permite distinguir original, normalizado, duplicado y mutado.
4. Los timestamps originales se guardan como texto y como valor canónico; el timestamp de ingesta se registra, pero no se usa para ordenar.
5. Los campos normalizados son un mapa plano de claves con puntos (`user.name`) a escalares JSON. Los objetos anidados del original no se aplanan silenciosamente: la transformación se registra.
6. Nada se deduce sin dejarlo en `transformations` o en un checkpoint de integridad.

## 2. Identidad

### `event_id`

Identifica el evento lógico en la fuente. Se calcula en la ingestión, antes de cualquier mutación:

```text
material = source.kind || 0x1F || source.name || 0x1F ||
           source.sequence || 0x1F || raw.hash
event_id = "evt_" || hex(BLAKE3(material))[0..32]
```

- `source.sequence` es el número de orden declarado por la fuente; si no existe, el ingest asigna el ordinal de lectura y lo documenta como `sequence_origin: "reader"`.
- El hash del original impide que dos eventos distintos con la misma secuencia colisionen.
- Se usan 128 bits (32 hex) para mantener IDs legibles; la probabilidad de colisión es despreciable para el volumen objetivo, pero el campo no es un identificador de seguridad.
- `event_id` **no** autentica el evento. Es identidad de contenido, no firma.

### `record_id`

Identifica una representación concreta:

```text
record_id = "rec_" || hex(BLAKE3(
  event_id || 0x1F || stage || 0x1F || revision_kind ||
  0x1F || revision_ordinal || 0x1F || content_hash
))[0..32]
```

`revision_kind` ∈ `original | normalized | duplicate | faulted | replayed`. Un duplicado intencional comparte `event_id` y tiene otro `record_id`; por eso la integridad puede contar duplicados sin confundirlos con eventos distintos.

## 3. Esquema JSON

Ejemplo mínimo de un evento almacenado (el payload real se escapa dentro de `raw.payload`):

```json
{
  "schema_version": "aegis.event/v0.1",
  "event_id": "evt_5f2c1a9b7e4d3c0a1b2c3d4e5f607182",
  "record_id": "rec_9a8b7c6d5e4f30211203f4e5d6c7b8a9",
  "experiment": {
    "id": "EXP-001",
    "version": "0.1.0",
    "run_id": "run_20261214T100000Z_7f3a"
  },
  "source": {
    "kind": "jsonl",
    "name": "auth-fixture",
    "instance": "local-lab",
    "sequence": 42,
    "sequence_origin": "source"
  },
  "event_type": "process_start",
  "timestamps": {
    "event": {
      "original_text": "2026-12-14T10:00:00.123456789Z",
      "utc": "2026-12-14T10:00:00.123456789Z",
      "unix_nanos": 1765706400123456789,
      "precision": "nanosecond",
      "source_timezone": "UTC"
    },
    "ingest": {
      "utc": "2026-12-14T10:00:00.456Z",
      "unix_nanos": 1765706400456000000
    }
  },
  "raw": {
    "format": "json",
    "encoding": "utf-8",
    "payload": "{\"ts\":\"2026-12-14T10:00:00.123456789Z\",\"event\":\"process_start\",\"user\":\"alice\",\"process\":\"bash\"}",
    "bytes": 95,
    "hash": "blake3:4a1f0e9d8c7b6a5f4e3d2c1b0a9f8e7d6c5b4a3f2e1d0c9b8a7f6e5d4c3b2a1f"
  },
  "normalized": {
    "schema": "aegis.normalized/v0.1",
    "fields": {
      "user.name": "alice",
      "process.name": "bash",
      "event.type": "process_start"
    },
    "hash": "blake3:1b2c3d4e5f60718293a4b5c6d7e8f901a2b3c4d5e6f708192a3b4c5d6e7f8091",
    "transformations": [
      {
        "op": "rename",
        "from": "user",
        "to": "user.name",
        "stage": "normalize",
        "loss": false,
        "reason": "canonical-field-map"
      }
    ],
    "status": "ok"
  },
  "provenance": {
    "pipeline_version": "aegis/0.1.0",
    "stage": "replay",
    "parent_record_id": "rec_0123456789abcdef0123456789abcdef",
    "derived_from_event_id": "evt_5f2c1a9b7e4d3c0a1b2c3d4e5f607182",
    "fault_ids": []
  },
  "labels": {
    "ground_truth": "benign",
    "attack_techniques": [],
    "expected_detections": []
  },
  "limits": {
    "truncated": false,
    "original_bytes": 95
  }
}
```

## 4. Campos y reglas

| Campo | Obligatorio | Regla |
|---|---|---|
| `schema_version` | sí | `aegis.event/v0.1`; cambios incompatibles suben versión. |
| `event_id` | sí | 32 hex tras `evt_`; estable. |
| `record_id` | sí | 32 hex tras `rec_`; único por representación. |
| `experiment.id/version/run_id` | sí | Enlaza con el manifiesto y el run. |
| `source.kind` | sí | `jsonl`, `log`, `auditd`, `fixture`, `export`. |
| `source.name` | sí | Nombre lógico, sin ruta absoluta. |
| `source.sequence` | sí | Entero ≥ 0; si lo asigna el lector, `sequence_origin: "reader"`. |
| `event_type` | sí | Tipo de dominio; no se infiere del payload sin registrarlo. |
| `timestamps.event` | no | Puede faltar; entonces la integridad debe reportar `TIMESTAMP_INVALID`, no inventarlo. |
| `timestamps.ingest` | sí | Reloj de pared del ingest; no determinista, excluido del replay. |
| `raw` | sí | Original íntegro; `payload` es string, no objeto reinterpretado. |
| `normalized` | no | `null` si la normalización falló; el error va en `normalized.status`/`error`. |
| `provenance` | sí | Etapa, padre y fallos aplicados. |
| `labels` | no | Solo laboratorio; no se usan para el diagnóstico automático. |
| `limits` | sí | Truncamiento y tamaño; un evento truncado no puede pasar checks que dependan del original. |

### Tamaños y validación (propuesta)

- Máximo por evento: **1 MiB** de payload; máximo por experimento: configurable, por defecto **100 000 eventos / 256 MiB**.
- Profundidad JSON máxima: 32; claves máximo 1 024; longitud de string máximo 64 KiB.
- Se rechazan números no finitos, claves duplicadas y UTF-8 inválido.
- La ruta de un fixture se resuelve dentro del directorio del experimento; `..` y symlinks que escapen se rechazan.
- No se permiten campos con nombres que empiecen por `__` en la vista normalizada (reservados).

## 5. Timestamps

- `original_text` conserva exactamente lo recibido.
- `utc` es la interpretación canónica en UTC; si el original no trae zona, se usa la zona declarada por la fuente y se registra.
- `unix_nanos` es un entero de 64 bits con signo: cubre aproximadamente **1677-09-21 a 2262-04-11**. Fuera de ese rango se rechaza con `TIMESTAMP_OUT_OF_RANGE`; no se satura.
- `precision` ∈ `second | millisecond | microsecond | nanosecond | unknown`.
- `ingest.unix_nanos` se registra para auditoría, pero **nunca** se usa como clave de orden de replay.
- Un timestamp ausente o inválido no se sustituye por el de ingesta. Se marca y se propaga como fallo.

## 6. Normalización y pérdida

Cada transformación se registra con `op`, `from`, `to`, `stage`, `loss` y `reason`. Operaciones permitidas: `rename`, `cast`, `derive`, `drop`, `merge`, `split`, `default`, `truncate`.

- `loss: true` obliga a que la integridad pueda reclamar `NORMALIZATION_LOSS` si el campo era requerido.
- Un `default` nunca cuenta como valor observado; se marca `synthetic: true` en la transformación.
- Si un campo requerido desaparece, la normalización puede completar el resto, pero el evento queda `status: "partial"` y el check correspondiente falla.
- La vista normalizada no sustituye al original: ambos se conservan.

## 7. Registro de fallos

Los fallos no se codifican como campos del evento original. Se guardan en una tabla/objeto separado:

```json
{
  "fault_id": "F-001",
  "run_id": "run_20261214T100000Z_7f3a",
  "stage": "after_normalize",
  "op": "drop_field",
  "target_event_id": "evt_5f2c1a9b7e4d3c0a1b2c3d4e5f607182",
  "params": { "field": "process.command_line" },
  "seed": 12345,
  "ordinal": 1,
  "before_hash": "blake3:aaaa...",
  "after_hash": "blake3:bbbb...",
  "preserved_original_record_id": "rec_0123456789abcdef0123456789abcdef"
}
```

El original permanece accesible. Un fallo que elimina el evento no borra la fila original: crea una vista de replay sin ese evento y un registro `drop_event` con el `event_id` afectado.

## 8. Códigos de integridad v0.1

| Código | Detecta |
|---|---|
| `INGEST_COUNT_MISMATCH` | El número de eventos leídos no coincide con el esperado. |
| `EVENT_MISSING` | Un `event_id` esperado no aparece en la etapa. |
| `EVENT_DUPLICATED` | El mismo `event_id` aparece más de una vez sin justificación. |
| `ORDER_VIOLATION` | La secuencia de replay no respeta la clave declarada. |
| `SCHEMA_INVALID` | Falta un campo obligatorio o el tipo no es válido. |
| `REQUIRED_FIELD_MISSING` | Un campo requerido por la expectativa no está. |
| `TYPE_CHANGED` | Un campo cambió de tipo JSON. |
| `VALUE_CHANGED` | Un valor cambió respecto al original o al baseline. |
| `TIMESTAMP_INVALID` | Timestamp ausente, no parseable o fuera de rango. |
| `TIMESTAMP_SHIFTED` | El timestamp difiere del esperado más allá de la tolerancia. |
| `NORMALIZATION_LOSS` | Una transformación perdió información requerida. |
| `HASH_MISMATCH` | El hash de un artefacto no coincide con el registrado. |
| `LIMIT_EXCEEDED` | Se superó un límite de tamaño, eventos o tiempo. |
| `UNKNOWN` | No hay evidencia suficiente para decidir. |

## 9. Versionado y compatibilidad

- `schema_version` sigue `aegis.event/vMAJOR.MINOR`.
- Añadir un campo opcional sube MINOR; cambiar semántica o eliminar campos sube MAJOR.
- Un lector rechaza MAJOR desconocida y avisa de MINOR más alta.
- Los experimentos declaran la versión de esquema que esperan; un run no puede mezclar versiones.
- Las migraciones de SQLite se versionan por separado (`schema_migrations`); no se confunden con el esquema del evento.

## 10. Privacidad

Los fixtures deben ser sintéticos o estar sanitizados. El modelo admite campos personales porque la telemetría real los contiene, pero el modo por defecto no incluye captura de producción. El bundle exportado puede omitir `raw.payload` solo si se marca `redacted: true` y se registra el hash del original; en ese caso la reconstrucción exacta deja de ser posible y el experimento no puede declararse íntegro.
