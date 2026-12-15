# Fase 3 — Diseño: evidencia persistente e integridad

**Fecha:** 2026-12-15  
**Alcance:** ingerir JSONL, conservar bytes exactos por registro, hashear con BLAKE3 versionado, persistir en SQLite, mantener checkpoints atómicos, reanudar de forma verificada y detectar corrupción. **No** implementa replay, inyección de fallos, diagnóstico, Sigma, Tokio, REST, dashboard, cloud ni firma.

## 1. Arquitectura

Módulos nuevos, síncronos, sin `unsafe` propio:

```text
aegis ingest --root DIR --store DB REL_PATH
  DatasetRoot::open -> open_file          (rutas seguras, Fase 2)
  Store::open                             (metadatos/contrato del almacén)
  Store::ingest_file
    reanudación? verificar checkpoint + prefijo fuente
    JsonlReader::with_start               (frame streaming, offsets)
    interpret_payload                     (UTF-8/JSON/ValidDocument, Fase 1-2)
    hashing::payload_hash / record_hash / PrefixHasher
    transacción SQLite: evidence + checkpoint (+ estado)
  StoreIngestOutcome -> texto/JSON
```

- `src/hashing.rs`: contrato de hashes versionado y fingerprints; sin SQLite.
- `src/store.rs`: esquema, transacciones, ingestión persistente, checkpoints, verificación, inspección.
- `src/jsonl.rs`: añade `with_start` (reanudación) y bytes/códigos de terminador; sigue sin conocer JSON.
- `src/ingest.rs`: sin cambios de comportamiento; expone helpers `pub(crate)` para issues/report.
- `src/cli.rs`: `--store` en ingest y subcomandos `store init|verify|inspect`.

## 2. Modelo de evidencia

| Concepto | Definición |
|---|---|
| Registro | Frame JSONL no vacío: payload exacto (sin terminador), offsets, línea, índice, terminador, estado de validación, issue opcional, hashes |
| Payload | Bytes exactos UTF-8/JSON del registro; nunca se reserializa ni normaliza |
| Terminador | `LF`, `CRLF` o `NONE`; metadato de framing y parte del hash de evidencia; no forma parte del payload |
| Línea vacía | Frame sin payload; se persiste con línea, offset y terminador para reconstrucción exacta |
| Ingestión | Ejecución lógica identificada por `ingestion_id`, ligada a un `dataset_path` y configuración semántica |
| Evidencia | Filas de `records` + `empty_lines` + checkpoint que describen el prefijo procesado |
| Prefijo procesado | Bytes `[0, next_offset)` del archivo fuente original, incluyendo terminadores y líneas vacías |

Los bytes originales se recuperan de `records.payload` / `empty_lines`; concatenando frames ordenados por offset y añadiendo el terminador de cada uno se reconstruye el prefijo sin ambigüedad.

## 3. Identidad

- **Dataset lógico:** `dataset_path` relativo validado por `DatasetRoot::open_file`; único en el almacén.
- **Ejecución:** `ingestion_id` determinista de `dataset_path` + `config_fingerprint` (BLAKE3, 128 bits hex, prefijo `ing_`).
- **Configuración semántica:** `max_file_bytes`, `max_record_bytes`, `max_records`, versiones de esquema/contrato/hash y contrato de profundidad; `read_buffer_bytes` queda excluido.
- **Integridad de contenido:** hashes por registro y hash del prefijo; `initial_source_size` es solo metadato para detectar cambios de longitud en reanudación.
- Sin timestamps ni rutas absolutas en identidad, consultas o salida.

## 4. Estados de ingestión

| Estado | `complete` | Significado | Reintento misma ruta/config |
|---|---:|---|---|
| `in_progress` | 0 | Prefijo persistido, sin EOF; interrumpida o con `RECORD_TOO_LARGE` | Reanuda si fuente y checkpoint coinciden |
| `complete` | 1 | EOF alcanzado y todo el archivo persistido | Rechaza `INGESTION_ALREADY_COMPLETE` (18) |
| `failed` | 0 | Registro inválido persistido como evidencia terminal | Rechaza `INGESTION_PREVIOUSLY_FAILED` (19) |

Un registro inválido (UTF-8, JSON, duplicado, profundidad, esquema) se guarda con sus bytes exactos, `validation_status='invalid'`, código/mensaje y checkpoint en la misma transacción; la ingestión queda `failed`. Un `RECORD_TOO_LARGE` no se persiste (no hay payload completo dentro del límite): se reporta el issue, el lote previo se confirma y la ingestión sigue `in_progress`.

## 5. Transacciones y durabilidad

- SQLite con `foreign_keys=ON`, `journal_mode=WAL`, `synchronous=FULL`, `busy_timeout=5s`.
- Lotes de hasta 256 frames. Cada lote es una transacción que inserta filas de evidencia y actualiza checkpoint/estado; error de base → rollback del lote.
- Un error fatal de lectura/límite de dataset cierra el lote anterior (checkpoint coherente) y devuelve error sin marcar completo.
- El cierre abrupto entre transacciones deja un prefijo `in_progress` verificable y reanudable.

## 6. Verificación e inspección

`Store::verify` abre el almacén, valida `schema_meta`, recorre ingestiones ordenadas y comprueba: hashes recalculados, longitudes/offsets/líneas/índices, terminadores, contadores, checkpoint, prefijo reconstruido, último hash y coherencia de estado. No modifica la base. `Store::inspect` devuelve metadatos y resúmenes sin payloads.

## 7. CLI

```console
aegis store init <STORE>
aegis ingest --root <DIR> --store <STORE> [--format text|json] [límites] <REL_PATH>
aegis store verify <STORE> [--format text|json]
aegis store inspect <STORE> [--format text|json]
```

Sin `--store`, `aegis ingest` conserva exactamente su salida y códigos de Fase 2. `store verify` emite un reporte estructurado (`status`, `issues`) también cuando falla la apertura.

## 8. Fuera de alcance

Sin replay, fault injection, alteración semántica, diagnóstico, Sigma, Wazuh, auditd, eBPF/Aya, Tokio, REST, dashboard, frontend, Docker obligatorio, PostgreSQL, cloud, usuarios, autenticación ni firma criptográfica. Ver [ADR-0017](../decisions/0017-persistent-evidence-store.md).
