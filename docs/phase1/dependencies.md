# Fase 1 — Dependencias, licencias y red

- **Fecha de verificación:** 2026-12-14
- **Fuente:** `Cargo.lock`, `cargo metadata --format-version 1 --locked`, `cargo tree --target x86_64-unknown-linux-gnu --edges normal`, `cargo tree -e features`.

## Dependencias directas

| Crate | Versión | Licencia | Uso en Fase 1 |
|---|---|---|---|
| `clap` (feature `derive`) | 4.6.10 | MIT OR Apache-2.0 | Parseo de `aegis validate`; exit code 2 y ayuda |
| `serde` (feature `derive`) | 1.0.230 | MIT OR Apache-2.0 | Serialización/deserialización de tipos |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | Parseo JSON y representación de `interpreted` |
| `jsonschema` (`default-features = false`) | 0.66.1 | MIT | Validación contra JSON Schema Draft 2020-12 embebido |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | Tipos de error explícitos |

Dependencias de desarrollo:

| Crate | Versión | Licencia | Uso |
|---|---|---|---|
| `assert_cmd` | 2.2.2 | MIT OR Apache-2.0 | Tests de integración del binario |
| `predicates` | 3.1.4 | MIT OR Apache-2.0 | Aserciones sobre stdout/stderr/exit |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | Archivos temporales de los tests |

No se añadieron `tokio`, `sqlx`, `blake3`, `sha2`, `serde_yaml`, `reqwest` ni `tracing` en Fase 1.

## Huella transitiva

- `Cargo.lock` contiene **107 paquetes**: el paquete raíz `aegisrange` y **106 dependencias** (incluyendo dependencias específicas de otras plataformas y de desarrollo).
- El árbol normal para `x86_64-unknown-linux-gnu` (sin dev-dependencies), contando entradas únicas `name version`, contiene **73 entradas**: la raíz y **72 dependencias externas**. Se obtuvo con `cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal --format '{p}' --prefix none | sed 's/ (\*)$//' | sort -u | wc -l`.
- Las cifras anteriores (106/105 y 84/83) eran incorrectas y se corrigieron en Fase 1.1 sin modificar `Cargo.lock`.
- `jsonschema` con `default-features = false` no activa `reqwest`, `tokio`, `hyper`, TLS ni resolución remota. La búsqueda de esas features en `cargo tree -e features` devolvió 0 coincidencias. Los esquemas se embeben con `include_str!`.
- Parte del árbol viene de `jsonschema` (regex, URI, JSON Pointer, etc.) y de `clap`; no hay runtime asíncrono ni cliente HTTP.

## Licencias de todo el grafo resuelto

Agrupación de las **106 dependencias** de `Cargo.lock` (sin contar el paquete raíz) según la expresión SPDX declarada por `cargo metadata`; son 13 expresiones distintas:

| Expresión declarada | Nº | Paquetes |
|---|---:|---|
| `MIT OR Apache-2.0` | 65 | ahash, allocator-api2, anstream, anstyle, anstyle-parse, anstyle-query, anstyle-wincon, assert_cmd, bitflags, bstr, bumpalo, cfg-if, clap, clap_builder, clap_derive, clap_lex, colorchoice, email_address, errno, getrandom, hashbrown, heck, is_terminal_polyfill, itoa, js-sys, libc, lock_api, num-bigint, num-integer, num-traits, once_cell, once_cell_polyfill, parking_lot, parking_lot_core, percent-encoding, predicates, predicates-core, predicates-tree, proc-macro2, quote, ref-cast, ref-cast-impl, regex, regex-automata, regex-syntax, rustversion, scopeguard, serde, serde_core, serde_derive, serde_json, smallvec, syn, tempfile, thiserror, thiserror-impl, wasm-bindgen, wasm-bindgen-macro, wasm-bindgen-macro-support, wasm-bindgen-shared, windows-link, windows-sys |
| `MIT` | 20 | data-encoding, difflib, fancy-regex, float-cmp, fluent-uri, jsonschema, jsonschema-graph, jsonschema-regex, jsonschema-value, micromap, outref, redox_syscall, referencing, strsim, strum, strum_macros, termtree, uuid-simd, vsimd, zmij |
| `Apache-2.0 OR MIT` | 6 | autocfg, bit-set, bit-vec, equivalent, fastrand, utf8parse |
| `Apache-2.0` | 2 | normalize-line-endings, unicode-general-category |
| `MIT/Apache-2.0` | 2 | version_check, wait-timeout |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 2 | linux-raw-sys, rustix |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 | zerocopy, zerocopy-derive |
| `Unlicense OR MIT` | 2 | aho-corasick, memchr |
| `Apache-2.0/MIT` | 1 | bytecount |
| `MIT-0` | 1 | borrow-or-share |
| `Zlib` | 1 | foldhash |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 1 | unicode-ident |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 1 | r-efi (dependencia UEFI; no entra en el árbol Linux) |

No se detectó ninguna licencia GPL/AGPL/LGPL obligatoria en el árbol normal de Linux. `r-efi` incluye LGPL como una de tres alternativas (se puede elegir MIT o Apache-2.0) y no se compila en Linux. `unicode-ident` exige cumplir también la licencia Unicode-3.0. Esta revisión es técnica y no constituye asesoramiento legal.

## Controles ejecutados y no ejecutados

| Control | Estado |
|---|---|
| `cargo fmt --all -- --check` | Ejecutado, correcto |
| `cargo clippy --all-targets --all-features -- -D warnings` | Ejecutado, correcto |
| `cargo test --locked` | Ejecutado, **67 tests en verde** (15 unitarios de lib, 20 CLI, 32 API) |
| `cargo tree` / `cargo metadata` para features y licencias | Ejecutado |
| `cargo audit` / RUSTSEC | **No ejecutado**: `cargo-audit` no está instalado |
| `cargo deny check` | **No ejecutado**: `cargo-deny` no está instalado |
| `gitleaks` | **No ejecutado**: no instalado; no hay secretos en el repo |
| `trivy` | **No ejecutado**: no instalado; no hay imagen Docker |
| Análisis de `unsafe` en dependencias | No auditado; el código propio usa `#![forbid(unsafe_code)]` |

No se instalaron estas herramientas porque el encargo pide 0 € y no introducir cambios de entorno no solicitados. Quedan como deuda de CI/verificación para Fase 2 o la fase de calidad.
