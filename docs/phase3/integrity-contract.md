# Fase 3 — Contrato de integridad y hashing

**Fecha:** 2026-12-15  
**Algoritmo:** BLAKE3-256 (`blake3` 1.8.9), representación `blake3:` + 64 hex minúscula.  
**Contrato:** `aegis.raw.v1`; esquema de almacén `aegis.store/v1`.

## 1. Capas

1. **Bytes originales:** payload exacto de cada registro (sin terminador). No se normaliza UTF-8, espacios, orden de claves, escapes, números ni Unicode.
2. **Envelope/framing:** terminador (`LF`/`CRLF`/`NONE`), offsets, línea, índice de registro y línea vacía. El terminador no es payload.
3. **Derivado:** interpretación/validación y metadatos; no sustituye a los bytes originales.

`payload_len` y `payload_end` excluyen el terminador; `next_offset = payload_end + terminator_len`. `bytes_processed` del reporte coincide con `next_offset` del último frame procesado.

## 2. Dominios y codificaciones

`u64be(x)` = 8 bytes big-endian. `lenprefixed(x) = u64be(len(x)) || x`.

| Función | Bytes hasheados | Devuelve |
|---|---|---|
| `payload_hash(payload)` | `"aegis.raw.payload.v1\0" || payload` | `blake3:<hex>` |
| `record_hash(payload, term)` | `"aegis.raw.evidence.v1\0" || u64be(len(payload)) || payload || code(term)` | `blake3:<hex>` |
| `prefix_hash(bytes[0..n])` | `"aegis.raw.prefix.v1\0" || bytes[0..n]` | `blake3:<hex>` |
| `config_fingerprint(limits)` | `"aegis.config.v1\0" || u64be(max_file) || u64be(max_record) || u64be(max_records) || lenprefixed("aegis.store/v1") || lenprefixed("aegis.raw.v1") || lenprefixed("blake3-256") || lenprefixed("json-depth-containers-127")` | `blake3:<hex>` |
| `ingestion_id(path, config)` | `"aegis.ingestion.v1\0" || lenprefixed(path) || lenprefixed(config)`; primeros 16 bytes hex | `ing_` + 32 hex |

Códigos de terminador: `NONE=0`, `LF=1`, `CRLF=2`.

- El dominio y la longitud explícita evitan concatenaciones ambiguas (`"ab"+"c"` vs `"a"+"bc"`).
- El terminador cambia `record_hash` y `prefix_hash`, no `payload_hash`.
- Un espacio o escape distinto cambia `payload_hash`; dos JSON semánticamente iguales con bytes distintos no son la misma evidencia.
- `read_buffer_bytes` no entra en `config_fingerprint` (no altera evidencia).
- Un payload vacío no es un registro; las líneas vacías se hashean solo dentro del prefijo por sus bytes de terminador.

## 3. Vectores fijados en pruebas

Vector oficial BLAKE3 de entrada vacía:

```text
af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262
```

Vectores dorados del contrato (`tests/hashing_api.rs`):

| Entrada | Hash |
|---|---|
| `payload_hash(b"")` | `blake3:20bb4e377fc8217b7cc0aa41722653fba1579e504945762723b049d56833e7d5` |
| `record_hash(b"", LF)` | `blake3:d061f091f404a8fc35271e68603a4b8e30f995de43ad68895916731cc47b925a` |
| `prefix_hash(b"")` | `blake3:29ede5e36c4850e0e47b70bb1f089588a8d213f75b420203501b73946be22be9` |
| `payload_hash(b"{\"a\":1}")` | `blake3:8b05ec84830144959bef9cccec3bbe3002a45fc411877653e18054971312d799` |
| `record_hash(b"{\"a\":1}", NONE)` | `blake3:5552b71dd15e1baea0c284762916317add9111cf1d77b587af979c2d46bf7af1` |
| `prefix_hash(b"x\n")` | `blake3:5fee848aafcf1e62f4021a34ca2fa17170f9d2d6c1e74f83508c0b1899cadee4` |

Cambiar dominio, orden, codificación o algoritmo exige una versión nueva del contrato (`aegis.raw.v2`/`aegis.store/v2`) y no reinterpretar filas v1.

## 4. Hash frente a autenticidad

BLAKE3 sin clave es una función de integridad, **no** una firma ni MAC. Detecta:

- bytes modificados en payload o terminador frente a hashes almacenados;
- incoherencia entre evidencia, checkpoint y metadatos;
- corrupción accidental o edición parcial de la base.

**No** detecta a un atacante con control de escritura de la base que reescriba coordinadamente payload, hashes, checkpoint y prefijo. No hay autenticación de usuarios ni clave; queda fuera de Fase 3 (ver [security-review.md](security-review.md)).

## 5. Verificación sin reparación

`store verify` recalcula y compara; nunca escribe hashes, bytes ni checkpoints. Resultado estructurado:

| Estado | Exit | Códigos de ejemplo |
|---|---:|---|
| `intact` | 0 | — |
| `corrupt` | 13 | `RECORD_PAYLOAD_HASH_MISMATCH`, `RECORD_EVIDENCE_HASH_MISMATCH`, `RECORD_PAYLOAD_LENGTH_MISMATCH`, `INVALID_TERMINATOR_VALUE`, `STORE_CORRUPT` |
| `metadata_inconsistent` | 14 | `RECORD_COUNT_MISMATCH`, `EMPTY_LINE_COUNT_MISMATCH`, `FRAME_OFFSET_MISMATCH`, `FRAME_LINE_MISMATCH`, `RECORD_INDEX_MISMATCH`, `CHECKPOINT_OFFSET_MISMATCH`, `INGESTION_STATUS_INCONSISTENT` |
| `checkpoint_invalid` | 15 | `MISSING_CHECKPOINT`, `CHECKPOINT_PREFIX_HASH_MISMATCH`, `CHECKPOINT_LAST_RECORD_MISMATCH`, `CHECKPOINT_CONFIG_MISMATCH` |
| `incompatible_version` | 12 | `STORE_INCOMPATIBLE_VERSION` |
| `storage_access_error` | 3 | `STORE_NOT_INITIALIZED`, `STORE_IO_ERROR` |

La prioridad del estado global es `corrupt` > `checkpoint_invalid` > `metadata_inconsistent` > `intact`. Una ingestión `failed` con registro inválido puede ser `intact` estructuralmente (evidencia y checkpoint coherentes) sin ser `complete`.
