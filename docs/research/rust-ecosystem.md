# Ecosistema Rust para AEGISRANGE

Fecha: **2026-12-14**. Este documento profundiza en el stack Rust; la comparación funcional está en [technology-evaluation.md](technology-evaluation.md).

## 1. Restricción dura: MSRV

Host: `rustc 1.91.1`, toolchain stable. La siguiente escalera usa el MSRV declarado por crates.io/Cargo.toml:

```text
anyhow 1.68
serde / serde_json 1.71
predicates 1.74
thiserror 1.77
clap 1.85
jsonschema 1.85
rand_chacha 1.85
assert_cmd 1.85
criterion 1.86
time 1.88
proptest 1.88
rusqlite 1.89
redb 1.90
sqlx 1.94        ← incompatible con 1.91.1
rsigma 1.97.1    ← incompatible
aya 1.98         ← incompatible
```

Consecuencias:

- El stack seleccionado cabe en 1.91.1.
- **No** se pueden adoptar `sqlx`, `rsigma` 0.31 ni `aya` sin actualizar el toolchain o usar versiones anteriores.
- `blake3` no declara MSRV; hay que compilarlo y fijarlo en CI.
- `jsonschema` 0.66.1 declara 1.85; su árbol transitivo se medirá con `cargo tree`.
- El proyecto declarará `rust-version = "1.91"` y `edition = "2024"`.

## 2. Mantenimiento y actividad

| Crate | Actividad observada | Riesgo | Lectura |
|---|---|---|---|
| clap | push 2026-12-01; 4.6.10 | Bajo | Muy activo, release reciente. |
| serde | push 2026-12-08; 1.0.230 | Bajo | Ecosistema estable, SemVer 1.x. |
| rusqlite | push 2026-12-13; 0.44.0 | Bajo-medio | Activo; FFI y matriz de features. |
| blake3 | push 2026-12-01; 1.8.9 | Bajo | Activo; sin MSRV declarado. |
| jsonschema | release 0.66.1 2026-12-14 | Medio | Muy activo, pero árbol de dependencias por medir. |
| time | 0.3.55 2026-08-01 | Bajo | Activo; usar solo UTC. |
| rand_chacha | 0.10.0 2026-11-18 | Bajo | Mantenido por rust-random. |
| proptest | push 2026-10-10; 1.12.0 | **Medio** | README declara mantenimiento pasivo. |
| criterion | 0.8.2 2026-02-04 | Bajo | 36 issues, el más sano del conjunto. |
| tokio | 1.54.2 2026-12-11 | Bajo, pero innecesario | 478 issues; no se usa. |
| sqlx | 0.9.1 2026-11-18 | Alto para nosotros | 813 issues; MSRV 1.94. |
| aya | 0.16.0 2026-10-28 | Alto para nosotros | MSRV 1.98; eBPF. |
| rsigma | 0.31.0 | Medio | MSRV 1.97.1; Fase 7. |

Las estrellas no se usan como criterio de calidad. Los issues abiertos incluyen PRs y no miden deuda por sí solos.

## 3. `unsafe`

No se hizo una auditoría de memoria. Lo observado en archivos concretos:

- `clap_builder/src/lib.rs`: `#![forbid(unsafe_code)]`, 0 ocurrencias.
- `sqlx-core/src/lib.rs`: `#![forbid(unsafe_code)]`; `sqlx-sqlite` permite FFI.
- `serde/src/lib.rs`: 0 ocurrencias.
- `BLAKE3/src/lib.rs`: 0; `platform.rs`: 13 (SIMD/FFI).
- `rusqlite/src/lib.rs`: 44 (FFI sobre SQLite).
- `aya/src/lib.rs`: 2; `aya-ebpf` 20 (`no_std`).
- `tokio`: el `unsafe` está encapsulado en drivers/runtime, no auditado.
- `proptest`, `criterion`: 0 en `src/lib.rs`; resto no auditado.

**Política del proyecto:** `#![forbid(unsafe_code)]` en nuestro crate. Cualquier excepción requiere ADR, justificación, tests y revisión. Las dependencias con FFI (SQLite) se aceptan por necesidad, no se copian.

## 4. Dependencias transitivas

No se resolvió el árbol porque todavía no existe `Cargo.toml`. La Fase 1 debe ejecutar:

```bash
cargo tree -e normal
cargo tree -d
cargo deny check
```

Riesgos esperados:

