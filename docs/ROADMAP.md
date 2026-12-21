# Roadmap

El objetivo inmediato es un **MVP pequeño, funcional y seguro**: una sola categoría de limpieza (temporales) construida sobre un motor de seguridad completo y probado. Todo lo demás se apoya en ese motor una vez validado.

## Estrategia de ramas

- `main` es estable y protegida: no se desarrolla directamente sobre ella.
- Cada funcionalidad vive en su propia rama `feat/*`, `fix/*`, `docs/*` o `chore/*` creada desde `main`.
- Una rama se integra por pull request con todas las verificaciones en verde y, si es destructiva, con los [criterios de aceptación de seguridad](SECURITY.md#criterios-de-aceptación-para-funcionalidades-destructivas) cumplidos.
- Commits con [Conventional Commits](https://www.conventionalcommits.org/).

## Fase 0 — Fundación

| Rama                       | Alcance                                                                                   | Estado      |
| -------------------------- | ----------------------------------------------------------------------------------------- | ----------- |
| `chore/project-foundation` | Tooling de calidad, Serena, documentación, arquitectura, políticas de seguridad, licencia | En progreso |

## Fase 1 — MVP (v0.1)

Orden recomendado. `feat/cleanup-history` se adelanta respecto del listado original porque el registro persistente de resultados es parte del flujo de limpieza obligatorio, no un extra.

| #   | Rama                      | Alcance                                                                                                                                                                                                                                                                                                                       | Destructiva  |
| --- | ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------ |
| 1   | `feat/app-shell`          | Layout, navegación entre secciones, `shared/ipc` tipado, CSP estricta, revisión de capabilities, eliminar plantilla                                                                                                                                                                                                           | No           |
| 2   | `feat/system-overview`    | Dashboard con información de solo lectura: SO, discos, espacio libre                                                                                                                                                                                                                                                          | No           |
| 3   | `feat/scan-engine`        | Modelos (`Candidate`, IDs opacos), escáner de solo lectura, clasificación, estado de sesión, `safety` de lectura (raíces protegidas, reparse points, rutas manipuladas)                                                                                                                                                       | No           |
| 4   | `feat/temp-cleaner`       | Primera categoría: temporales de usuario. `planner`, revalidación, `executor` por handle, vista previa, confirmación, reporte estimado vs. real                                                                                                                                                                               | **Sí**       |
| 4.1 | `feat/cleanup-production` | Infraestructura productiva sin habilitar la eliminación real: política por categoría, regla estricta de miniaturas (informativa), journal en la carpeta de la app, bloqueo entre instancias, recuperación de solo lectura, historial y reconocimiento. Diseño en [CLEANUP-PRODUCTION-DESIGN.md](CLEANUP-PRODUCTION-DESIGN.md) | No (prepara) |
| 4.2 | `feat/cleanup-production` | Permiso productivo, vigencias, D-6 y `execute_cleanup` sin registrar (**implementados, inalcanzables**; auditoría independiente pendiente). Pendiente: arnés de validación en máquina virtual (definido, no construido) y decisión sobre R-9. Habilitación solo con D-1 aceptada y criterios GO                               | **Sí**       |
| 5   | `feat/cleanup-history`    | Lo que quede del historial tras 4.1: retención (D-4, operación destructiva propia sobre datos de la app) y configuración                                                                                                                                                                                                      | No           |
| 6   | `feat/release-packaging`  | Metadatos, iconos, instalador, firma de código (si es viable sin costo recurrente), checklist de release                                                                                                                                                                                                                      | No           |

**Definición de MVP:** un usuario puede ver el estado de su sistema, escanear temporales, revisar y confirmar un plan, ejecutar la limpieza con revalidación, ver espacio estimado vs. recuperado con omisiones explicadas, y consultar el historial. Sin elevación de privilegios, sin telemetría.

## Fase 2 — Ampliación sobre el motor validado (v0.2+)

| Rama                        | Alcance                                                                                                                                       | Destructiva |
| --------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | ----------- |
| `feat/broken-installations` | Detección de aplicaciones con desinstalador o directorio inexistente; restos verificados. Backup de registro antes de tocar cualquier entrada | Sí          |
| `feat/storage-analyzer`     | Análisis de uso de disco por carpeta, solo lectura                                                                                            | No          |
| `feat/developer-cleanup`    | Artefactos regenerables (`node_modules`, `target/`, cachés de gestores de paquetes) con allowlist por herramienta                             | Sí          |

## Fase 3 — Avanzado (solo tras validar el motor de seguridad en producción)

- Archivos duplicados (verificación por hash completo, nunca eliminación automática).
- Docker: limpieza de imágenes, contenedores detenidos y caché de build mediante su CLI oficial. Volúmenes protegidos por defecto.
- WSL: información y compactación guiada mediante herramientas oficiales. Los VHDX nunca se eliminan.
- Cachés de navegadores (solo caché, nunca sesiones, cookies, credenciales ni marcadores).

## Explícitamente fuera de alcance

- Limpieza indiscriminada del registro.
- Optimizadores de RAM y cambios automáticos de servicios.
- Telemetría, cuentas o servicios en la nube.
- Elevación de privilegios al iniciar.
