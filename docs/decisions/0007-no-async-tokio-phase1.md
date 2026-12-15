# ADR-0007 — Sin Tokio en Fase 1: síncrono y por lotes

- **Estado:** aceptada para Fase 1
- **Fecha:** 2026-12-14

## Contexto

La CLI procesa ficheros locales y SQLite. La carga inicial es de decenas de miles de eventos por experimento, no de miles de conexiones concurrentes. Tokio es excelente para I/O concurrente, pero añade runtime, features, modelos de cancelación y una superficie de test (loom, time) que no resuelve un problema actual.

## Decisión

Fase 1–6 usan un diseño **síncrono y por lotes**:

- lectura secuencial de JSONL;
- un escritor SQLite y transacciones por lotes;
- paralelismo, si se necesita, con `std::thread` y canales acotados, no con un runtime async;
- límites de memoria y de tiempo explícitos.

Tokio se reevalúa si aparece una necesidad real: servidor, streaming concurrente, cancelación, o integración con un colector.

## Alternativas consideradas

1. **Tokio desde el inicio.** Permite añadir API/collector después sin refactor, pero contamina la API de dominio con `async`, complica los tests deterministas y aumenta el árbol de dependencias.
2. **Async-std / smol.** Mismo problema con menos ecosistema.
3. **Hilos del sistema sin runtime.** Suficiente para hashing/benchmarks; se puede introducir más adelante sin cambiar el dominio.

## Consecuencias

- La CLI no necesita `#[tokio::main]`, ni features `rt-multi-thread`, ni `tokio::test`.
- El rendimiento se mide antes de optimizar; si el cuello es CPU, se paraleliza con rayon/hilos, no con async.
- Una futura API REST o colector puede añadir Tokio en un crate de borde sin reescribir el núcleo.
- Se evita la trampa de “async porque suena moderno”.

## Evidencia

Tokio 1.54.2, MSRV 1.85, licencia MIT, feature `test-util` y uso de loom/Miri en su CI. Es maduro, pero no hay requisito de concurrencia en Fase 1. La decisión se revisa con datos de benchmark, no por preferencia.
