# AEGISRANGE — Auditoría técnica independiente de Fase 1

**Fecha:** 2026-12-14  
**Rol:** revisión técnica independiente (Rust, seguridad y arquitectura)  
**Alcance:** Fase 1 implementada; Fase 2 no auditada como implementación porque no existe.  
**Decisión final:** **APPROVED WITH CONDITIONS** — ver sección 18.

> Esta auditoría se hizo desde cero contra el código y los documentos, sin asumir como ciertas las conclusiones del informe de Fase 1. No se modificó código, esquemas, tests, dependencias ni documentación existente. Solo se creó este informe.

---

## 1. Resumen ejecutivo

La implementación de Fase 1 es pequeña, legible y coherente con su alcance declarado: un modelo JSON estricto para eventos y manifiestos mínimos, JSON Schema embebido, una CLI de validación y 47 tests en verde. No se encontraron vulnerabilidades explotables demostradas (corrupción de memoria, ejecución de comandos, red o escritura inesperada) en el código propio.

Sin embargo, **los 47 tests no demuestran que el modelo sea apto para iniciar una ingestión real**. Los dos huecos más importantes son de diseño de datos, no de compilación:

1. **`original.text` conserva el valor de texto UTF-8, no los bytes crudos de la fuente.** Un `String` no puede representar UTF-8 inválido, binario, el framing exacto de una línea JSONL ni el envelope original. No hay hash de bytes. Esto es una limitación declarada, pero debe convertirse en un contrato y un ADR antes de implementar ingestión.
2. **Las claves JSON duplicadas se aceptan silenciosamente y gana la última.** Se demostró que un documento con un `schema_version` futuro seguido de uno válido, o un `dataset.path` traversal seguido de uno seguro, devuelve `OK` y exit 0. Para una herramienta de integridad, dos parsers pueden interpretar el mismo documento de forma distinta.

Además hay problemas menores verificados: pánico del CLI ante un pipe de salida cerrado (`exit 101`), versión SemVer `1.0.0-01` aceptada pese a documentarse como SemVer estricto, tipos públicos que pueden serializar documentos inválidos, validación de rutas solo léxica, y cifras de dependencias en la documentación que no coinciden con las mediciones actuales.

**Conteo de hallazgos:** 0 CRITICAL, 0 HIGH, 2 MEDIUM, 6 LOW, 1 INFO.  
La decisión es **APPROVED WITH CONDITIONS** porque la Fase 1 sirve como capa de validación documental, pero la Fase 2 no debe comenzar su ingestión hasta cerrar las dos condiciones MEDIUM (contrato de bytes crudos y política de claves duplicadas).

---

## 2. Alcance y metodología

### Archivos inspeccionados

- `AGENTS.md`, `README.md`.
- `docs/PHASE0-REPORT.md` completo.
- `docs/phase1/report.md`, `architecture.md`, `event-model.md`, `experiment-model.md`, `cli.md`, `dependencies.md`.
- ADRs `0001` a `0010`, en especial `0004` y `0010`; `0010` es la corrección vigente de identidad para Fase 1.
- Todo `src/`: `lib.rs`, `main.rs`, `event.rs`, `experiment.rs`, `validation.rs`, `cli.rs`.
- Todo `tests/`: `validation_api.rs` y `cli_validate.rs`.
- `schemas/event.schema.json`, `schemas/experiment.schema.json`.
- Todos los fixtures de `fixtures/valid/` y `fixtures/invalid/`.
- `Cargo.toml`, `Cargo.lock`, `.gitignore`, ficheros de licencia.

No se releyeron en profundidad los documentos de investigación de Fase 0 ajenos al informe; esta auditoría es de la implementación, no una nueva revisión de mercado. No se consultaron advisories externos ni se ejecutaron herramientas no instaladas.

### Comandos y comprobaciones ejecutadas

- `pwd`, `git status --short`, `git ls-files`, `git branch --show-current`, `git rev-parse --abbrev-ref HEAD`.
- `cargo test --locked`, `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`.
- `cargo metadata`, `cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal` y variantes con features.
- Ejecución del binario release `target/release/aegis` con fixtures y archivos temporales fuera del repositorio.
- Pruebas adversariales con: claves duplicadas, UTF-8 inválido, anidamiento profundo, SemVer con cero inicial, rutas límite, archivo de ~1 MB, `/dev/null`, `/dev/zero`, directorio, archivo sin permisos, pipes cerrados y `/dev/full`.
- Programas temporales de solo lectura enlazados contra la librería compilada para comprobar roundtrip tipado y estados inválidos construibles desde la API pública.

Los artefactos temporales se crearon en `/tmp/opencode` y se eliminaron al terminar. No se instalaron herramientas globales ni se tocó el lockfile.

### Limitaciones de la auditoría

- `cargo-audit`, `cargo-deny`, `gitleaks` y `trivy` **no están instalados**; no se ejecutaron y no se afirma que las dependencias estén libres de vulnerabilidades.
- No hay historial Git (cero commits), por lo que no se pudo verificar el orden TDD declarado ni comparar contra versiones anteriores.
- No se hizo fuzzing ni análisis de `unsafe` dentro de dependencias.
- Las pruebas de escritura fallida se hicieron con pipes controlados desde Python y con `/dev/full`.

---

## 3. Estado del repositorio

- Directorio: `<repo>`.
- Rama: `main`, **sin commits** (`HEAD` no existe); repo inicializado pero todo el árbol está sin versionar.
- `git ls-files`: vacío; no hay archivos versionados.
- `git status --short`: todos los archivos aparecen como `??` (no tracked). Antes de esta auditoría había 59 archivos fuera de `target/` y `.git/`.
- No hay ramas remotas, tags, releases ni historial que permita atribuir cambios.
- `target/` existe por compilaciones locales y está ignorado por `.gitignore`.
- Este informe es el único archivo nuevo creado por la auditoría; el directorio `docs/audits/` no existía.

Consecuencia: el estado es reproducible solo por contenido actual, no por un commit. Para una fase de integridad esto es una deuda operativa, aunque el encargo pedía no hacer commits.

---

## 4. Auditoría del modelo de eventos

Archivo principal: `src/event.rs`. Esquema: `schemas/event.schema.json`.

### Lo que está bien

- `EventId` y `RecordId` son newtypes con `parse`, `Serialize`/`Deserialize` propios y validación estricta de prefijo, longitud 32 y hex minúscula (`src/event.rs:19-86`).
- `Event` rechaza campos desconocidos (`deny_unknown_fields`, `src/event.rs:140-155`). `source` y `original` también rechazan campos desconocidos.
- `parent_record_id` es obligatorio y nullable: el `deserialize_with` exige su presencia y el test `typed_event_requires_parent_field_presence` lo comprueba (`src/event.rs:131-148`, `src/event.rs:203-214`).
- `original` es un objeto separado con `media_type` y `text`; `interpreted` es opcional y nunca sustituye al original (`src/event.rs:123-129`, `src/event.rs:151-154`).
- La relación auto-padre se rechaza en la validación JSON (`src/validation.rs:247-261`).
- La identidad es deliberadamente opaca: el ADR-0010 corrige la promesa de Fase 0 de derivar IDs con BLAKE3. El código no finge generar hashes que no puede verificar.

### Distinción evento lógico / representaciones

**Respuesta a la pregunta fundamental:** el modelo *puede representar* la diferencia entre un evento lógico y sus representaciones, pero **no la garantiza**. `event_id` es una etiqueta lógica declarada por el productor; `record_id` identifica una representación; `parent_record_id` enlaza una representación derivada.

