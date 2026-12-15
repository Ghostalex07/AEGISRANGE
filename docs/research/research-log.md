# Research log

Registro cronológico de investigaciones. Cada entrada indica pregunta, fuentes, resultado, decisión e impacto. Las fuentes se consultaron el **2026-12-14** salvo que se indique otra fecha.

---

## R-001 — ¿Existe una herramienta que cubra el hueco completo?

- **Pregunta:** ¿Hay una herramienta open-source que combine integridad E2E de telemetría, replay determinista, fallos semánticos, primera etapa fallida y evidence store?
- **Fuentes:** búsquedas web (`telemetry pipeline testing`, `detection replay`, `fault injection telemetry`, `event replay integrity`); GitHub; README de OTel, Chaos Mesh, Jepsen, DRL, DetectTrace, rsigma.
- **Resultado:** no se encontró la combinación. Sí se encontraron piezas maduras y varios competidores adyacentes. DetectTrace es el más cercano en diagnóstico; DRL, en replay.
- **Decisión:** mantener la idea con alcance estrecho; no afirmar originalidad absoluta.
- **Impacto:** posicionamiento en fault injection + integridad + evidencia; ver `originality-analysis.md` y `competitive-analysis.md`.

## R-002 — DetectTrace: ¿es un competidor directo?

- **Pregunta:** ¿DetectTrace ya hace el diagnóstico de primera etapa y la inyección de fallos?
- **Fuentes:** README/documentación de `g0dse11/DetectTrace`; licencia Apache-2.0; v0.13.0; backend Elastic/offline.
- **Resultado:** modela el pipeline y tiene `first-failing-stage`, estados y códigos; **no** inyecta fallos (su caso roto es un fixture) ni ofrece replay/integridad genéricos.
- **Decisión:** citarlo como prior art directo; diferenciar en el **cómo** se produce el fallo y se conserva el original.
- **Impacto:** riesgo competitivo alto; el producto no puede vender “primera etapa” como novedad.

## R-003 — Detection-Replay-Lab y regresión Sigma

- **Pregunta:** ¿El replay/evaluación de reglas ya está resuelto?
- **Fuentes:** `carterlasalle/Detection-Replay-Lab` (MIT, 1★), `scythe-io/sigma-regression-testing`, `bradleyjkemp/sigma-test`, docs de Sigma.
- **Resultado:** DRL hace replay offline, correlación, métricas y evidencia; los proyectos de regresión están acoplados a Splunk/CI. Ninguno verifica pérdida/duplicados ni inyecta fallos semánticos.
- **Decisión:** no competir en “replay de reglas”; usar ese terreno como entrada, no como producto.
- **Impacto:** Fase 7 se apoya en Sigma/rsigma; el núcleo se centra en integridad.

## R-004 — Motor Sigma en Rust

- **Pregunta:** ¿Existe un parser/evaluador Sigma Rust maduro y compatible?
- **Fuentes:** SigmaHQ/sigma (3 163 reglas, DRL-1.1), pySigma 2.4.0, `pySigma#393`, `timescale/rsigma` 0.31.0 (MIT, MSRV 1.97.1), `jopohl/sigma-rust`, `SigmaHQ/sigma_engine`.
- **Resultado:** no hay motor oficial; rsigma es el más completo pero incompatible con Rust 1.91.1; sigma_engine es experimental y sin licencia detectada.
- **Decisión:** no implementar parser propio; Fase 7 con rsigma o pySigma externo.
- **Impacto:** ADR-0008; elimina un riesgo enorme de alcance.

## R-005 — Integridad en pipelines maduros

