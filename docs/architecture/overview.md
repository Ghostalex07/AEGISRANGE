# Arquitectura — Fase 0

Estado: **propuesta**, no implementada. Este documento fija límites y contratos para la Fase 1; no describe código existente.

## 1. Objetivo y no-objetivos

AEGISRANGE verifica que una señal de seguridad conserva lo necesario para ser observada y detectada a lo largo de un pipeline, y localiza la primera etapa donde deja de ser válida. El resultado es un **experimento reproducible con evidencia**, no una alerta de producción.

**Objetivos**

- Conservar el evento original y separar todo dato derivado.
- Reproducir una ejecución con la misma entrada, configuración, versión y semilla.
- Inyectar fallos semánticos controlados y registrar la mutación exacta.
- Comprobar pérdida, duplicados, orden, campos, tipos, timestamps y pérdida de normalización.
- Diagnosticar de forma determinista la primera etapa fallida, con evidencia enlazada.
- Guardar el experimento completo de forma reconstruible y verificable por hash.

**No-objetivos de Fase 0/1**

- SIEM, dashboard, API REST, multiusuario, cloud, Kubernetes.
- Motor Sigma completo, ejecución de ataques, eBPF/Aya, colector Linux completo.
- Detección basada en IA o heurísticas opacas.
- Garantizar autenticidad criptográfica o resistencia a un atacante con control total del host.
- Medir producción a gran escala.

## 2. Contexto

```text
 Fuente de laboratorio           AEGISRANGE (un binario + SQLite)              Consumidor
 ─────────────────────           ─────────────────────────────────             ──────────
 JSONL / log / auditd   ───────►  ingest → normalize → replay → (detect)  ───►  informe CLI
 fixture sanitizado              │         │           │          │              JSON/JUnit
                                 │         │           │          └─ integrity
                                 │         │           └─ fault injection
                                 │         └─ event model + provenance
                                 └─ evidence store (originales, derivados, hashes)
```

Todo ocurre en local. No hay red obligatoria, ni credenciales, ni servicios externos. Sigma se integra como formato de entrada en una fase posterior; no se reimplementa su parser.

## 3. Monolito modular

Se propone un **monolito modular** con un solo binario y crates internos solo cuando exista una frontera real. Para la Fase 1 no se crearán diez crates vacíos.

| Módulo | Responsabilidad | Frontera |
|---|---|---|
| `model` | Tipos del evento, IDs, timestamps, procedencia, errores de dominio | Sin I/O |
| `ingest` | Leer JSONL/log/fixture, limitar tamaño, calcular IDs y hashes, conservar bytes originales | Solo lectura |
| `normalize` | Validar y transformar a un esquema canónico; registrar cada transformación y pérdida | Determinista, sin red |
| `replay` | Ordenar y emitir eventos según una política explícita y un reloj reproducible | Sin reloj de pared |
| `faults` | Aplicar mutaciones declarativas con semilla; conservar antes/después | Solo datos de laboratorio |
| `integrity` | Ejecutar checks por etapa y producir resultados con evidencia | Sin diagnóstico |
| `diagnosis` | Reglas deterministas sobre checks; primera etapa fallida; `BLOCKED`/`UNKNOWN` | Sin IA, sin efectos |
| `storage` | SQLite: originales inmutables, derivados, runs, fault log, checks, diagnósticos, hashes | Transaccional |
| `evidence` | Exportar un bundle reconstruible y verificable | Solo lectura del store |
| `cli` | Composición, validación de argumentos, salida texto/JSON/JUnit | Sin lógica de dominio |

La dirección de dependencias es hacia `model`; `cli` compone. `storage` no conoce la CLI. `diagnosis` no escribe en `storage` directamente: recibe resultados y devuelve un diagnóstico que la composición persiste.

## 4. Flujo y etapas

Etapas canónicas, en orden causal:

1. **`source`** — fixture o fichero de entrada; se registra ruta lógica, hash y tamaño, nunca se modifica.
2. **`ingest`** — se lee, se valida el límite, se asigna identidad y se guarda el original.
3. **`normalize`** — se produce la vista canónica; se anotan transformaciones y campos perdidos.
4. **`replay`** — se ordena con una clave explícita y se materializa la secuencia de replay.
5. **`detect`** *(opcional, Fase 7)* — evaluación Sigma o un stub declarativo; no se implementa ahora.
6. **`integrity`** — checks sobre las salidas de las etapas anteriores.
7. **`diagnosis`** — se calcula el primer fallo probado y se bloquea lo que depende de él.