El validador no comprueba que:

- dos representaciones con el mismo `event_id` sean realmente el mismo evento;
- un `record_id` sea único;
- `parent_record_id` exista o apunte a un registro del mismo evento;
- un hijo comparta `event_id` con su padre;
- un ID haya sido derivado correctamente;
- un evento con `parent_record_id: null` sea realmente un original.

Esto está admitido en ADR-0010 y en `docs/phase1/event-model.md`, y es la decisión correcta para una fase sin ingestion. El riesgo residual es que el modelo permite estados inválidos desde la API tipada (ver AUDIT-005).

### Duplicados, secuencias y malformados

- **Duplicados:** no se detectan en Fase 1. Dos documentos pueden tener el mismo `record_id` y ambos validar. En fases posteriores la unicidad debe ser una restricción del store, no del JSON Schema aislado.
- **Eventos sin secuencia de origen:** el modelo no tiene un estado “sin secuencia”; exige `source.sequence` y `sequence_origin` (`source` o `reader`). Es una decisión razonable: si la fuente no numera, el lector debe asignar un índice determinista y marcarlo como `reader`. Falta definir si será base 0 o 1, si cuenta líneas físicas o registros válidos y cómo se relaciona con el offset de bytes. Debe fijarse antes de ingerir.
- **Eventos malformados:** se rechazan con `SCHEMA_ERROR`/`SEMANTIC_ERROR`; no hay modo de cuarentena ni de conservar un documento rechazado. Para un laboratorio de integridad, la ingestión deberá decidir si un registro inválido se rechaza, se conserva como evidencia cruda o ambas cosas.

### Campos y compatibilidad

- `schema_version` es un `String` en el struct, no una constante tipada; un `Event` construido o deserializado directamente puede llevar otra versión (AUDIT-005).
- `event_type`, `source.name`, longitudes y rangos solo están en JSON Schema; `serde` directo no los aplica. La documentación lo advierte (`docs/phase1/event-model.md:24`).
- La política de versión exacta y rechazo de campos desconocidos es estricta y segura para v0.1, pero implica que añadir cualquier campo obligatorio u opcional requiere `aegis.event/v0.2`; no hay negociación de capacidades. Es aceptable para el tamaño actual.
- `interpreted` como `Map<String, Value>` es libre; no se valida contra `original`, no se normaliza y no tiene límites internos distintos del tamaño total del documento. Es una vista, no una fuente de verdad.
- El orden de claves de `interpreted` al serializar no está documentado como contrato; si se usa en hashes futuros, habrá que definir serialización canónica (ya previsto en Fase 0).

---

## 5. Auditoría de conservación de datos

### Qué conserva realmente `original.text`

`OriginalContent.text` es un `String` de Rust (`src/event.rs:126-129`). El parser JSON (`src/validation.rs:136-137`) decodifica el string del envelope y entrega un valor UTF-8 válido.

Resultados experimentales:

- Un documento con `original.text` que contiene secuencias de escape literales (`\u0041`, `\/`), CRLF final, escapes `\r\n` y Unicode se validó correctamente.
- Al deserializar el `Event`, volver a serializarlo y deserializarlo, el **valor** de `original.text` fue idéntico: 49 bytes antes y después, incluyendo el CRLF final y las secuencias de escape.
- El envelope completo no fue idéntico: el archivo bruto medía 397 bytes y la reserialización 395 bytes. Desaparecen formato, orden de claves, espacios y posibles claves duplicadas del envelope; el CRLF exterior también se normaliza.
- Un byte UTF-8 inválido (`0xff`) produce `SYNTAX_ERROR` (exit 5); no se conserva.
- El modelo no tiene campo para bytes crudos, longitud original, offset, terminador de línea, codificación, hash ni error de decodificación.

Por tanto:

| Nivel | ¿Se conserva? |
|---|---|
| Secuencia de caracteres del texto asignado a `original.text` | **Sí** (UTF-8 válido, sin normalización Unicode) |
| Bytes UTF-8 exactos de ese texto | **Sí, para texto UTF-8 válido** (la codificación UTF-8 es canónica) |
| Bytes crudos de un registro fuente que no es UTF-8 válido o es binario | **No** |
| Framing exacto de una línea JSONL (LF/CRLF, línea final incompleta, si el terminador pertenece al payload) | **No definido por el modelo** |
| Bytes exactos del envelope JSON de Fase 1 | **No** |
| Prueba criptográfica de que el texto es el original recibido | **No** (sin hash ni firma) |

La documentación de Fase 1 reconoce que `original.text` no es necesariamente el flujo de bytes crudo (`docs/phase1/report.md:66`, ADR-0010). Es una descripción honesta, pero insuficiente para la promesa “nunca perder el original” a nivel byte a byte.

### Contrato conceptual recomendado para la ingestión futura

No se implementa en esta auditoría; debe quedar en un ADR antes de Fase 2:

1. **Leer bytes, no `String`.** El registro fuente se lee como bytes; se conserva el payload exacto en un almacén de bytes o BLOB. `original.text` pasa a ser una vista derivada solo si el registro es UTF-8 válido.
2. **Definir el framing.** Separador LF, política para CRLF, si el terminador forma parte del payload o solo del framing, y tratamiento de una última línea sin terminador. Guardar `offset`, longitud, número de línea/registro y tipo de terminador.
3. **Hashing sobre bytes exactos.** Calcular BLAKE3 completo (256 bits) sobre el dominio elegido (payload sin terminador o registro completo, pero documentado y versionado). El hash de evidencia no debe truncarse; si se usa para IDs, el truncado debe ser un campo distinto y documentado.
4. **No reserializar como fuente de verdad.** Parsear una copia para validar/interpretar; el original crudo es el arte de evidencia. Nunca reconstruir el original desde `interpreted` ni desde un `String`.
5. **UTF-8 inválido.** Rechazar el registro o conservarlo en cuarentena con el error de decodificación y los bytes crudos; nunca usar decodificación con pérdida (`from_utf8_lossy`) para evidencia.
6. **Límites antes de asignar.** Límite por registro, por número de registros y por dataset; leer de forma acotada sin cargar el archivo completo. La lectura debe usar buffers limitados, no `read_to_string` sobre el fichero entero.
7. **Claves duplicadas.** Política explícita antes de interpretar JSON: idealmente rechazar duplicados o preservar el crudo y marcar la ambigüedad; no usar `serde_json::Value` como única fuente de verdad (AUDIT-002).
8. **Secuencia del lector.** Índice determinista acordado (por ejemplo, ordinal de registro desde 0) y relación explícita con offset/línea; nunca basado en metadatos del sistema de archivos.
9. **Reanudación.** Un checkpoint debe incluir offset de bytes, secuencia, hash acumulado y estado de la última línea; reprocesar los mismos bytes debe producir los mismos IDs, hashes y errores.
10. **Errores parciales.** Cada registro inválido debe tener posición y causa; la ejecución debe decidir si aborta o continúa con evidencia de los registros ya procesados, sin transacciones a medias ambiguas.

Sin este contrato, una futura implementación que simplemente haga `serde_json::from_str::<Event>` o `BufRead::lines()` perdería exactamente la información que AEGISRANGE dice proteger. **Esto bloquea la ingestión de Fase 2.**

---

## 6. Auditoría del modelo de experimentos

Archivo: `src/experiment.rs`; esquema: `schemas/experiment.schema.json`.

