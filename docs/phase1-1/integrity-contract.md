# Contrato de integridad para Fase 2

- **Estado:** contrato aprobado documentalmente; **no implementado**.
- **Decisiones fuente:** [ADR-0011](../decisions/0011-original-bytes-and-jsonl-contract.md) (bytes, framing, límites, hash, reanudación, errores) y [ADR-0013](../decisions/0013-safe-dataset-path-resolution.md) (rutas).
- **Regla:** este documento resume el contrato operativo. Si hay duda, manda el ADR.

## 1. Tres capas que no se mezclan

| Capa | Qué es | Garantía |
|---|---|---|
| **Bytes originales** | `raw_payload_bytes = file[payload_start..payload_end]` | Evidencia canónica. Nunca se decodifica con pérdida, se normaliza ni se reescribe. |
| **Envelope AEGIS** | Documento JSON v0.1 con `original.text`, IDs y procedencia | Describe el evento; `original.text` es una vista UTF-8, **no** sustituye a los bytes. |
| **Derivado** | Interpretación, campos normalizados, transformaciones y hashes | Se deriva de los bytes, conserva su referencia y tiene `record_id` propio. |

Prohibiciones:

- `String::from_utf8_lossy` no puede crear, comparar ni persistir evidencia original. Solo vale para mensajes efímeros.
- Un payload con UTF-8 inválido conserva sus bytes exactos. En JSONL se rechaza (`RECORD_UTF8_INVALID`) sin reemplazar bytes por `U+FFFD`.
- Un formato binario futuro se declara con `media_type`; no se adivina charset.
- El envelope v0.1 no se amplía silenciosamente para referenciar blobs: si hace falta, será `v0.2`.

## 2. Framing JSONL

Un registro es una línea delimitada por `LF`; el terminador es framing, no payload.

| Campo | Definición |
|---|---|
| `payload_start` | Offset absoluto 0-based del primer byte del payload. |
| `payload_len` | Bytes exactos del payload, sin terminador. |
| `payload_end` | `payload_start + payload_len`. |
| `terminator` | `LF`, `CRLF` o `NONE` (último registro sin salto). |
| `next_offset` | `payload_end` si `NONE`; si hay terminador, bytes posteriores a él. |
| `line_number` | Línea física 1-based. |
| `record_index` | Índice 0-based de registros emitidos; no cuenta líneas vacías. |
| `reader_sequence` | Secuencia 0-based del lector cuando la fuente no declara una. |
| `raw_payload_bytes` | `file[payload_start..payload_end]`. |

Reglas:

- **LF:** `0x0A` termina el registro; no pertenece al payload.
- **CRLF:** si el byte anterior al `LF` es `0x0D`, ambos forman el terminador y ninguno pertenece al payload. Un `CR` aislado antes de EOF es payload.
- **Último registro sin salto:** EOF con payload no vacío emite un registro `NONE`. EOF justo después de un terminador no crea un registro vacío extra.
- **Líneas vacías:** `payload_len == 0` no es registro; se cuentan en `empty_lines` con offset y terminador. Una línea con espacios, tabuladores o `CR` es payload no vacío y fallará el parseo JSON.
- **Registro final incompleto:** JSON truncado es `RECORD_JSON_INVALID`, con sus bytes conservados. Solo se clasifica como `DATASET_TRUNCATED` si el manifiesto declara un tamaño/hash esperado que no coincide.
- **BOM:** no se elimina en silencio; se rechaza el dataset.
- LF y CRLF con el mismo contenido tienen el mismo `payload_hash` pero distinto `terminator`, `next_offset` y `dataset_hash`.

## 3. Límites iniciales

Configurables por experimento/CLI, registrados en el manifiesto del run y no modificables entre reintentos del mismo run.

