# Fase 1 — Modelo de experimento `aegis.experiment/v0.1`

Schema: [`schemas/experiment.schema.json`](../../schemas/experiment.schema.json). Implementación: [`src/experiment.rs`](../../src/experiment.rs).

## Alcance

La Fase 1 valida la **cabecera mínima** de un experimento: identidad, versión, título, semilla y referencia al dataset. No ejecuta experimentos ni lee el dataset. `pipeline`, `faults`, `assertions`, `expected` y `limits` quedan diferidos a fases posteriores; incluirlos ahora habría fijado un contrato sin implementación que lo respalde.

## Campos

| Campo | Tipo | Obligatorio | Regla |
|---|---|---:|---|
| `schema_version` | string | sí | Constante `aegis.experiment/v0.1` |
| `id` | string | sí | `^EXP-[A-Z0-9-]+$`, longitud máxima 64 |
| `version` | string | sí | SemVer 2.0.0 (`MAJOR.MINOR.PATCH` con prerelease/build opcionales; identificadores numéricos de prerelease sin ceros iniciales; build sí puede llevarlos) |
| `title` | string | sí | 1–200 caracteres |
| `description` | string | no | Máximo 2000 caracteres |
| `seed` | entero | sí | 0–9 007 199 254 740 991 |
| `dataset.path` | string | sí | 1–512 caracteres; semánticamente relativa y segura |
| `dataset.format` | enum | sí | Solo `jsonl` en v0.1 |

No se permiten campos desconocidos en la raíz ni en `dataset`. El límite global del documento es 1 048 576 bytes por defecto. La validación normativa es `validate_bytes`/`validate_file` o el CLI; deserializar `Experiment` directamente con serde no aplica todas las restricciones de rango ni la regla semántica de `dataset.path`.

## Ejemplo

```json
{
  "schema_version": "aegis.experiment/v0.1",
  "id": "EXP-001",
  "version": "0.2.0",
  "title": "Validacion con descripcion opcional",
  "description": "Documento de laboratorio para comprobar campos opcionales.",
  "seed": 12345,
  "dataset": {
    "path": "experiments/EXP-001/input.jsonl",
    "format": "jsonl"
  }
}
```

## Regla de `dataset.path`

La validación semántica exige una ruta relativa con al menos un componente normal:

- se rechazan ruta vacía, `/...`, `..`, componentes `..`, `\` y NUL;
- se permiten `input.jsonl`, `./input.jsonl` y `experiments/EXP-001/input.jsonl`.

En Fase 1 la ruta **no se abre ni se resuelve**. No se comprueba que el archivo exista, que esté dentro de una raíz de experimentos tras resolver symlinks ni que su contenido sea JSONL válido. **Esta validación léxica no autoriza ninguna apertura.** Esa comprobación pertenece al ingestion engine (Fase 2), que deberá usar una raíz explícita, abrir con `openat`/`O_NOFOLLOW` o `openat2` y verificar con `fstat` que es un fichero regular; el contrato está en [ADR-0013](../decisions/0013-safe-dataset-path-resolution.md).

## Identidad y versión

- `id` identifica el experimento de forma estable (`EXP-001`, `EXP-002-A`). No incluye la versión.
- `version` es la versión SemVer del manifiesto/experimento. Cambiar el dataset o los fallos debería reflejarse en esta versión cuando exista ejecución real.
- `seed` se conserva ya en v0.1 para que el formato no cambie cuando se implemente la selección determinista de fallos. En Fase 1 no se usa.
- `schema_version` versiona el formato del documento; `version` versiona el experimento concreto. No son intercambiables.

## Qué falta deliberadamente

| Campo futuro | Fase prevista | Nota |
|---|---|---|
| `pipeline` | 3 | Orden de etapas y configuración reproducible |
| `faults` | 5 | Catálogo declarativo, objetivo y parámetros; semilla |
| `assertions` | 4 | Checks de integridad esperados |
| `expected` | 6 | Primera etapa/diagnóstico esperado para tests de aceptación |
| `limits` | 2 | Límites de eventos/bytes y truncado |
| Hash del dataset | 2 | Deberá calcularse sobre bytes exactos antes de leer el primer evento |

## Compatibilidad

Cualquier cambio incompatible exige `aegis.experiment/v0.2`. Los documentos con otra versión `aegis.experiment/*` se rechazan con `UNSUPPORTED_VERSION` (exit 6) antes de validar la estructura.