- `id`: prefijo `EXP-`, mayúsculas/dígitos/guiones, máximo 64; correcto en schema y en `ExperimentId::parse` (`src/experiment.rs:22-41`). No se comprueba unicidad ni que la versión del manifiesto corresponda a una versión del dataset.
- `version`: el regex del schema y la documentación lo llaman “SemVer estricto” (`schemas/experiment.schema.json:19`; `docs/phase1/experiment-model.md:15`), pero acepta `1.0.0-01`. SemVer 2.0.0 prohíbe identificadores numéricos de prerelease con ceros iniciales. Ver AUDIT-004.
- `title` 1–200 y `description` opcional 0–2000; correctos en schema. El struct no los limita si se usa serde directo.
- `seed`: rango JSON seguro 0..9007199254740991 en schema; `u64` en Rust permite valores superiores si se deserializa directamente (AUDIT-005). No se usa todavía.
- `dataset.format`: solo `jsonl`; correcto para el alcance.
- `dataset.path`: validación léxica en `src/validation.rs:280-293`. Rechaza vacío, `/` inicial, NUL, `\`, `..`, componentes `ParentDir` y exige al menos un componente normal. No resuelve la ruta, no comprueba existencia, tipo de archivo ni symlinks.
- Formas aceptadas que conviene revisar: `dir/` (parece directorio), `a\nb.jsonl` (caracteres de control), `C:/x.jsonl` (en Linux es relativa; en Windows sería una unidad). No son traversal por sí solas en Linux, pero un consumidor futuro no debe tratar la validación léxica como autorización de apertura. Ver AUDIT-006.
- **Reproducibilidad:** no es demostrable todavía. `seed` no se usa, no hay hash de dataset, pipeline, fallos, assertion, versión de binario ni fecha lógica en el manifiesto. Es correcto para el alcance mínimo, pero no debe presentarse el manifiesto como suficiente para reproducir un experimento.

No se encontró path traversal clásico en Linux mediante `..`, ruta absoluta o backslash con la validación actual. La protección real de apertura y symlinks pertenece a Fase 2.

---

## 7. Auditoría de JSON Schema y validación

### Configuración

- Ambos esquemas usan Draft 2020-12 y `jsonschema::validator_for`; los tests confirman que compilan.
- Los esquemas se embeben con `include_str!` y no tienen `$ref` externos. `jsonschema` está con `default-features = false`; el árbol Linux no contiene `reqwest`, `tokio`, `hyper` ni TLS. La resolución de red está deshabilitada de facto.
- Los validadores se compilan una vez por proceso mediante `OnceLock` (`src/validation.rs:224-238`).
- `additionalProperties: false` y `deny_unknown_fields` son coherentes en raíz, `source`, `original` y `dataset`; `interpreted` es la excepción libre intencional.
- Las diferencias entre schema y structs tipados están documentadas: `schema_version` no es constante en el struct, patrones y rangos no se aplican en deserialización directa, `interpreted: null` lo acepta serde pero lo rechaza el schema, y el auto-padre se detecta en semántica. Ver AUDIT-005.

### Claves duplicadas — hallazgo confirmado

`serde_json::from_slice::<Value>` no rechaza claves duplicadas; la última gana (`src/validation.rs:136-137`). Pruebas realizadas:

| Documento temporal | Resultado del CLI |
|---|---|
| `schema_version` primero `aegis.event/v9.9`, después `aegis.event/v0.1` | `OK event aegis.event/v0.1`, exit 0 |
| `event_type` primero `BAD TYPE`, después `process_start` | `OK event aegis.event/v0.1`, exit 0 |
| `dataset.path` primero `../secret.jsonl`, después `input.jsonl` | `OK experiment aegis.experiment/v0.1`, exit 0 |

Esto no es solo una curiosidad: un validador que aplica la primera clave, un indexador que aplica la última o una herramienta que preserva el texto pueden discrepar sobre un documento aceptado. En una plataforma de integridad, la ambigüedad de parseo es un fallo de integridad. La limitación está documentada (`docs/phase1/event-model.md:87`), pero no hay test ni política de rechazo. Ver AUDIT-002.

### Anidamiento, tamaño y entradas hostiles

- Un `interpreted` con 126 arrays anidados (más los niveles del envelope, por encima del límite de recursión de 128 de `serde_json`) se rechaza con `SYNTAX_ERROR` / exit 5. El límite protege la pila, pero clasifica como error de sintaxis un JSON válido que excede una política de profundidad (AUDIT-008, INFO). No se observó desbordamiento de pila.
- Con el límite por defecto de 1 MiB, un documento válido de 1 000 440 bytes se validó correctamente; RSS máximo medido 8 576 KB. El tamaño de entrada acota la memoria de forma práctica en estas pruebas; no hay garantía formal de coste máximo más allá del límite.
- Los patrones son anclados y sencillos; no se identificaron expresiones regulares con backtracking explotable en los esquemas propios. No se hizo fuzzing de la librería `jsonschema`.
- Un documento con BOM UTF-8 inicial se rechaza como `SYNTAX_ERROR` (exit 5); JSON RFC 8259 no exige aceptar BOM, pero conviene documentarlo si se ingieren archivos de Windows.
- Un archivo con basura tras el objeto JSON se rechaza como `SYNTAX_ERROR` (exit 5).
- `validate_schema` informa solo del primer error; suficiente para automatización, aunque no ofrece lista completa.

---

## 8. Auditoría del CLI

Implementación: `src/cli.rs`, `src/main.rs`, `src/validation.rs`.

### Comportamiento verificado

| Prueba | Resultado real |
|---|---|
| `validate` sobre evento/experimento válido | exit 0, stdout `OK ...` |
| `--version` | exit 0 (`aegis 0.1.0`) |
| `--help`, `help validate` | exit 0 |
| Subcomando/opción incorrectos, `--max-bytes -1`, `--max-bytes abc` | exit 2 (clap) |
| Archivo inexistente | exit 3, `FILE_NOT_FOUND` |
| Directorio `/tmp` | exit 3, `IO_ERROR` (`EISDIR`) |
| Archivo sin permisos de lectura | exit 3, `IO_ERROR` (`Permission denied`) |
| `/dev/zero` | exit 4, `FILE_TOO_LARGE`, sin agotar memoria (lectura acotada) |
| `/dev/null` | exit 5, `SYNTAX_ERROR` |
| UTF-8 inválido, JSON truncado, trailing garbage, BOM | exit 5, `SYNTAX_ERROR` |
| Auto-padre | exit 8, `SEMANTIC_ERROR` |
| `--max-bytes` demasiado pequeño | exit 4, `FILE_TOO_LARGE` |

Los códigos 0 y 2–8 coinciden con la documentación en los casos probados. El límite por defecto es 1 048 576 bytes y la lectura usa `take(max_bytes.saturating_add(1))`; la comprobación de metadata es solo una optimización y no sustituye la lectura acotada (`src/validation.rs:149-187`). El archivo se abre y se lee del mismo descriptor, por lo que no hay un TOCTOU de tamaño por reemplazo de ruta entre `metadata` y `read`; sigue siendo posible un archivo especial que bloquee la apertura (FIFO), comportamiento normal de Unix no cubierto por tests.

### Defecto confirmado: pánico al fallar stdout/stderr

`run_from` usa `println!` para el éxito y `eprintln!` para errores (`src/cli.rs:45`, `src/cli.rs:49`). Estas macros entran en pánico si la escritura falla. Pruebas con pipes controlados desde Python (extremo lector cerrado antes de que el proceso escriba) y con `/dev/full`:

- `validate` de un fixture válido con stdout roto: **exit 101**, `failed printing to stdout: Broken pipe (os error 32)`.
- `validate` de un fixture inválido con stderr roto: **exit 101**.
- `validate` con stdout a `/dev/full`: **exit 101**, `No space left on device`.
- `--help > /dev/full`: exit 0 porque `error.print()` ignora el error (comportamiento distinto y silencioso, pero no es un pánico).

Esto contradice la afirmación de que el proceso no entra en pánico y rompe los códigos de salida documentados en una automatización Unix normal (`aegis ... | head`, colectores de logs que cierran su pipe, disco lleno). No es una vulnerabilidad de seguridad ni corrupción de datos; es robustez de CLI. Ver AUDIT-003. La solución recomendada es escribir con `writeln!` sobre `stdout().lock()`/`stderr().lock()`, manejar el `Result` y definir/documentar el exit code para error de salida (por ejemplo 3 o 0 para EPIPE), en lugar de `println!`/`eprintln!`.

### Otros aspectos

- Sin red, sin escritura de archivos, sin comandos externos, sin root; `#![forbid(unsafe_code)]` en lib y bin.
- Los únicos `expect` de `validation.rs` (`compile_schema`, `validate_semantics`) están respaldados por esquemas embebidos y validación previa; no dependen de entrada de usuario.
- El binario resuelve rutas relativas al directorio actual (normal en CLI). Los tests de CLI usan rutas relativas a la raíz del paquete; `cargo test` las resuelve correctamente, pero ejecutar el binario de test desde otro cwd no está soportado por esos tests.