| Límite | Valor inicial | Motivo |
|---|---:|---|
| `max_record_bytes` | 1 048 576 (1 MiB) | Igual al límite del validador; buffer acotado. |
| `max_dataset_bytes` | 268 435 456 (256 MiB) | Acota un run de laboratorio; hay 379 GB libres en el equipo de desarrollo. |
| `max_records` | 100 000 | Orden de magnitud de Fase 0; evita millones de registros mínimos. |
| `read_buffer_bytes` | 65 536 (64 KiB) | Streaming; memoria O(registro), no O(dataset). |
| `max_json_depth` | 128 niveles de parser | Límite efectivo de `serde_json` (125 arrays OK, 126 rechazado). |

Se lee como máximo `max_record_bytes + terminador + 1` por registro; al superarlo se emite `RECORD_TOO_LARGE` con offset y no se carga el resto. No se promete un RSS total duro: se medirá en Fase 2.

## 4. Hashing e identidad

Se elige **BLAKE3** para Fase 2, condicionado a compilarlo y medirlo en Rust 1.91.1; **no se implementa en Fase 1.1**. Todos los dominios están versionados.

| Concepto | Definición | Qué prueba |
|---|---|---|
| `payload_hash` | `BLAKE3-256("aegis.raw.payload.v1\0" || raw_payload_bytes)` | Contenido exacto del payload; no incluye terminador ni posición. |
| `dataset_hash` | `BLAKE3-256("aegis.raw.file.v1\0" || bytes del fichero, con terminadores)` | Fichero completo y framing; detecta CRLF/LF. |
| Hash de representación | `BLAKE3-256("aegis.repr.v1\0" || bytes de la representación)` | Contenido derivado; nunca se presenta como hash del original. |
| `event_id` | `evt_` + 128 bits hex de `BLAKE3("aegis.event-id.v1\0" || source_key || u64be(sequence) || payload_hash)` | Identidad lógica: mismo contenido en posiciones distintas tiene distinto `event_id`; misma fuente/secuencia/contenido da el mismo. |
| `record_id` | `rec_` + 128 bits según ADR-0004/0010 (event_id, etapa, clase de revisión, ordinal, hash de representación) | Representación concreta. |

- La secuencia usa la de la fuente si existe (`sequence_origin = source`); si no, la del lector (`reader`). `record_index` y offsets se guardan aparte.
- Hex completo de 64 caracteres para hashes; 32 para IDs truncados.
- Manifiesto: `hash_algorithm = "blake3-256"`, `hash_contract = "aegis.raw.v1"`. Cambiar dominio/orden/campos exige `v2`.
- **Integridad no es autenticidad:** sin firma, clave ni anclaje externo, quien controle store y manifiesto puede reescribir ambos.

## 5. Reanudación determinista

Checkpoint mínimo:

```text
dataset_id, config_fingerprint, schema_version, hash_contract,
next_offset, record_index, reader_sequence,
prefix_hash, last_record_hash (o null), completed, dataset_hash (solo al completar)
```

Procedimiento:

1. Abrir con la resolución segura de ADR-0013 y la misma configuración; si cambia `config_fingerprint`, rechazar.
2. Leer y hashear `[0, next_offset)` en streaming; debe igualar `prefix_hash` (`"aegis.raw.prefix.v1\0" || bytes`). Un cambio anterior invalida la reanudación.
3. Continuar en `next_offset` con los mismos contadores; no recalcular `record_index` desde el número de línea.
4. Al llegar a EOF, comparar `dataset_hash`; si difiere de un run completado previo, el dataset cambió.
5. Persistir el checkpoint en la **misma transacción** que el lote de evidencia. Un fallo entre ambos no deja un checkpoint que afirme datos no guardados.

No se usan `mtime`, `inode` ni tamaño como prueba de integridad.

## 6. Errores y atomicidad

Política inicial fail-closed y fail-fast: al primer error, el run queda `FAILED` con código, offset, línea, longitud y hash de los bytes disponibles. Los registros completos anteriores pueden conservarse como evidencia del run fallido, pero no pasan a normalización/replay. No se omite un registro en silencio.

