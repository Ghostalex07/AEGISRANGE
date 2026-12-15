# Fase 2 — Revisión de seguridad de la ingestión JSONL

**Fecha:** 2026-12-14  
**Alcance:** lector JSONL, interpretación mínima, resolución de rutas y CLI `aegis ingest`. No incluye persistencia, red, ejecución de comandos, normalización, replay, fallos ni Sigma.

## 1. Activos y límites de confianza

| Activo | Confianza |
|---|---|
| Binario `aegis` y código fuente | Confiable (código del proyecto) |
| Directorio `--root` | **Confiable y explícito** por el operador; se abre una vez como descriptor |
| Ruta relativa `REL_PATH` | No confiable; se valida léxicamente y se resuelve sin seguir symlinks |
| Contenido del fichero JSONL | No confiable; bytes acotados, UTF-8/JSON validados, nunca ejecutados |
| stdout/stderr | Pueden fallar o romperse; no deben provocar pánico ni ocultar errores |
| Dependencias | Auditadas por licencia; sin `cargo-audit`/`cargo-deny` instalados en este entorno |

No se ejecutan comandos, no se abre red, no se escribe en disco, no se requieren privilegios y no se modifica el sistema operativo.

## 2. Controles implementados

### 2.1 Entrada y memoria

- Lectura streaming con `BufReader` y buffer acotado (64 KiB por defecto); el límite de fichero se comprueba sobre bytes realmente consumidos, no sobre metadatos.
- Límite de registro aplicado durante el escaneo, con tope adicional para `CRLF`; no se carga una línea excesiva completa.
- Límite de 100 000 registros no vacíos; las líneas vacías se contabilizan sin asignar payload.
- El lector conserva bytes exactos en `Vec<u8>` solo hasta `max_record_bytes`; no usa `from_utf8_lossy` ni sustituye bytes inválidos.
- Los límites son explícitos y configurables; no hay valores ilimitados por defecto.

### 2.2 Parseo JSON y frontera

- `interpret_payload` comprueba BOM y UTF-8 antes de parsear.
- El parseo usa el mismo `parse_unique_json` de Fase 1.1: rechaza claves duplicadas en cualquier objeto (incluidas formas escapadas equivalentes) y clasifica el límite de profundidad como `RECORD_RESOURCE_LIMIT`.
- Solo los objetos con `schema_version` que empieza por `aegis.event/` o `aegis.experiment/` entran en `validate_value` y se convierten en `ValidDocument`; el resto queda como JSON corriente, sin convertirse en evento AEGIS.
- No se usa `unsafe` directo en el crate (`#![forbid(unsafe_code)]`).
- Los mensajes de error no vuelcan el payload; solo describen el problema, código y ubicación.

### 2.3 Rutas

