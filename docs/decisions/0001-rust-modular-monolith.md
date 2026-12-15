# ADR-0001 — Monolito modular en Rust, un paquete al inicio

- **Estado:** aceptada para Fase 1 (sujeta a revisión tras el informe de Fase 0)
- **Fecha:** 2026-12-14
- **Decisores:** autor del proyecto

## Contexto

El dominio tiene fronteras claras (modelo, ingestión, normalización, replay, fallos, integridad, diagnóstico, almacén), pero el producto es una CLI local con un único usuario y un único proceso. Crear un workspace con diez crates antes de tener código genera compilaciones y APIs prematuras. Al mismo tiempo, meter todo en `main.rs` impide testear y aislar el dominio.

## Decisión

Fase 1 se implementa como **un solo paquete Cargo** con `src/lib.rs` (dominio y módulos) y `src/main.rs` (CLI fina). Los módulos internos reflejan las fronteras del dominio. Solo se extraerá un crate cuando exista una razón medida: reutilización externa, tiempo de compilación, o una frontera de seguridad/FFI que lo justifique.

## Alternativas consideradas

1. **Workspace con 9–10 crates desde el día 1.** Aísla dependencias, pero multiplica `Cargo.toml`, versiones y ciclos de compilación; no hay equipos ni consumidores que lo justifiquen.
2. **Un único `main.rs`.** Menos estructura, pero mezcla I/O, dominio y presentación; los tests de integración no pueden invocar la librería.
3. **Microservicios o daemon desde el inicio.** Contradice local-first, 0 € y un solo usuario.

## Consecuencias

- La CLI no contiene reglas de integridad ni diagnóstico.
- Los tests unitarios y de propiedad prueban la librería; los de CLI prueban el binario.
- Si en Fase 7 se integra Sigma, el adaptador puede ser un módulo o un crate separado, no un servicio.
- Se evita crear crates vacíos, un riesgo explícito del encargo.

## Evidencia

El ecosistema Rust separa fachada, derive y core en proyectos maduros (serde, clap), pero esa separación responde a millones de consumidores. AEGISRANGE todavía no los tiene. La estructura de módulos se documenta en [overview.md](../architecture/overview.md).
