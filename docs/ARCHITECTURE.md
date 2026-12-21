# Arquitectura

Este documento describe la **estructura objetivo** de Woden Cleaner. No todos los módulos existen todavía: cada uno se crea cuando una funcionalidad concreta lo necesita (ver [Regla de creación de módulos](#regla-de-creación-de-módulos)). Las políticas de seguridad que esta arquitectura implementa están en [SECURITY.md](SECURITY.md).

## Visión general

```text
┌─────────────────────────────── Proceso WebView (no confiable) ───────────────────────────────┐
│  React + TypeScript                                                                          │
│  App shell · Dashboard · Scanner · Cleanup · Applications · Storage · Developer · Settings    │
│  shared/ipc  ──►  comandos tipados, solo IDs opacos y parámetros acotados                    │
└───────────────────────────────────────────────┬──────────────────────────────────────────────┘
                                                │  Tauri IPC (capabilities de mínimo privilegio)
┌───────────────────────────────────────────────▼──────────────────────────────────────────────┐
│  Proceso Rust (confiable)                                                                    │
│  commands ─► scanner ─► (candidatos)                                                         │
│          ─► planner  ─► safety ─► (plan autorizado)                                          │
│          ─► executor ─► safety (revalidación) ─► platform::windows ─► sistema de archivos    │
│          ─► system (información de solo lectura)                                             │
│          ─► persistence (historial, backups de registro, configuración)                      │
└──────────────────────────────────────────────────────────────────────────────────────────────┘
```

Ideas centrales:

1. **El frontend presenta, el backend decide.** La UI nunca construye rutas ni operaciones del sistema; solo referencia entidades que el backend creó.
2. **Separación lectura / escritura.** `scanner` y `system` son de solo lectura. Solo `executor` puede modificar el sistema, y solo a partir de un plan autorizado.
3. **Defensa en profundidad.** `safety` valida al generar el plan **y** otra vez inmediatamente antes de cada operación.
4. **Adaptadores por plataforma y herramienta.** Todo acceso a APIs de Windows, Docker o WSL vive detrás de adaptadores específicos, nunca dispersos en la lógica de dominio.

## Límites de confianza

| Límite                       | Origen no confiable                      | Control                                                                            |
| ---------------------------- | ---------------------------------------- | ---------------------------------------------------------------------------------- |
| WebView → Rust (IPC)         | Cualquier dato enviado por el frontend   | Comandos explícitos, tipos estrictos, solo IDs opacos, capabilities mínimas        |
| Sistema de archivos → Rust   | Rutas, atributos y contenido observados  | Sin seguir reparse points, verificación de identidad de archivo, raíces protegidas |
| Tiempo (escaneo → ejecución) | Estado que pudo cambiar desde el escaneo | Revalidación completa justo antes de ejecutar (TOCTOU)                             |
| Herramientas externas        | Salida de Docker, WSL, desinstaladores   | Adaptadores dedicados, parsing estricto, nunca comandos arbitrarios                |

## Frontend

Estructura objetivo, organizada por funcionalidad (_screaming architecture_):

```text
src/
├── app/                 # App shell: layout, navegación, routing, providers
├── features/
│   ├── dashboard/       # Resumen del sistema y accesos rápidos
│   ├── scanner/         # Lanzar escaneos y ver progreso
│   ├── cleanup/         # Selección, vista previa del plan, confirmación, resultados
│   ├── applications/    # Aplicaciones instaladas e instalaciones rotas
│   ├── storage/         # Análisis de uso de disco
│   ├── developer/       # Cachés y artefactos de herramientas de desarrollo
│   └── settings/        # Preferencias locales
├── shared/
│   ├── components/      # Componentes de UI reutilizables y sin lógica de dominio
│   ├── ipc/             # Cliente IPC tipado: única puerta hacia `invoke`
│   └── types/           # Tipos compartidos espejo de los modelos Rust
└── tests/               # Setup y utilidades de testing
```

Reglas:

- **Solo `shared/ipc` llama a `invoke`.** Las features consumen funciones tipadas (`scanTemp()`, `createCleanupPlan(candidateIds)`), nunca strings de comandos sueltos.
- Cada feature contiene sus componentes, hooks y tests. Lo que se reutiliza en dos o más features sube a `shared/`.
- Patrón contenedor/presentacional: los componentes de presentación no conocen el IPC.
- Los tipos de `shared/types` deben reflejar exactamente los modelos serializados por Rust. Cuando el contrato crezca, evaluar generación automática (por ejemplo `ts-rs` o `specta`) en vez de mantenerlos a mano.
- Tailwind CSS 4 para estilos; sin librerías de componentes pesadas salvo necesidad justificada.

## Backend Rust

Estructura objetivo dentro de `src-tauri/src/`:

```text
src-tauri/src/
├── main.rs              # Punto de entrada (sin lógica)
├── lib.rs               # Construcción de la app Tauri y registro de comandos
├── commands/            # Capa IPC delgada: deserializa, delega, serializa errores
├── models/              # Tipos de dominio: Candidate, CleanupPlan, ExecutionReport, IDs
├── scanner/             # Escaneo de solo lectura por categoría → candidatos
├── planner/             # Selección de candidatos → plan de limpieza inmutable
├── safety/              # Validador: raíces protegidas, reparse points, identidad, rutas manipuladas
├── executor/            # Ejecuta exclusivamente un plan autorizado y revalidado
├── system/              # Información del sistema de solo lectura (discos, SO, memoria)
├── platform/
│   └── windows/         # Adaptadores Win32: handles, file IDs, atributos, registro
├── adapters/            # Integraciones con herramientas: docker, wsl, gestores de paquetes
└── persistence/         # Historial de ejecuciones, backups de registro, configuración
```

Responsabilidades:

| Módulo        | Responsabilidad                                                                        | Puede modificar el sistema   |
| ------------- | -------------------------------------------------------------------------------------- | ---------------------------- |
| `commands`    | Punto de entrada IPC. Sin lógica de negocio. Convierte errores a un tipo serializable. | No                           |
| `models`      | Tipos de dominio y IDs opacos. Sin I/O.                                                | No                           |
| `scanner`     | Enumera candidatos y estima tamaños. Nunca sigue reparse points.                       | No                           |
| `planner`     | Convierte IDs seleccionados en un plan inmutable, validado por `safety`.               | No                           |
| `safety`      | Funciones puras + consultas de solo lectura que aprueban o rechazan una operación.     | No                           |
| `executor`    | Revalida y ejecuta cada operación del plan. Registra resultados reales.                | **Sí** (único)               |
| `system`      | Datos de diagnóstico de solo lectura.                                                  | No                           |
| `platform`    | Encapsula `unsafe` y llamadas Win32 con APIs seguras y testeables.                     | Solo invocado por `executor` |
| `adapters`    | Docker/WSL/otros mediante sus interfaces oficiales, con allowlist de operaciones.      | Solo invocado por `executor` |
| `persistence` | Escritura en el directorio de datos de la app (historial, backups, settings).          | Solo en su propio directorio |

Reglas:

- Lógica de dominio independiente de Tauri: `scanner`, `planner`, `safety` y `executor` se testean sin levantar la app.
- Acceso al sistema detrás de traits (por ejemplo un `FileSystem` abstracto) para poder testear con fixtures temporales y nunca con datos reales.
- Todo `unsafe` queda confinado a `platform/` con comentarios `// SAFETY:` que justifiquen cada bloque.
- Errores tipados por módulo (`thiserror` cuando haga falta); nada de `unwrap()`/`expect()` en caminos alcanzables desde IPC.
- Operaciones largas en tareas asíncronas con progreso y cancelación cooperativa; la cancelación nunca deja una operación a medio aplicar sin registrarla.

## Contrato IPC

- Los comandos aceptan **IDs opacos generados por el backend** (`CandidateId`, `PlanId`) y parámetros acotados (enums, flags), nunca rutas para operaciones destructivas.
- El backend mantiene en memoria el estado de la sesión: resultados de escaneo y planes. Un ID desconocido, expirado o de otra sesión se rechaza.
- Los IDs no son predecibles ni derivados de la ruta (por ejemplo UUID v4 o contador más nonce de sesión).
- Las respuestas pueden incluir rutas **para mostrar**, pero el frontend no puede devolverlas como entrada de una operación.
- Los errores se serializan como un tipo estable con código y mensaje, sin filtrar información sensible.

Flujo IPC de limpieza (implementado; detalle en [CLEANUP.md](CLEANUP.md)):

```text
get_scan_candidates(...)                        -> CandidatePage { items: [Candidate { id, cleanup }] }
create_cleanup_plan(sessionId, candidateIds)    -> PlanPreview { planId, confirmation, items, rejected, totals }
simulate_cleanup(planId, confirmation)          -> ExecutionStatus { state, processed, report? }
get_cleanup_execution(planId)                   -> ExecutionStatus
get_cleanup_history(page)                       -> HistoryPage { runs, total, attention, complete, storage }
acknowledge_cleanup_run(planId)                 -> ()   // archivo aparte; nunca modifica el registro
```

No existe un comando de ejecución real: se agregará solo tras la auditoría y la autorización descritas en [CLEANUP.md](CLEANUP.md#condiciones-para-habilitar-la-ejecución-en-producción).

## Flujo de limpieza

```text
1. Escaneo (solo lectura)       scanner      → candidatos con tamaño estimado e identidad registrada
2. Clasificación                scanner      → categoría, nivel de riesgo, motivo
3. Selección explícita          UI           → el usuario marca candidatos (sin preselección de riesgo)
4. Generación del plan          planner      → plan inmutable con PlanId, validado por safety
5. Vista previa                 UI           → ítems, espacio estimado, advertencias
6. Confirmación                 UI → backend → confirmación explícita ligada al PlanId
7. Revalidación                 safety       → por ítem, justo antes de operar
8. Ejecución acotada al plan    executor     → solo los ítems del plan, nada fuera de él
9. Registro de resultados       executor     → eliminados, omitidos, fallidos, bytes reales
```

Detalles:

- **Clasificación.** Cada candidato lleva categoría (temporales, cachés, artefactos de desarrollo, restos de instalaciones…), un nivel de riesgo y una explicación legible de por qué es candidato.
- **Plan inmutable.** Un plan no se edita; cambiar la selección genera un plan nuevo. Los planes expiran y se invalidan si el escaneo de origen se descarta.
- **Revalidación.** Antes de cada operación se verifica nuevamente: ruta dentro de una raíz permitida, ausencia de reparse points, identidad de archivo igual a la registrada en el escaneo, que no esté bloqueado y que siga cumpliendo las reglas de su categoría. Si algo cambió, el ítem se **omite** con motivo, no se reintenta forzando.
- **Espacio estimado vs. recuperado.** `estimated_bytes` proviene del escaneo; `freed_bytes` suma solo lo efectivamente eliminado. La UI siempre muestra ambos y nunca presenta la estimación como resultado.
- **Resultados.** `ExecutionReport` lista cada ítem con estado (`deleted`, `skipped`, `failed`) y motivo, y se persiste en el historial.

## Modelos de dominio (borrador)

```rust
struct Candidate {
    id: CandidateId,
    category: CleanupCategory,
    risk: RiskLevel,
    display_path: String,        // solo para mostrar
    estimated_bytes: u64,
    reason: String,
    // interno, nunca serializado al frontend:
    // path canónico, FileIdentity { volume_serial, file_id }, timestamps
}

struct CleanupPlan {
    id: PlanId,
    items: Vec<PlannedOperation>,
    estimated_bytes: u64,
    warnings: Vec<PlanWarning>,
    created_at: Timestamp,
    expires_at: Timestamp,
}

struct ExecutionReport {
    plan_id: PlanId,
    freed_bytes: u64,
    results: Vec<ItemResult>,    // Deleted | Skipped { reason } | Failed { error }
    started_at: Timestamp,
    finished_at: Timestamp,
}
```

## Persistencia

- Implementado: el journal de ejecuciones reales y los reconocimientos en `%LOCALAPPDATA%\com.woden.cleaner\cleanup-journal` (`platform::windows::JournalStore`), resuelto con `SHGetKnownFolderPath` y abierto relativo a handles sin seguir reparse points; detalle en [CLEANUP-PRODUCTION-DESIGN.md](CLEANUP-PRODUCTION-DESIGN.md#5-journal-persistente-implementado-solo-lo-usan-ejecuciones-sobre-fixtures). Sin retención automática todavía.
- Ubicación: directorio de datos de la aplicación del usuario, nunca junto al ejecutable.
- Contenido: historial de ejecuciones (`ExecutionReport`), backups de registro previos a cualquier modificación, preferencias.
- Formato: archivos JSON versionados al inicio; migrar a SQLite solo si el volumen del historial lo justifica.
- Sin datos personales innecesarios: el historial guarda categorías, conteos, tamaños y rutas solo cuando el usuario puede necesitarlas para auditar, con política de retención configurable.

## Estrategia de testing

| Nivel                 | Herramienta | Alcance                                                                                                   |
| --------------------- | ----------- | --------------------------------------------------------------------------------------------------------- |
| Unitario Rust         | Cargo Test  | `safety`, `planner`, normalización de rutas, reglas de categorías                                         |
| Integración Rust      | Cargo Test  | Escaneo y ejecución sobre **directorios temporales** creados por el test, incluyendo symlinks y junctions |
| Unitario frontend     | Vitest      | Servicios IPC con `invoke` mockeado, hooks y componentes                                                  |
| Seguridad (regresión) | Cargo Test  | Rutas manipuladas, reparse points, sustitución de archivos entre escaneo y ejecución                      |

Nunca se ejecutan pruebas destructivas sobre rutas reales del usuario. Los tests de integración crean su propio árbol en un directorio temporal y verifican que nada fuera de él fue tocado.

## Regla de creación de módulos

- No crear directorios, módulos, traits ni abstracciones vacías "por las dudas".
- Un módulo nace cuando una rama de funcionalidad lo necesita, con código real y tests.
- Este documento es la referencia del destino: si una implementación necesita desviarse, se actualiza este archivo en la misma rama.

## Identidad e iconos

- **En la interfaz:** la marca vive solo en `src/shared/components/BrandMark.tsx` (runa ᚨ). Es el único punto a cambiar cuando exista el logo oficial.
- **Iconos de la aplicación** (`src-tauri/icons/`, exe, instalador y ventana): hoy son los de la plantilla de Tauri, solo como marcador de posición. Para reemplazarlos, colocar el icono oficial (PNG cuadrado o SVG con transparencia; se recomienda 1024×1024) fuera de `src-tauri/icons/` y ejecutar `pnpm tauri:icon <ruta.png>`. La lista `bundle.icon` de `tauri.conf.json` ya referencia los archivos que se regeneran, así que no requiere cambios.

## Estado actual

`feat/app-shell` reemplazó la plantilla (shell de navegación, capa IPC tipada, Tauri endurecido con CSP estricta y capabilities sin permisos). `feat/system-overview` agrega la primera funcionalidad real, de solo lectura:

- **Comando IPC:** `get_system_overview` (sin argumentos) devuelve `SystemOverview`: SO, procesador, memoria, nombre del equipo y volúmenes locales. Los modelos están en `src-tauri/src/system/models.rs` y se reflejan a mano en `src/shared/ipc/system.ts`.
- **Backend:** `system/` contiene los modelos, la aritmética de espacio (`usage.rs`) y `collect.rs`, que transforma lecturas crudas a modelos a través del trait `SystemProbe`; los tests lo usan con un probe falso y nunca leen el hardware real. `platform/windows/` implementa el probe con `windows-sys` (APIs Win32 de solo lectura: sin procesos externos, sin PowerShell/WMIC, sin enumerar archivos). Solo ahí hay `unsafe`, con `// SAFETY:`. `commands/` es la capa IPC delgada; la lectura corre en un hilo bloqueante para no frenar el runtime.
- **Datos parciales:** cada sección se lee por separado. Lo que no se puede leer llega como `null` y se lista en `unavailable`; nunca se reemplaza por cero. Una capacidad incoherente (total 0, disponible > total, o mayor que 2^53 − 1, que JavaScript no representa) se descarta.
- **Volúmenes, no discos:** cada unidad es un volumen de Windows. Se excluyen red, ópticas, discos RAM, alias `SUBST` y extraíbles sin medio; un volumen alcanzable desde dos letras se lista una vez (por GUID). `diskNumber` se informa solo si el volumen está en exactamente un disco físico. El tipo (SSD/HDD) sale de la consulta de penalización de búsqueda y queda `unknown` para extraíbles y volúmenes que abarcan varios discos.
- **Frontend:** `features/system-overview` mantiene una única lectura compartida por Inicio y Almacenamiento (`SystemOverviewProvider`), con carga inicial, error recuperable, datos parciales, actualización manual y una sola solicitud en vuelo. No hay polling. Umbrales visuales de ocupación: ≥ 85 % advertencia, ≥ 95 % crítico (ocupación, no salud del disco). Los tamaños se muestran en base 1024 con las etiquetas de Explorer (KB, MB, GB).
- **Registro:** solo se leen, en modo lectura, `DisplayVersion` (versión de la edición, p. ej. 24H2) y `ProcessorNameString`, con claves constantes. No se escribe nada.

`feat/scan-engine` agrega el análisis de solo lectura; sus reglas están en [SCAN.md](SCAN.md):

- **Comandos IPC:** `start_scan(categories)`, `get_scan_status()`, `cancel_scan(sessionId)`, `get_scan_summary(sessionId)` y `get_scan_candidates(sessionId, category, search, eligibility, sort, order, offset, limit)`. Solo reciben códigos de categoría conocidos, ids de sesión opacos y valores acotados (texto de búsqueda de hasta 200 caracteres, enums, paginación de 1 a 100); nunca rutas. Los modelos están en `src-tauri/src/scanner/models.rs` y se reflejan en `src/shared/ipc/scan.ts`.
- **Backend:** `safety/` (validación de rutas, atributos, raíces protegidas y protección por tipo) y `scanner/` (categorías, recorrido, almacén con deduplicación por identidad y consultas, sesiones con cancelación cooperativa) son independientes de Tauri y se testean con una plataforma en memoria con fallas inyectables. `platform/windows/scan.rs` implementa el puerto `ScanPlatform` con handles de solo lectura; sus tests crean árboles reales en directorios temporales (junctions, hard links, sustituciones).
- **Riesgo y elegibilidad separados:** cada entrada tiene riesgo (bajo, medio, alto) y elegibilidad (elegible, requiere revisión, protegido, no verificable) con motivo. Solo lo elegible suma al espacio potencialmente recuperable.
- **Frontend:** `features/scan` (proveedor compartido, progreso, resultados con búsqueda, filtro, orden y paginación resueltos por el backend) y `features/cleanup` (revisión).

`feat/temp-cleaner` agrega el motor de limpieza; sus reglas están en [CLEANUP.md](CLEANUP.md):

- **Backend:** `cleanup/` reúne lo que este documento llamaba `planner` y `executor`: `policy` (autorización destructiva), `plan` (planes inmutables), `manager` (registro de planes, consumo atómico, ejecuciones), `executor` (revalidación por archivo y única llamada destructiva), `journal` (registro durable) y `port` (`CleanupPlatform`). `activity` comparte el cerrojo que excluye análisis y limpieza. `platform/windows/cleanup.rs` implementa el puerto con aperturas relativas (`NtCreateFile`) y eliminación por el mismo handle.
- **Comandos IPC:** `create_cleanup_plan`, `get_cleanup_plan`, `invalidate_cleanup_plan`, `simulate_cleanup`, `get_cleanup_execution` y `cancel_cleanup`. Solo ids opacos y el código de confirmación; ningún comando elimina.
- **Frontend:** selección por id que sobrevive a paginación, búsqueda y filtros, resumen de selección, vista previa del plan con excluidos y advertencia irreversible, estados vencido y desactualizado, y resultados de la simulación. Selección y flujo viven en `CleanupProvider`, sobre la vista de sección (como `ScanProvider`): navegar no oculta una simulación en curso. La eliminación real se muestra deshabilitada.
- **Producción solo simula.** La eliminación real existe únicamente en tests, dentro de fixtures creados por los propios tests.

`feat/cleanup-production` agrega la infraestructura productiva sin habilitar la eliminación real; diseño en [CLEANUP-PRODUCTION-DESIGN.md](CLEANUP-PRODUCTION-DESIGN.md):

- **Backend:** `cleanup::production` (modo cerrado por categoría, `ProductionCategory` sin variantes, regla estricta de miniaturas y reconocimiento de cabecera, como veredicto informativo de la simulación), `cleanup::history` (recuperación de solo lectura y precedencia de estados) y `platform::windows::JournalStore` (journal en la carpeta de la app, bloqueo entre instancias, límites globales, reconocimientos aparte). El puerto suma `inspect_root`, `root_facts` y `read_header` (lectura de los primeros 24 bytes por el mismo handle).
- **Comandos IPC:** `get_cleanup_history(page)` y `acknowledge_cleanup_run(planId)`. `execute_cleanup(planId, confirmation)` existe en `commands::cleanup` **sin** `#[tauri::command]` y fuera de `generate_handler!`: el frontend no puede invocarlo.
- **Ejecutor productivo (inalcanzable):** `cleanup::permit` (permiso productivo ligado a plan, sesión, `Grant`, raíz e identidades, orden y pertenencia, plazo de inicio de 60 s y uso único; `Grant` solo tiene, fuera de los tests, la variante sobre `ProductionCategory`, que no tiene valores), `CleanupManager::execute` (pre-validación, capacidad del journal, `cleanup.lock`, `Gate`, validación decisiva y transición atómica, hilo) y el executor auditado con la compuerta productiva por archivo (cabecera por el mismo handle que elimina, raíz, `Grant`). El puerto `RunJournal` abstrae el `JournalStore` (`check_capacity`, `lock`, `create`). Orden de locks: `cleanup.lock` → `Gate` → registro → análisis.
- **Frontend:** `features/history` (Historial con paginación, estados, tamaños estimados y registrados separados, operaciones inciertas y reconocimiento) y un aviso discreto en Inicio.