---

## 9. Auditoría de seguridad

Modelo de amenaza proporcional: CLI local que lee un archivo JSON elegido por el usuario, sin red, sin privilegios y sin persistencia.

### A. Vulnerabilidades demostradas

No se demostró ninguna vulnerabilidad de memoria, ejecución, red, escritura arbitraria, path traversal clásico ni elevación de privilegios en Fase 1. El pánico por pipe roto (AUDIT-003) es un fallo de robustez, no una vulnerabilidad de seguridad. La ambigüedad de claves duplicadas (AUDIT-002) es un fallo de integridad/validación, no de ejecución.

### B. Riesgos plausibles

- **Advisories de dependencias:** no verificados; `cargo-audit`/`cargo-deny` ausentes. Podría haber vulnerabilidades conocidas en el árbol; no se afirma que no las haya.
- **Claves duplicadas:** un documento ambiguo puede superar la validación y ser interpretado de otra forma por un consumidor posterior.
- **Futura resolución de `dataset.path`:** la validación léxica no impide symlinks que escapen de la raíz, ni TOCTOU, ni directorios. No es explotable hoy porque no se abre la ruta, pero sí sería un riesgo de seguridad si Fase 2 la abre sin anclaje.
- **Consumo de recursos:** `--max-bytes` lo controla quien invoca; con un valor enorme, un archivo enorme puede consumir memoria/CPU. Es una decisión del operador local, no una entrada remota; el valor por defecto es 1 MiB. El parser limita profundidad, pero no hay límite separado de número de claves/arrays dentro del MiB.
- **Error de salida:** un pipe roto provoca pánico; no filtra secretos, pero puede generar ruido y códigos engañosos en CI.

### C. Limitaciones aceptadas del diseño

- No hay firma, autenticación ni anclaje externo; los hashes futuros serán de integridad, no de autenticidad.
- La ruta de entrada del CLI se abre siguiendo symlinks; el usuario local controla el argumento. No hay sandbox ni intención de aislar un atacante local.
- No hay conservación de bytes crudos en Fase 1 (AUDIT-001).
- No hay detección de claves duplicadas (AUDIT-002).
- No hay resolución de dataset (AUDIT-006).
- No hay CI, gitleaks ni trivy; no se ejecutaron.

---

## 10. Auditoría de Rust

- **Calidad idiomática:** buena para el tamaño. Módulos pequeños, nombres claros, `Result` explícito, `thiserror` para errores de dominio, sin `unwrap()` en rutas de entrada de usuario (`unwrap_or(1)` seguro en conversión de exit code). No hay `unsafe` propio; `#![forbid(unsafe_code)]` en `lib.rs` y `main.rs`.
- **Ownership/borrowing:** sin clones innecesarios relevantes; los clones de `path_text` están solo en errores de apertura; el `String` del `ValidDocument` es una copia pequeña. `OnceLock` evita recompilar esquemas.
- **Tipos:** newtypes de IDs y enums de `source.kind`, `sequence_origin`, `media_type` y `dataset.format` son buenos. `schema_version`, `event_type`, `version` y longitudes quedan como `String`/tipos amplios; esto permite estados inválidos vía serde directo (AUDIT-005). No se propone añadir campos ni abstracciones prematuras; sí que el límite de validación sea explícito en la API de ingestión.
- **Manejo de errores:** `ValidationError`/`ErrorKind` con códigos estables está bien. `compile_schema` usa `expect` solo sobre recursos embebidos; aceptable. El único problema de pánico real es la salida por `println!`/`eprintln!` (AUDIT-003).
- **Modularidad:** un paquete con lib+bin; no hay crates vacíos; coherente con ADR-0001. `validation.rs` es el módulo más grande y concentra carga, parseo, clasificación, schema y semántica; sigue siendo manejable (~350 líneas), pero al añadir ingestión convendrá no hacerlo crecer con I/O de datasets.
- **API pública:** `validate_bytes`/`validate_file`/`ValidDocument`/`ValidationError` son una interfaz pequeña y testeable. Los structs `Event`/`Experiment` exportan campos públicos; si se usan como API de construcción, conviene un constructor validado o documentar que `validate_bytes` es obligatorio.
- **Duplicación menor:** la validación de IDs está repetida entre `EventId` y `RecordId`; no justifica una abstracción genérica todavía.
- **MSRV/edición:** `rust-version = "1.91"`, edition 2024, compila con rustc 1.91.1. `cargo fmt --check` y `cargo clippy -D warnings` pasan. Sin `unsafe` propio. No se verificó MSRV de cada transitiva más allá de la compilación real.

---

## 11. Auditoría de dependencias

### Estado real