`faults` no es una etapa lineal: es una capa que se aplica en una frontera declarada (`after_ingest`, `after_normalize`, `after_replay`). Cada mutación tiene un `fault_id`, una semilla y un registro antes/después.

## 5. Invariantes

1. **Original inmutable.** El payload de entrada se guarda antes de normalizar y no se sobrescribe. Cualquier representación derivada apunta a su original.
2. **Identidad separada de representación.** `event_id` identifica el evento lógico; `record_id` identifica una representación concreta (original, normalizada, duplicada o mutada). Un duplicado comparte `event_id`, no `record_id`.
3. **Procedencia explícita.** Cada derivado declara `parent_record_id`, etapa, operación y `fault_id` si aplica.
4. **Replay sin reloj de pared.** La ordenación usa `event_time`, `source.sequence` y `event_id`. `ingest_time` se registra, pero nunca decide el orden.
5. **Determinismo acotado.** Misma entrada + misma configuración + misma versión + misma semilla ⇒ misma secuencia, mismos checks y mismo diagnóstico. La ruta absoluta, el reloj de ingesta y el entorno no forman parte del resultado lógico.
6. **Diagnóstico conservador.** Un fallo aguas arriba bloquea la evaluación aguas abajo; la falta de evidencia produce `UNKNOWN`, no un aprobado.
7. **Hash no es firma.** BLAKE3 detecta cambios accidentales o posteriores; no demuestra autoría ni resiste a quien pueda reescribir el store y el manifiesto.
8. **Sin ejecución de datos.** Los campos de un evento no se interpretan como comandos, rutas de escritura ni expresiones.
9. **Presupuesto de recursos.** Límites de eventos, bytes y tiempo por ejecución; se falla de forma explícita al superarlos.

## 6. Modelo de fallo

Cada checkpoint devuelve uno de estos estados:

| Estado | Significado |
|---|---|
| `PASS` | La comprobación se ejecutó y la evidencia satisface la expectativa. |
| `FAIL` | La comprobación se ejecutó y la evidencia la contradice. |
| `BLOCKED` | No se puede evaluar porque una etapa anterior falló. |
| `UNKNOWN` | La evidencia necesaria no está disponible o no es concluyente. |
| `SKIPPED` | No aplica a esta configuración, declarado explícitamente. |

Regla de diagnóstico: **evidencia antes que inferencia; gana el primer fallo probado**. Si `normalize` falla, `replay`, `detect` y `alert` quedan `BLOCKED`, aunque no sepamos si habrían funcionado.

## 7. Persistencia y evidencia

SQLite en un único fichero, en modo WAL para lectura concurrente limitada. Tablas conceptuales:

- `experiments`, `runs`, `run_config`, `schema_migrations`
- `raw_events` (inmutable), `normalized_events` (derivado), `faults`
- `check_results`, `diagnoses`, `artifacts`, `artifact_hashes`

Los originales se guardan como bytes/texto con su hash. Los derivados se pueden regenerar; aun así se persisten para que el bundle sea reconstruible sin depender de la versión futura del normalizador. Un `run_manifest` enumera configuración, versión, hashes de entrada, semilla y hashes de salida. El bundle exportado incluye un verificador documentado; la firma queda fuera de alcance.

## 8. Seguridad y privilegios

- El procesamiento no requiere root. La captura privilegiada (auditd/eBPF) queda fuera de Fase 1 y se separará en un proceso/etapa distinta.
- Se validan tamaños, rutas y esquemas; se prohíben rutas que escapen del directorio de experimento.
- No se deserializan objetos ejecutables; JSON/YAML se tratan como datos.
- No se cargan extensiones SQLite, no se usa `load_extension`.
- Los logs de error no incluyen secretos; los fixtures deben ser sintéticos o sanitizados.
- No se ejecutan comandos del sistema a partir de campos de eventos.

## 9. Despliegue local

Un binario `aegis` + un directorio de datos (`~/.local/share/aegisrange` por defecto, configurable). SQLite embebido con `rusqlite` y feature `bundled` para no depender de la versión del sistema. Sin Docker obligatorio. La instalación y los comandos previstos están en [local-install.md](local-install.md).

## 10. Decisiones abiertas

- Licencia final del código (`MIT OR Apache-2.0` propuesta).
- Formato exacto de `run_manifest` y del bundle exportado.
- Política de retención y compactación de SQLite.
- Umbral de tamaño por evento y por experimento.
- Integración Sigma: `rsigma` compatible con el toolchain o actualización de Rust; se decide en Fase 7.
