# ADR-0012 — Claves JSON duplicadas y límite de profundidad

- **Estado:** aceptada e implementada en Fase 1.1
- **Fecha:** 2026-12-14
- **Cierra:** AUDIT-002 (duplicados), AUDIT-008 (profundidad)

## Contexto

`serde_json::from_slice::<Value>` conserva la última aparición de una clave repetida. La auditoría demostró que un documento con `schema_version` inválida seguida de una válida superaba la validación (exit 0), igual que un `event_type` inválido oculto o un `dataset.path` con traversal oculto. Para AEGISRANGE, que debe conservar y diagnosticar datos, aceptar un documento ambiguo es inaceptable.

Además, `serde_json` limita la recursión a 128 niveles. Al superarla, el error se clasificaba como `SYNTAX_ERROR` (exit 5), aunque no era JSON malformado sino un límite de recursos.

## Decisión

### Duplicados en cualquier objeto

`validate_bytes` deserializa con un tipo interno `UniqueValue` que implementa `serde::Deserialize` mediante un `Visitor` recursivo, **antes** de construir `serde_json::Value`:

- En cada objeto se guardan las claves ya vistas en un `BTreeSet<String>`. La clave se rechaza en cuanto se repite, antes de insertar el siguiente valor.
- La comprobación se aplica en el objeto raíz, objetos anidados en cualquier campo y objetos dentro de arrays. Incluye `interpreted`, que es libre pero no puede ser ambiguo.
- Las claves se comparan por su valor decodificado: `"a"` y `"\u0061"` son la misma clave y producen error.
- No se añade parser ni dependencia externa. Serde ya está en el árbol y el visitor no usa `unsafe`.
- El error de serde lleva el prefijo estable `duplicate JSON object key: ` y se mapea a `ErrorKind::DuplicateKey`, código `DUPLICATE_KEY`, exit **9**. El mensaje incluye la clave truncada/escapada y la posición de serde, nunca el documento completo.
- Una clave duplicada dentro de una **cadena** (`original.text` contiene un JSON) no se inspecciona: es payload opaco, no un objeto del envelope. Se validará cuando exista un parser de payload (Fase 2+).

Coste: O(n) en bytes y O(k log k) en claves por objeto; `BTreeSet` evita hashing no determinista y ataques de colisiones. El límite de 1 MiB acota el coste.

### Profundidad

- No se desactiva el límite de recursión de `serde_json` (128). La medición confirma que 125 arrays anidados dentro de `interpreted` se aceptan y 126 se rechazan.
- El error de serde cuyo mensaje contiene `recursion limit exceeded` se clasifica como `ErrorKind::ResourceLimit`, código `RESOURCE_LIMIT`, exit **10**. Es un fallo de recurso, no de sintaxis.
- El resto de errores de parseo sigue siendo `SYNTAX_ERROR` (exit 5).
- No se promete aceptar documentos más profundos; si una fuente legítima los necesita, se revisará con medición y esquema nuevo.

### Compatibilidad

Los códigos y exits existentes 0, 2–8 no cambian. Se añaden 9 y 10. `ErrorKind`, `ValidationError` y la documentación CLI se actualizan. `ValidDocument` solo puede obtenerse tras pasar estas comprobaciones.

## Alternativas consideradas

1. **Comprobar duplicados solo en la raíz con un escaneo de texto.** No cubre anidamiento ni claves escapadas; rechazado.
2. **Parser JSON adicional (p. ej. `json5`, `jiter`).** Más dependencia y otro conjunto de reglas; serde ya permite un visitor recursivo; rechazado.
3. **Aceptar duplicados y documentar “gana la última”.** Incompatible con integridad y con el objetivo del proyecto; rechazado.
4. **Desactivar el límite de profundidad.** Riesgo de pila/DoS; rechazado.

## Consecuencias

- Cualquier documento con claves duplicadas en el envelope falla antes de schema/semántica, aunque la última clave fuera válida.
- Los tests adversariales cubren raíz, `source`, `original`, `dataset`, `interpreted`, anidamiento, objetos en arrays y clave escapada.
- El límite de profundidad queda documentado y probado; no se añaden códigos de salida incompatibles.
- La validación de payloads JSON internos (dentro de `original.text`) queda fuera de esta decisión.

## Evidencia

`src/validation.rs` (`UniqueValue`, `parse_unique_json`, `ErrorKind`); tests `rejects_duplicate_keys_at_every_checked_level`, `duplicate_key_cannot_hide_an_invalid_value`, `depth_limit_is_reported_as_a_resource_limit`, `cli_reports_duplicate_key_with_exit_code_9`; auditoría AUDIT-002/AUDIT-008.

## Aclaración Fase 2.1 (2026-12-15)

El límite efectivo de `serde_json` son **127 contenedores JSON anidados totales contando la raíz**; el contenedor 128 produce `RESOURCE_LIMIT`/`RECORD_RESOURCE_LIMIT` (exit 10). La cifra “125 arrays OK / 126 rechazados” de este ADR corresponde a un evento con raíz + `interpreted` + `deep` (127/128 contenedores totales). En ingestión, con objeto raíz + `deep`, el límite es 126 arrays OK / 127 rechazado. Ambas rutas comparten `parse_unique_json`; no hay cambio de comportamiento. Ver ADR-0016.
