# ADR-0011 — Contrato de bytes originales, framing JSONL, límites, hash y reanudación

- **Estado:** aceptada para Fase 2 (contrato; no implementada todavía)
- **Fecha:** 2026-12-14
- **Sustituye en parte:** ADR-0004 (hash de bytes exactos) y ADR-0010 (aclaración de que `original.text` no es evidencia de bytes)
- **Relacionada:** ADR-0013 (resolución segura de rutas)

## Contexto

La auditoría de Fase 1 demostró que `original.text: String` conserva el valor Unicode, pero no los bytes exactos del fichero: un envelope de 397 bytes pasó a 395 al reserializarse. También se confirmó que `serde_json::Value` pierde las claves duplicadas y que el validador no es un lector JSONL. Para que la Fase 2 no empiece con una garantía falsa, hace falta un contrato previo, implementable y comprobable.

Este ADR **no implementa** lectura, almacenamiento, hashing ni resolución de rutas. Define qué deberá cumplir la implementación.

## Decisión

### A. Tres capas distintas que nunca se mezclan

1. **Bytes originales de un registro (`raw_payload_bytes`).** La secuencia exacta de bytes del payload, sin decodificar, normalizar, reescribir ni sustituir. Es la única evidencia de entrada.
2. **Envelope AEGIS.** Documento JSON que describe el evento y su procedencia. En Fase 1 incluye `original.text` para poder validar fixtures; **ese texto no es la evidencia de bytes** de una ingestión real.
3. **Representación normalizada/derivada.** Interpretación tipada, transformaciones, campos normalizados y hashes. Se deriva de la capa 1 y conserva su referencia; nunca la sustituye.

Un `original.text` futuro solo puede ser una **vista de texto** derivada de `raw_payload_bytes`, marcada como tal. La evidencia canónica será un blob de bytes (o su almacenamiento direccionado por hash) más metadatos de longitud, offset y hash.

Reglas:

- Prohibido usar `String::from_utf8_lossy` para construir, comparar o almacenar evidencia original. Solo puede usarse para mensajes de diagnóstico efímeros, nunca persistidos como original.
- Un payload con UTF-8 inválido conserva sus bytes tal cual; no se reemplazan por `U+FFFD`. Para `dataset.format = "jsonl"` la política es **fail-closed**: el registro se rechaza como JSON inválido y el run falla (sección F).
- Un charset distinto de UTF-8 no se adivina. Si se soporta en el futuro, será un formato declarado y una transformación derivada, no una mutación del original.
- Datos binarios: el modelo de evidencia usa bytes y `media_type`; nunca un `String`. Para JSONL, un payload binario no es JSON válido; se rechaza sin pérdida de los bytes almacenados. No se implementa decodificación base64 en Fase 2 salvo que un formato futuro lo declare.

### B. Framing JSONL

Un dataset JSONL es una secuencia de registros separados por `LF` (`0x0A`). El terminador es **framing**, no payload.

| Concepto | Definición |
|---|---|
| `payload_start` | Offset absoluto en bytes del primer byte del payload (0-based). |
| `payload_len` | Número exacto de bytes del payload, sin terminador. |
| `payload_end` | `payload_start + payload_len`. |
| `terminator` | `LF`, `CRLF` o `NONE` (último registro sin salto). |
| `next_offset` | `payload_end` si `NONE`; si hay terminador, offset posterior al terminador. |
| `line_number` | Línea física 1-based (cada terminador incrementa). |
| `record_index` | Índice 0-based de registros emitidos (sin contar líneas vacías). |
| `reader_sequence` | Secuencia monótona 0-based asignada por el lector cuando no existe una secuencia de origen. |
| `raw_payload_bytes` | Bytes `[payload_start, payload_end)`, exactamente. |

Reglas de delimitación:

- **LF:** termina el registro. El byte `LF` no pertenece al payload.
- **CRLF:** si el byte inmediatamente anterior a `LF` es `CR` (`0x0D`), el par `CRLF` es el terminador y ninguno de los dos bytes pertenece al payload. El `CR` anterior a ese par, si existe, es payload; un `CR` aislado seguido de EOF es payload, no terminador.
- **Último registro sin salto:** un EOF con payload no vacío cierra un registro con `terminator = NONE`. Un EOF inmediatamente posterior a un terminador no crea un registro vacío adicional.
- **Líneas vacías:** una línea con `payload_len == 0` es una línea vacía, no un registro. Se omiten de `record_index`/`reader_sequence`, pero **se contabilizan** en el manifiesto con offset y terminador (`empty_lines`); no se ignoran en silencio. Una línea solo con espacios, tabuladores o `CR` es payload no vacío y fallará el parseo JSON.
- **Línea final incompleta:** si el último registro tiene JSON sintácticamente incompleto, es un error de registro (`RECORD_JSON_INVALID`) y sus bytes permanecen como evidencia. No se confunde con un fichero truncado por el sistema (sección F).
- **BOM:** no se elimina silenciosamente. Un BOM UTF-8 al inicio produce `RECORD_UTF8_INVALID`/`RECORD_JSON_INVALID` según la clasificación; la política inicial es rechazar el dataset.

