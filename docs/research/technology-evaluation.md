# Evaluación tecnológica

Fecha: **2026-12-14**. Versiones y MSRV consultados en crates.io; licencias en el manifiesto o en la API de versiones. “Seleccionada” significa decisión para Fase 1, no que ya esté integrada.

## 1. Criterios

1. Encaje con el problema, no popularidad.
2. Rust stable compatible con **1.91.1**.
3. Licencia permisiva y compatible con `MIT OR Apache-2.0`.
4. Mantenimiento y actividad verificables.
5. API segura, errores explícitos, bajo `unsafe` propio.
6. Dependencias transitivas razonables.
7. Testabilidad y determinismo.
8. Coste 0 € y funcionamiento local.
9. Rendimiento suficiente, medido antes de optimizar.
10. Que no reinventing un estándar (Sigma, SQLite, JSON, hashing).

## 2. Lenguaje y runtime

| Opción | Ventajas | Costes | Decisión |
|---|---|---|---|
| **Rust** | Binario único, seguridad de memoria, buen rendimiento, ecosistema CLI/DB, sin runtime obligatorio | Curva, compilación, MSRV de crates | **Seleccionado** |
| Go | Buen tooling, binario único, ecosistema de observabilidad | GC, menos control de memoria, muchas herramientas ya existen | No; el encargo pide Rust |
| Python | Prototipado rápido, ecosistema Sigma/DFIR | Runtime, dependencias, distribución, rendimiento | No para el núcleo; posible herramienta externa Sigma |
| C/C++ | Control, eBPF | Seguridad de memoria, mantenimiento | No |

**Runtime:** síncrono, por lotes, sin Tokio en Fase 1. Ver ADR-0007. El paralelismo, si hace falta, usará hilos y canales acotados.

## 3. Almacenamiento

| Opción | Licencia/MSRV | Ventajas | Inconvenientes | Decisión |
|---|---|---|---|---|
| **SQLite + rusqlite `bundled`** | MIT / 1.89 | SQL, transacciones, migraciones, un fichero, build reproducible | FFI, API sync, binario mayor | **Seleccionada** |
| sqlx + SQLite | MIT/Apache / 1.94 | Async, queries verificadas, migraciones | MSRV incompatible, más superficie, async innecesario | Rechazada |
| redb | MIT/Apache / 1.90 | KV embebido Rust, seguro | Sin SQL/joins; esquema y consultas a mano | Rechazada |
| LMDB / sled | — | Muy rápido | Sin SQL; ecosistema/mantenimiento a evaluar | Rechazada |
| DuckDB | — | Analítica embebida | Binario C++ grande; overkill para OLTP pequeño | Rechazada |
| JSONL + índices | — | Inspeccionable | Integridad referencial y transacciones a mano | Solo export, no store |

Configuración SQLite propuesta: `journal_mode=WAL`, `synchronous=FULL`, `foreign_keys=ON`, `busy_timeout`, un escritor, transacciones por lote. No se habilitan extensiones.

## 4. Serialización y validación

| Opción | Licencia/MSRV | Evaluación | Decisión |
|---|---|---|---|
| **serde + serde_json** | MIT/Apache / 1.71 | Estándar, estable, inspeccionable, MSRV bajo | **Seleccionada** |
| serde_yaml | MIT/Apache / 1.64 | Deprecado desde 2024 | Rechazada |
| serde_yaml_ng | MIT / 1.64 | Fork sin release reciente | Rechazada |
| serde_yml | MIT/Apache / 1.85 | Fork joven 0.0.x | Rechazada |
| CBOR/bincode | — | Binario, menos auditable; estabilidad de formato | No necesaria |
| **jsonschema** | MIT / 1.85 | Validación declarativa de manifiestos; 0.66.1 | **Seleccionada para manifiestos** |

Los eventos se validan con tipos serde + comprobaciones semánticas; el JSON Schema se usa para manifiestos y como documentación. `deny_unknown_fields` en manifiestos; los campos desconocidos del evento se conservan en `raw`.

## 5. Hashing e identidad

| Opción | Licencia | Evaluación | Decisión |
|---|---|---|---|
| **BLAKE3 1.8.9** | CC0/Apache/LLVM-exception | Rápido, árbol, implementación Rust/C, API clara | **Seleccionada para integridad** |
| SHA-256 (`sha2`) | MIT/Apache | Estándar interoperable, más lento | Solo si se exporta a terceros; no ahora |
| UUID v4/v7 | MIT/Apache | Identidad sin contenido; no detecta duplicados | Rechazada para identidad |
| Firma Ed25519 | — | Autenticidad, gestión de claves | Fuera de alcance |

**Hash ≠ firma.** BLAKE3 detecta cambios; no autentica. Ver ADR-0004 y ADR-0009.

## 6. Tiempo y aleatoriedad

| Crate | Licencia/MSRV | Rol | Decisión |
|---|---|---|---|
| **time 0.3.55** | MIT/Apache / 1.88 | Parseo/formato RFC3339, UTC, precisión | **Provisional**; validar API y features en Fase 1 |
| chrono 0.4.46 | — | Alternativa madura, más superficie de zonas horarias | Reserva |
| **rand_chacha 0.10.0** | MIT/Apache / 1.85 | PRNG determinista para muestreo de fallos | **Seleccionada** |
| rand 0.10 | — | Fachada; la usa proptest | Indirecta |

