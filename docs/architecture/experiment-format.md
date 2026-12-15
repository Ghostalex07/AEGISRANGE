# Formato de experimentos — v0.1

Estado: **contrato propuesto**. El formato canónico es **JSON**, no YAML.

## 1. Por qué JSON

- Ya es el formato de los eventos y de la salida del diagnóstico; una sola familia de parsers.
- `serde_json` es estable, ampliamente usado y con MSRV 1.71; no añade un parser YAML joven o deprecado.
- Los IDs, la semilla y los límites numéricos se expresan sin ambigüedad.
- YAML se reserva para reglas **Sigma** en la Fase 7, donde es el formato de interoperabilidad, no para nuestros experimentos.

`serde_yaml` está deprecado desde 2024; los forks `serde_yaml_ng` y `serde_yml` no tienen una trayectoria de mantenimiento suficiente para convertirlos en dependencia central. Esta decisión se revisa si aparece un requisito real de interoperabilidad.

## 2. Estructura de un experimento

```text
experiments/
└── EXP-001/
    ├── experiment.json      # manifiesto inmutable y versionado
    ├── input.jsonl          # datos de laboratorio (puede ser un enlace lógico)
    └── README.md            # hipótesis y notas humanas (opcional)
```

Un experimento se identifica por `id` estable (`EXP-001`) y `version` SemVer (`0.1.0`). Cambiar la entrada, el pipeline o los fallos exige una versión nueva; el manifiesto anterior no se sobrescribe.

## 3. Manifiesto

```json
{
  "schema_version": "aegis.experiment/v0.1",
  "id": "EXP-001",
  "version": "0.1.0",
  "title": "Pérdida de command_line antes de la detección",
  "description": "Comprueba que el diagnóstico localiza la normalización como primera etapa fallida cuando se elimina process.command_line.",
  "seed": 12345,
  "dataset": {
    "path": "input.jsonl",
    "format": "jsonl",
    "hash": "blake3:4a1f0e9d8c7b6a5f4e3d2c1b0a9f8e7d6c5b4a3f2e1d0c9b8a7f6e5d4c3b2a1f",
    "event_count": 1
  },
  "pipeline": {
    "version": "aegis/0.1.0",
    "stages": ["ingest", "normalize", "replay", "integrity", "diagnosis"],
    "config": {
      "ordering": ["event_time", "source.sequence", "event_id"],
      "timestamp_tolerance_ms": 0,
      "detection": "none"
    }
  },
  "faults": [
    {
      "id": "F-001",
      "stage": "after_ingest",
      "op": "drop_field",
      "target": { "event_id": "evt_5f2c1a9b7e4d3c0a1b2c3d4e5f607182" },
      "params": { "field": "process.command_line" },
      "count": 1
    }
  ],
  "assertions": [
    {
      "id": "A-001",
      "stage": "normalize",
      "check": "required_field",
      "params": { "field": "process.command_line" },
      "severity": "error"
    },
    {
      "id": "A-002",
      "stage": "replay",
      "check": "event_count",
      "params": { "expected": 1 },
      "severity": "error"
    }
  ],
  "expected": {
    "first_failed_stage": "normalize",
    "failure_codes": ["REQUIRED_FIELD_MISSING"],
    "affected_event_ids": ["evt_5f2c1a9b7e4d3c0a1b2c3d4e5f607182"],
    "diagnosis_status": "FAIL"
  },
  "limits": {
    "max_events": 100000,
    "max_bytes": 268435456,
    "max_duration_ms": 30000
  },
  "labels": {
    "category": "normalization-loss",
    "attack_techniques": []
  }
}
```

## 4. Semántica de campos

| Campo | Obligatorio | Semántica |
|---|---|---|
| `schema_version` | sí | `aegis.experiment/v0.1`. |
| `id` | sí | `EXP-[A-Z0-9-]+`; estable. |
| `version` | sí | SemVer; un cambio material sube versión. |
| `seed` | sí | Entero sin signo; gobierna muestreo y elección de objetivos. |
| `dataset.path` | sí | Relativa al directorio del experimento; sin `..`. |
| `dataset.hash` | sí | Hash del contenido exacto; si no coincide, el run se rechaza. |
| `pipeline.stages` | sí | Subconjunto ordenado de etapas canónicas; no se permiten etapas desconocidas. |
| `pipeline.config` | sí | Parámetros explícitos; los valores por defecto también se materializan. |
| `faults` | sí | Puede ser `[]` (baseline). Cada fallo tiene ID único. |
| `assertions` | sí | Puede ser `[]`; sin assertions no hay aprobado, solo observaciones. |
| `expected` | no | Ground truth del experimento; si existe, el diagnóstico se compara con ella. |
| `limits` | sí | Se aplican antes de procesar; superarlos es `LIMIT_EXCEEDED`. |