- `clap` arrastra `anstyle`, `anstream`, `strsim`, `terminal_size` (ligeros).
- `jsonschema` puede arrastrar regex/URL/formatos; es el candidato con más superficie.
- `rusqlite` arrastra `libsqlite3-sys` y compila SQLite con `bundled`.
- `criterion` (dev) arrastra bastantes dependencias, pero no entra en el binario.
- `proptest` arrastra `rand`, `regex-syntax`, `rusty-fork`, `bit-set`, `unarray`.
- `blake3` puede compilar C/asm según target; el build debe verificarse en el host.

Criterio: si `jsonschema` añade un árbol desproporcionado, se sustituye por validación serde + reglas manuales; no se acepta una dependencia gigante para validar un manifiesto pequeño.

## 5. Testing: lo que se aprende de los crates

| Proyecto | Patrón | Aplicación |
|---|---|---|
| clap | snapshot tests de help/errores (`snapbox`) | Tests de CLI y mensajes. |
| tokio | loom/Miri, `test-util` | No se usa runtime, pero sí la idea de tests de concurrencia si se añaden hilos. |
| rusqlite | matriz de features (`bundled`, `bundled-full`) | CI con `--all-features` y `bundled`. |
| proptest | shrinking por valor, state machines | Propiedades de IDs, orden, mutaciones. |
| criterion | intervalos y baseline | Comparar rendimiento, no promedios sueltos. |
| BLAKE3 | implementación de referencia + vectores | Vectores conocidos para el hash. |
| sqlx | modo offline/migraciones | Idea de migraciones embebidas; no se adopta sqlx. |

## 6. Diseño de API

- Newtypes para `EventId`, `RecordId`, `RunId`, `ExperimentId`; no `String` suelto en el dominio.
- Enums cerrados para `Stage`, `Status`, `FaultOp`, `CheckCode`; `#[non_exhaustive]` donde se prevea evolución.
- Errores de dominio con `thiserror`; contexto de CLI con `anyhow`.
- Sin `unwrap`/`expect` en rutas de datos; solo en invariantes testeables.
- Serialización explícita; los campos desconocidos del evento se conservan, no se descartan.
- Sin traits genéricos hasta tener dos implementaciones reales. Un trait `Detector` puede esperar a Fase 7.
- Sin `async` en el núcleo.

## 7. Licencias

| Licencia | Uso | Compatibilidad |
|---|---|---|
| MIT / Apache-2.0 | clap, serde, rusqlite, jsonschema, time, rand_chacha, thiserror, anyhow, proptest, criterion | Sí |
| CC0 / Apache / LLVM-exception | BLAKE3 | Sí, permisiva |
| MPL-2.0 | Vector (no se usa) | Copyleft débil; evitar copia |
| EPL-1.0 | Jepsen (no se usa) | Evitar copia |
| GPL/AGPL | Wazuh, Chainsaw | **No** copiar |
| RPL-1.5 | Hayabusa | **No** copiar |
| Elastic-2.0 | Soda | **No** usar como dependencia |
| DRL-1.1 | Reglas Sigma | Usar con atribución |

`cargo-deny` se configurará con una allowlist permisiva y denegará GPL/AGPL/RPL/Elastic/SSPL en dependencias. Las reglas Sigma no son código y se tratan aparte.

## 8. Riesgos específicos

1. **BLAKE3 sin MSRV:** puede fallar en 1.91.1; compilar antes de fijar.
2. **`jsonschema`:** árbol grande o cambios de API; aislar en un módulo y tener validación manual de respaldo.
3. **`proptest` pasivo:** no depender de sus macros en el dominio; propiedades acotadas.
4. **`time`:** evitar zonas locales; solo UTC y features mínimas.
5. **`rusqlite` FFI:** no exponer API insegura; parámetros SQL; tests de inyección.
6. **Crates con MSRV alto:** no actualizar el toolchain por moda; decisión explícita.
7. **Compilación lenta:** medir; no añadir `tokio`/`sqlx` “por si acaso”.

## 9. Selección final (Fase 1)

**Normales:** clap, serde, serde_json, jsonschema, rusqlite (`bundled`), blake3, time, rand_chacha, thiserror, anyhow.

**Dev:** proptest, criterion, assert_cmd, predicates, tempfile.

**Diferidas:** tokio, sqlx, aya, rsigma, sha2, tracing.

Esta lista es deliberadamente corta. Cualquier nueva dependencia debe justificar: problema, alternativa estándar, licencia, MSRV, mantenimiento, árbol transitivo y test.