- `Cargo.lock` version 4 contiene **107 paquetes**: raíz `aegisrange` + **106 dependencias** (incluye dev-dependencies y paquetes específicos de otras plataformas).
- El árbol normal para `x86_64-unknown-linux-gnu` con `--edges normal` da **73 nombres+versión únicos** en mi medición, no 84. El comando documentado en `docs/phase1/dependencies.md:4` no reproduce la cifra de 84 de ese informe. No es un problema funcional, pero las cifras de auditoría deben ser trazables.
- Directas runtime: `clap` 4.6.10, `serde` 1.0.230, `serde_json` 1.0.157, `jsonschema` 0.66.1 (`default-features = false`), `thiserror` 2.0.21. Dev: `assert_cmd` 2.2.2, `predicates` 3.1.4, `tempfile` 3.27.0. Todas están justificadas por uso real en el código/tests.
- `jsonschema` es la dependencia más pesada en número de transitivas; a cambio evita validación manual incompleta. Con `default-features = false` no aparecen `reqwest`, `tokio`, `hyper`, TLS ni cliente HTTP en el árbol Linux. Los esquemas están embebidos y no usan resolución de ficheros/URL.
- Licencias declaradas por `cargo metadata`: MIT, Apache-2.0, MIT/Apache, BSD-2-Clause/Apache/MIT, Unlicense/MIT, MIT-0, Zlib, Unicode-3.0 y LLVM-exception; `r-efi` con alternativa LGPL no entra en el árbol Linux. No se detectó GPL/AGPL/LGPL obligatoria en Linux. La tabla de `dependencies.md` cuenta 106 dependencias en sus filas pero su encabezado dice 105 y el informe dice 106 paquetes totales; ver AUDIT-007.
- `LICENSE-MIT` y `LICENSE-APACHE` existen; `Cargo.toml` declara `MIT OR Apache-2.0`. Las obligaciones de avisos de licencias permisivas (por ejemplo Zlib/Unicode) no tienen aún un `THIRD_PARTY_NOTICES` generado; es deuda de release, no bloqueo de Fase 1.
- **No ejecutado:** `cargo audit`, `cargo deny check`, `gitleaks`, `trivy`; los cuatro comandos están ausentes. No hay CI ni workflow que los ejecute. Por tanto, no se afirma que no haya advisories ni secretos; simplemente no se verificó.
- No hay `unsafe` propio; no se auditó el uso de `unsafe` en dependencias (`jsonschema` y transitivas incluyen crates con `unsafe`/SIMD/FFI).

---

## 12. Auditoría de pruebas

### Resultado observado

`cargo test --locked`:

| Suite | Tests | Resultado |
|---|---:|---|
| Unitarios de librería | 12 | 12 passed |
| Tests del binario | 0 | 0 passed |
| Integración CLI | 13 | 13 passed |
| Integración API | 22 | 22 passed |
| Doc-tests | 0 | 0 passed |
| **Total** | **47** | **47 passed, 0 failed** |

`cargo fmt --all -- --check` y `cargo clippy --all-targets --all-features -- -D warnings` también pasan. El historial TDD no es verificable porque no hay commits; se acepta como afirmación del informe, no como evidencia independiente.

### Evaluación

Los tests cubren bien el camino feliz de ambos documentos, roundtrip tipado, códigos de salida 2–8, límites de tamaño, versión no soportada, campos desconocidos, auto-padre, path traversal/absoluto, JSON inválido, raíz no objeto y ayuda. No dependen de red y usan temporales para el archivo grande.

Puntos débiles:

- **No cubren los fallos encontrados:** claves duplicadas, pipe de salida roto, SemVer con cero inicial, UTF-8 inválido, anidamiento profundo, permisos/directorios, BOM/trailing garbage, estados tipados inválidos.
- `error_kinds_have_distinct_automation_exit_codes` no incluye `FileNotFound`, `Io` ni `FileTooLarge`; los códigos 3 y 4 se cubren solo en CLI, no en la matriz de unicidad.
- `cli_accepts_default_size_limit_for_normal_fixture` es casi redundante con los dos tests de éxito previos.
- Los tests CLI usan rutas relativas al cwd del paquete; funcionan con `cargo test`, pero no prueban invocación desde otro directorio ni con `--max-bytes` en el límite exacto.
- No hay tests de propiedades, fuzz ni mutación; no hay test de que el error de un documento no dependa del entorno.
- No hay test que documente explícitamente que `original.text` conserva escapes/CRLF/Unicode, ni que no conserva bytes inválidos.

### Casos adicionales concretos, por prioridad

1. **Claves duplicadas:** al menos `schema_version`, `event_type`, `dataset.path` y una clave dentro de `interpreted`; decidir si se rechazan o se documenta la última-gagna y comprobar el contrato.
2. **Salida:** stdout cerrado antes de escribir (EPIPE), stderr cerrado en error, `/dev/full`; esperar exit code gestionado y ausencia de pánico.
3. **Conservación:** evento con escapes JSON, CRLF, Unicode combinado, NUL escapado; comprobar valor de `original.text`; byte inválido `0xff` y UTF-8 truncado deben dar error gestionado sin corrupción.
4. **SemVer:** `1.0.0-01`, `1.0.0-0A`, `1.0.0+01`, `01.0.0`, prerelease vacío, build vacío; alinear schema, documentación y tests.
5. **Tipos:** deserialización directa de `Event` con `parent_record_id == record_id`, `interpreted: null`, `schema_version` incorrecta y `Experiment.seed` fuera de rango; si no se corrige la API, dejar explícito el límite con tests.
6. **I/O y límites:** archivo vacío, directorio, permiso denegado, FIFO con timeout (si se cubre), `--max-bytes` exactamente igual al tamaño, `0`, valor enorme y no numérico.
7. **Profundidad y tamaño:** 127/128/129 niveles anidados, array grande dentro de `interpreted`, documento válido cercano a 1 MiB; verificar código de error y memoria acotada.
8. **Rutas:** `dir/`, control characters/newline, `C:/x`, `./a/../b` (rechazo), y en Fase 2 symlink que sale de la raíz.
9. **CLI:** `--version`, `help validate`, opción desconocida, falta de valor para `--max-bytes`, invocación desde otro cwd.
10. **Propiedades/fuzz:** generar JSON aleatorio y mutaciones de fixtures; comprobar ausencia de pánicos, terminación y errores tipados.

---

## 13. Auditoría de rendimiento

No se inventaron benchmarks. Mediciones propias con el binario release actual:

| Medición | Resultado |
|---|---|
| Tamaño de `target/release/aegis` | 8 301 576 bytes |
| SHA-256 del binario | `464446896466d20744cd2c09e548aa9efe7480bd7173ef1e0b8a7e81108b81db` (coincide con el informe) |
| `validate event-minimal.json` | wall 0.00 s (resolución de `time`), RSS máximo 6 656 KB |
| 100 ejecuciones de `validate event-minimal.json` | wall 0.54 s, user 0.20 s, sys 0.34 s, RSS máximo 6 784 KB (~5,4 ms/invocación) |
| Documento válido de 1 000 440 bytes | exit 0, wall 0.00 s, RSS máximo 8 576 KB |
| `validate fixtures/valid/experiment-full.json` (informe) | 7 168 KB RSS; no se repitió la medición exacta |

Observaciones:

- El coste dominante en documentos pequeños es el arranque del proceso y la compilación inicial del validador de schema en cada invocación (no se reutiliza entre procesos). Para una CLI de un documento es aceptable; para ingestión masiva se compilará una vez por proceso.
- El RSS medido es bajo y el consumo con 1 MB de entrada aumentó solo ~2 MB. No se observó un problema de rendimiento que justifique optimizar prematuramente.
- Las cifras del informe (0,50 s/100, RSS 6 784 KB) son compatibles con las mías (0,54 s/100, RSS 6 784 KB) dentro de la variación de ejecución; no hay contradicción relevante.
- No hay benchmarks de throughput, datasets grandes, concurrencia, SQLite ni BLAKE3 porque no están implementados. No se afirma nada sobre ellos.
- La dependencia `jsonschema` aumenta tamaño de binario y tiempo de compilación; es un trade-off razonable frente a escribir un validador propio. No se recomienda cambiarla en Fase 1.

---

## 14. Preparación para Fase 2

La arquitectura actual **no está lista para ingerir JSONL sin una capa nueva bien definida**. Está preparada como base de validación, no como almacén de bytes ni motor de ingestión. Análisis de los puntos solicitados:

