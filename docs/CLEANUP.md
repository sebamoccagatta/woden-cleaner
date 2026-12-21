# Motor de limpieza

Reglas del primer motor destructivo (`feat/temp-cleaner`): política de autorización, planes, confirmación, ejecución, registro persistente y garantías verificadas. Complementa [SECURITY.md](SECURITY.md) (políticas obligatorias) y [SCAN.md](SCAN.md) (detección de solo lectura).

> **Estado: la eliminación real está DESHABILITADA en producción.** El binario de producción solo puede **simular**: revalida cada archivo exactamente como lo haría una ejecución real y no elimina nada. Habilitar la eliminación real requiere una auditoría independiente y una autorización explícita posterior (ver [Condiciones para habilitar la ejecución en producción](#condiciones-para-habilitar-la-ejecución-en-producción)).

## Modos de ejecución

| Modo                               | Dónde existe                  | Qué hace                                                                                                                                                                             |
| ---------------------------------- | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Eliminación real sobre fixtures    | Solo en builds de test        | Borra por handle verificado, únicamente dentro de un directorio creado por el propio test.                                                                                           |
| Simulación sobre candidatos reales | Producción (único disponible) | Abre cada archivo con permisos de solo lectura de atributos, revalida todo y reporta qué se eliminaría.                                                                              |
| Ejecución real en producción       | **Inalcanzable**              | Implementada sin registrar ni habilitar; pendiente de auditoría, validación aislada y autorización. No hay comando registrado, flag, variable de entorno ni argumento que la active. |

La restricción vive en Rust, no en un botón deshabilitado:

- `CleanupPlatform::delete` exige un `DestructivePermit` (`cleanup::permit`). Tiene dos constructores: `for_fixture(root)`, `#[cfg(test)]`, y `production(...)`, `pub(super)`, que solo llama el consumo productivo del manager y exige un `Grant`. Fuera de los tests, la única variante de `Grant` envuelve un `ProductionCategory`, enum **sin variantes**: no existe ningún valor con el que construir un permiso productivo, así que el camino destructivo es inalcanzable en el binario normal. Detalle en [CLEANUP-PRODUCTION-DESIGN.md §4](CLEANUP-PRODUCTION-DESIGN.md#4-permiso-destructivo-productivo).
- El permiso además solo autoriza rutas estrictamente dentro de su raíz de fixture (`is_within`), comprobado dos veces: en el executor (antes de abrir) y en el adaptador Windows (sobre la ruta final del handle, antes de marcar la eliminación).
- La única ejecución expuesta por IPC es `simulate_cleanup`. Un test (`no_registered_command_can_run_a_real_cleanup`) lee la lista de comandos que registra `lib.rs` y falla si aparece un comando de eliminación o ejecución real. `execute_cleanup(planId, confirmation)` está implementado sin `#[tauri::command]` ni registro (otro test lo verifica); aun llamado directamente, responde `categoryNotEnabled` sin consumir el plan.

## Modelo de amenazas

| Amenaza                                                                           | Control                                                                                                                                                           |
| --------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Frontend comprometido o manipulado envía rutas o metadatos                        | Los comandos solo aceptan ids opacos y el código de confirmación; Rust resuelve los ids contra su propio almacén y decide la autorización.                        |
| Ids inventados, repetidos, de otra sesión o enormes                               | Límite de longitud antes de buscar, deduplicación, rechazo de sesiones no actuales; los ids desconocidos se reportan como excluidos.                              |
| Confirmación vieja, reutilizada o de otro plan                                    | Planes de un solo uso con expiración, código de confirmación por plan y consumo atómico.                                                                          |
| Proceso del mismo usuario sustituye archivo o carpeta entre escaneo y ejecución   | Reapertura componente por componente relativa al handle del padre, sin seguir reparse points; identidad, ruta final, tamaños, fechas y atributos deben coincidir. |
| Junction, symlink o reparse point en la cadena                                    | `FILE_OPEN_REPARSE_POINT` en cada apertura y rechazo de cualquier objeto con atributo de reparse.                                                                 |
| Archivo en uso o bloqueado                                                        | Apertura para eliminar sin compartir: si otro programa tiene acceso de datos o de borrado, falla con violación de compartición y se omite.                        |
| Hard links (borrar un nombre no libera espacio y puede tocar datos de otro lugar) | La política exige exactamente un vínculo, revalidado desde el handle.                                                                                             |
| Archivo sensible renombrado como temporal                                         | Mitigado, no resuelto (ver [Limitaciones](#limitaciones)).                                                                                                        |
| Caída del proceso a mitad de una ejecución                                        | Registro durable escrito antes de cada eliminación; una ejecución sin registro final se informa como interrumpida.                                                |

## Política de autorización destructiva

`cleanup::policy` decide, con independencia del análisis, si un archivo puede entrar en un plan y bajo qué regla. `Eligible` del scanner es **una entrada más**, nunca la autorización. La misma función se aplica dos veces: al construir el plan (sobre el resultado del análisis) y en la ejecución (sobre lo que reporta el handle del archivo en ese momento).

Requisitos comunes a todas las reglas: elegibilidad `eligible`, nombre que no cae en ninguna protección por tipo (con la única excepción justificada de la regla de miniaturas), exactamente un vínculo físico, tamaño en disco conocido, atributos permitidos (`classify_file`: sin solo lectura, sistema, reparse, offline ni marcas de nube), antigüedad conocida y un tamaño máximo. Nunca se decide por extensión y antigüedad solamente.

| Regla                 | Ubicación                                            | Nombre                                    | Profundidad          | Antigüedad mínima | Tamaño máximo |
| --------------------- | ---------------------------------------------------- | ----------------------------------------- | -------------------- | ----------------- | ------------- |
| `userTempFile`        | Temporales del usuario (`%LOCALAPPDATA%\Temp`)       | Solo `*.tmp`                              | Cualquiera permitida | 14 días           | 512 MiB       |
| `thumbnailCache`      | `%LOCALAPPDATA%\Microsoft\Windows\Explorer`          | `thumbcache_<alfanumérico o _>.db`        | 0 (nivel superior)   | 7 días            | 512 MiB       |
| `archivedErrorReport` | `%LOCALAPPDATA%\Microsoft\Windows\WER\ReportArchive` | Extensiones de WER (`wer`, `dmp`, `xml`…) | Exactamente 1        | 7 días            | 4096 MiB      |

La antigüedad se mide sobre la más reciente de creación, escritura y cambio de metadatos. Las reglas son más estrictas que el análisis: `userTempFile` acepta solo `.tmp` (no `.log`, `.old`, `.chk`, `.etl`), pide el doble de antigüedad y limita el tamaño, porque un archivo grande es más probablemente algo que alguien quiere.

Encima de estas reglas, `cleanup::production` fija por categoría un modo cerrado en código (`analysisOnly`, `simulation`, `production`, `protected`) y separa la autorización de simulación de la de producción: `ProductionCategory` no tiene variantes, así que ninguna categoría puede ejecutarse de verdad. En la simulación de la caché de miniaturas se evalúa además la regla productiva estricta (lista cerrada de 14 nombres sin `thumbcache_idx.db`, identidad de la raíz, NTFS local fijo, atributos, antigüedad, tamaño, un vínculo y cabecera leída por el mismo handle) como veredicto **informativo**: nunca cambia el resultado ni autoriza nada.

Quedan **diferidos** (se muestran con su motivo, nunca entran en un plan):

- Temporales de Windows (`categoryDeferred`): compartidos por servicios y cuentas.
- Informes de error en cola, del usuario o del sistema (`queuedReport`): pueden no haberse enviado.
- Archivo de informes del sistema en `ProgramData` (`sharedLocation`).
- Todo lo que el análisis marcó `needsReview`, `protected` o `notVerifiable`.
- Archivos con varios vínculos, metadatos inciertos, atributos prohibidos o identidad dudosa.
- Directorios completos (solo se eliminan archivos; nunca se borra una carpeta ni se recorre recursivamente para borrar).
- Docker, WSL, navegadores y Papelera de reciclaje.

## Selección de candidatos

- Nada está preseleccionado. Solo se pueden marcar candidatos que Rust marcó como autorizables (`Candidate.cleanup`); los demás muestran el motivo del bloqueo.
- La selección se guarda por id, así que se mantiene al paginar, buscar, filtrar o cambiar de categoría. Un nuevo análisis la descarta completa.
- Se muestran la cantidad seleccionada y el espacio estimado en disco (suma de tamaños asignados conocidos; se avisa si alguno es desconocido).
- Límite: 1000 archivos por selección y por plan.

## Ciclo de vida de los planes

Un plan es una foto inmutable construida y guardada por Rust: id opaco (`plan-<128 bits>`), id de la sesión de análisis, código de confirmación, ítems autorizados con identidad nativa (volumen + file ID de 128 bits), categoría, regla, raíz, ruta canónica, profundidad, tamaños, fechas y atributos, más los ids rechazados con motivo, fecha de creación, expiración y estado.

```text
Ready ──► Executing ──► Executed
  │
  ├──► Invalidated   (descartado por el usuario)
  ├──► Superseded    (reemplazado por un plan nuevo o por un análisis nuevo)
  └──► Expired       (pasó su tiempo de vida sin confirmarse)
```

- **Inmutable:** un cambio de selección exige un plan nuevo; la interfaz marca el plan como desactualizado y solo ofrece reemplazarlo.
- **Un solo uso:** consumirlo (aunque sea para simular) lo deja en `Executing` y luego `Executed`. No vuelve a ejecutarse.
- **Un plan vigente:** crear uno nuevo reemplaza al anterior. El backend recuerda los últimos 16 planes retirados para explicar por qué un id ya no sirve.
- **Expiración: 10 minutos.** Alcanza para leer una vista previa completa y es lo bastante corto como para que lo revisado siga describiendo el disco. No reemplaza la revalidación: limita cuán vieja puede ser una confirmación, no lo que se verifica.
- **Límites:** 1000 ítems por plan (memoria acotada y tiempo máximo con el disco reservado), ids de hasta 64 caracteres, sin duplicados (por id y por identidad de archivo).
- **Nada del frontend entra al plan** salvo los ids: rutas, tamaños, categorías y reglas salen del almacén del análisis y de la política.

## Confirmación y ejecución

La vista previa muestra archivos, categorías, cantidad total, espacio potencialmente recuperable (estimación), los excluidos con su motivo y la advertencia de eliminación irreversible. La confirmación referencia exactamente el `planId` y devuelve su código de confirmación; no hay confirmaciones genéricas reutilizables. El botón de eliminación real está siempre deshabilitado en esta versión.

Consumo atómico (`CleanupManager::consume`): primero se toma el cerrojo compartido de sistema de archivos (análisis y limpieza se excluyen); luego, bajo el lock del registro de planes, el plan debe estar `Ready`, no vencido, coincidir con el código y pertenecer a la sesión de análisis **actual**. Solo entonces pasa a `Executing`. Una falla de esas comprobaciones deja intacto un plan todavía válido (salvo sesión reemplazada o vencimiento, que lo retiran).

Revalidación por archivo, justo antes de actuar e independiente del análisis (`executor::revalidate`):

1. Si el permiso de fixture no cubre la ruta (modo test), se omite sin abrir nada.
2. La raíz se reconstruye desde la carpeta conocida del sistema y debe coincidir con la raíz que recorrió el análisis.
3. La ruta del plan se descompone en componentes; su cantidad debe coincidir con la profundidad registrada y cada componente debe ser un nombre simple válido.
4. El adaptador abre la raíz y sus antecesores, luego cada carpeta y el archivo **relativos al handle del padre**, sin seguir reparse points, y lee los metadatos desde el handle del archivo.
5. Se exige: no pendiente de borrado, misma identidad, misma ruta final, atributos permitidos, un solo vínculo, y atributos, tamaño lógico, tamaño en disco y las tres fechas **idénticos** a los del plan.
6. La política se vuelve a aplicar sobre esos hechos frescos y debe dar la misma regla.
7. Lectura final por el **mismo handle** (`CleanupPlatform::observe`) y las mismas comprobaciones, justo antes de actuar. Achica la ventana; no congela los metadatos (ver "Metadatos concurrentes").
8. En modo eliminación (solo tests): registro `intent` durable, marca de borrado sobre el handle, **nueva lectura por el mismo handle ya marcado** y, si algo difiere, retiro de la marca (`DO_NOT_DELETE`) y archivo omitido. Si retirarla fallara, el archivo se informa `failed` con motivo `deleteUncertain` (puede haberse eliminado), nunca como omitido.

### Cancelación y punto de inicio de una operación

- La cancelación es cooperativa y está serializada con el estado final por un único lock (`executor::Cancellation`, estados `Open → Requested → Closed`). El executor la **cierra** una sola vez, al decidir el estado final: una cancelación aceptada antes de ese punto termina siempre en `cancelled` (nunca `completed`), y una que llega después se rechaza. Es la misma decisión del motor de análisis (cancelación aceptada gana sobre `completed`, finalización y cancelación bajo el mismo lock).
- Se comprueba antes de cada archivo, **después de cada apertura y revalidación bloqueante** (cuyo resultado, éxito o error, se descarta si la cancelación ya fue aceptada) y antes de iniciar cada acción.
- Una operación **se considera iniciada** cuando su registro `intent` quedó escrito en disco. Desde ahí corre hasta el final (marca, verificación, cierre) y se informa su resultado; no se promete interrupción instantánea ni reversión. Una cancelación aceptada durante una operación iniciada deja terminarla y omite las siguientes.
- Los resultados parciales se conservan; los archivos no procesados quedan omitidos con motivo `cancelled`.
- `CleanupManager::cancel` consulta el resultado publicado bajo su lock antes de pedir la cancelación: una ejecución terminal (o cuyo estado final ya se decidió) no acepta cancelación ni se informa como `cancelling`.

Cualquier diferencia o dato ilegible **omite** el archivo con motivo; nunca se reintenta con una estrategia más agresiva. No se toma propiedad, no se cambian permisos, no se cierran aplicaciones, no se pide elevación ni se programa la eliminación al reinicio.

## APIs nativas

| Operación                            | API                                                                                                                                                                                                                                                                                                                                                     |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Raíz y antecesores                   | `CreateFileW` con `FILE_LIST_DIRECTORY \| FILE_READ_ATTRIBUTES`, `FILE_FLAG_OPEN_REPARSE_POINT`, compartiendo solo lectura y escritura (sin borrado)                                                                                                                                                                                                    |
| Vínculo con el padre                 | `GetFinalPathNameByHandleW`: la ruta final de cada objeto debe estar exactamente un nivel debajo de la del padre verificado                                                                                                                                                                                                                             |
| Carpetas debajo de la raíz y archivo | `NtCreateFile` con `OBJECT_ATTRIBUTES.RootDirectory` = handle del padre, `FILE_OPEN`, `FILE_OPEN_REPARSE_POINT`, `FILE_DIRECTORY_FILE` o `FILE_NON_DIRECTORY_FILE`                                                                                                                                                                                      |
| Metadatos                            | `GetFileInformationByHandleEx` (`FileBasicInfo`, `FileStandardInfo`, `FileIdInfo`, `FileCompressionInfo`)                                                                                                                                                                                                                                               |
| Simulación                           | Archivo abierto con `FILE_READ_ATTRIBUTES` compartiendo todo: no bloquea ni modifica nada                                                                                                                                                                                                                                                               |
| Eliminación (solo tests)             | Archivo abierto con `DELETE \| FILE_READ_ATTRIBUTES` **sin compartir**; `SetFileInformationByHandle(FileDispositionInfoEx, DELETE \| FORCE_IMAGE_SECTION_CHECK)` (semántica clásica, sin `POSIX_SEMANTICS`) sobre ese mismo handle; relectura por el handle marcado; `DO_NOT_DELETE` si algo cambió; el archivo se elimina al cerrarse su último handle |
| Espacio libre observado              | `GetDiskFreeSpaceExW` sobre la raíz del volumen                                                                                                                                                                                                                                                                                                         |

No se usa `remove_file` ni `DeleteFileW` sobre una ruta validada. `IGNORE_READONLY_ATTRIBUTE` no se usa: un archivo de solo lectura no se fuerza (la política ya lo rechaza; un test lo comprueba en el adaptador).

## Garantías verificadas y análisis de carreras

Cada garantía tiene tests (`cleanup::tests`, `platform::windows::cleanup::tests`, `commands::cleanup::tests`):

- **Sustitución de carpeta entre escaneo y ejecución:** una carpeta renombrada y reemplazada por otra con el mismo nombre de archivo reporta otra identidad; reemplazada por un junction, se rechaza como reparse point.
- **Junction en la cadena o como raíz:** se rechaza sin seguirlo; el archivo del otro lado queda intacto.
- **Ventana entre validación y eliminación (datos, nombre, cadena):** la validación ocurre sobre el **mismo handle** que luego marca la eliminación. Ese handle no comparte nada, así que mientras está abierto nadie puede escribir datos, cambiar el tamaño, renombrar ni borrar el archivo; las carpetas de la cadena están tomadas sin compartir borrado, así que no pueden renombrarse ni reemplazarse (test `while_held_for_deletion_nothing_can_write_rename_or_swap_it`). No queda una ruta que re-resolver. Los **metadatos** son otra historia: ver "Metadatos concurrentes".
- **Archivo en uso:** otro handle con acceso de lectura impide abrirlo para eliminar (`inUse`), sin afectar la simulación.
- **Hard links, atributos, tamaño, fechas e identidad cambiados, archivo desaparecido o pendiente de borrado, raíz movida:** cada caso se omite con su motivo.
- **Planes:** ids manipulados, sesiones viejas, planes vencidos, reutilizados, descartados o reemplazados, confirmaciones erróneas y confirmaciones concurrentes (8 hilos, exactamente uno consume el plan).
- **Exclusión con el análisis:** mientras corre una ejecución el análisis no puede iniciar, y viceversa; el cerrojo se libera aunque el trabajador entre en pánico.
- **Fin a fin con eliminación real en un fixture:** plan, consumo, executor, registro en disco y adaptador Windows; borra los archivos verificados, omite el que cambió después del plan y no toca nada fuera de la raíz.
- **Cancelación:** último archivo con apertura bloqueante exitosa o fallida, ambos órdenes cancelación/finalización, cancelación antes de iniciar la operación (nada eliminado, sin `intent`) y con la operación ya iniciada (termina, con `intent` y `outcome`).

### Metadatos concurrentes (N-01)

Contrato de Windows ([CreateFileW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew), "Remarks"): las comprobaciones de compartición solo involucran accesos de datos, ejecución y borrado. Un handle abierto únicamente con `FILE_READ_ATTRIBUTES`/`FILE_WRITE_ATTRIBUTES` no participa: el modo exclusivo **no** lo impide.

Comprobado experimentalmente sobre fixtures propios (`platform::windows::cleanup::tests`, Windows 11 build 26300, NTFS), con el archivo tomado con `DELETE` y sin compartir:

| Cambio concurrente                                                                        | ¿Windows lo permite?                          | Qué hace el motor                                                       |
| ----------------------------------------------------------------------------------------- | --------------------------------------------- | ----------------------------------------------------------------------- |
| Escribir datos, truncar, cambiar tamaño                                                   | No (requiere acceso de datos)                 | —                                                                       |
| Renombrar, mover, borrar                                                                  | No (requiere `DELETE`)                        | —                                                                       |
| Cambiar identidad (file id)                                                               | No es posible sin reemplazar el objeto        | —                                                                       |
| Atributos (oculto, sistema...) y fechas                                                   | **Sí**, con un handle `FILE_WRITE_ATTRIBUTES` | Detectado por la relectura tras marcar: marca retirada, archivo omitido |
| Nuevo vínculo físico (`CreateHardLinkW`)                                                  | **Sí**                                        | Detectado tras marcar (vínculos ≠ 1): marca retirada, archivo omitido   |
| Abrir un handle nuevo **después** de marcar                                               | No: el archivo queda pendiente de borrado     | —                                                                       |
| Cambiar metadatos con un handle abierto **antes** de marcar, después de la última lectura | **Sí** (ventana residual demostrada)          | No detectable: el archivo se elimina igual al cerrarse el último handle |

Notas del experimento: con el archivo pendiente de borrado, NTFS informa `NumberOfLinks` sin el nombre que se borra (1 → 0); el adaptador le suma ese vínculo y un sistema de archivos que no lo descontara leería 2 y conservaría el archivo (falla cerrada).

- **Garantías demostradas:** datos, tamaño, nombre e identidad inmutables mientras se sostiene el handle; cambios de atributos, fechas o vínculos ocurridos antes de la relectura posterior a la marca retiran la marca; tras marcar, nadie puede abrir un handle nuevo.
- **Ventana residual:** un programa que **ya** tenía un handle de atributos abierto antes de la marca puede cambiar atributos o fechas entre la última lectura y el cierre. Una segunda consulta no es atomicidad y no se presenta como tal. En las APIs evaluadas no se identificó una operación condicional que compare todos los metadatos de política y elimine atómicamente bajo nuestras restricciones; no se afirma inexistencia universal de mecanismos de Windows.
- **Modelo de amenazas:** un proceso del mismo usuario que modifica metadatos (no datos) de un temporal viejo en la ventana exacta. El riesgo incluye eliminar un archivo cuyos atributos relevantes para la política cambiaron (por ejemplo SYSTEM), además de oculto o fechas más nuevas. La identidad del objeto no demuestra elegibilidad actual. El alcance y las alternativas están en [Investigación de seguridad de metadatos](CLEANUP-METADATA-SAFETY.md).
- **Estado:** parcialmente resuelto. Condición para producción: aceptar explícitamente esta ventana residual en la autorización, o encontrar un mecanismo documentado que la cierre.

### Imágenes mapeadas (N-02)

[MS-FSCC 2.4.12](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fscc/2e860264-018a-47b3-8555-565a13b35a45): sin `FILE_DISPOSITION_FORCE_IMAGE_SECTION_CHECK` y con `POSIX_SEMANTICS`, el archivo **puede** eliminarse aunque tenga una sección de imagen; con el flag, el sistema debe rechazarlo. La marca ahora usa semántica clásica más ese flag ([FILE_DISPOSITION_INFORMATION_EX](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddk/ns-ntddk-_file_disposition_information_ex): `STATUS_CANNOT_DELETE` si es de solo lectura o hay una vista mapeada). Ante cualquier rechazo el archivo se omite con motivo `deleteRefused`; no hay alternativa destructiva por ruta.

Resultados reales (copia de una DLL del sistema dentro del fixture, sección `SEC_IMAGE` creada, handles de archivo y sección cerrados, solo la vista mapeada; el contenido nunca se ejecuta):

- Con los flags actuales: rechazado (`STATUS_CANNOT_DELETE` → acceso denegado), archivo conservado.
- Con los flags anteriores (`DELETE | POSIX_SEMANTICS`), en este build: **también rechazado**. El borrado que la especificación permite no pudo reproducirse aquí; el flag se mantiene porque la especificación no garantiza ese rechazo en otras versiones o sistemas de archivos.
- Archivo mapeado como **datos** (no imagen): también rechazado en este build y conservado. Se documenta aparte: no se asume que todos los mapeos se comporten igual.
- Limitaciones: un solo build de Windows y NTFS; una sola DLL; no se probaron volúmenes ReFS, redes ni filtros de terceros.

## Estados y concurrencia

- Una sola ejecución a la vez y nunca en paralelo con un análisis: `activity::Gate` compartido; el `Token` se libera al soltarse, también en retornos tempranos y pánicos.
- Estados de ejecución: `running → cancelling → completed | cancelled | failed`.
- Cancelación cooperativa y serializada con el estado final (ver "Cancelación y punto de inicio de una operación"); los restantes quedan omitidos con motivo `cancelled`. Lo ya eliminado **no se revierte**. Los handles se liberan al terminar cada archivo.
- En la interfaz, selección y flujo viven en `CleanupProvider`, por encima de la vista de sección: navegar no oculta una simulación en curso ni su botón de cancelar. Mientras una simulación o un descarte esperan respuesta, no se puede descartar ni simular; si la respuesta falla (error IPC, `planConsumed`), se consulta al backend si la ejecución existe y, si existe, se muestra con su progreso y cancelación.
- La simulación corre en un hilo propio; un pánico (builds con `unwind`) termina en `failed` sin reporte y libera el cerrojo. Las builds de producción usan `panic = "abort"`.
- Orden de locks: cerrojo → registro de planes → locks del gestor de análisis. El gestor de análisis nunca llama al de limpieza.

## Registro persistente y recuperación

`cleanup::journal` define los registros y su validación; `platform::windows::JournalStore` los guarda en `%LOCALAPPDATA%\com.woden.cleaner\cleanup-journal\plan-<32 hex>.jsonl` (ubicación resuelta con `SHGetKnownFolderPath`, carpetas abiertas relativas al handle del padre sin seguir reparse points, registro creado con `FILE_CREATE` exclusivo y `FILE_WRITE_THROUGH`, compartido solo para lectura). Cada registro comprueba el margen libre (16 MiB, una comprobación, no una reserva) y el tope de 4 MiB, se escribe completo y se baja a disco (`FlushFileBuffers`) antes de seguir:

1. `begin`: plan, sesión, modo, inicio, cantidad de archivos y tamaños estimados. **Antes de cualquier eliminación.** Si no se puede escribir, no se elimina nada.
2. `intent`: posición en el plan, id del candidato, nombre (no ruta) e identidad nativa (volumen + file id), antes de iniciar la operación. Si falla, la ejecución se detiene antes de esa operación (falla cerrada).
3. `outcome`: misma posición y resultado del archivo (eliminado, omitido, fallido, motivo, tamaños). Si falla, la ejecución se detiene antes del archivo siguiente.
4. `finish`: estado final, conteos, bytes lógicos y asignados eliminados, espacio libre antes y después.

La lectura (`journal::summarize`) parsea cada línea a un registro **tipado** (campos desconocidos o tipos inválidos son error) y valida la secuencia completa: un único `begin` primero, del mismo plan y en modo de eliminación; `intent` en orden de plan, dentro de la cantidad de archivos, con nombre e identidad válidos; cada `outcome` responde a la operación pendiente (misma posición e id); sin operaciones ni resultados duplicados; `finish` completo con conteos y bytes coherentes; nada después de `finish`; toda línea terminada en salto de línea.

Solo un registro completo y coherente cuenta como terminado. Todo lo demás se informa con su problema (`unfinished`, `truncated`, `invalidRecord`, `countMismatch`, `linked`, `tooLarge`...) y nunca se presenta como éxito. Un `intent` sin `outcome` o un resultado `deleteUncertain` es una **operación incierta**: su resultado es desconocido y nada la reintenta. Solo se guardan ids, nombres de archivo, identidad nativa, categorías, tamaños y resultados: ni contenido, ni rutas completas, ni credenciales.

**Recuperación al iniciar y historial** (`cleanup::history`, solo lectura): estados con precedencia actividad indeterminada > corrupta > incierta > interrumpida > fallida / cancelada / completada. Las operaciones inciertas se muestran siempre, también bajo un `finish` de cancelación o fallo. Un registro retenido tiene actividad indeterminada: el bloqueo global no permite identificarlo como activo en otra instancia. Límites globales: 1024 entradas, 512 registros, 64 MiB leídos (presupuesto de lectura, no límite estricto de memoria ni cuota de disco), 1024 reconocimientos; al agotarse se informa y no puede registrarse (ni, por lo tanto, iniciarse) ninguna ejecución real. Los reconocimientos son archivos vacíos aparte (`acknowledged\plan-….ack`), nunca una modificación del registro. Solo se puede reconocer un registro cuyo contenido se leyó e inspeccionó en un listado nuevo al procesar la solicitud; uno bloqueado, no disponible o no inspeccionado (varios nombres, tamaño excedido) se rechaza sin crear marca y su aviso sigue visible. Nada borra registros en esta etapa. Detalle completo, garantías de durabilidad y límites ante cortes de energía en [CLEANUP-PRODUCTION-DESIGN.md](CLEANUP-PRODUCTION-DESIGN.md#5-journal-persistente-implementado-solo-lo-usan-ejecuciones-sobre-fixtures).

Hoy solo escriben registros las ejecuciones reales sobre fixtures (en tests): producción no tiene ejecución real, así que el historial queda vacío.

## Fixtures de prueba

Los tests nativos crean sus carpetas con `platform::windows::FixtureDir`: nombre único e impredecible, `create_dir` exclusivo (una carpeta existente nunca se adopta; ante colisión se reintenta con otro nombre), ancestros sin reparse points (antes de crear y antes de borrar), carpeta tomada sin compartir borrado durante todo el test e identidad (volumen + file id) registrada. Al terminar solo se elimina si el objeto en esa ruta conserva esa identidad: su contenido sin seguir junctions y la carpeta por el handle verificado. Regresiones: carpeta preexistente con centinela (rechazada, centinela intacto), ancestro junction, carpeta reemplazada (no se borra) y junction interno (su destino queda intacto).

## Métricas de espacio

Se distinguen siempre tres magnitudes y ninguna estimación se presenta como espacio recuperado:

- **Bytes lógicos** de los archivos eliminados (o que se eliminarían).
- **Bytes asignados** en disco de esos archivos: estimación de lo que libera una eliminación.
- **Cambio observado del espacio libre** del volumen antes y después (solo en ejecuciones reales; otros programas también lo modifican).

La simulación muestra solo la estimación y declara explícitamente que no eliminó nada.

## Limitaciones

- **Archivos sensibles renombrados:** la clasificación usa nombre, ubicación, atributos y metadatos, nunca el contenido. Un archivo sensible renombrado `algo.tmp`, viejo y de un solo vínculo, supera las reglas. Las reglas más estrictas (solo `.tmp`, 14 días, tamaño máximo, un vínculo, sin ubicaciones compartidas) reducen la exposición pero no la eliminan.
- Lo que el análisis no recorrió (límites, carpetas inaccesibles) no puede seleccionarse.
- La simulación verifica el estado del disco en ese momento; una ejecución posterior volvería a verificar todo.
- Comparar raíz reconstruida con la registrada es textual sobre rutas canónicas; si Windows devolviera la carpeta conocida con otra grafía (por ejemplo nombres cortos), los archivos se omiten.

## Condiciones para habilitar la ejecución en producción

El diseño (política productiva, permiso, journal, recuperación, IPC, validación y criterios GO/NO-GO) está en [CLEANUP-PRODUCTION-DESIGN.md](CLEANUP-PRODUCTION-DESIGN.md). La política, la regla estricta, el journal, la recuperación, el historial, el permiso productivo, el consumo productivo (`CleanupManager::execute`) y `execute_cleanup` están implementados, pero **inalcanzables**: ninguna categoría es productiva y el comando no está registrado. Siguen pendientes: D-1 sin aceptar, D-4 (retención), una decisión sobre R-9 antes de habilitar, la ventana residual N-01, **R-10** (una interrupción del proceso entre el marcado y su verificación completa la eliminación sin verificar; bloqueante de habilitación, ver [R-10](CLEANUP-PRODUCTION-DESIGN.md#r-10-aborto-durante-el-marcado-de-eliminación-bloqueante-de-habilitación)) y la validación destructiva aislada (§8.1, definida y no ejecutada).

1. Auditoría de seguridad independiente de esta rama (Codex) sin hallazgos abiertos, incluida una decisión explícita sobre la ventana residual de metadatos (N-01) y la verificación de imágenes mapeadas en otros builds (N-02).
2. Autorización explícita del responsable del proyecto, posterior a la auditoría.
3. Diseño revisado de cómo se crea un permiso en producción (por ejemplo, ligado a un plan consumido y a sus raíces autorizadas, nunca a una ruta arbitraria), sin flags ni variables de entorno.
4. ~~Ubicación del registro en el directorio de datos de la app e informe de ejecuciones interrumpidas al iniciar~~ (implementados). Pendiente: la retención (D-4), que será una operación destructiva propia sobre datos de la app.
5. Comando IPC de ejecución real con el mismo contrato (`planId` + confirmación), tests de regresión del contrato y actualización de esta guía, [SECURITY.md](SECURITY.md) y [ARCHITECTURE.md](ARCHITECTURE.md).
6. Validación manual en una máquina de prueba (nunca con datos reales del responsable) y revisión de la checklist de [criterios de aceptación](SECURITY.md#criterios-de-aceptación-para-funcionalidades-destructivas).
