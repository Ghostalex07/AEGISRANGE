# Riesgos técnicos y de proyecto

Fecha: 2026-12-14. Escala: probabilidad/impacto cualitativos. No se han medido rendimiento ni cobertura; esos riesgos siguen abiertos.

| # | Riesgo | Prob. | Impacto | Mitigación / disparador |
|---|---|---|---|---|
| R1 | **Solapamiento y erosión de originalidad.** DetectTrace ya diagnostica la primera etapa; Detection-Replay-Lab ya hace replay; ambos podrían añadir inyección de fallos. | Alta | Alto | Posicionar en inyección semántica + integridad + evidencia local; comparar explícitamente; no reclamar novedad absoluta. Si un competidor cubre la combinación, redefinir el nicho o cancelar. |
| R2 | **Alcance excesivo.** Convertirlo en SIEM/collector/dashboard. | Alta | Alto | Fases cerradas; no empezar Fase 2 sin cerrar Fase 1; lista de no-objetivos en README y revisión por gate. |
| R3 | **Determinismo falso.** Hash maps, orden de SQLite, reloj, rutas o paralelismo alteran el resultado. | Media | Alto | Orden total explícito, `BTreeMap`, `logical_result_hash`, tests en dos procesos/timezones, revisión de cada fuente de orden. |
| R4 | **Timestamps ambiguos.** Logs sin zona, precisiones distintas, relojes no sincronizados. | Alta | Medio | Conservar texto original, declarar zona, fallar si falta, no usar ingesta para ordenar; tests de borde 1677/2262. |
| R5 | **Confusión hash = firma.** Un bundle manipulado se presenta como “verificado”. | Media | Alto | Documentar límites; `verify` solo detecta cambios; firma fuera de alcance; no usar lenguaje de autenticidad. |
| R6 | **Licencias incompatibles.** Copiar código de Hayabusa (RPL), Wazuh (GPL/AGPL), Chainsaw (GPL) o Soda (Elastic). | Media | Alto | Clean-room; allowlist MIT/Apache/BSD; revisar `cargo-deny`; atribución DRL-1.1 para reglas Sigma; no copiar código. |
| R7 | **MSRV incompatible.** `rsigma` 0.31 exige 1.97.1; `sqlx` 1.94; `aya` 1.98; el host tiene 1.91.1. | Alta | Medio | No adoptar esas dependencias ahora; fijar `rust-version`; probar en CI; actualizar toolchain solo con decisión explícita. |
| R8 | **Dependencia en mantenimiento pasivo.** `proptest` se declara casi feature-complete. | Media | Bajo | Propiedades acotadas + casos fijos; plan de sustitución; no parchear localmente. |
| R9 | **Rendimiento no medido.** 100k eventos pueden consumir más de lo estimado. | Alta | Medio | Benchmark antes de optimizar; límites; streaming; no publicar cifras sin ficha de hardware/dataset. |
| R10 | **Sobreajuste a fixtures.** Un diagnóstico que solo funciona con datos sintéticos. | Alta | Alto | Múltiples fuentes y formatos; casos negativos; datos reales sanitizados en fase posterior; no declarar cobertura universal. |
| R11 | **Privacidad.** Telemetría real contiene usuarios, comandos y rutas. | Media | Alto | Fixtures sintéticos por defecto; sanitización; no capturar producción; redacción explícita y marcada como no íntegra. |
| R12 | **SQLite se corrompe o crece sin control.** | Baja | Medio | WAL, backup consistente, `integrity_check`, retención, límites, migraciones; export bundle. |
| R13 | **Falsa sensación de seguridad.** Un `PASS` se interpreta como “no hubo ataque”. | Media | Alto | El informe declara que mide integridad del pipeline, no verdad absoluta; `UNKNOWN` cuando falta evidencia. |
| R14 | **eBPF/collector prematuro.** Complejidad, privilegios y MSRV. | Media | Medio | Fase 8; separar captura; Aya solo con necesidad y toolchain compatible. |
| R15 | **Fase 0 incompleta.** Sin código, sin benchmarks, sin auditoría de issues/CVEs, sin validación externa. | Alta | Medio | Declararlo en el informe; no marcar “producción”; revisión antes de Fase 1; completar en fases con evidencia. |
| R16 | **Adopción.** Sin usuarios, el proyecto no se valida. | Media | Medio | Casos de uso concretos (detection engineering, DFIR), CLI simple, ejemplos reproducibles, comparación honesta. |

## Riesgos que no se aceptan

- Ejecutar datos de eventos como comandos.
- Requerir root para procesar.
- Enviar telemetría a la nube por defecto.
- Introducir IA obligatoria o heurísticas no explicables.
- Prometer exactly-once, orden global o autenticidad criptográfica.
- Copiar código de proyectos con licencias incompatibles.

## Disparadores de parada

1. Un competidor publica la misma combinación con evidencia y mejor alcance: revisar el proyecto antes de escribir código.
2. El prototipo no logra el mismo resultado en dos ejecuciones: no avanzar a Fase 6.
3. Un fallo no puede atribuirse a una etapa con evidencia: no vender diagnóstico.
4. El coste de mantener un componente supera su valor: eliminar o integrar una herramienta existente.
