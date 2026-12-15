# ADR-0003 — JSON como formato canónico; YAML solo para Sigma

- **Estado:** aceptada para Fase 1
- **Fecha:** 2026-12-14

## Contexto

Los experimentos necesitan un formato legible, versionable y validable. El encargo pide evaluar YAML frente a JSON y no añadir YAML sin una ventaja clara. El ecosistema YAML de Rust está fragmentado: `serde_yaml` está deprecado desde 2024 y los forks no tienen una trayectoria larga.

## Decisión

- **Eventos, manifiestos de experimento, configuración y resultados:** JSON.
- **YAML:** solo se acepta como formato de entrada de reglas **Sigma** en la Fase 7, mediante una herramienta existente, nunca como formato propio de experimentos.
- Los manifiestos usan `serde` con `deny_unknown_fields`; los eventos conservan campos desconocidos en `raw` y no los interpretan.

## Alternativas consideradas

1. **YAML para experimentos.** Más cómodo para comentarios y multilínea, pero añade un parser con historial de mantenimiento irregular, reglas de tipos sorprendentes y una superficie de validación mayor. No compensa para manifiestos pequeños.
2. **TOML.** Bueno para configuración, malo para listas anidadas de fallos y para el mismo formato de los eventos.
3. **JSON + comentarios (JSONC).** Comentarios no estándar; la herramienta tendría que aceptar una variante y perder interoperabilidad.

## Consecuencias

- Una sola familia de parsers y de esquemas para eventos, experimentos y resultados.
- Los comentarios humanos van en `README.md` del experimento, no dentro del JSON.
- La validación puede usar JSON Schema sin convertir formatos.
- Si en el futuro se necesita YAML para comodidad, se añadirá como **export/import** con una dependencia evaluada, no como fuente de verdad.

## Evidencia

`serde_yaml` 0.9.34+deprecated (2024); `serde_yaml_ng` 0.10.0 (2024) y `serde_yml` 0.0.13 (2026) son forks jóvenes. `serde_json` 1.0.157, MSRV 1.71, licencia MIT/Apache-2.0. Consulta 2026-12-14.
