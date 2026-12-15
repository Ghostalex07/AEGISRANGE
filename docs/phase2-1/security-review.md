# Fase 2.1 — Revisión de seguridad

**Fecha:** 2026-12-15  
**Alcance:** ingestión JSONL, apertura de raíz, fallback de rutas y CLI `aegis ingest` antes de persistir.

## 1. Activos y confianza

| Activo | Confianza |
|---|---|
| Código y binario `aegis` | Confiable |
| `--root` | Explícitamente confiable; puede ser symlink a directorio |
| `REL_PATH` | No confiable; validación léxica + apertura relativa a descriptor |
| Contenido JSONL | No confiable; bytes acotados, UTF-8/JSON validados, nunca ejecutados |
| stdout/stderr | Pueden fallar; no deben ocultar errores ni simular éxito |
| Almacén SQLite (Fase 3) | Confiable local; sin firma (ver Fase 3) |

## 2. Controles comprobados

- Raíz abierta con `open` + `O_DIRECTORY|O_NONBLOCK|O_CLOEXEC`; un FIFO no bloquea y un fichero regular se rechaza como `ROOT_NOT_DIRECTORY`.
- `openat2` con `RESOLVE_BENEATH|NO_SYMLINKS|NO_MAGICLINKS` y `O_NOFOLLOW|NONBLOCK|CLOEXEC`; fallback por componentes con `O_NOFOLLOW` en todos, `O_DIRECTORY` en intermedios, `fstat` final regular.
- Fallback probado con errores simulados `NOSYS`/`INVAL`/`PERM`; errores distintos no activan fallback.
- Rechazo léxico antes de cualquier syscall de apertura.
- Reporte de ingestión renderizado completo antes de escribir; no hay líneas de éxito parciales por construcción de la API.
- `BrokenPipe` y `ENOSPC`/`StorageFull` se traducen a los códigos documentados sin pánico; stderr roto no oculta el error principal.
- Límite de profundidad único: 127 contenedores JSON totales; 128 produce código de recurso.

## 3. Hallazgos y estados

| ID | Severidad | Hallazgo | Estado |
|---|---|---|---|
| P2-SEC-001 | Info | Sin persistencia/hash en Fase 2 | **VERIFIED en Fase 3** (almacén SQLite, BLAKE3, verificación) |
| P2-SEC-002 | Baja | Raíz confiable puede ser symlink | **ACCEPTED** — modelo de confianza |
| P2-SEC-003 | Baja | Hardlinks/montajes dentro de raíz | **ACCEPTED** — límite de confianza; no hay aislamiento de montajes |
| P2-SEC-004 | Baja | Fallback sin `RESOLVE_BENEATH` | **FIXED** en pruebas y documentación; diferencia exacta en ADR-0016 |
| P2-SEC-005 | Info | Bloqueo en FIFO como raíz | **FIXED** con `O_DIRECTORY|O_NONBLOCK` y test sin bloqueo |
| P2-SEC-006 | Info | Herramientas de auditoría ausentes | **DEFERRED** — requieren instalación/CI; no ejecutadas |
| P2-SEC-007 | Info | Sin fuzzing/proptest | **ACCEPTED** por alcance; pruebas adversariales deterministas |
| P2.1-01 | Info | Escritura parcial del kernel en stdout tras fallo | **ACCEPTED** — el exit es 3; no se puede garantizar atomicidad de un pipe/writer externo |

No se identificaron vulnerabilidades críticas o altas nuevas.

## 4. Riesgos residuales

- Un atacante con control de la raíz puede usar mounts/hardlinks; no es el modelo de amenaza.
- El fallback no reproduce literalmente `RESOLVE_BENEATH/NO_MAGICLINKS`; su garantía se basa en no aceptar separadores ni `..` y abrir un componente por descriptor con `O_NOFOLLOW`. No protege mounts dentro de la raíz, igual que el contrato de ADR-0013.
- Sin fuzzing ni auditoría de dependencias automatizada en este entorno; pendiente de Fase de calidad/CI.
- Sin firma: Fase 3 detecta corrupción local, no autentica autoría.

## 5. Conclusión

Los controles de Fase 2.1 son proporcionales al alcance y están respaldados por pruebas deterministas. El gate pasa con los límites de confianza y herramientas no instaladas declarados.