1. **Lectura incremental:** no existe. Fase 2 debe leer por bloques/registros acotados, no el archivo completo; `std::io::BufRead` con límite por línea o un lector de bytes propio. No se requiere Tokio.
2. **Conservación de bytes originales:** no existe; `original.text` es `String`. Debe añadirse almacenamiento de bytes crudos y no derivar la evidencia de `String` (ver sección 5 y AUDIT-001).
3. **Secuencias de lector:** el modelo tiene `sequence_origin: reader`, pero no define el algoritmo. Fijar ordinal determinista por registro, base y relación con offset/línea.
4. **Generación de IDs:** Fase 1 no la implementa (ADR-0010). Antes de ingerir, decidir en ADR si el ingestion genera IDs opacos o derivados de fuente+posición+hash; no puede depender de `interpreted`.
5. **Hashing futuro:** no hay BLAKE3. Si se introduce, hashear bytes exactos con dominio documentado; BLAKE3 completo para evidencia, truncado solo para IDs si se decide. `blake3` no está aún compilado en este árbol; su adopción requiere el ADR y test de compilación.
6. **Límites de bytes y eventos:** el CLI limita el documento de validación a 1 MiB; no existe límite de dataset ni de número de eventos. Definir límites por registro, por archivo y por experimento antes de leer.
7. **Límites por línea:** no existe lector de líneas. Definir máximo de bytes de registro y política para líneas vacías; no usar `read_to_string` ni `lines()` sin cota.
8. **Claves duplicadas:** sin política (AUDIT-002). En un JSONL crudo, preservar bytes permite detectarlas o rechazarlas; no usar `Value` como única representación.
9. **UTF-8 inválido:** el validador rechaza el documento completo con `SYNTAX_ERROR`; no hay cuarentena ni bytes crudos. Decidir rechazo con evidencia o cuarentena.
10. **CRLF y línea final incompleta:** no definidos. Fijar si CRLF se conserva o se normaliza, cómo se cuenta, y si una última línea sin LF es un registro válido marcado o un error de truncado.
11. **Resolución segura de rutas:** `dataset.path` solo es léxico. Anclar a una raíz de experimentos explícita; rechazar rutas absolutas, `..`, componentes vacíos y caracteres de control; comprobar tipo de archivo. No confiar en la validación del manifiesto como autorización.
12. **Symlinks y TOCTOU:** no comprobados. En Linux, abrir la raíz y recorrer componentes con `openat`/`O_NOFOLLOW`, o usar `openat2` con `RESOLVE_BENEATH`/`RESOLVE_NO_SYMLINKS` (kernel 6.8 disponible) mitiga escapes; si se usa `canonicalize`, comprobar prefijo de raíz y documentar la ventana TOCTOU. No añadir dependencias sin evaluarlas.
13. **Determinismo:** no hay aún pipeline; el orden de lectura por offset, secuencia del lector, IDs/hashes y errores debe ser independiente de `HashMap`, mtime, orden de directorios y reloj de pared. Reutilizar el principio de orden total de ADR-0005.
14. **Errores parciales:** hoy el CLI falla el documento completo. En ingestión, decidir y registrar errores por registro con offset/línea; no perder los ya leídos ni dejar estado ambiguo.
15. **Reanudación y reproducibilidad:** no existe checkpoint. Debe basarse en offset de bytes + secuencia + hash/estado, y reproducir los mismos IDs/hashes al repetir. La reproducibilidad del manifiesto actual es mínima (sin hash de dataset ni pipeline); ampliarla cuando exista ejecución real.

### Arquitectura mínima recomendada (no implementada)

Un módulo de ingestión síncrono con dos responsabilidades separadas: (a) un **record reader** de bytes con límites y framing explícito; (b) un **interpreter** que parsea una copia, valida y produce la vista tipada, dejando el crudo intacto. El almacén de evidencia puede posponerse si el primer slice trabaja en memoria y produce un bundle verificable; SQLite, BLAKE3 y Tokio deben entrar solo con justificación de consumidor real. No se autoriza Fase 2 automáticamente.

---

## 15. Hallazgos clasificados

### AUDIT-001 — Conservación de bytes crudos no garantizada (MEDIUM)

- **Archivo/línea:** `src/event.rs:123-129` (`OriginalContent { media_type, text: String }`), `src/event.rs:151-154`; `docs/phase1/report.md:66`; ADR-0010 líneas 10 y 23.
- **Evidencia:** roundtrip tipado con `original.text` de 49 bytes (escapes `\u0041`, `\/`, CRLF final, Unicode) conserva exactamente el valor del texto, pero el envelope pasó de 397 a 395 bytes; un byte UTF-8 `0xff` se rechaza con `SYNTAX_ERROR`; no hay campo de bytes crudos ni hash.
- **Comportamiento observado:** se preserva el texto UTF-8 como valor, no el flujo de bytes de la fuente, el framing JSONL, binario/UTF-8 inválido ni el envelope original.
- **Impacto:** no se puede demostrar conservación byte a byte, hashear el original de forma reproducible ni reconstruir la fuente si no era UTF-8 válido. Es el riesgo central para la hipótesis de integridad.
- **Reproducibilidad:** alta (fixture temporal de escape/CRLF/Unicode + roundtrip; byte inválido).
- **Solución recomendada:** ADR y contrato de bytes crudos de la sección 5 antes de la ingestión; almacenar bytes, framing y offsets; hash BLAKE3 del dominio exacto; `original.text` como vista derivada. No añadir campos a v0.1 sin subir versión si cambia el significado.
- **¿Bloquea Fase 2?** **Sí**, la ingestión no debe empezar sin ese contrato.

### AUDIT-002 — Claves JSON duplicadas aceptadas silenciosamente (MEDIUM)

- **Archivo/línea:** `src/validation.rs:136-137` (`serde_json::from_slice::<Value>`); `docs/phase1/event-model.md:87` (limitación documentada).
- **Evidencia:** tres documentos temporales con claves duplicadas devolvieron exit 0: `schema_version` `v9.9`→`v0.1`; `event_type` `BAD TYPE`→`process_start`; `dataset.path` `../secret`→`input.jsonl`.
- **Comportamiento observado:** `serde_json::Value` conserva la última clave; el validador no detecta la ambigüedad.
- **Impacto:** un documento puede parecer inválido a un lector first-wins y válido a AEGISRANGE; oculta valores y rompe la reproducibilidad del parseo. En integridad de telemetría es un fallo relevante.
- **Reproducibilidad:** alta (CLI + documentos temporales).
- **Solución recomendada:** política explícita de rechazo (preferible) o preservación/marcado de duplicados; parser raw-aware o pre-scan de claves antes de `Value`; tests para raíz, `source`, `original`, `dataset` e `interpreted`. No usar solo `serde_json::Value` como base de ingestión.
- **¿Bloquea Fase 2?** **Sí**, debe decidirse y probarse antes de ingerir/parsear JSONL.

### AUDIT-003 — Pánico del CLI al fallar stdout/stderr (LOW)

- **Archivo/línea:** `src/cli.rs:45` (`println!`), `src/cli.rs:49` (`eprintln!`); `src/cli.rs:37` ignora `error.print()`.
- **Evidencia:** con el extremo lector de stdout cerrado antes de escribir, `validate` de fixture válido terminó con exit 101 y panic `failed printing to stdout: Broken pipe (os error 32)`; con stderr cerrado en un documento inválido, exit 101; con stdout a `/dev/full`, exit 101. `--help > /dev/full` terminó 0.
- **Comportamiento observado:** error de escritura de salida se convierte en pánico de Rust; no se usan los códigos documentados.
- **Impacto:** rompe automatización Unix (`| head`, cierre de logs, disco lleno), genera ruido y contradice la afirmación de ausencia de pánicos. No hay pérdida de datos ni seguridad comprometida.
- **Reproducibilidad:** alta (pipes controlados con Python; `/dev/full`).
- **Solución recomendada:** `writeln!` sobre stdout/stderr bloqueados, manejar `Result`, definir y documentar exit code para error de salida (EPIPE/ENOSPC); tests de pipes cerrados. No cambiar los códigos de validación existentes.
- **¿Bloquea Fase 2?** No.

