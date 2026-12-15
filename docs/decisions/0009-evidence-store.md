# ADR-0009 — Evidence store reconstruible; hashes sin firma

- **Estado:** aceptada para Fase 2/6
- **Fecha:** 2026-12-14

## Contexto

El resultado de un experimento debe poder revisarse meses después: qué entró, qué se transformó, qué falló, qué diagnóstico se emitió y con qué configuración. También debe poder detectarse una alteración accidental del bundle. No se pretende resistance frente a un atacante con control total del host.

## Decisión

El store SQLite conserva:

- manifiesto y configuración efectiva del run;
- originales inmutables y sus hashes;
- derivados con procedencia y hashes;
- fallos aplicados (antes/después);
- resultados de checks con evidencia;
- diagnóstico y su regla;
- un `run_manifest` con versión, semilla, hashes de entrada y de salida.

El bundle exportado contiene los artefactos necesarios para reconstruir el run y un `manifest.json` con hashes BLAKE3. Un comando `verify` recalcula los hashes y detecta divergencias. **No hay firma digital ni anclaje externo en Fase 1**; por tanto, el bundle es *tamper-evident* solo frente a cambios que no reescriban el manifiesto.

## Alternativas consideradas

1. **Solo base de datos, sin bundle.** Cómodo, pero no portable y difícil de revisar fuera del host.
2. **Solo ficheros JSONL.** Fácil de inspeccionar, pero sin transacciones ni integridad referencial.
3. **Firma Ed25519 + transparencia externa.** Añade clave, rotación y un log externo; fuera de alcance.
4. **Hash chain en SQLite.** Detecta ediciones locales, pero si el atacante reescribe toda la cadena no hay anclaje. Se puede añadir como capa opcional, no como garantía.

## Consecuencias

- El bundle puede verificarse sin la base de datos original.
- Un `raw` redactado rompe la reconstrucción exacta y se marca como no íntegro.
- El almacenamiento crece; se documenta retención y compactación.
- La reproducibilidad lógica se apoya en el `logical_result_hash`, no en la igualdad byte a byte de SQLite.

## Evidencia

El patrón de historia/evidencia se inspira en Jepsen; la separación buffer/replay, en OTel/Vector. Ninguno ofrece un bundle de integridad de pipeline de detección. Ver [overview.md](../architecture/overview.md).