`time` se usará solo en UTC y sin `local-offset`; no se convierte silenciosamente una zona ausente. El PRNG y su versión forman parte de la reproducibilidad.

## 7. CLI, errores y logging

| Crate | Licencia/MSRV | Rol | Decisión |
|---|---|---|---|
| **clap 4.6.10** | MIT/Apache / 1.85 | Subcomandos, help, validación | **Seleccionada** (`derive`) |
| argh 0.1.19 | — | CLI pequeña | No; menos flexible |
| lexopt 0.3.2 | — | Parser mínimo | No; haría falta más código |
| **thiserror 2.0.21** | MIT/Apache / 1.77 | Errores de dominio | **Seleccionada** |
| **anyhow 1.0.105** | MIT/Apache / 1.68 | Contexto en el binario | **Seleccionada** |
| tracing 0.1.44 | MIT / 1.65 | Instrumentación | Diferida; no necesaria en Fase 1 |

## 8. Testing y benchmarks

| Crate | Licencia/MSRV | Rol | Decisión |
|---|---|---|---|
| **proptest 1.12.0** | MIT/Apache / 1.88 | Propiedades y shrinking | **Seleccionada**, con riesgo de mantenimiento pasivo |
| quickcheck 1.1.0 | Unlicense/MIT / 1.85 | Alternativa simple | Reserva |
| **criterion 0.8.2** | Apache/MIT / 1.86 | Benchmarks | **Seleccionada** (dev) |
| **assert_cmd 2.2.2** | MIT/Apache / 1.85 | Tests de CLI | **Seleccionada** (dev) |
| **predicates 3.1.4** | MIT/Apache / 1.74 | Assertions de salida | **Seleccionada** (dev) |
| **tempfile 3.27.0** | MIT/Apache / 1.63 | Aislamiento de tests | **Seleccionada** (dev) |
| insta | — | Snapshot testing | Diferida; los goldens JSON pueden compararse sin dependencia |

## 9. Sigma

No se implementa parser propio. Opciones:

| Opción | Licencia | Estado | Decisión |
|---|---|---|---|
| **rsigma** | MIT | 0.31.0 exige 1.97.1; 0.20.0 exige 1.88 | **Fase 7**, evaluar versión compatible/actualizar toolchain |
| pySigma/sigma-cli | Apache/LGPL (verificar) | Ecosistema canónico, Python | Herramienta externa de validación |
| sigma-rust (jopohl) | Apache-2.0 | Menor madurez | Reserva |
| Parser propio | — | Duplica spec | **Rechazado** |

Reglas Sigma: **DRL-1.1**, con atribución. No se copian al código.

## 10. Dependencias rechazadas o diferidas

| Crate | Motivo |
|---|---|
| tokio | Sin requisito async; complejidad y features innecesarias. |
| sqlx | MSRV 1.94 y drivers no usados. |
| aya | MSRV 1.98; eBPF fuera de alcance. |
| rsigma 0.31 | MSRV 1.97.1; Fase 7. |
| serde_yaml / forks | Deprecado o joven; JSON canónico. |
| redb / DuckDB | Sin SQL o demasiado pesado. |
| sha2 | BLAKE3 cubre la necesidad local; interoperabilidad futura. |
| tracing | No hay necesidad de instrumentación estructurada todavía. |
| argh / lexopt | clap cubre CLI con menos código. |

## 11. Licencias y costes

- Todas las dependencias seleccionadas son **MIT/Apache-2.0/CC0/LLVM-exception**; no hay copyleft en el núcleo.
- Riesgo de licencia: BLAKE3 triple (permisiva), `jsonschema` MIT, `time` dual.
- Proyecto: `MIT OR Apache-2.0` propuesto; pendiente de confirmación.
- Coste económico: **0 €**. Hardware propio; GitHub Actions para repo público (verificar límites del plan); sin cloud, sin servicios.
- Coste de mantenimiento: 10 dependencias directas de runtime + 5 de desarrollo; `cargo-deny` controla licencias/avisos; se evita un árbol gigante.

## 12. Deuda de evaluación

- No se resolvió el árbol transitivo (`cargo tree`) porque no hay `Cargo.toml` todavía.
- No se ejecutaron benchmarks ni tests de crates.
- No se verificaron CVEs/RUSTSEC.
- `time` y `blake3` requieren una compilación real con 1.91.1 antes de fijarlos.
- `jsonschema` puede arrastrar dependencias; se medirá y se valorará una validación manual si el árbol es excesivo.
- No se evaluó el tamaño final del binario ni el tiempo de compilación.

## 13. Conclusión

El stack mínimo viable es: **Rust 2024 + clap + serde/serde_json + jsonschema + rusqlite bundled + BLAKE3 + time + rand_chacha + thiserror/anyhow**, con `proptest`/`criterion`/`assert_cmd` como dev-dependencies. Es deliberadamente pequeño. Cada añadido posterior debe pasar por un ADR y por `cargo-deny`.