- **Pregunta:** ¿La pérdida/duplicado/desorden son problemas reales o teóricos?
- **Fuentes:** issues de OTel (#15475, #16061, #5902, #16628), Vector (#23076, #23619), Fluent Bit (#12780), Logstash (#9022).
- **Resultado:** aparecen en bordes: overflow, shutdown, rotación, errores no reintentables, batching. Ninguna herramienta ofrece un veredicto E2E de integridad de detección.
- **Decisión:** tratar pérdida, duplicado, orden y mutación como checks de primera clase.
- **Impacto:** modelo de integridad y estados `BLOCKED`/`UNKNOWN`; ver `event-model.md`.

## R-006 — Ingeniería del caos y fallos reproducibles

- **Pregunta:** ¿Qué patrón de inyección de fallos conviene?
- **Fuentes:** Chaos Mesh, Chaos Monkey, Jepsen, Toxiproxy, Pumba; issues #1662 y #4477 de Chaos Mesh.
- **Resultado:** Jepsen aporta historia + nemesis + checker; Chaos Mesh aporta catálogo, pero es K8s/privilegiado; Toxiproxy es red, no semántica. Los fallos declarados no siempre se comportan como se espera.
- **Decisión:** inyección in-process, declarativa, con semilla, antes/después y conservación del original; no introducir K8s/JVM.
- **Impacto:** ADR-0006; catálogo de fallos y tests de efecto real.

## R-007 — Almacenamiento local

- **Pregunta:** ¿SQLite/rusqlite o una alternativa?
- **Fuentes:** crates.io/Cargo.toml de rusqlite 0.44.0 (MIT, MSRV 1.89), sqlx 0.9.1 (MSRV 1.94), redb 5.0.1 (MSRV 1.90), DuckDB.
- **Resultado:** rusqlite encaja por SQL, transacciones, `bundled` y MSRV; sqlx excede el toolchain y añade async; redb no da SQL; DuckDB es analítico y pesado.
- **Decisión:** SQLite + rusqlite `bundled`, sync, WAL, un escritor.
- **Impacto:** ADR-0002; esquema de evidencia y migraciones.

## R-008 — JSON o YAML para experimentos

- **Pregunta:** ¿Merece la pena YAML?
- **Fuentes:** crates.io `serde_yaml` 0.9.34+deprecated, `serde_yaml_ng` 0.10.0, `serde_yml` 0.0.13; `serde_json` 1.0.157.
- **Resultado:** `serde_yaml` está deprecado; los forks no tienen trayectoria suficiente. JSON ya es el formato de eventos/resultados y tiene MSRV 1.71.
- **Decisión:** JSON canónico; YAML solo Sigma.
- **Impacto:** ADR-0003 y `experiment-format.md`; una sola familia de parsers.

## R-009 — Validación de manifiestos

- **Pregunta:** ¿Validación manual o JSON Schema?
- **Fuentes:** crates.io `jsonschema` 0.66.1 (MIT, MSRV 1.85, release 2026-12-14); serde.
- **Resultado:** `jsonschema` es viable y evita duplicar reglas; su árbol transitivo debe medirse. serde sigue siendo necesario para tipos.
- **Decisión:** usar `jsonschema` para manifiestos y serde para tipos; validación semántica adicional en Rust. Si el árbol es excesivo, fallback manual.
- **Impacto:** Fase 1 incluye validación de manifiesto; dependencia adicional sujeta a `cargo tree`.

## R-010 — Tiempo y aleatoriedad determinista

- **Pregunta:** ¿Qué crates usar para timestamps y muestreo?
- **Fuentes:** crates.io `time` 0.3.55 (MIT/Apache, MSRV 1.88), `chrono` 0.4.46, `rand_chacha` 0.10.0 (MIT/Apache, MSRV 1.85), `rand` 0.10.
- **Resultado:** `time` ofrece RFC3339 y UTC con MSRV compatible; `rand_chacha` da un PRNG reproducible. No se verificó RUSTSEC.
- **Decisión:** `time` provisional (solo UTC, sin local-offset) y `rand_chacha`; validar en compilación real.
- **Impacto:** determinismo del replay y de la selección de fallos; ver ADR-0005.

## R-011 — MSRV y mantenimiento del ecosistema

- **Pregunta:** ¿El stack cabe en Rust 1.91.1 y está mantenido?
- **Fuentes:** crates.io, GitHub API, Cargo.toml de aya/tokio/serde/BLAKE3/sqlx/rusqlite/clap/proptest/criterion.
- **Resultado:** el stack seleccionado cabe; sqlx 1.94, rsigma 1.97.1 y aya 1.98 no. `proptest` está en mantenimiento pasivo. BLAKE3 no declara MSRV.
- **Decisión:** fijar `rust-version = 1.91`; no adoptar los crates incompatibles; plan de sustitución para proptest.
- **Impacto:** `rust-ecosystem.md`; CI debe compilar el MSRV declarado.

## R-012 — Licencias y reutilización

- **Pregunta:** ¿Qué podemos reutilizar sin contaminar el proyecto?
- **Fuentes:** LICENSE/README de Hayabusa (RPL-1.5), Wazuh (GPL/AGPL), Chainsaw (GPL-3.0), Soda (Elastic-2.0), Sigma (DRL-1.1), OTRF (MIT/GPL discrepancia), Atomic (MIT), rsigma (MIT), DetectTrace (Apache-2.0).
- **Resultado:** el núcleo puede ser MIT/Apache; Hayabusa/Wazuh/Chainsaw/Soda no son aptos para copiar; Sigma requiere atribución; Security-Datasets tiene licencia ambigua.
- **Decisión:** clean-room; allowlist permisiva; no copiar código; atribuir reglas; resolver Security-Datasets antes de usarlo.
- **Impacto:** `github-references.md`, `rust-ecosystem.md`, riesgos R6.

## R-013 — Hash, evidencia y autenticidad

- **Pregunta:** ¿BLAKE3 basta para la evidencia?
- **Fuentes:** BLAKE3 1.8.9 (CC0/Apache/LLVM), ADR de evidencia, prácticas de hash chain.
- **Resultado:** BLAKE3 detecta cambios accidentales; no autentica. Un atacante con control del store y el manifiesto puede reescribir ambos. La firma queda fuera de alcance.
- **Decisión:** BLAKE3 para integridad; bundle verificable; lenguaje explícito de “tamper-evident”, no “tamper-proof”.
- **Impacto:** ADR-0004 y ADR-0009; el informe no promete autenticidad.

## R-015 — Identidad de fuente e inmutabilidad al reanudar (Fase 3.2)

- **Pregunta:** ¿Cómo evitar que una ingestión reanudada mezcle registros de versiones distintas del mismo archivo sin introducir snapshots pesados?
- **Fuentes:** ADR-0017/0018, auditoría independiente Fase 3 (`AUDIT3-008`), semántica de descriptores Linux (`open`, `fstat`, `dev`/`ino`, `mtime`/`ctime`), prácticas de hashing completo en streaming, alternativas snapshot/lease consideradas.
- **Resultado:** hash del archivo completo con dominio propio (`aegis.raw.source.v1`) establecido antes de escribir y verificado al reanudar/terminar; comprobaciones de metadatos del descriptor como señal temprana (no prueba de contenido); migración aditiva con tabla `source_identities` y marca legacy; ingestas legacy `in_progress` no reanudables. No se usa copia snapshot ni lock del SO: la garantía es detección/fallo explícito, no inmutabilidad física.
- **Decisión:** opción B (hash completo + metadatos de descriptor) implementada; alternativas snapshot/lease documentadas como trabajo futuro; AUDIT3-008 FIXED para almacenes nuevos/migrados; AUDIT3-009 sigue aceptada.
- **Impacto:** ADR-0019, `docs/phase3-2/*`, tests de regresión y README/documentación profesionalizada.

## R-014 — Decisión de alcance

- **Pregunta:** ¿Merece la pena pasar a Fase 1?
- **Fuentes:** síntesis de R-001–R-013; entorno real; riesgos.
- **Resultado:** el hueco existe pero es estrecho; el valor depende de ejecutar fault injection + integridad + evidencia, no de reimplementar Sigma/SIEM.
- **Decisión:** **GO condicionado** a Fase 1 (modelo + CLI), no a producto completo; revisión humana antes de escribir código.
- **Impacto:** `PHASE0-REPORT.md`, sección 18 y `roadmap.md`.

---

## Pendiente de investigación (no bloquea Fase 1)

- RUSTSEC/CVEs de las dependencias.
- Árbol transitivo real y tamaño de binario.
- Roadmap/issues de DetectTrace y DRL por si añaden fault injection.
- Benchmarks de ingesta/replay.
- Compatibilidad de `rsigma` con versiones futuras de Rust.
- Licencia definitiva de Security-Datasets.
- Comportamiento real de `jsonschema` con manifiestos grandes.
