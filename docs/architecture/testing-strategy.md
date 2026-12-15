# Estrategia de pruebas — Fase 0

Estado: **planificada**. En Fase 0 no existe código de producción; no se ha ejecutado ninguna suite de tests del proyecto. Este documento define qué debe demostrar la Fase 1 y cómo.

## 1. Qué debe demostrar el sistema

No basta con que “no pete”. Cada experimento debe demostrar:

1. **Conservación:** el original sigue disponible y su hash coincide.
2. **Determinismo:** misma entrada + configuración + versión + semilla ⇒ mismo resultado lógico.
3. **Atribución:** el primer fallo está localizado en una etapa y enlazado a evidencia.
4. **No contaminación:** los fallos no mutan el original ni afectan a otros runs.
5. **Reproducibilidad del bundle:** se puede verificar y reconstruir el resultado.

## 2. Niveles

| Nivel | Herramienta | Qué cubre |
|---|---|---|
| Unitario | `cargo test` | IDs, timestamps, parseo, transformaciones, checks, prioridad de diagnóstico. |
| Propiedades | `proptest` | Round-trips, estabilidad de IDs, orden total, conservación del original, mutaciones acotadas. |
| Integración | `cargo test` + SQLite temporal | Ingesta→normalización→replay→checks→diagnóstico con fixtures reales. |
| CLI | `assert_cmd` + `predicates` + `tempfile` | Argumentos, exit codes, stdout JSON, errores, rutas. |
| Golden | ficheros JSON normalizados | Salida estable revisada; no se aprueba un golden sin explicar el cambio. |
| Benchmarks | `criterion` | Ingesta, hashing, normalización, replay; comparación con baseline. |
| Seguridad | tests dedicados | Path traversal, tamaño, UTF-8, JSON profundo, claves duplicadas, SQL parametrizado. |
| CI | GitHub Actions | fmt, clippy, test, cargo-deny, gitleaks; sin Docker obligatorio. |

## 3. Matriz mínima de Fase 1

| Área | Caso | Resultado esperado |
|---|---|---|
| Identidad | Mismo raw + misma secuencia | Mismo `event_id`. |
| Identidad | Misma secuencia, raw distinto | `event_id` distinto. |
| Identidad | Normalización o mutación | `event_id` estable; `record_id` nuevo. |
| IDs | 10 000 eventos sintéticos | Sin colisiones; orden reproducible. |
| Timestamps | RFC3339 con `Z`, offset y sin zona declarada | Parseo correcto o error explícito; nunca sustitución silenciosa. |
| Timestamps | Año 1600 / 2300 | `TIMESTAMP_OUT_OF_RANGE`. |
| JSON | UTF-8 inválido, clave duplicada, `NaN`, profundidad 33 | Rechazo con error tipado. |
| Límites | Evento > 1 MiB; experimento > límite | `LIMIT_EXCEEDED`, sin OOM. |
| Fallos | Cada operación del catálogo | `before_hash`/`after_hash` correctos; original intacto. |
| Fallos | Objetivo inexistente | `FAULT_TARGET_NOT_FOUND`; run no aprobado. |
| Fallos | Semilla distinta | Solo cambian las selecciones sembradas, no el orden base. |
| Integridad | Evento eliminado | `EVENT_MISSING` en la etapa correcta. |
| Integridad | Duplicado | `EVENT_DUPLICATED`, dos `record_id`, un `event_id`. |
| Integridad | Campo requerido ausente tras normalizar | `REQUIRED_FIELD_MISSING` en `normalize`; `replay`/`diagnosis` posteriores `BLOCKED`. |
| Integridad | Tipo cambiado | `TYPE_CHANGED`. |
| Integridad | Timestamp desplazado | `TIMESTAMP_SHIFTED` con delta exacto. |
| Diagnóstico | Fallo en `ingest` | No se atribuye a `normalize`; etapas posteriores `BLOCKED`. |
| Diagnóstico | Sin evidencia | `UNKNOWN`, no `PASS`. |
| Diagnóstico | Hipótesis incorrecta | `HYPOTHESIS_MISMATCH`, sin ocultar el resultado real. |
| Determinismo | Dos runs mismos parámetros | `logical_result_hash` idéntico. |
| Determinismo | `TZ` distinto | Resultado idéntico (se usa UTC). |
| Bundle | Exportar y verificar | Todos los hashes coinciden. |
| Bundle | Alterar un byte | `HASH_MISMATCH`. |

## 4. Property-based testing

Propiedades prioritarias:

