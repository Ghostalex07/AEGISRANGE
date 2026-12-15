# ADR-0013 — Resolución segura de rutas de dataset en Fase 2

- **Estado:** aceptada para Fase 2 (no implementada)
- **Fecha:** 2026-12-14
- **Cierra:** AUDIT-006

## Contexto

`dataset.path` se valida léxicamente en Fase 1: rechaza vacío, `/`, `..`, `\` y NUL, y exige al menos un componente normal. Es una comprobación de forma, **no una autorización de apertura**. Acepta `dir/`, nombres con saltos de línea y `C:/x` (en Linux es una ruta relativa válida), y no impide que un symlink dentro del árbol apunte fuera. La Fase 2 abrirá ficheros; debe hacerlo sin convertir esa validación en una falsa garantía de confinamiento.

## Decisión

### Modelo de resolución

1. **Raíz explícita.** El llamador proporciona una raíz de datasets ya existente y de confianza (argumento `--datasets-root` o campo explícito de configuración). Nunca se infiere del directorio actual, de `HOME`, de variables de entorno ni de la ubicación del manifiesto sin declararlo. La raíz se abre una vez como descriptor de directorio; la ruta de la raíz es el único componente de confianza.
2. **Ruta relativa.** `dataset.path` se interpreta siempre relativa a esa raíz. Se rechazan rutas absolutas, prefijos de unidad, `..`, componentes vacíos por normalización, `\`, NUL y caracteres de control C0/C1/DEL (para evitar ambigüedad y log injection). Se permite `.` solo como prefijo explícito; la ruta se normaliza a componentes `Normal` no vacíos. Se rechaza un path vacío, `.` a secas, terminador `/` y cualquier componente que no sea un nombre normal.
3. **Sin expansión.** No se expanden `~`, variables de entorno, `%xx`, comodines ni rutas con `:`. En Linux `C:/x` es un nombre relativo válido, pero se documenta que el proyecto es Linux-first y no se promete portabilidad Windows.
4. **Apertura relativa al descriptor.** En Linux, para cada componente se usa `openat(dirfd, componente, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | (O_DIRECTORY en intermedios))`. El último componente se abre con `O_NOFOLLOW` y se verifica con `fstat` que es un fichero regular (`S_ISREG`), no directorio, FIFO, socket ni dispositivo. Nunca se hace `stat` y luego `open` por nombre.
5. **`openat2` cuando esté disponible.** Se prefiere `openat2` con `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS` en kernels que lo soporten (Linux ≥ 5.6; el entorno de desarrollo es 6.8). El fallback es el recorrido por componentes con `openat`/`O_NOFOLLOW`; si el fallback no puede garantizar la semántica, se falla de forma explícita en vez de degradar en silencio.
6. **Symlinks.** Se rechaza cualquier symlink en la ruta relativa, incluidos directorios intermedios y el componente final. Un symlink dentro de la raíz que apunte a otro punto del mismo árbol también se rechaza por política (predecible y auditable). La raíz en sí es el punto de confianza; si la raíz es un symlink, se resuelve una vez al configurarla y se documenta.
7. **TOCTOU.** Validar nombres y abrir deben ser una sola operación sobre descriptores: se abre la cadena con `openat`/`openat2` y se opera sobre el descriptor resultante. No se reabre por ruta tras validar. La comprobación de tipo se hace con `fstat` sobre el descriptor abierto. Cambiar un componente entre la validación y la apertura no debe permitir escapar porque no hay ventana de nombre.
8. **Directorios y tipos especiales.** Un dataset debe ser un fichero regular. Directorios, FIFOs, dispositivos, sockets y `/proc` mágicos se rechazan antes de leer. No se sigue `/proc/self/fd/...`.
9. **Límites de ruta.** Se mantiene el máximo de 512 caracteres del esquema; se rechazan componentes con nombre vacío o demasiado largos según el sistema. La resolución no debe recorrer más componentes de los presentes en la ruta validada.
10. **Hard links y montajes.** Un hard link dentro de la raíz puede apuntar al mismo inodo que un fichero externo; no se detecta de forma portable y se acepta como parte del límite de confianza de la raíz (el hash de contenido detecta cambios, no confinamiento). Bind mounts y montajes dentro de la raíz tampoco se neutralizan; la raíz es una frontera administrativa del usuario, no un sandbox del kernel.

### Errores previstos

Códigos de Fase 2 (no añadidos al CLI de validación en Fase 1.1): `ROOT_NOT_DIRECTORY`, `PATH_INVALID` (componentes/caracteres), `PATH_ESCAPE` (`..`/absoluta), `SYMLINK_REJECTED`, `NOT_REGULAR_FILE`, `OPEN_IO_ERROR`. El mensaje incluye la ruta relativa y el componente fallido, nunca la ruta absoluta si puede contener información sensible del entorno.

### Relación con la validación léxica actual

`validate_semantics` sigue siendo una comprobación de forma útil para rechazar manifiestos obviamente inválidos, pero **no autoriza** ninguna apertura. La Fase 2 debe llamar al resolvedor seguro aunque `validate_bytes` haya devuelto `Ok`. Está prohibido usar `Path::join` + `File::open` directamente sobre `dataset.path`.

### Alcance de plataforma

La implementación inicial es Linux (entorno de desarrollo Linux Mint 22.3, kernel 6.8, Rust 1.91.1). `openat`/`O_NOFOLLOW` están disponibles; `openat2` se detecta en tiempo de compilación/ejecución o con una comprobación de soporte. En plataformas sin estas garantías no se promete resolución segura: se devuelve error explícito o se pospone el soporte. No se introduce `unsafe` propio: las llamadas POSIX se harán mediante una dependencia auditada (p. ej. `rustix`/`nix`) o se evaluará entonces su coste y licencia.

## Alternativas consideradas

1. **Canonicalizar con `fs::canonicalize` y comprobar prefijo.** Sigue habiendo TOCTOU entre canonicalizar y abrir, y resuelve symlinks antes de decidir; insuficiente como garantía.
2. **`O_NOFOLLOW` solo en el último componente.** No impide que un directorio intermedio sea un symlink; rechazado.
3. **Confiar en la validación léxica de Fase 1.** No protege contra symlinks ni cambios; rechazado explícitamente.
4. **Sandbox con namespaces/chroot.** Fuera de alcance, requiere privilegios y no es necesario para un laboratorio local.

## Consecuencias

- La Fase 2 necesitará una dependencia POSIX pequeña y auditada o una capa fina de apertura; no se añade todavía.
- Los tests de Fase 2 deben incluir symlink final e intermedio, `..`, absolutas, NUL, control chars, directorio, FIFO y sustitución de fichero después de la validación.
- El contrato de bytes (ADR-0011) se apoya en este resolvedor para leer un fichero estable; un cambio de contenido se detecta por hash, no por la ruta.

## Evidencia

Auditoría AUDIT-006; `src/validation.rs::is_safe_relative_dataset_path`; `docs/phase1-1/integrity-contract.md`.
