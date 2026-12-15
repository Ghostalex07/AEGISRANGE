# ADR-0002 — SQLite embebido con rusqlite síncrono

- **Estado:** aceptada para Fase 1/2
- **Fecha:** 2026-12-14

## Contexto

El evidence store debe ser local, reconstruible, consultable y sin servicios. El volumen objetivo inicial es decenas de miles de eventos por experimento, no millones por segundo. El toolchain instalado es Rust 1.91.1; varias alternativas exigen versiones superiores.

## Decisión

Usar **SQLite** en un fichero, mediante **`rusqlite` 0.44.0** con la feature `bundled`, en modo **síncrono**, con un solo escritor y transacciones explícitas. Se activan `foreign_keys`, `journal_mode=WAL`, `synchronous=FULL` y `busy_timeout`. No se cargan extensiones.

## Alternativas consideradas

| Alternativa | Por qué no |
|---|---|
| `sqlx` 0.9.1 | MSRV 1.94 (> 1.91.1); trae runtime async y drivers que no necesitamos; 813 issues abiertos en la consulta. Útil solo si se añade Postgres/MySQL. |
| LMDB / sled / redb | Excelente rendimiento embebido, pero no dan SQL, migraciones, joins ni consultas ad hoc para evidencia. Añaden un formato propietario que hay que documentar. |
| Ficheros JSONL + índices | Simple, pero la integridad referencial, transacciones y consultas por etapa/evento quedan a cargo nuestro. |
| PostgreSQL | Servicio externo, instalación y operación; contradice local-first y 0 €. |

## Consecuencias

- Build reproducible: `bundled` compila SQLite con el proyecto y no depende de la versión del sistema.
- El binario y el tiempo de compilación crecen; se acepta a cambio de reproducibilidad.
- La API es síncrona; la CLI no necesita Tokio.
- Las migraciones se versionan con `schema_migrations`; nunca se modifica una base existente sin migración.
- El store no es un sistema multiusuario. La concurrencia se limita a un escritor y lectores WAL.
- `synchronous=FULL` prioriza durabilidad sobre velocidad; se medirá antes de cambiar.

## Evidencia

`rusqlite` 0.44.0: licencia MIT, MSRV 1.89, feature `bundled`, 174 issues abiertos (consulta 2026-12-14). `sqlx` 0.9.1: MSRV 1.94 y `#![forbid(unsafe_code)]` en core, pero FFI de SQLite y mayor superficie. No se midió rendimiento de ninguno.
