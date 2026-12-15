# Instalación y operación local — Fase 0

Estado: **planificado**. No hay binario todavía; los comandos de compilación fallarán hasta que exista `Cargo.toml` en Fase 1. Este documento fija el entorno real y el procedimiento previsto.

## 1. Entorno verificado (2026-12-14)

| Elemento | Valor real |
|---|---|
| SO | Linux Mint 22.3 (Zena), base Ubuntu noble |
| Kernel | 6.8.0-155-generic, x86_64 |
| Equipo | Lenovo 21C6S2J100, AMD Ryzen 5 PRO 5675U (6C/12T) |
| RAM | 31 617 716 kB (~30.15 GiB), swap 2 GiB |
| Disco `/home` | 628 GB, 379 GB disponibles |
| Rust | rustc/cargo 1.91.1, toolchain stable-x86_64-unknown-linux-gnu |
| Calidad | rustfmt 1.8.0-stable, clippy 0.1.91 |
| SQLite | 3.50.6 del sistema; el proyecto usará `bundled` |
| Docker | 29.10.2 / Compose 5.8.1 (no necesario) |
| Ausentes | cargo-audit, cargo-deny, gitleaks, trivy |

No se requiere root para compilar ni para procesar datos. No se requiere Docker, nube ni servicios.

## 2. Requisitos

- Linux x86_64 (Fase 1). Windows/macOS no se soportan todavía.
- Rust stable ≥ 1.91.1. El proyecto declarará `rust-version` y lo probará en CI.
- ~2 GB libres para toolchain, target y SQLite compilado; ~1 GB para datos de laboratorio de prueba.
- `git` para clonar; `pkg-config`/compilador C solo si se desactiva `bundled` (no recomendado).

## 3. Instalación prevista

```bash
git clone <url-del-repositorio> AEGISRANGE
cd AEGISRANGE
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --release
./target/release/aegis --help
```

Instalación en el usuario, sin escribir en `/usr`:

```bash
cargo install --path . --locked
# o, tras el primer release:
cargo install aegisrange --locked
```

No se usa `sudo`. Si se publica un binario, se verificará su hash y se documentará la plataforma.

## 4. Directorios

Prioridad de resolución:

1. `--data-dir <ruta>`.
2. `AEGIS_DATA_DIR`.
3. `$XDG_DATA_HOME/aegisrange` o `~/.local/share/aegisrange`.

```text
~/.local/share/aegisrange/
├── aegis.sqlite3        # store principal (WAL + SHM mientras corre)
├── experiments/         # manifiestos copiados/registrados
├── bundles/             # exports verificables
└── logs/                # opcional, sin secretos
```

Los fixtures no se copian por defecto: se referencian por ruta lógica y hash. El manifiesto del run registra la ruta relativa, no la absoluta, para que el bundle sea portable.

## 5. Primer flujo previsto (Fase 1+)

```bash
# 1. Validar un manifiesto (sin ejecutar)
aegis validate experiments/EXP-001/experiment.json

# 2. Ejecutar
aegis run experiments/EXP-001/experiment.json --seed 12345

# 3. Ver el diagnóstico y la evidencia
aegis show <run_id> --format json

# 4. Exportar y verificar
aegis export <run_id> --out bundles/EXP-001
aegis verify bundles/EXP-001
```

En Fase 1 solo se espera `validate` y los tipos; `run` llega con ingestión/replay en fases posteriores.

## 6. Presupuesto de recursos (estimación, no medición)

| Escenario | Disco | RAM pico esperada | Nota |
|---|---|---|---|
| 1 000 eventos | < 20 MB | < 50 MB | Incluye SQLite y binario. |
| 100 000 eventos (~500 B) | 50–250 MB | 100–300 MB | Depende de índices, WAL y derivados; **medir**. |
| 1 000 000 eventos | 0.5–2.5 GB | 0.3–1 GB | Fuera del objetivo inicial; requiere lotes y límites. |

No se publican cifras de rendimiento sin benchmark reproducible. El presupuesto se revisa tras la primera medición.

## 7. Operación y mantenimiento

- Copia de seguridad: cerrar el proceso o usar la API de backup de SQLite; copiar `.sqlite3` con WAL/SHM de forma consistente.
- Retención: los runs se pueden archivar/exportar y borrar; los originales no se comprimen silenciosamente.
- Migraciones: al abrir una base antigua, se aplican migraciones versionadas; nunca se edita el esquema a mano.
- Diagnóstico de problemas: `aegis doctor` (previsto) comprueba versión, permisos, espacio y estado de SQLite.
- Desinstalación: borrar el binario y, si se desea, el directorio de datos. No se toca el sistema.

## 8. CI local (opcional)

```bash
cargo install cargo-deny --locked
cargo install gitleaks --locked   # o binario verificado
cargo deny check
gitleaks detect --no-git -v
```

No se instalan herramientas globales sin necesidad. `cargo-audit` no se añade si `cargo-deny` ya cubre avisos. `trivy` solo si se publica una imagen; no es el caso en Fase 1.