| Condición | Código propuesto | Comportamiento |
|---|---|---|
| JSON malformado/truncado | `RECORD_JSON_INVALID` | Conservar bytes del registro; fallar; no avanzar checkpoint más allá. |
| UTF-8 inválido o BOM | `RECORD_UTF8_INVALID` | Igual; bytes disponibles; nunca `from_utf8_lossy`. |
| Registro demasiado grande | `RECORD_TOO_LARGE` | Detectar con `max+1`; reportar offset/límite; fallar. |
| Dataset demasiado grande | `DATASET_TOO_LARGE` / `DATASET_TOO_MANY_RECORDS` | Detectar por contadores; fallar; no procesar exceso. |
| Error de E/S | `READ_IO_ERROR` | Fallar; no tratar como EOF; no avanzar checkpoint. |
| Tamaño/hash esperado no coincide | `DATASET_TRUNCATED` / `DATASET_HASH_MISMATCH` | Fallar; no reutilizar como completo. |
| Dataset vacío | — | Válido: 0 registros; los checks posteriores deciden. |
| Línea vacía | — | Contabilizar; no es registro ni error por defecto. |

Un fallo al escribir evidencia es error del run, no del registro; no se confirma checkpoint. Los mensajes incluyen `record_index`, `line_number`, `payload_start` y código, nunca el contenido completo.

## 7. Resolución segura de rutas (Fase 2)

`dataset.path` validado léxicamente **no autoriza** ninguna apertura. Reglas de ADR-0013:

1. **Raíz explícita** de confianza abierta como descriptor de directorio (`--datasets-root` o configuración); no se infiere de cwd, `HOME` ni entorno.
2. Ruta siempre relativa a esa raíz; rechazar absolutas, prefijos de unidad, `..`, componentes vacíos, `\`, NUL y controles C0/C1/DEL; rechazar `.` a secas, terminador `/` y componentes no normales.
3. Sin expansión de `~`, variables, `%xx`, comodines ni `:`.
4. En Linux: recorrer componentes con `openat(dirfd, nombre, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_DIRECTORY en intermedios)`; el último con `O_NOFOLLOW`; verificar con `fstat` que es fichero regular. No hacer `stat` y luego `open` por nombre.
5. Preferir `openat2` con `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS` si el kernel lo soporta; fallback por componentes; si no se puede garantizar, fallar explícitamente.
6. Rechazar cualquier symlink en la ruta relativa. La raíz es el único punto de confianza.
7. TOCTOU: validar y abrir son una sola operación sobre descriptores; nunca reabrir por nombre.
8. Rechazar directorios, FIFOs, sockets, dispositivos y `/proc` mágicos; el dataset debe ser fichero regular.
9. Hard links y montajes dentro de la raíz quedan dentro del límite de confianza administrativo; el hash detecta cambios de contenido, no confinamiento.
10. Errores previstos: `ROOT_NOT_DIRECTORY`, `PATH_INVALID`, `PATH_ESCAPE`, `SYMLINK_REJECTED`, `NOT_REGULAR_FILE`, `OPEN_IO_ERROR`. Solo Linux en la implementación inicial; no se promete compatibilidad Windows. Las llamadas POSIX se harán con una dependencia auditada (`rustix`/`nix` a evaluar) sin `unsafe` propio.

## 8. Qué debe demostrar Fase 2 antes de confiar en esto

- Lector binario streaming con tests de LF/CRLF/NONE, offsets, líneas vacías, BOM, UTF-8 inválido, truncado, límites exactos, reanudación con prefijo alterado y hashes.
- Implementación del resolvedor de rutas con tests de symlink, `..`, rutas absolutas, TOCTOU y directorios.
- Compilación y medición de BLAKE3 en Rust 1.91.1.
- Ninguna de estas piezas se implementa en Fase 1.1.