- La raíz se abre como descriptor de directorio y se verifica con `fstat`.
- Validación léxica: rechaza vacío, `.` aislado, rutas absolutas, `..`, `\`, `:`, NUL, controles C0/C1/DEL, componentes vacíos, `.` no inicial y `/` final; permite `.` solo como prefijo.
- Apertura con `openat2` relativo al descriptor de raíz y `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS|RESOLVE_NO_MAGICLINKS`, `O_NOFOLLOW|O_NONBLOCK|O_CLOEXEC|O_RDONLY`.
- Fallback por componentes con `openat` + `O_NOFOLLOW` (y `O_DIRECTORY` en intermedios) cuando `openat2` no está disponible.
- Verificación final con `fstat` sobre el descriptor abierto: solo fichero regular; `O_NONBLOCK` evita bloquearse en FIFOs.
- Sin `stat`-y-luego-`open`: no hay ventana TOCTOU sobre la ruta relativa.
- Los mensajes muestran la ruta relativa escapada y truncada (160 caracteres) y el componente fallido en el fallback; no revelan la ruta absoluta de la raíz.
- `rustix` 1.1.6 es la única dependencia añadida a `Cargo.toml`; ya estaba en `Cargo.lock` como transitiva, por lo que no entraron paquetes nuevos. Licencia permisiva.

### 2.4 CLI

- Escritura con `Write`/`writeln!`; nunca `println!`/`eprintln!` en producción.
- `BrokenPipe` en stdout con éxito devuelve 0; en fallo de ingesta conserva el código; otros errores de stdout intentan `error[IO_ERROR]` en stderr y devuelven 3; stderr roto no oculta el código de error.
- Salida JSON determinista sin timestamps ni volcado de eventos.

## 3. Hallazgos de la revisión

No se identificaron vulnerabilidades críticas o altas en el alcance implementado. Observaciones y límites:

| ID | Severidad | Observación | Estado |
|---|---|---|---|
| P2-SEC-001 | Info | El fichero se lee en memoria por registro, pero no se persiste ni se hashea; no hay evidencia duradera todavía. | Aceptado por alcance; contrato en ADR-0011 |
| P2-SEC-002 | Baja | `--root` es confiable y se sigue si es un symlink; un operador que apunte a una raíz ajena confía en esa raíz. | Documentado; el modelo de confianza es la raíz explícita |
| P2-SEC-003 | Baja | Hardlinks y montajes dentro de la raíz no se detectan; un atacante con control de la raíz puede eludir el confinamiento. | Documentado como límite de confianza (ADR-0013) |
| P2-SEC-004 | Baja | En kernels sin `openat2` o bajo seccomp que devuelve `EPERM`/`EINVAL`, el fallback por componentes no aplica `RESOLVE_BENEATH`; mantiene `O_NOFOLLOW` y verificación por descriptor, pero no protege frente a montajes dentro de la raíz. | Documentado |
| P2-SEC-005 | Info | `DatasetRoot::open` usa `File::open`; una raíz que sea FIFO podría bloquear antes de la comprobación `fstat`. | Aceptado: la raíz es una ruta confiable proporcionada por el operador |
| P2-SEC-006 | Info | `cargo-audit`, `cargo-deny`, Gitleaks y Trivy no están instalados; no se ejecutaron. | Pendiente para fase de calidad/CI |
| P2-SEC-007 | Info | No se añadió `proptest`/fuzz; los casos adversariales son deterministas y están listados en la matriz. | Aceptado por alcance |

## 4. Pruebas adversariales relevantes

- Duplicados en raíz, objetos anidados, arrays y claves escapadas (`tests/ingest_api.rs`, `tests/cli_ingest.rs`).
- UTF-8 inválido, UTF-8 truncado, BOM, JSON truncado, JSON no objeto y envelope AEGIS inválido.
- Límites exactos y un byte por encima de registro/fichero/número de registros; buffer cero; lecturas de un byte; error de E/S simulado.
- Rutas `..`, absolutas, backslash, `C:/...`, symlink, directorio, fichero inexistente y verificación de que la raíz absoluta no aparece en stderr.
- Pipes rotos y `/dev/full` en la CLI de validación (Fase 1.1) y política equivalente reutilizada en ingestión.

## 5. Riesgos residuales

- Sin hashing ni firma, la integridad de bytes solo existe durante la ejecución; no hay cadena de custodia persistente.
- La confianza en la raíz, hardlinks y montajes queda fuera del modelo; el aislamiento contra un atacante local con control de la raíz no es un objetivo de esta fase.
- No hay auditoría de vulnerabilidades de dependencias en este entorno; debe ejecutarse en CI o en una fase de calidad con red.
- El fallback de `openat2` no está cubierto por un test que simule explícitamente `ENOSYS`; se revisó por código.

## 6. Conclusión

La ingestión de Fase 2 aplica defensas proporcionales a su alcance: bytes acotados y exactos, parser sin pérdida de duplicados, frontera `ValidDocument`, apertura relativa a descriptor con `O_NOFOLLOW`/`fstat` y CLI sin pánicos. No se declara resistencia a un atacante con control de la raíz ni integridad persistente; ambas quedan documentadas como límites y trabajo futuro.