### AUDIT-004 — SemVer no es estricto: acepta prerelease numérico con cero inicial (LOW)

- **Archivo/línea:** `schemas/experiment.schema.json:19`; `docs/phase1/experiment-model.md:15`.
- **Evidencia:** `version: "1.0.0-01"` devuelve `OK experiment aegis.experiment/v0.1` (exit 0). SemVer 2.0.0 exige que identificadores numéricos de prerelease no tengan ceros iniciales.
- **Comportamiento observado:** el regex de v0.1 acepta una versión inválida según la especificación que dice aplicar.
- **Impacto:** manifiestos rechazados por herramientas SemVer estrictas pueden pasar AEGISRANGE; inconsistencia de contrato, sin impacto de seguridad.
- **Reproducibilidad:** alta (CLI).
- **Solución recomendada:** ajustar el regex o usar un parser SemVer; añadir tests de ceros iniciales, prerelease/build vacíos y límites; mantener v0.1 solo si el cambio es compatible o documentar corrección de validación.
- **¿Bloquea Fase 2?** No.

### AUDIT-005 — La API tipada permite construir/deserializar documentos inválidos (LOW)

- **Archivo/línea:** `src/event.rs:140-155` (campos públicos, `schema_version: String`, `event_type: String`); `src/experiment.rs:73-84`; advertencia en `docs/phase1/event-model.md:24` y `docs/phase1/experiment-model.md:22`.
- **Evidencia:** un `Event` temporal con `schema_version: "not-a-version"` y `event_type: "BAD TYPE"` se serializa correctamente, pero `validate_bytes` lo rechaza; `serde_json::from_value::<Event>` acepta auto-padre e `"interpreted": null`; `Experiment.seed = 9007199254740992` se deserializa y luego no valida.
- **Comportamiento observado:** `serde` directo no es la frontera de validación; solo `validate_bytes`/CLI aplican schema y semántica.
- **Impacto:** un consumidor futuro (o test) que construya/deserialice tipos y los persista sin pasar por el validador puede emitir documentos inválidos. Está documentado como advertencia, no oculto.
- **Reproducibilidad:** alta (programa temporal enlazado contra la librería).
- **Solución recomendada:** si la API va a usarse para ingerir, añadir constructores validados o hacer privados los campos mutables, o imponer `validate_bytes` antes de persistir; tests de los estados inválidos. No es necesario un rediseño grande ahora.
- **¿Bloquea Fase 2?** No si la ingestión valida siempre antes de persistir; condición recomendada.

### AUDIT-006 — Validación de `dataset.path` solo léxica (LOW)

- **Archivo/línea:** `src/validation.rs:280-293`; `docs/phase1/experiment-model.md:41-48`.
- **Evidencia:** aceptan exit 0 `"dir/"`, `"a\nb.jsonl"` y `"C:/x.jsonl"`; no se comprueba existencia, tipo, raíz ni symlinks (documentado).
- **Comportamiento observado:** la función rechaza traversal clásico en Linux, pero no es una autorización de apertura ni una resolución de ruta.
- **Impacto:** si Fase 2 abre la ruta validada sin anclaje puede sufrir escape por symlink/TOCTOU o intentar abrir un directorio; hoy no hay apertura y no es explotable en Fase 1.
- **Reproducibilidad:** alta (CLI con manifiestos temporales).
- **Solución recomendada:** resolver en Fase 2 bajo una raíz explícita, rechazar directorios/controles, usar `openat`/`O_NOFOLLOW` u `openat2` con `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS`; tests con symlink fuera de raíz. Endurecer la política de componentes si se considera necesario.
- **¿Bloquea Fase 2?** No para el validador actual; es requisito de aceptación del slice de ingestión que abra datasets.

### AUDIT-007 — Cifras de dependencias en documentación no coinciden con el estado actual (LOW)

- **Archivo/línea:** `docs/phase1/dependencies.md:28-29` y `:35`; `docs/phase1/report.md:132`.
- **Evidencia:** `Cargo.lock`/`cargo metadata` tienen **107 paquetes** (raíz + 106 dependencias), no 106/105; la tabla de licencias tiene filas que suman 106 dependencias pero el encabezado dice 105. Mi conteo del árbol Linux normal da 73 nombres+versión únicos, no 84.
- **Comportamiento observado:** las cifras del informe no se reproducen con los comandos documentados; no afecta a compilación ni licencias detectadas.
- **Impacto:** trazabilidad y confianza en el informe; deuda documental.
- **Reproducibilidad:** alta (`cargo metadata`, `Cargo.lock`, `cargo tree`).
- **Solución recomendada:** recalcular con un script reproducible, documentar el comando exacto y qué incluye (raíz, dev, target), y corregir ambos documentos; no tocar el lock.
- **¿Bloquea Fase 2?** No.

### AUDIT-008 — JSON válido demasiado anidado se reporta como `SYNTAX_ERROR` (INFO)

- **Archivo/línea:** `src/validation.rs:136-137`; sin test de profundidad.
- **Evidencia:** un evento con 126 arrays anidados dentro de `interpreted` (más niveles del envelope, por encima del límite de recursión de `serde_json`) devuelve exit 5 con `recursion limit exceeded`.
- **Comportamiento observado:** el límite de profundidad del parser protege la pila, pero la clasificación es `SYNTAX_ERROR` y no está documentado como política de Fase 1.
- **Impacto:** el llamador no distingue JSON mal formado de límite de recursos; documentos válidos pero profundos se rechazan con un código engañoso. Bajo impacto.
- **Reproducibilidad:** alta (documento temporal).
- **Solución recomendada:** documentar el límite y añadir tests de profundidad; opcionalmente mapear el error de recursión a un código de límite si se necesita en automatización. No es necesario cambiarlo ahora.
- **¿Bloquea Fase 2?** No.

### AUDIT-009 — Cobertura de tests insuficiente para los contratos de integridad (LOW)

- **Archivo/línea:** `tests/validation_api.rs`, `tests/cli_validate.rs`.
- **Evidencia:** 47 tests en verde; ninguna prueba cubre claves duplicadas, pipes cerrados, UTF-8 inválido, anidamiento, ceros iniciales SemVer, permisos/directorios o estados tipados inválidos; se observaron los fallos de AUDIT-002/003/004/005/008 fuera de la suite.
- **Comportamiento observado:** la suite no detecta regresiones en los puntos más delicados para integridad y automatización.
- **Impacto:** confianza excesiva en el verde; los bugs actuales pasaron inadvertidos.
- **Reproducibilidad:** alta (ejecución de la suite y pruebas temporales).
- **Solución recomendada:** incorporar los casos priorizados de la sección 12 antes de ampliar el alcance; no añadir tests en esta auditoría.
- **¿Bloquea Fase 2?** No, pero deben estar presentes antes de confiar en el pipeline de ingestión.

---

## 16. Riesgos aceptados

