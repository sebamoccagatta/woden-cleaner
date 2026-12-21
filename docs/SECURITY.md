# Seguridad

Woden Cleaner borra archivos en la máquina del usuario. Un error acá no es un bug cosmético: es pérdida de datos. Por eso las políticas de este documento son **obligatorias** y ninguna funcionalidad destructiva se integra sin cumplir los [criterios de aceptación](#criterios-de-aceptación-para-funcionalidades-destructivas).

La arquitectura que implementa estas políticas está en [ARCHITECTURE.md](ARCHITECTURE.md).

## Reporte de vulnerabilidades

No publiques detalles de vulnerabilidades en issues públicos. Usá el reporte privado de GitHub (_Security → Report a vulnerability_) del repositorio [sebamoccagatta/woden-cleaner](https://github.com/sebamoccagatta/woden-cleaner). Si todavía no está habilitado, abrí un issue pidiendo un canal de contacto, sin incluir detalles técnicos.

## Políticas obligatorias

### Operaciones y autorización

1. Todo escaneo es de **solo lectura**.
2. Ningún archivo se elimina sin **autorización explícita** del usuario.
3. Toda operación destructiva requiere un **plan previo**, previsualizado y confirmado.
4. El backend **revalida** cada operación inmediatamente antes de ejecutarla.
5. La ejecución se limita **estrictamente** a los ítems del plan autorizado.

### Contrato con el frontend

6. El frontend **no puede proporcionar rutas** para eliminar.
7. Las operaciones usan **identificadores de candidatos y planes generados por el backend**, opacos y no predecibles.
8. No existe ejecución arbitraria de comandos desde el frontend (ni shell, ni procesos, ni scripts).
9. Las capabilities de Tauri siguen el **principio de mínimo privilegio**: sin plugins de `fs` o `shell` expuestos a la WebView.

### Sistema de archivos

10. Detectar y **rechazar rutas manipuladas** (ver [controles técnicos](#controles-técnicos-del-sistema-de-archivos)).
11. Proteger **directorios críticos** mediante restricciones explícitas (lista de raíces protegidas).
12. **No seguir** enlaces simbólicos, junctions ni otros reparse points durante operaciones destructivas.
13. Considerar **TOCTOU**, cambios de identidad de archivos y sustituciones de rutas.
14. **Omitir** archivos bloqueados o en uso; nunca forzar su cierre.
15. **No tomar posesión** de archivos ni modificar ACLs/permisos para forzar eliminaciones.

### Privilegios y sistema

16. **No elevar privilegios** al iniciar la aplicación. Si una operación puntual lo requiriera en el futuro, se diseñará aparte, explícita y opcional.
17. No implementar **limpieza indiscriminada del registro**.
18. **Respaldar** toda entrada del registro antes de modificarla.
19. No implementar optimizadores artificiales de RAM ni **modificaciones automáticas de servicios**.

### Datos del usuario

20. No eliminar automáticamente **datos personales** (documentos, escritorio, descargas, fotos, etc.).
21. Preservar **sesiones, credenciales, marcadores y cookies** de navegadores.
22. Proteger **volúmenes Docker** por defecto.
23. No eliminar **archivos VHDX de WSL**.
24. Usar **adaptadores específicos** para Docker y WSL (sus CLIs/APIs oficiales), nunca borrar sus archivos internos directamente.

### Privacidad y desarrollo

25. **Sin telemetría** ni conexiones de red no solicitadas.
26. No registrar **credenciales** ni información personal innecesaria en logs o historial.
27. **Nunca** ejecutar pruebas destructivas sobre datos reales del usuario.

## Modelo de amenazas inicial

### Activos

- Archivos personales y de trabajo del usuario.
- Integridad del sistema operativo y de las aplicaciones instaladas.
- Datos de navegadores (sesiones, credenciales, cookies, marcadores).
- Datos de desarrollo valiosos: volúmenes Docker, distribuciones WSL, repositorios.
- Registro de Windows.
- Historial y backups de la propia aplicación.

### Actores y vectores

| Amenaza                                     | Descripción                                                                                           | Mitigación principal                                                         |
| ------------------------------------------- | ----------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| **WebView comprometida**                    | XSS o contenido inyectado envía comandos IPC maliciosos                                               | Sin rutas en IPC, IDs opacos, capabilities mínimas, CSP estricta             |
| **Proceso local malicioso (mismo usuario)** | Reemplaza un archivo candidato por un symlink/junction hacia datos valiosos entre escaneo y ejecución | No seguir reparse points, verificación de identidad, operar por handle       |
| **Error lógico propio**                     | Regla de categoría demasiado amplia, normalización de rutas incorrecta                                | Raíces protegidas, allowlists por categoría, tests de regresión de seguridad |
| **Archivo en uso / estado cambiante**       | Archivo bloqueado, modificado o recreado después del escaneo                                          | Revalidación, omitir con motivo, nunca forzar                                |
| **Herramienta externa**                     | Salida inesperada de Docker/WSL/desinstaladores                                                       | Adaptadores con allowlist de operaciones y parsing estricto                  |
| **Escalada de impacto**                     | La app corre elevada y amplifica cualquier error                                                      | Sin elevación al inicio, sin toma de posesión ni cambios de ACL              |
| **Fuga de información**                     | Logs o historial con rutas/datos sensibles                                                            | Logs mínimos, sin credenciales, retención configurable                       |

### Fuera de alcance (inicial)

- Un atacante con privilegios de administrador o acceso físico: ya puede hacer cualquier cosa que haría la app.
- Malware que modifica el binario de Woden Cleaner: mitigable con firma de código en `feat/release-packaging`, no a nivel de diseño interno.

### Límites de confianza

1. **WebView → Rust.** Todo lo que llega por IPC es no confiable. El backend valida tipos, existencia y vigencia de cada ID.
2. **Sistema de archivos → Rust.** Lo observado en disco puede cambiar o estar manipulado; se verifica antes de actuar.
3. **Escaneo → ejecución.** El tiempo entre ambos es una ventana de ataque; la revalidación cierra esa ventana por ítem.
4. **Rust → herramientas externas.** Solo operaciones de una allowlist, con argumentos construidos por el backend.

## Controles técnicos del sistema de archivos

Los siguientes controles deben implementarse en `safety` y `platform::windows` antes de cualquier funcionalidad destructiva:

### Rutas manipuladas

Rechazar o normalizar con cuidado:

- Componentes `..` y `.` remanentes tras la canonicalización.
- Alternate Data Streams (`archivo.txt:stream`) y cualquier `:` fuera de la letra de unidad.
- Rutas de dispositivo (`\\.\`, `\\?\GLOBALROOT`, `CON`, `NUL`, `COM1`…) y UNC/rutas de red.
- Nombres cortos 8.3 (`PROGRA~1`) que aliasan otras rutas: comparar siempre contra la ruta canónica larga.
- Diferencias de mayúsculas y separadores mixtos: comparar raíces de forma case-insensitive sobre rutas canónicas.
- Espacios o puntos finales que Win32 descarta silenciosamente.

### Raíces protegidas

Nunca operar sobre estas ubicaciones ni sus padres; dentro de ellas solo se permiten subrutas explícitamente allowlisteadas por categoría:

- Raíz de cada volumen, `%SystemRoot%` (`C:\Windows`), `Program Files`, `Program Files (x86)`, `ProgramData`.
- Perfil del usuario y sus carpetas conocidas (Documentos, Escritorio, Descargas, Imágenes, Música, Videos, OneDrive).
- Directorios de perfiles de navegadores (salvo cachés allowlisteadas, nunca cookies, credenciales, sesiones ni marcadores).
- Datos de Docker (volúmenes) y discos virtuales de WSL (`*.vhdx`).
- El directorio de datos de la propia aplicación (historial y backups).

Las categorías definen **allowlists** (por ejemplo `%TEMP%`), no denylists: lo que no está explícitamente permitido, está prohibido.

### Reparse points y TOCTOU

- Durante escaneo y ejecución, abrir con `FILE_FLAG_OPEN_REPARSE_POINT` y comprobar `FILE_ATTRIBUTE_REPARSE_POINT`; nunca descender a un reparse point.
- Registrar en el escaneo la **identidad** de cada candidato (número de serie del volumen + file ID, vía `GetFileInformationByHandle`/`FILE_ID_INFO`), además de tamaño y timestamps.
- En la ejecución, abrir el archivo por handle sin seguir reparse points, verificar que la identidad coincida y **eliminar a través de ese mismo handle** (`SetFileInformationByHandle` con `FILE_DISPOSITION_INFO(_EX)`), para no volver a resolver la ruta.
- Verificar también la cadena de directorios padres: un padre sustituido por un junction invalida el ítem.
- Ante cualquier discrepancia: **omitir y registrar**, nunca reintentar con una estrategia más agresiva.

### Archivos en uso

- Abrir sin compartir escritura/eliminación incompatibles; si el sistema devuelve violación de compartición o acceso denegado, el ítem se omite con motivo.
- No usar herramientas para cerrar handles ajenos, no programar eliminaciones al reinicio sin consentimiento explícito y separado.

### Análisis de solo lectura

El motor de análisis (`feat/scan-engine`) aplica estos controles en modo lectura y documenta sus reglas en [SCAN.md](SCAN.md): categorías y raíces autorizadas, criterios de antigüedad, protección por tipo, riesgo, elegibilidad, estimación de espacio, límites y limitaciones. Políticas que no se negocian:

- Estar en una carpeta temporal y ser antiguo **no alcanza**: discos virtuales, bases de datos no reconocidas por la categoría, credenciales, certificados y claves, configuración sensible, ejecutables, bibliotecas, módulos nativos e instaladores quedan **protegidos** en cualquier raíz genérica, revisando todos los segmentos de extensión y sin distinguir mayúsculas.
- Solo una categoría puede exceptuar una familia, y solo la que su propio patrón justifica (hoy: `thumbcache_*.db` en la carpeta del Explorador).
- Protegidos y no verificables nunca suman al espacio potencialmente recuperable; lo que requiere revisión se estima aparte.
- Validar en el análisis no habilita una eliminación: la limpieza futura revalida cada ítem por handle.
- La clasificación usa nombre, ubicación, atributos y metadatos, nunca el contenido: un archivo sensible renombrado puede superar las reglas. "Elegible" no es una autorización destructiva; la eliminación requerirá políticas adicionales y una revalidación independiente.
- Una raíz autorizada se abre con sus antecesores tomados sin compartir borrado y vinculados entre sí por ruta final real, no por comparación textual ni por pertenecer al mismo volumen. Los atributos de cada subcarpeta se revalidan desde su handle antes de recorrerla. Detalle y excepciones en [SCAN.md](SCAN.md#raíces-autorizadas-cómo-se-abren).

### Limpieza

El motor de limpieza (`feat/temp-cleaner`) documenta su política, planes, ejecución, registro y garantías en [CLEANUP.md](CLEANUP.md). Políticas que no se negocian:

- **La eliminación real está deshabilitada en producción.** Solo la simulación es alcanzable. El camino productivo (`CleanupManager::execute`, `execute_cleanup`) está implementado pero es inalcanzable: `execute_cleanup` no es un comando registrado, y el permiso productivo exige un `Grant` que fuera de los tests solo puede envolver un `ProductionCategory`, enum sin variantes. Los permisos de fixture y los `Grant` de fixture existen solo en builds de test. No hay flag, variable de entorno ni argumento IPC que cree un permiso.
- El comando destructivo futuro solo acepta `planId` y confirmación. El consumo es atómico y de un solo uso: los errores previos no consumen el plan, y un plan consumido nunca vuelve a `Ready`. Toma `cleanup.lock` durante toda la ejecución, escribe registros durables antes de cada operación y se detiene ante cualquier falla de persistencia.
- La autorización destructiva es una política propia, más estricta que la elegibilidad del análisis y aplicada de nuevo sobre los hechos frescos de cada handle. Ante la duda, se bloquea.
- Planes inmutables, de un solo uso, con expiración de 10 minutos, ligados a la sesión de análisis actual y confirmados con el `planId` y su código.
- Cada archivo se reabre componente por componente relativo al handle del padre (`NtCreateFile` + `RootDirectory`), sin seguir reparse points, y se elimina marcando **ese mismo handle**, abierto sin compartir (`FileDispositionInfoEx`, semántica clásica con `FORCE_IMAGE_SECTION_CHECK`: una imagen mapeada nunca se borra). Tras marcar se relee por el mismo handle y cualquier cambio retira la marca. Nunca se elimina por ruta ni se borran directorios.
- El modo exclusivo no impide cambios de atributos, fechas o vínculos físicos mediante handles de solo atributos: la ventana residual está demostrada y documentada en [CLEANUP.md](CLEANUP.md#metadatos-concurrentes-n-01) y debe aceptarse explícitamente antes de habilitar producción.
- La cancelación aceptada nunca termina como completada; una operación se considera iniciada cuando su `intent` es durable y no se revierte.
- Un registro durable se escribe antes de cualquier operación; al leerlo se valida tipado y semánticamente. Solo un registro completo y coherente cuenta como terminado; un resultado desconocido queda explícito y nunca se reintenta solo.
- El modo de cada categoría está fijado en código (`cleanup::production`); `ProductionCategory` no tiene variantes y la autorización de simulación está separada de la de producción. Agregar una variante es la habilitación misma y exige los criterios GO de [CLEANUP-PRODUCTION-DESIGN.md](CLEANUP-PRODUCTION-DESIGN.md#11-criterios-go--no-go), incluida la aceptación explícita de D-1.
- La carpeta de la app en `LocalAppData` no se considera segura por ser del usuario: el journal se abre relativo a handles, sin seguir reparse points, crea registros en modo exclusivo, exige un solo vínculo y se detiene (falla cerrada) ante errores, escrituras incompletas, falta de margen o límites agotados. Si no puede registrarse, no se inicia ninguna operación destructiva. El journal y los reconocimientos **nunca** autorizan ni reintentan nada, y ningún registro se borra automáticamente.
- Una ejecución solo puede marcarse como revisada si su registro se leyó e inspeccionó al procesar la solicitud (verificado en Rust, no en el frontend): un reconocimiento nunca cubre evidencia que nadie pudo ver.
- El reconocimiento de formato de una base de miniaturas (cabecera leída por el mismo handle) descarta archivos que claramente no lo son; **no** prueba legitimidad.
- Las marcas de revisión solo se consideran completas si se leyeron todas; una carpeta ilegible nunca equivale a "sin revisiones" y bloquea revisiones nuevas. Los rechazos productivos se registran con su causa antes de seguir; si no pueden registrarse, la ejecución se detiene.
- Una interrupción del proceso entre el marcado de eliminación y su verificación (pánico, abort, terminación) completa la eliminación al cerrarse el handle. Queda registrada como incierta, pero no se evita: es **bloqueante** para habilitar producción (R-10 en [CLEANUP-PRODUCTION-DESIGN.md](CLEANUP-PRODUCTION-DESIGN.md)). Ni `panic = unwind` ni un `Drop` lo resuelven.

## Tauri

- Capabilities por ventana con la lista mínima de permisos. Revisar cada permiso agregado en code review.
- Sin plugins `fs`, `shell` ni `process` expuestos al frontend: toda operación sensible es un comando Rust propio.
- Definir una **CSP estricta** en `tauri.conf.json` (hoy `csp: null` por la plantilla; endurecer en `feat/app-shell`).
- Reevaluar el plugin `opener` heredado de la plantilla: mantenerlo solo si hay una necesidad concreta y acotar su alcance.

## Registro de Windows

- Solo claves concretas, conocidas y documentadas por funcionalidad (por ejemplo entradas de desinstalación huérfanas verificadas).
- Exportar la clave completa a un backup en `persistence` antes de modificarla y ofrecer restauración.
- Nunca "limpiadores" heurísticos masivos.

## Criterios de aceptación para funcionalidades destructivas

Una rama que introduzca o amplíe una operación destructiva **no se integra** hasta cumplir todos estos puntos:

- [ ] El escaneo asociado es de solo lectura y está cubierto por tests.
- [ ] El frontend solo envía IDs generados por el backend; no hay rutas en los comandos destructivos.
- [ ] La categoría define una allowlist explícita y documentada; las raíces protegidas no se pueden alcanzar.
- [ ] Existe un plan inmutable con vista previa, confirmación explícita y expiración.
- [ ] La revalidación por ítem verifica raíz permitida, ausencia de reparse points (incluidos padres), identidad de archivo y estado de bloqueo.
- [ ] La eliminación opera por handle verificado, sin re-resolver la ruta.
- [ ] Archivos bloqueados, cambiados o sospechosos se omiten con motivo; nada se fuerza.
- [ ] El reporte distingue espacio estimado de espacio recuperado y lista eliminados, omitidos y fallidos.
- [ ] Tests de integración sobre directorios temporales cubren: symlink, junction, sustitución entre escaneo y ejecución, ruta fuera de allowlist, ADS, nombre 8.3 y archivo bloqueado.
- [ ] Los tests verifican que nada fuera del directorio temporal fue modificado.
- [ ] No se agregaron permisos de Tauri innecesarios ni elevación de privilegios.
- [ ] Logs e historial no contienen credenciales ni datos personales innecesarios.
- [ ] `docs/SECURITY.md` y `docs/ARCHITECTURE.md` actualizados si cambió alguna regla.