Un CRLF y un LF producen el mismo `raw_payload_bytes`, pero distinto `terminator` y distinto `next_offset`. El hash del fichero completo (sección D) cubre el framing; el hash del payload no.

### C. Límites iniciales

Todos son configurables por experimento/CLI y se registran en el manifiesto del run. Los valores son bytes exactos, no unidades ambiguas.

| Límite | Valor inicial | Justificación |
|---|---:|---|
| `max_record_bytes` (payload) | 1 048 576 (1 MiB) | Coincide con el límite por defecto del validador; cubre con holgura eventos de seguridad típicos y permite un buffer acotado en el portátil de 30 GiB. |
| `max_dataset_bytes` | 268 435 456 (256 MiB) | Acota una ingesta de laboratorio de decenas de miles de eventos sin acercarse al disco disponible (379 GB libres en la inspección inicial). |
| `max_records` | 100 000 | Coincide con el orden de magnitud diseñado en Fase 0; evita que un fichero pequeño con millones de líneas vacías o mínimas domine el run. |
| `read_buffer_bytes` | 65 536 (64 KiB) | Buffer de lectura streaming; la memoria de un registro es O(`max_record_bytes`), no O(tamaño del dataset). |
| `max_json_depth` | 128 niveles del parser | Límite efectivo de `serde_json` (125 arrays anidados aceptados, 126 rechazados en la medición de Fase 1.1); no se desactiva. |

No se promete un límite duro de RSS total: el presupuesto de memoria es el buffer de lectura más el registro actual y las estructuras de índice; se medirá en Fase 2. Un límite configurable mayor debe quedar registrado; no se permite cambiarlo entre reintentos de un mismo run.

Detección de excesos: se lee como máximo `max_record_bytes + terminador + 1` bytes por registro; al superar el límite se emite `RECORD_TOO_LARGE` con offset inicial sin cargar el resto en memoria. Los límites de dataset se comprueban por contadores incrementales.

### D. Hashing e identidad

Se elige **BLAKE3** (crate `blake3` 1.8.9; licencia `CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception`) para Fase 2, pero **no se implementa en Fase 1.1**. La decisión está condicionada a compilarlo y medirlo en Rust 1.91.1.

Separación de conceptos:

- **Hash de evidencia (`payload_hash`):** BLAKE3-256 completo (32 bytes) de `"aegis.raw.payload.v1\0" || raw_payload_bytes`. Identifica el contenido exacto; no incluye el terminador ni la posición.
- **Hash de fichero (`dataset_hash`):** BLAKE3-256 de `"aegis.raw.file.v1\0" || todos los bytes del fichero, incluidos terminadores`; cubre el framing y detecta cambios de CRLF/LF.
- **Hash de representación:** el de los bytes de la representación derivada, con su propio dominio de versión (`aegis.repr.v1\0`), nunca presentado como hash del original.
- **Identificador lógico (`event_id`):** `evt_` + 128 bits hexadecimales de `BLAKE3("aegis.event-id.v1\0" || source_key || u64be(sequence) || payload_hash)`, donde `source_key` identifica kind/name y `sequence` es la secuencia de origen o de lector. Es una **función de identidad**, no un hash de evidencia: dos posiciones distintas con el mismo contenido tienen el mismo `payload_hash` pero distinto `event_id`; el mismo contenido en la misma posición de origen produce el mismo `event_id`.
- **Identificador de representación (`record_id`):** se deriva como en ADR-0004/0010 (event_id, etapa, clase de revisión, ordinal y hash de la representación), con 128 bits y prefijo `rec_`. Sigue siendo opaco para el validador de Fase 1.
- **Secuencia:** si el origen declara una secuencia propia se usa esa (`sequence_origin = source`); si no, el lector asigna `reader_sequence` (`sequence_origin = reader`). El `record_index` y los offsets siempre se conservan aparte.

Versionado: cada dominio incluye `v1`; cambiar bytes hasheados, orden de campos o dominio exige `v2` y versión nueva de esquema/manifiesto. Los hashes completos se almacenan en hexadecimal de 64 caracteres; los IDs truncados, en 32. El procedimiento se documenta en el manifiesto (`hash_algorithm = "blake3-256"`, `hash_contract = "aegis.raw.v1"`).

**Integridad no es autenticidad.** Un hash detecta cambios accidentales o comparaciones contra un valor de confianza previo; no impide que quien controle el store y el manifiesto reescriba ambos. No hay firma, clave ni anclaje externo en esta fase.