1. **Sin autenticidad ni firma:** hashes futuros solo detectarán cambios accidentales/simples; no hay anclaje externo.
2. **Confianza en la ruta de entrada:** el CLI lee el archivo que indique el usuario y sigue symlinks; no es un sandbox.
3. **Sin aislamiento de procesos:** no hay límites de CPU/tiempo; solo límite de bytes y profundidad del parser.
4. **`--max-bytes` controlado por el invocador:** puede aumentarse; el valor por defecto es 1 MiB.
5. **Sin resolución de datasets en Fase 1:** `dataset.path` es una declaración léxica.
6. **Sin advisories ni escaneo de secretos ejecutado:** deuda de CI; no se sabe si hay CVEs en dependencias.
7. **Sin `unsafe` propio, pero dependencias no auditadas:** el riesgo de FFI/unsafe transitivo permanece.
8. **Sin commits:** el estado no es reproducible por hash Git; el informe de fase anterior y este documento conviven con el árbol sin versionar.
9. **Cifras de dependencias documentadas desactualizadas:** corregibles sin impacto funcional.
10. **BOM y JSON con límites del parser:** documentados como rechazo de sintaxis; si se requiere interoperabilidad con archivos Windows/BOM, se decidirá en ingestión.

---

## 17. Correcciones recomendadas

Sin implementar nada, en orden de prioridad:

1. **Antes de Fase 2 (bloqueante):** escribir un ADR de contrato de bytes crudos y framing JSONL; definir almacenamiento de bytes, offsets, terminadores, UTF-8 inválido, límites, hash BLAKE3 y derivación/opacidad de IDs (AUDIT-001).
2. **Antes de Fase 2 (bloqueante):** fijar la política de claves duplicadas, implementar detección/rechazo o cuarentena y añadir tests; no basar la ingestión en `serde_json::Value` sin política (AUDIT-002).
3. **Corrección pequeña recomendada ya:** reemplazar `println!`/`eprintln!` por escritura controlada y definir exit code de error de salida; tests de pipes cerrados y `/dev/full` (AUDIT-003).
4. **Corrección pequeña:** endurecer SemVer o documentar la desviación; añadir tests (AUDIT-004).
5. **Diseño de API:** decidir si los tipos públicos se construyen solo mediante validación o si se añaden constructores validados; como mínimo, la ingestión debe validar antes de persistir (AUDIT-005).
6. **Fase 2:** implementar resolución de dataset anclada a raíz y resistente a symlinks/TOCTOU; rechazar directorios y componentes de control; tests (AUDIT-006).
7. **Documentación:** corregir conteos de dependencias y método de medición (AUDIT-007).
8. **Robustez:** documentar/mapear el límite de profundidad y añadir test (AUDIT-008).
9. **Tests:** incorporar los casos priorizados de la sección 12 y, cuando exista CI, `cargo fmt --check`, clippy, tests, `cargo audit`/`cargo deny`, gitleaks/trivy según disponibilidad; no afirmar que ya están (AUDIT-009).

---

## 18. Decisión final

# APPROVED WITH CONDITIONS

La Fase 1 es técnicamente sólida para su alcance declarado —validación de documentos JSON, modelo mínimo y CLI— y no presenta hallazgos CRITICAL/HIGH. Los 47 tests pasan, el formato y clippy están limpios, el binario release se construye y las comprobaciones de memoria/tiempo son razonables.

La aprobación es **condicionada** porque los tests verdes no cubren los dos problemas que más afectan a la misión de AEGISRANGE:

- **Condición bloqueante 1 (AUDIT-001):** antes de implementar ingestión, aprobar un ADR con el contrato de bytes crudos, framing, UTF-8 inválido, hashing y relación con IDs.
- **Condición bloqueante 2 (AUDIT-002):** antes de ingerir/parsear JSONL, definir e implementar la política de claves duplicadas y sus tests.

Condiciones no bloqueantes recomendadas antes de usar la CLI en automatización o cerrar la deuda de Fase 1: corregir el pánico de salida (AUDIT-003), SemVer (AUDIT-004), aclarar la frontera de la API tipada (AUDIT-005), documentar/implementar la resolución segura de rutas en Fase 2 (AUDIT-006), corregir cifras documentales (AUDIT-007) y ampliar tests (AUDIT-009).

**No se autoriza Fase 2 por esta auditoría.** Una vez cerradas las dos condiciones bloqueantes y revisadas por el responsable, el siguiente paso razonable es un slice mínimo de ingestión JSONL con lector de bytes acotado, política de duplicados, resolución de rutas y tests adversariales; sin Tokio, sin SQLite y sin BLAKE3 hasta que el ADR de bytes/IDs justifique su incorporación.

---

## Estado de resolución tras Fase 1.1 (2026-12-14)

Esta sección se añade sin borrar ni reescribir la evidencia original de la auditoría. El detalle de cambios y comandos está en [docs/phase1-1/report.md](../phase1-1/report.md).

| Hallazgo | Estado | Evidencia de cierre |
|---|---|---|
| AUDIT-001 (MEDIUM) bytes/framing | **DOCUMENTED** | ADR-0011 y [integrity-contract.md](../phase1-1/integrity-contract.md): contrato de bytes, framing LF/CRLF/NONE, límites, hashes, reanudación y errores. **No implementado**; la condición se considera satisfecha documentalmente, no en código |
| AUDIT-002 (MEDIUM) claves duplicadas | **FIXED** | `UniqueValue` en `src/validation.rs` rechaza duplicados en cualquier objeto del envelope; `DUPLICATE_KEY`/exit 9; tests en raíz, `source`, `original`, `dataset`, `interpreted`, anidados, arrays y clave escapada |
| AUDIT-003 (LOW) pánico CLI | **FIXED** | `src/cli.rs` escribe con `Write`/`writeln!`; BrokenPipe y errores de stdout/stderr gestionados; tests unitarios, `/dev/full` y pipes reales |
| AUDIT-004 (LOW) SemVer | **FIXED** | Regex de `schemas/experiment.schema.json` alineada con SemVer 2.0.0; pruebas de válidos/inválidos |
| AUDIT-005 (LOW) API cruda | **FIXED** | `ValidDocument` privado con getters y solo obtenible por validación; ADR-0014 |
| AUDIT-006 (LOW) rutas | **DOCUMENTED** | ADR-0013 e [integrity-contract.md](../phase1-1/integrity-contract.md): raíz explícita, `openat`/`O_NOFOLLOW`/`openat2`, `fstat`, TOCTOU, symlinks. **No implementado**; validación léxica sigue sin autorizar apertura |
| AUDIT-007 (LOW) cifras de dependencias | **FIXED** | Cifras recalculadas y corregidas: 107 paquetes en `Cargo.lock` (raíz + 106), 73 entradas únicas en árbol normal Linux (raíz + 72) |
| AUDIT-008 (INFO) profundidad | **FIXED** | `RESOURCE_LIMIT`/exit 10 para `recursion limit exceeded`; test de 125/126 niveles; sin desactivar el límite |
| AUDIT-009 (LOW) tests adversariales | **FIXED** | Suite ampliada a 67 tests; matriz en [test-matrix.md](../phase1-1/test-matrix.md). Fuzzing/property tests/CI no forman parte de este cierre |

**Decisión:** la Fase 1.1 recibe **APPROVED** para su alcance (hardening y contratos). **Esta aprobación no autoriza Fase 2**; la implementación de ADR-0011/ADR-0013 y la revisión del responsable son pasos separados. `cargo-audit`, `cargo-deny`, Gitleaks y Trivy siguen sin ejecutarse por no estar instalados.