1. **Original:** para cualquier evento válido, `raw.payload` y `raw.hash` no cambian tras normalizar, mutar o replay.
2. **Identidad:** cambiar solo la etapa o la representación no cambia `event_id`; cambiar la secuencia o el contenido sí.
3. **Orden:** la clave `(event_time, sequence, event_id)` produce una permutación total y estable, sin depender del orden de inserción.
4. **Duplicado:** duplicar `n` veces produce `n+1` representaciones con el mismo `event_id` y `record_id` únicos.
5. **Fallo de campo:** `drop_field` no elimina el campo del original, solo del derivado.
6. **Timestamp:** un desplazamiento `+d` seguido de `-d` recupera el valor original (si no hay saturación).
7. **Normalización:** toda transformación con `loss: true` aparece en el log y es detectable por al menos un check cuando el campo es requerido.
8. **Idempotencia de lectura:** leer dos veces el mismo fixture produce la misma secuencia lógica.

`proptest` 1.12.0 está en mantenimiento pasivo; se usa con propiedades acotadas y casos de regresión fijos. Si deja de compilar o de recibir correcciones, se sustituye por tablas deterministas + `quickcheck`/`arbitrary`, no se parchea el crate.

## 5. Integración y CLI

Cada test de integración crea un directorio temporal y una base SQLite nueva. No comparte estado global. Se prueban:

- `aegis validate <experiment>`: válido, esquema desconocido, hash de dataset incorrecto, fallo/aserción duplicados.
- `aegis run <experiment> --seed N`: salida 0 si todas las aserciones pasan; 1 si hay fallo esperado o no; 2 si el manifiesto/configuración es inválido; 3 si hay error interno/I/O.
- `aegis show <run>`: JSON estable, sin rutas absolutas.
- `aegis export <run>` + `aegis verify <bundle>`: round-trip y detección de manipulación.
- `--data-dir` y `AEGIS_DATA_DIR`: prioridad documentada y testeada.

## 6. Determinismo: cómo se comprueba

1. Ejecutar el mismo experimento dos veces en procesos distintos.
2. Comparar `logical_result_hash` y la salida JSON canónica.
3. Repetir con `TZ=UTC` y `TZ=Europe/Madrid`; no debe cambiar.
4. Repetir con el fixture en otra ruta absoluta; no debe cambiar el hash lógico (sí puede cambiar el manifiesto de origen, que se excluye).
5. Repetir con `HashMap` sustituido por `BTreeMap` en una compilación de prueba; si el resultado cambia, hay orden no determinista.
6. Ejecutar los tests con `--test-threads=1` y en paralelo; no deben interferir.

## 7. Seguridad

- Ruta de dataset con `..` o symlink que escape: rechazo.
- Evento con un campo que parece un comando (`; rm -rf /`): se conserva como dato, nunca se ejecuta.
- JSON con 10 000 claves o anidamiento 1 000: rechazo por límites, no stack overflow.
- SQL: todas las consultas usan parámetros; un test intenta inyectar en un nombre de fuente y verifica que se almacena como texto.
- Bundle: un `.zip`/tar con rutas absolutas o `..` se rechaza al extraer (si se usa compresión; en Fase 1 se prefiere un directorio).
- No se cargan extensiones SQLite; `load_extension` no se habilita.
- No se leen ficheros fuera del directorio del experimento salvo rutas explícitas validadas.

## 8. Rendimiento

Se medirá, no se adivinará:

- 1 000, 10 000 y 100 000 eventos JSONL pequeños (~500 B).
- Throughput de ingesta, normalización, hashing y replay.
- Memoria pico (RSS) y tamaño de SQLite.
- Tiempo de export/verify.

Cada resultado debe registrar: CPU, RAM, SO, kernel, versión de Rust, commit, dataset, tamaño, número de eventos, comando y fecha. Sin esa ficha, una cifra no se publica.

## 9. CI prevista

```text
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo deny check
gitleaks detect --no-git -v
```

`cargo-deny` cubre avisos, licencias, bans y fuentes; no se añade `cargo-audit` en paralelo para evitar redundancia. `trivy` se evalúa solo si se publica una imagen; no hay Docker en Fase 1. No se exige cobertura numérica al inicio: se exige que las rutas críticas tengan tests.

## 10. Estado real en Fase 0

- Suite del proyecto: **no existe / no ejecutada**.
- Benchmarks: **no ejecutados**.
- CI: **no configurada** (el directorio aún no es un repositorio Git).
- Lo único verificable hoy son los documentos y la coherencia de sus ejemplos JSON; el informe final declara esta limitación.
