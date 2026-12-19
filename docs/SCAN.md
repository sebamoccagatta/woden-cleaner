# Motor de análisis (solo lectura)

Referencia del motor de análisis de `feat/scan-engine`. Complementa [SECURITY.md](SECURITY.md) (políticas obligatorias) y [ARCHITECTURE.md](ARCHITECTURE.md) (módulos y contrato IPC). El código vive en `src-tauri/src/scanner/`, `src-tauri/src/safety/` y `src-tauri/src/platform/windows/scan.rs`.

El análisis **no modifica nada**: no borra, no mueve, no cambia atributos ni permisos, no lee contenido de archivos, no pide elevación y no toca el registro. Detectar un archivo no autoriza a eliminarlo: una futura limpieza deberá revalidar cada elemento de forma independiente (ver [Limitaciones conocidas](#limitaciones-conocidas)).

## Categorías disponibles

| Categoría (`id`)                        | Raíces autorizadas                                                            | Qué reporta                                                                         | Profundidad | Antigüedad mínima           | Riesgo base                  |
| --------------------------------------- | ----------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- | ----------- | --------------------------- | ---------------------------- |
| Temporales del usuario (`user-temp`)    | `%LOCALAPPDATA%\Temp`                                                         | Cualquier archivo regular                                                           | 12 niveles  | 7 días                      | Bajo                         |
| Temporales de Windows (`windows-temp`)  | `%SystemRoot%\Temp`                                                           | Cualquier archivo regular                                                           | 12 niveles  | 7 días                      | Medio                        |
| Caché de miniaturas (`thumbnail-cache`) | `%LOCALAPPDATA%\Microsoft\Windows\Explorer`                                   | Solo `thumbcache_*.db`, sin subcarpetas                                             | 0 (raíz)    | 7 días                      | Bajo                         |
| Informes de errores (`error-reports`)   | `ReportArchive` y `ReportQueue` de WER, en `%LOCALAPPDATA%` y `%ProgramData%` | Extensiones de WER: `wer`, `dmp`, `mdmp`, `hdmp`, `xml`, `txt`, `csv`, `etl`, `log` | 1 nivel     | 7 días (archivo), 14 (cola) | Bajo (archivo), Medio (cola) |

- Las bases (`LocalAppData`, `ProgramData`, `Windows`) se resuelven con `SHGetKnownFolderPath`, nunca desde variables de entorno ni desde el frontend.
- Son **allowlists**: lo que no está listado no se analiza. Docker, WSL, navegadores y cualquier otra ubicación quedan fuera.
- `windows-temp` suele no poder listarse sin administrador: se informa como "No disponible", nunca se fuerza.

## Raíces autorizadas: cómo se abren

1. La ruta se arma con la base del sistema y componentes constantes, y se valida con `validate_root`: solo `X:\...` sobre letra de unidad. Se rechazan UNC (`\\server\share`), rutas de dispositivo (`\\.\`, `\\?\GLOBALROOT`), relativas, con `/`, con `..`, con `:` fuera de la unidad (ADS), con puntos o espacios finales y nombres reservados (`CON`, `NUL`, `COM1`…).
2. El volumen debe ser **fijo y local** (`DRIVE_FIXED`) y no un alias `SUBST`.
3. Cada componente intermedio, desde la raíz del volumen, se abre sin seguir reparse points, se verifica con la política de componentes de raíz (abajo) y **queda abierto** con `FILE_LIST_DIRECTORY` y una compartición que **niega el borrado** (`FILE_SHARE_READ | FILE_SHARE_WRITE`). Renombrar o borrar una carpeta exige acceso de borrado sobre ella, así que mientras la cadena está tomada ningún antecesor puede reemplazarse por un junction. El permiso de listado es necesario: un handle con solo `FILE_READ_ATTRIBUTES` no participa del control de compartición.
4. Cada objeto abierto se **vincula a su padre por ubicación real**: su ruta final (`GetFinalPathNameByHandleW`, siempre en nombres largos) debe estar exactamente un componente debajo de la ruta final del padre ya verificado. Así los alias 8.3 y las diferencias de mayúsculas resuelven a la misma cadena, y un objeto alcanzado por un componente sustituido informa dónde está realmente y se rechaza. Estar en el mismo volumen **no** alcanza.
5. Recién entonces se abre la raíz, sin seguir un reparse point final, y se le aplica la misma verificación. Al terminar se liberan los handles de la cadena; la raíz conserva el suyo para el recorrido.
6. Si algo no se puede probar (identidad, ubicación, atributos, compartición), la raíz queda "No se pudo verificar como segura" o "Sin acceso"; nunca se reintenta por otro camino.
7. Si la raíz canónica cae dentro de una raíz protegida (perfil, carpetas conocidas redirigidas, `Program Files`, etc.), no se analiza.

**Política de componentes de raíz.** La raíz y sus antecesores se rechazan si son reparse points, si están sin conexión o en la nube (`OFFLINE`, `RECALL_ON_OPEN`, `RECALL_ON_DATA_ACCESS`, `PINNED`, `UNPINNED`) o si no son carpetas. **Excepción justificada:** el atributo de sistema se acepta solo en estos componentes, porque las raíces son ubicaciones conocidas resueltas por el sistema y Windows marca como sistema algunas carpetas de shell personalizadas; rechazarlas dejaría categorías enteras sin analizar sin aportar seguridad. Dentro de la raíz, una carpeta de sistema se sigue omitiendo.

**Garantía comprobada y límite.** Las pruebas nativas intentan la sustitución exactamente dentro de la ventana entre validar los antecesores y abrir la raíz: el renombre del antecesor falla, se abre la raíz auténtica y no se listan entradas externas; reemplazar la propia raíz por un junction en esa ventana se rechaza como reparse point. El vínculo por ruta final se prueba con tests unitarios de la comparación; no hay forma determinista de forzar en una prueba nativa una sustitución que la compartición ya impide. Si otro proceso mantiene un antecesor abierto con acceso de borrado, la apertura falla por compartición y la raíz se informa sin acceso.

## Recorrido

- Profundidad primero con pila explícita y **un solo handle de directorio abierto a la vez**; los handles se cierran al salir de alcance (RAII con `CloseHandle`), también ante errores o cancelación.
- Accesos: archivos con `FILE_READ_ATTRIBUTES`; directorios con `FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE`. Siempre con `FILE_FLAG_OPEN_REPARSE_POINT` y compartición total para no interferir con otros procesos; la única excepción son los antecesores de una raíz mientras esta se abre (ver arriba).
- El listado usa `FileIdExtdDirectoryInfo`: nombre, file ID de 128 bits, atributos, tag de reparse, tamaño y fechas. Los nombres de listado pasan por `validate_component`; un nombre con `:` (stream), de dispositivo, con punto final o no representable se omite como "Nombre no válido".
- **Identidad nativa:** número de serie del volumen + file ID (`FILE_ID_INFO`). Cada subdirectorio se reabre y se compara con la identidad del listado y con su ruta final; si no coincide (sustitución entre listado y apertura), se omite como "Cambiaron durante el análisis" y no se entra.
- **Revalidación de atributos:** la política de carpetas que se aplicó al listado se vuelve a aplicar con los atributos leídos **desde el handle abierto**. Si entre el listado y la apertura una carpeta pasó a ser de sistema, sin conexión, de nube, con recuperación (`RECALL_*`) o reparse point, se omite con el motivo correspondiente y no se recorre.
- **Reparse points:** archivos y carpetas con el atributo o con tag se omiten y nunca se siguen (junctions, symlinks, placeholders de nube, deduplicación, WOF).
- **Nube y sin conexión:** `OFFLINE`, `RECALL_ON_OPEN`, `RECALL_ON_DATA_ACCESS`, `PINNED`, `UNPINNED` se omiten: leerlos podría disparar una descarga.
- **Atributos:** archivos de solo lectura o de sistema se omiten (requerirían cambiar atributos, que la app nunca hace sola). En carpetas, solo lectura se ignora (Windows lo usa para vistas personalizadas) y sistema se omite.
- **Hard links:** un mismo archivo físico (misma identidad) se reporta una sola vez; si tiene más de un vínculo, requiere revisión y su espacio recuperable es 0.
- **Fallos parciales:** una carpeta que no se puede abrir o listar (o que falla a mitad de listado) marca la raíz y la categoría como parciales; lo leído hasta ese momento se conserva.
- Validar en el análisis **no** garantiza una eliminación segura futura: entre el análisis y cualquier operación el archivo puede cambiar. Ver [Limitaciones conocidas](#limitaciones-conocidas).

## Criterios de antigüedad

- Se usan las tres fechas del archivo: creación, última escritura y **cambio de metadatos** (que también se mueve con renombres y cambios de atributos). La más nueva debe superar el umbral de la categoría.
- Basta una fecha confiable dentro de la ventana para considerarlo **reciente** y omitirlo. Fechas futuras cuentan como recientes.
- Una fecha sin valor o anterior a 1601 (≤ 0) es **no confiable**: si ninguna otra fecha lo hace reciente, el archivo queda **No verificable** (antigüedad desconocida).
- La fecha de último acceso se ignora: Windows puede no actualizarla y antivirus o indexadores la tocan sin uso real.
- La antigüedad se calcula con el listado y se **recalcula con el handle**, que es la fuente autoritativa.

## Políticas de protección

Estar en una carpeta temporal y ser antiguo **no alcanza**. En todas las raíces genéricas (incluidas las temporales) se protegen por nombre, sin abrir el archivo:

| Familia                   | Ejemplos                                                                                                                                                                |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Discos virtuales          | `vhd`, `vhdx`, `avhdx`, `vmdk`, `vdi`, `qcow2`, `vmcx`, `vmrs`, `vmgs`…                                                                                                 |
| Credenciales y claves     | `pem`, `key`, `pfx`, `p12`, `cer`, `crt`, `kdbx`, `ppk`, `ovpn`, `id_rsa`, `.env*`, `.npmrc`, `Login Data`, `key4.db`, nombres con `secret`, `password`, `private-key`… |
| Bases de datos            | `db`, `sqlite`, `sqlite3`, `db-wal`, `db-shm`, `mdb`, `accdb`, `mdf`, `ldf`, `edb`, `ldb`…                                                                              |
| Módulos nativos           | `node` (módulos nativos de Node.js)                                                                                                                                     |
| Ejecutables y bibliotecas | `exe`, `dll`, `sys`, `ocx`, `pyd`, `so`, `jar`, `ps1`, `bat`, `cmd`, `vbs`, `js`, `lnk`…                                                                                |
| Instaladores y reparación | `msi`, `msp`, `msu`, `msix`, `appx`, `cab`, `inf`, `cat`, `nupkg`, `iso`…                                                                                               |
| Configuración sensible    | `config`, `ini`, `env`, `reg`, `yaml`, `toml`, `settings.json`, `appsettings.json`, `web.config`, `desktop.ini`…                                                        |

Reglas:

- Se compara sin distinguir mayúsculas y se revisan **todos** los segmentos de extensión: `x.dll.tmp`, `disk.vhdx.tmp` y `BACKUP.TMP.VHD` quedan protegidos. Un punto inicial marca un nombre oculto, no una extensión.
- La extensión no es la única señal: antes de la protección por nombre ya se aplicaron atributos, identidad, ubicación (raíces y carpetas protegidas) y la regla de la categoría; después, el handle confirma identidad, ruta y atributos de lo que no está protegido.
- Ejecutables e instaladores quedan fuera de la limpieza genérica del MVP; solo una futura regla específica y justificada podría incluirlos.
- **Excepciones por categoría:** una categoría solo puede exceptuar la familia que su propio patrón justifica. Hoy la única es la caché de miniaturas, que exceptúa _bases de datos_ solo para `thumbcache_*.db` en la carpeta del Explorador (Windows las regenera). El mismo nombre en `Temp` sigue protegido.
- Los protegidos se **listan** con su motivo (para que se entienda por qué no cuentan), nunca se abren y nunca suman espacio.

## Clasificación de riesgo

El riesgo describe qué tan delicado es el tipo de archivo; es independiente de la elegibilidad.

| Riesgo | Cuándo                                                                                                                                            |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| Bajo   | Formato reconocido por la regla en una categoría de riesgo bajo (temporales conocidos como `tmp`, `log`, `etl`; miniaturas; informes archivados). |
| Medio  | Categoría de riesgo medio (`windows-temp`, informes en cola) o tipo **no reconocido** en una raíz genérica.                                       |
| Alto   | Familia protegida.                                                                                                                                |

## Elegibilidad

Estado de cada entrada según los controles de solo lectura. La autorización para limpiar es otra decisión, más estricta, que toma el motor de limpieza ([CLEANUP.md](CLEANUP.md#política-de-autorización-destructiva)):

| Estado            | Cuándo                                                                                                                                      | Motivo informado                                                                                      |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| Elegible          | Pasó todos los controles, formato reconocido, un solo vínculo y espacio en disco conocido.                                                  | —                                                                                                     |
| Requiere revisión | Pasó todos los controles, pero el tipo no se reconoce como temporal o el archivo tiene otros hard links.                                    | `unrecognizedType`, `hardLinked`                                                                      |
| Protegido         | Familia protegida por nombre (tabla anterior).                                                                                              | `virtualDisk`, `database`, `credential`, `sensitiveConfig`, `executable`, `nativeModule`, `installer` |
| No verificable    | Algún control no se pudo completar: sin acceso o en uso al abrir, fechas no confiables, metadatos ilegibles o espacio en disco desconocido. | `inaccessible`, `uncertainTimestamps`, `unreadableMetadata`, `unknownAllocation`                      |

Lo que desapareció o cambió durante el análisis no se lista: se cuenta como omitido, porque ya no es lo que se listó.

**Alcance de la clasificación.** La elegibilidad se decide con **nombre, ubicación, atributos y metadatos** (identidad, fechas, vínculos, espacio asignado). El contenido **no se inspecciona**: un archivo sensible renombrado con una extensión temporal conocida (por ejemplo una base de datos exportada como `clientes.tmp`) supera las reglas y puede quedar **Elegible**; sin extensión reconocida queda en "Requiere revisión". Por eso **Elegible no es una autorización destructiva**: indica que el archivo pasó los controles de solo lectura en el momento del análisis. La limpieza aplica su propia política (selección y confirmación explícitas, plan revisado, reglas más estrictas) y una revalidación independiente justo antes de actuar ([CLEANUP.md](CLEANUP.md)).

## Estimación de espacio recuperable

- **Potencialmente recuperable:** suma del espacio asignado en disco de las entradas **elegibles**. Es la única cifra presentada como recuperable (resumen, categorías, progreso e Inicio).
- **Requiere revisión:** estimación separada (`reviewBytes`). Un archivo con varios hard links aporta 0, porque borrar un nombre no libera espacio.
- **Excluidos:** protegidos y no verificables **no suman** a ninguna estimación. Su tamaño lógico se informa aparte (`excludedBytes`) solo como dato.
- Se usa el espacio asignado (`FileStandardInfo` / compresión), no el tamaño lógico. Todos los valores se acotan a 2^53 − 1 para que JavaScript los represente exactos; lo desconocido es `null`, nunca 0.
- Sigue siendo una **estimación**: el espacio real liberado solo se conocerá al ejecutar una limpieza.

## Límites de profundidad, memoria y resultados

| Límite                         | Valor              | Efecto al alcanzarlo                                                                               |
| ------------------------------ | ------------------ | -------------------------------------------------------------------------------------------------- |
| Profundidad por categoría      | 12 / 0 / 1 niveles | Las carpetas más profundas no se recorren; la categoría queda parcial ("demasiado profundas").     |
| Entradas examinadas por sesión | 500.000            | El análisis se detiene, informa `entryLimit` y las categorías restantes quedan "No analizada".     |
| Entradas en memoria por sesión | 50.000             | Incluye elegibles, a revisar, protegidos y no verificables. Se detiene e informa `candidateLimit`. |
| Página de resultados           | 1 a 100            | El frontend pide 25; el backend rechaza más de 100.                                                |
| Texto de búsqueda              | 200 caracteres     | Más largo o con caracteres de control se rechaza (`invalidArgument`).                              |
| Identificador de sesión        | 64 caracteres      | Más largo se rechaza antes de comparar.                                                            |

**Memoria de carpetas pendientes.** Cada carpeta pendiente guarda su ruta (UTF-8, hasta 32.767 unidades UTF-16) y su identidad (24 bytes). Toda carpeta pendiente se contó contra el límite de 500.000 entradas al listarse, así que la pila está acotada por ese límite y por la profundidad de cada categoría, no por el tamaño del árbol. En el peor caso teórico (500.000 carpetas hermanas) son unas 500.000 entradas en memoria: unos 56 bytes por entrada más su ruta; con rutas típicas de 100 a 200 bytes, del orden de 80 a 130 MB, más el margen de crecimiento del vector. No se aplicó ninguna optimización especulativa; en la validación real el pico del proceso fue de unos pocos MB.

Búsqueda, filtro por elegibilidad y orden (tamaño, antigüedad, riesgo; ascendente o descendente) los aplica **el backend sobre el conjunto completo** de la categoría antes de paginar; el frontend solo tiene una página en memoria. La búsqueda compara sin distinguir mayúsculas contra nombre y ruta. Las antigüedades desconocidas van al final en ambos sentidos. Los resultados de una sesión terminada no cambian, así que las páginas de una misma consulta son estables.

## Cancelación y concurrencia

- Una sola sesión a la vez, en un hilo dedicado (`woden-scan`). Iniciar otra mientras una corre devuelve `scanAlreadyRunning`; iniciar una nueva libera la anterior y sus identificadores quedan inválidos (`staleSession`).
- Estados: `idle → running → (cancelling) → completed | cancelled | failed`.
- La cancelación es cooperativa e idempotente: se revisa en cada entrada del listado y **antes de abrir cada carpeta pendiente**, así una serie de aperturas fallidas no sigue consumiendo la cola. Una llamada Win32 ya iniciada no se interrumpe: termina y su resultado se descarta. Lo encontrado antes de cancelar queda disponible; las categorías no iniciadas quedan "Cancelada".
- Si el hilo de trabajo entra en pánico (compilaciones con `panic = "unwind"`, como desarrollo y pruebas), la sesión termina como `failed`, sus entradas se liberan y se puede iniciar otra. La compilación de release usa `panic = "abort"`: un pánico termina el proceso completo.
- El estado (`get_scan_status`) se lee de contadores atómicos sin esperar al recorrido; los resultados solo se sirven cuando la sesión terminó (`scanInProgress` mientras tanto).
- Orden de bloqueo fijo (`slot` → `inner`) para evitar interbloqueos entre comandos y el hilo de trabajo.

## Limitaciones conocidas

- **Revalidación obligatoria:** la verificación del análisis es una foto. La limpieza reabre por handle, compara identidad, revisa la cadena de padres y opera sobre el mismo handle (ver [CLEANUP.md](CLEANUP.md#confirmación-y-ejecución)).
- **Protección por nombre:** se basa en nombres y extensiones conocidos. Un archivo sensible sin extensión reconocida no se detecta como protegido y queda en "Requiere revisión". Uno **renombrado** con una extensión temporal conocida (`.tmp`, `.log`…) puede quedar **Elegible**: ver [Alcance de la clasificación](#elegibilidad).
- **Sin lectura de contenido:** por diseño no se inspeccionan firmas ni contenido; la clasificación nunca abre el archivo para leer datos.
- **Protegidos no abiertos:** su identidad proviene del listado y su espacio en disco y vínculos no se conocen (se muestran como desconocidos).
- **Permisos de usuario:** `%SystemRoot%\Temp` y partes de `%ProgramData%\...\WER` suelen requerir administrador; se informan como sin acceso.
- **Límites:** con más de 500.000 entradas o 50.000 resultados el análisis es parcial y lo dice.
- **Archivos en uso:** si no se pueden abrir quedan como no verificables; no se cierran handles ajenos.
- **Nombres cortos 8.3:** el listado devuelve nombres largos y las rutas se comparan en forma canónica; los alias 8.3 nunca se usan para construir rutas. Si la ruta de una raíz llega con alias 8.3, cada componente se resuelve a su nombre largo por handle antes de compararlo.