## 5. Catálogo de fallos v0.1

Todos son **semánticos y locales**; ninguno ejecuta código ni toca sistemas externos.

| `op` | Efecto | Campos relevantes |
|---|---|---|
| `drop_event` | Elimina una representación del flujo. | `target`, `count` |
| `duplicate_event` | Duplica una representación con nuevo `record_id`. | `target`, `count` |
| `reorder_events` | Aplica una permutación determinista a la ventana. | `window`, `seed` |
| `drop_field` | Elimina un campo del evento derivado. | `field` |
| `rename_field` | Cambia el nombre de un campo. | `from`, `to` |
| `replace_value` | Sustituye un valor por otro. | `field`, `value` |
| `change_type` | Cambia el tipo JSON del valor. | `field`, `to_type` |
| `truncate_value` | Recorta una cadena. | `field`, `max_bytes` |
| `null_field` | Pone el campo a `null`. | `field` |
| `shift_timestamp` | Desplaza el timestamp del evento. | `delta_ms` |
| `drop_normalized_field` | Pierde un campo solo en la vista normalizada. | `field` |
| `corrupt_schema_version` | Cambia la versión de esquema de una representación. | `value` |

### Resolución de objetivos

1. Si `target.event_id` existe, se aplica a todas las representaciones de ese evento, en orden de `record_id`.
2. Si `target.selector` existe, se evalúa como predicado declarativo sobre campos normalizados (solo igualdad, pertenencia y comparación numérica; sin expresiones ejecutables).
3. Si no hay objetivo, se usa una muestra determinista de tamaño `count`, ordenada por `(event_time, event_id)` y elegida con `seed`.
4. Cada aplicación incrementa `ordinal`; el mismo fallo no se aplica dos veces al mismo `record_id`.
5. Si el objetivo no existe, el run falla con `FAULT_TARGET_NOT_FOUND`; no se ignora en silencio.

### Determinismo

- La semilla se usa con un PRNG documentado y versionado; cambiar de PRNG sube la versión del motor.
- La ordenación de entrada y de objetivos es total y estable.
- Los fallos se aplican en el orden declarado, no en orden de hash map.
- El reloj de ingesta no participa; los desplazamientos de timestamp son aritméticos sobre el valor original.
- La salida incluye `faults_applied` con `before_hash` y `after_hash`.

## 6. Aserciones y expectativas

Una aserción declara una comprobación y una etapa. El motor no “adivina” la intención: si no hay aserción para un campo, su pérdida puede ser visible en el diff pero no falla el experimento.

`expected` es la hipótesis del investigador. El diagnóstico se calcula sin mirar `expected`; después se compara. Si no coincide, el resultado es `HYPOTHESIS_MISMATCH`, que es un hallazgo, no un fallo del motor.

## 7. Baseline y comparación

Un experimento puede declarar `baseline: "EXP-000"`. El runner ejecuta ambos con la misma configuración y compara:

- eventos presentes/ausentes por `event_id`;
- campos normalizados por ruta y tipo;
- orden relativo;
- timestamps;
- resultados de checks;
- diagnóstico.

La comparación produce un diff estructurado y un `first_divergence` con etapa, evento y campo. Sin baseline, el diagnóstico se apoya en las aserciones y en los checks de integridad.

## 8. Versionado y validación

- El manifiesto se valida contra un JSON Schema antes de ejecutar.
- `dataset.hash` se verifica antes de leer el primer evento.
- Los IDs de fallo y aserción deben ser únicos.
- Las etapas de un fallo deben existir en `pipeline.stages` y ser una frontera válida.
- Un experimento con `expected` ausente puede ejecutarse, pero su salida se marca `exploratory`.
- Los manifiestos son inmutables: la CLI no los reescribe; un cambio crea `EXP-001@0.2.0`.

## 9. Ejemplo mínimo sin fallos

```json
{
  "schema_version": "aegis.experiment/v0.1",
  "id": "EXP-000",
  "version": "0.1.0",
  "title": "Baseline de integridad",
  "seed": 1,
  "dataset": { "path": "input.jsonl", "format": "jsonl", "event_count": 2 },
  "pipeline": {
    "version": "aegis/0.1.0",
    "stages": ["ingest", "normalize", "replay", "integrity", "diagnosis"],
    "config": { "ordering": ["event_time", "source.sequence", "event_id"], "detection": "none" }
  },
  "faults": [],
  "assertions": [],
  "limits": { "max_events": 1000, "max_bytes": 1048576, "max_duration_ms": 5000 }
}
```