### E. Reanudación determinista

Un checkpoint de ingesta contiene, como mínimo:

```text
dataset_id, config_fingerprint, schema_version, hash_contract,
next_offset (bytes), record_index, reader_sequence,
prefix_hash (BLAKE3 de "aegis.raw.prefix.v1\0" || bytes [0, next_offset)),
last_record_hash (o null), completed (bool), dataset_hash (solo al completar)
```

Para reanudar:

1. Se abre el dataset con la resolución segura de ADR-0013 y la misma configuración; si cambia `config_fingerprint`, se rechaza el checkpoint.
2. Se leen y hashean los bytes `[0, next_offset)` en streaming; el resultado debe igualar `prefix_hash`. Un cambio antes del checkpoint invalida la reanudación.
3. Se continúa desde `next_offset` con los mismos contadores. El registro siguiente usa el `record_index`/secuencia guardados; no se recalcula desde el número de línea.
4. Al llegar a EOF se calcula `dataset_hash` sobre el fichero completo. Si no coincide con el de un run completado previo, el dataset cambió: se rechaza reutilizar ese run como idéntico. Cambios posteriores al checkpoint se detectan aquí, no antes.
5. El checkpoint se persiste en la **misma transacción** que el lote de registros/evidencia al que representa. Un fallo entre ambos no debe dejar un checkpoint que afirme haber ingerido datos no guardados.

No se usa `mtime`, `inode` ni tamaño como prueba de integridad. Un checkpoint no es una frontera de seguridad: es estado de reanudación verificable por hash.

### F. Errores y atomicidad

Códigos de error de ingestión propuestos (se definirán en el esquema de errores de Fase 2; no se añaden al CLI de validación ahora):

| Condición | Código | Comportamiento |
|---|---|---|
| JSON malformado o truncado en un registro | `RECORD_JSON_INVALID` | Se conservan los bytes del registro; el run falla; no se normaliza ni se avanza el checkpoint más allá del registro. |
| UTF-8 inválido o BOM | `RECORD_UTF8_INVALID` | Igual; bytes crudos disponibles para inspección; nunca `from_utf8_lossy`. |
| Registro supera `max_record_bytes` | `RECORD_TOO_LARGE` | Se detecta al leer `max+1`; se reporta offset y límite; no se carga el resto; run falla. |
| Dataset supera bytes o registros | `DATASET_TOO_LARGE` / `DATASET_TOO_MANY_RECORDS` | Se detecta por contadores; run falla; no se procesa el exceso. |
| Error de E/S durante la lectura | `READ_IO_ERROR` | Run falla; no se interpreta como EOF limpio; no se avanza el checkpoint. |
| Fichero declarado con tamaño/hash esperado y no coincide | `DATASET_TRUNCATED` / `DATASET_HASH_MISMATCH` | Run falla; no se reutiliza como completo. Sin tamaño/hash declarado, un último registro JSON incompleto se clasifica como `RECORD_JSON_INVALID`, no se adivina truncamiento. |
| Dataset vacío (0 bytes) | — | Válido: 0 registros, 0 bytes; los checks posteriores deciden si es aceptable. |
| Línea vacía | — | Se contabiliza como `empty_line`; no es registro ni error por defecto. |

Política inicial **fail-closed y fail-fast**: ante el primer error de registro, el run queda `FAILED`, con el primer error, offset, línea, longitud y hash de los bytes disponibles. Los registros completos anteriores pueden conservarse como evidencia de un run fallido, pero no se presentan como dataset ingerido con éxito ni pasan a normalización/replay. No se omite un registro malformado en silencio.

Un fallo de disco al escribir evidencia es un error del run, no del registro; no se confirma checkpoint. Los errores parciales se reportan siempre con `record_index`, `line_number`, `payload_start` y código; nunca con el contenido completo en el mensaje de error.

## Consecuencias

- Fase 2 deberá añadir un lector binario streaming y un almacén de bytes; el validador de envelopes de Fase 1 no se reutiliza como lector de datasets.
- El envelope v0.1 no gana campos nuevos por este ADR; si se necesita un envelope que referencie blobs de bytes, se hará en una versión nueva del esquema.
- Los tests de Fase 2 deberán cubrir LF/CRLF/NONE, líneas vacías, offsets, BOM, UTF-8 inválido, truncado, límites exactos, reanudación con prefijo alterado y hashes de fichero.
- La decisión de BLAKE3 queda condicionada a compilación y medición; si falla en Rust 1.91.1 se revisa el ADR antes de implementar.

## Evidencia

Auditoría `docs/audits/PHASE1-TECHNICAL-AUDIT.md` (AUDIT-001); ADR-0004; ADR-0010; medición de Fase 1 (envelope 397→395 bytes); `docs/phase1-1/integrity-contract.md`.
