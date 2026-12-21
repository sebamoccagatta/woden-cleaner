# Diseño de la limpieza productiva (Fase 5.2)

> **Estado: arquitectura aprobada conceptualmente; infraestructura no destructiva implementada. La eliminación productiva sigue DESHABILITADA.** No existe constructor productivo de `DestructivePermit`, `ProductionCategory` no tiene variantes, `execute_cleanup` no existe y ninguna categoría está habilitada. D-1 (aceptación del residual N-01) sigue **pendiente** y no se acepta en nombre del usuario.

Complementa [CLEANUP.md](CLEANUP.md) (motor actual), [CLEANUP-METADATA-SAFETY.md](CLEANUP-METADATA-SAFETY.md) (investigación N-01), [SECURITY.md](SECURITY.md) y [ARCHITECTURE.md](ARCHITECTURE.md).

## Convenciones de evidencia

- **[Demostrado]**: comprobado con tests nativos sobre fixtures propios (Windows 11 build 26300, NTFS) presentes en el repositorio.
- **[Documentado]**: respaldado por documentación oficial de Microsoft (o, donde se indica, por documentación pública de ingeniería inversa), con enlace. No se comprobó por experimento propio salvo que se diga.
- **[Observado]**: visto en esta máquina sin modificar nada (listados y lectura de cabeceras en solo lectura). No generaliza a otros builds.
- **[Supuesto]**: inferencia no verificada. Debe validarse antes de producción o aceptarse explícitamente.

## Decisiones adoptadas

| Id  | Decisión                                                                                                   | Estado                                         |
| --- | ---------------------------------------------------------------------------------------------------------- | ---------------------------------------------- |
| D-1 | Aceptación del residual N-01 para miniaturas.                                                              | **Pendiente.** Ninguna categoría se habilita.  |
| D-2 | Comprobación obligatoria del formato por el mismo handle (cabecera completa, no solo firma).               | Adoptada; implementada en evaluación.          |
| D-3 | Identidad nativa (volumen + file id) y nombre en cada `intent`.                                            | Adoptada; implementada.                        |
| D-4 | Retención: 50 ejecuciones coherentes o 90 días, con límites globales de recursos.                          | Adoptada; límites implementados, borrado no.   |
| D-5 | Reconocimiento de ejecuciones problemáticas en almacenamiento separado del journal.                        | Adoptada; implementada.                        |
| D-6 | Rechazar planes productivos mixtos.                                                                        | Adoptada; se implementará con el executor.     |
| D-7 | Validación destructiva preferentemente en máquina virtual; cuenta local dedicada como alternativa.         | Adoptada.                                      |
| D-8 | Lista cerrada de **14** nombres; `thumbcache_idx.db` excluido.                                             | Adoptada; implementada.                        |
| D-9 | 60 s para iniciar una ejecución autorizada; 16 MiB de margen libre del journal (comprobación, no reserva). | Adoptada; margen implementado, plazo diseñado. |

Ninguna de estas decisiones autoriza eliminación real.

---

## 1. Modelo de amenazas

### 1.1 Activos y frontera

- Activo protegido: todo dato del usuario **fuera** del objeto verificado, y la intención del usuario respecto del objeto verificado.
- Woden corre como el **mismo usuario, sin elevación**. Todo objeto que Woden puede borrar, cualquier proceso de ese usuario también puede borrarlo. La amenaza relevante es el **diputado confundido**: que Woden borre algo que el usuario no quería porque otro actor manipuló el estado entre verificación y acción.

### 1.2 Matriz

| Escenario                                                      | Garantía obligatoria                                                                                                                                                   | Mitigación                                                                       | Riesgo residual                                                                                                                                 | Fuera del modelo                                      |
| -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------- |
| Actividad concurrente legítima (Explorer escribiendo la caché) | Un archivo con un handle ajeno de datos o borrado abierto no se elimina: la apertura sin compartir falla y se omite (`inUse`). **[Demostrado]**                        | Antigüedad mínima sobre las tres fechas; relectura tras marcar.                  | Sin residual de datos: tras marcar, ningún proceso abre handles nuevos **[Demostrado]**. Explorer recrea la base **[Supuesto]**.                | —                                                     |
| Procesos con handles previos (solo atributos)                  | Datos, tamaño, nombre e identidad inmutables mientras se sostiene el handle. **[Demostrado]**                                                                          | Relectura por el mismo handle tras marcar y retiro de la marca. **[Demostrado]** | Cambios de atributos y fechas por un handle previo después de la última lectura. **[Demostrado]** (N-01, §3)                                    | —                                                     |
| Cambios concurrentes de atributos                              | Cualquier cambio visible hasta la relectura posterior a la marca la retira. **[Demostrado]**                                                                           | Máscara estricta de atributos (§2.3).                                            | Igual que la fila anterior.                                                                                                                     | —                                                     |
| Archivos activos / mapeados                                    | Imagen mapeada nunca se borra (`FORCE_IMAGE_SECTION_CHECK`, sin fallback). **[Documentado]**, **[Demostrado]** en este build.                                          | Mapeo como datos: rechazado en este build. **[Demostrado]**                      | Otros builds y filesystems **[Supuesto]** hasta validar.                                                                                        | —                                                     |
| Sustitución de archivos y directorios                          | Reapertura componente por componente relativa al handle del padre; identidad y ruta final deben coincidir; antecesores tomados sin compartir borrado. **[Demostrado]** | Identidad de la **raíz** registrada en el plan y comparada en la ejecución.      | —                                                                                                                                               | —                                                     |
| Junctions y reparse points                                     | Nunca se siguen en la raíz, la cadena, el archivo, la carpeta del journal, los registros ni el bloqueo. **[Demostrado]**                                               | Volumen local fijo y NTFS exigidos.                                              | —                                                                                                                                               | —                                                     |
| Proceso malicioso del mismo usuario                            | Woden no amplía sus capacidades: no eleva, no cambia ACLs, no toma posesión, no borra por ruta.                                                                        | Ventana mínima, verificación por handle, regla estrecha.                         | Puede usar la ventana N-01 sobre el **mismo objeto verificado**; puede retener el bloqueo (negación de servicio) y manipular el journal (§5.7). | Integridad completa frente a él.                      |
| Procesos privilegiados                                         | Ninguna.                                                                                                                                                               | —                                                                                | —                                                                                                                                               | Administrador, SYSTEM, drivers y filtros de terceros. |
| Interrupciones inesperadas                                     | Nada se elimina antes de un `begin` durable; cada operación tiene `intent` durable antes de iniciar. Nada se reintenta solo.                                           | Recuperación al iniciar (§6).                                                    | Durabilidad de metadatos ante corte de energía depende de NTFS y del hardware (§5.4).                                                           | Hardware que ignora el flush.                         |
| Corrupción del journal                                         | Un registro incompleto o incoherente nunca se presenta como éxito; el journal nunca autoriza ni dispara acciones.                                                      | Parser tipado + validación semántica. **[Demostrado]**                           | Un actor del mismo usuario puede borrar o falsificar registros coherentes.                                                                      | Prueba forense de lo ocurrido.                        |

### 1.3 Principios que no se negocian

1. Ante cualquier dato desconocido, incierto o no soportado: **omitir**.
2. Nunca reintentar con una estrategia más agresiva ni por ruta.
3. Nunca cerrar procesos ajenos (tampoco Explorer), cambiar permisos ni programar eliminaciones al reinicio.
4. El journal y los reconocimientos son información para el usuario, nunca fuente de autorización.
5. Ningún riesgo residual queda aceptado por este documento.

---

## 2. Política productiva por categoría

### 2.1 Estados

| Estado         | Significado                                                   | Entra en un plan            |
| -------------- | ------------------------------------------------------------- | --------------------------- |
| `AnalysisOnly` | Se muestra en el análisis; no entra en planes.                | No                          |
| `Simulation`   | Entra en planes y simulaciones; nunca en una ejecución real.  | Simulación                  |
| `Production`   | Puede ejecutarse de verdad, bajo una regla productiva propia. | Simulación y ejecución real |
| `Protected`    | Nunca entra en un plan, ni simulado.                          | No                          |

### 2.2 Modelo (implementado en `cleanup::production`)

- Dos autorizaciones separadas:
  - **Simulación:** `policy::evaluate` (sin cambios).
  - **Producción:** `production::authorize(rule)` exige que la tabla diga `Production` **y** que exista una `ProductionCategory` para esa regla. Hoy siempre responde `categoryNotEnabled`.
- Tabla `const` cerrada, una fila por `RootLocation` (todas las ubicaciones que el análisis conoce). No hay configuración, flag, argumento, variable de entorno ni ajuste que la cambie.

| Ubicación                                                | Estado actual                                              |
| -------------------------------------------------------- | ---------------------------------------------------------- |
| Temporales del usuario (`userTempFile`)                  | `Simulation`                                               |
| Caché del Explorador (`thumbnailCache`)                  | `Simulation`                                               |
| Archivo de WER del usuario (`archivedErrorReport`)       | `Simulation`                                               |
| Temporales de Windows, colas de WER, archivo WER sistema | `AnalysisOnly`                                             |
| Elementos `protected` / `needsReview` / `notVerifiable`  | `Protected` (decidido por elegibilidad, antes de la tabla) |

- `ProductionCategory` es un **enum sin variantes**: ningún valor puede existir. Un test compila `match category {}` (solo válido sin variantes) y otro comprueba que ninguna fila de la tabla dice `Production`.
- Habilitar una categoría en el futuro: agregar **una** variante, mapearla a **una** regla productiva y cambiar **una** fila. Todo lo demás requiere repetir el proceso.

### 2.3 Regla productiva estricta de miniaturas (implementada solo para evaluación y simulación)

| Aspecto               | Requisito                                                                                                                                                                                                   | Evidencia                                                  |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Raíz                  | `FOLDERID_LocalAppData` por `SHGetKnownFolderPath` + `Microsoft\Windows\Explorer`, abierta con antecesores sin compartir borrado, sin reparse y enlazada por ruta final.                                    | **[Demostrado]** mecanismo actual                          |
| Identidad de la raíz  | Volumen + file id de la carpeta registrados al crear el plan; la ejecución abre la raíz y deben coincidir. Sin registro → `rootUnverified`.                                                                 | Nuevo                                                      |
| Volumen               | Unidad local fija (no `subst`) y sistema de archivos exactamente `NTFS` (`GetVolumeInformationByHandleW` sobre el handle de la raíz). Cualquier otro → `unsupportedVolume`.                                 | Decisión conservadora                                      |
| Profundidad           | 0.                                                                                                                                                                                                          | Actual                                                     |
| Nombre                | Lista cerrada de 14, sin distinguir mayúsculas: `thumbcache_{16,32,48,96,256,768,1280,1920,2560,sr,wide,exif,wide_alternate,custom_stream}.db`. `thumbcache_idx.db` y cualquier otro → `nameNotAuthorized`. | **[Observado]** build 26300; idx excluido (D-8)            |
| Atributos             | Solo bits de `ARCHIVE \| NOT_CONTENT_INDEXED` (al menos uno), o exactamente `NORMAL`. Cualquier otro bit → `attributesNotAllowed`.                                                                          | **[Observado]** los 14 tienen `Archive, NotContentIndexed` |
| Antigüedad            | ≥ 7 días sobre la más reciente de creación, escritura y cambio.                                                                                                                                             | Actual                                                     |
| Tamaño                | Lógico ≤ 512 MiB; asignado conocido.                                                                                                                                                                        | Actual                                                     |
| Identidad del archivo | Igual a la del plan.                                                                                                                                                                                        | **[Demostrado]**                                           |
| Vínculos              | Exactamente 1.                                                                                                                                                                                              | **[Demostrado]**                                           |
| Formato               | Cabecera de 24 bytes leída por el **mismo handle** y validada (§2.4).                                                                                                                                       | **[Documentado]** + **[Observado]**                        |
| Archivo activo        | En la futura ejecución: apertura `DELETE` sin compartir. La simulación **no** puede predecirlo (§2.5).                                                                                                      | **[Demostrado]** mecanismo                                 |
| Dato desconocido      | Cualquier campo ilegible o fuera de rango → bloqueado con motivo.                                                                                                                                           | Principio                                                  |

Llamarse `thumbcache_*.db` no alcanza: el nombre es una condición necesaria entre trece.

### 2.4 Reconocimiento del formato

Fuentes:

- Microsoft **no documenta** el formato de las bases de miniaturas.
- Documentación pública de ingeniería inversa: [libwtcdb, "Windows Explorer Thumbnail Cache database format"](https://github.com/libyal/libwtcdb/blob/main/documentation/Windows%20Explorer%20Thumbnail%20Cache%20database%20format.asciidoc). Cabecera de 24 bytes: firma `CMMM`, versión de formato (32 = Windows 10 y 11), tipo de caché (para la versión 32: 16→0, 32→1, 48→2, 96→3, 256→4, 768→5, 1280→6, 1920→7, 2560→8, sr→9, wide→10, exif→11, wide_alternate→12, custom_stream→13) y tres campos de 32 bits.
- Observación en este equipo (build 26300), leyendo **solo** los primeros 24 bytes de cada archivo, compartiendo todo:

| Archivo             | Firma                        | Versión | Tipo                                                    | Campo @12 | Campo @16 | Campo @20                       |
| ------------------- | ---------------------------- | ------- | ------------------------------------------------------- | --------- | --------- | ------------------------------- |
| Los 14 de la lista  | `CMMM`                       | 32      | Coincide con la tabla v32 para su nombre, sin excepción | 0         | 24        | 24 ≤ valor ≤ tamaño del archivo |
| `thumbcache_idx.db` | Otra (`IMMM` en el offset 4) | —       | —                                                       | —         | —         | —                               |

- La semántica que libwtcdb asigna a los campos @12, @16 y @20 **no coincide** con lo observado. No se adopta esa semántica: solo se exigen los invariantes observados.

Regla implementada (`production::check_header`), todo obligatorio:

1. Se leyeron exactamente 24 bytes y el tamaño lógico es ≥ 24. Menos → `headerTruncated`.
2. Firma `CMMM`.
3. Versión exactamente 32. Cualquier otra → `formatNotRecognized` (otros builds quedan bloqueados hasta tener evidencia).
4. Tipo de caché igual al que la tabla v32 asigna al nombre.
5. Campo @12 = 0, campo @16 = 24 y 24 ≤ campo @20 ≤ tamaño lógico (invariantes **observados**, no especificación).

Límites, sin maquillaje:

- La cabecera **no prueba legitimidad**: cualquiera puede escribir 24 bytes válidos. Solo descarta archivos que claramente no son una base de miniaturas (un documento renombrado, un archivo truncado, otro formato).
- No se lee nada después del byte 24: ni índices, ni miniaturas, ni contenido personal.
- El índice (`thumbcache_idx.db`) tiene un formato sin documentar para v31/v32: queda excluido.
- Lectura: acceso `FILE_READ_DATA | FILE_READ_ATTRIBUTES` compartiendo lectura, escritura y borrado (`Access::InspectHeader`): no bloquea a Explorer. En la ejecución real la misma lectura se hará por el handle `DELETE` sin compartir.

### 2.5 La simulación no garantiza exclusividad

La simulación abre compartiendo todo, así que **no garantiza disponibilidad exclusiva ni predice todos los archivos en uso**: un archivo que la simulación marca como "se eliminaría" puede omitirse por `inUse` en una ejecución real. El reporte lo dice siempre. El veredicto de la regla productiva se adjunta a cada ítem de miniaturas como **información**: no cambia el resultado de la simulación (`policy::evaluate` sigue decidiendo), y como ninguna categoría está habilitada el veredicto siempre indica que la ejecución real no está disponible.

---

## 3. Evaluación específica de N-01 para la caché de miniaturas

Sin cambios de fondo respecto de la investigación ([CLEANUP-METADATA-SAFETY.md](CLEANUP-METADATA-SAFETY.md)); no hubo evidencia nueva que justifique repetir la búsqueda de una API de eliminación condicional atómica.

### 3.1 Qué puede cambiar en la ventana

| Hecho                       | ¿Puede cambiar entre la última lectura y el cierre?                                                | Evidencia                        |
| --------------------------- | -------------------------------------------------------------------------------------------------- | -------------------------------- |
| Datos, tamaño, cabecera     | No: requieren acceso de datos y el handle no comparte nada.                                        | **[Demostrado]**                 |
| Nombre / ubicación          | No: renombrar requiere `DELETE`.                                                                   | **[Demostrado]**                 |
| Identidad del objeto        | No mientras se sostiene.                                                                           | **[Demostrado]**                 |
| Atributos (incluido SYSTEM) | **Sí**, con un handle de atributos abierto antes de la marca.                                      | **[Demostrado]**                 |
| Fechas                      | **Sí**, mismo caso.                                                                                | **[Demostrado]**                 |
| Vínculos físicos            | Handles nuevos fallan tras la marca **[Demostrado]**; un vínculo vía handle previo no se verificó. | **[Supuesto]** posible; residual |

### 3.2 Consecuencias

| Cambio en la ventana                             | Qué se elimina                                                                     | Consecuencia                                                                                                          |
| ------------------------------------------------ | ---------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| SYSTEM / HIDDEN agregado, fechas más nuevas      | El mismo objeto, con los mismos datos y cabecera verificados, en la misma carpeta. | Se pierde una caché regenerable que la política habría conservado. Sin pérdida de datos personales atribuible a N-01. |
| Vínculo físico agregado                          | Solo el nombre en la carpeta del Explorador; los datos siguen en el otro vínculo.  | Espacio informado como recuperable no se libera.                                                                      |
| Archivo sensible renombrado con un nombre válido | —                                                                                  | No es N-01. Mitigado por lista cerrada, atributos exactos, ubicación, edad, tamaño y cabecera.                        |

Conclusión **[Supuesto, razonado]**: N-01 no permite eliminar un objeto distinto del verificado ni datos distintos de los verificados. Un proceso malicioso del mismo usuario no gana nada que no pueda hacer solo. Para actividad legítima, un cambio de SYSTEM, HIDDEN o fechas de una base exactamente en esa ventana es improbable.

### 3.3 Condiciones para considerar razonable habilitar la categoría

1. D-1 aprobada explícitamente por el responsable.
2. Regla de §2.3 y cabecera de §2.4 aplicadas en plan y ejecución por el handle `DELETE`.
3. Validación de §8 superada en un entorno aislado, incluida la regeneración.
4. Journal, bloqueo y recuperación (§5, §6) probados.
5. Auditoría independiente sin hallazgos abiertos.
6. N-02 verificado en el build objetivo.

Si falta alguna, la categoría permanece en `Simulation`.

---

## 4. Permiso destructivo productivo

### 4.1 Forma (implementada en `cleanup::permit`; inalcanzable en el ejecutable normal)

```rust
pub struct DestructivePermit { scope: Scope }          // solo Debug

enum Scope {
    #[cfg(test)]
    Fixture { root: String },                          // tests del executor
    Production(ProductionScope),
}

enum Grant {
    Category(ProductionCategory),                      // enum sin variantes: deshabitado
    #[cfg(test)]
    Fixture { root: String },                          // solo builds de test
}

struct ProductionScope {
    plan_id, scan_session_id,
    grant: Grant,
    root_path: String, root_identity: FileIdentity,    // registrados por el plan
    items: Box<[PermittedItem]>,                       // candidate id + identidad nativa, en orden
    start_deadline: Instant,                           // monótono
    next: Cell<usize>,                                 // próxima posición admitida
}
```

- Sin `Clone`, `Copy`, `Default`, `Serialize` ni `Deserialize`. Se **mueve** al hilo de ejecución y muere con él: ejecución única.
- Un solo constructor productivo, `DestructivePermit::production`, `pub(super)`, llamado únicamente desde el consumo productivo de `cleanup::manager`, bajo el lock del registro y **después** de que el plan pasó a `Executing`.
- **Por qué no se puede construir en el ejecutable normal:** el constructor exige un `Grant`. Fuera de `cfg(test)` la única variante es `Grant::Category(ProductionCategory)`, y `ProductionCategory` es un enum sin variantes: no existe ningún valor con el que construirla, sin `unsafe` ni valores artificiales. `production::authorize` siempre devuelve error. El compilador no puede producir el permiso, y no hay flag, ajuste ni comando que cambie eso.
- **Cómo se prueba sin debilitar la frontera:** los tests usan `Grant::Fixture`, que solo existe con `cfg(test)` y exige además que la ubicación tenga regla productiva estricta y que el archivo esté dentro de la raíz del fixture. Todo lo demás (consumo, permiso productivo, executor, journal) es el mismo código. `DestructivePermit::for_fixture` sigue siendo `cfg(test)`.

### 4.2 Qué comprueba el permiso productivo

Antes del `begin` del registro:

- `binds(plan)`: id de plan, sesión, cantidad, orden y pertenencia de los ítems iguales a los del permiso. Si no → nada se ejecuta (`permitMismatch`).
- `start_expired(now)`: plazo de inicio (§4.4). Vencido → nada se ejecuta (`startExpired`). Es una detención temprana: la decisión sobre el plazo la toma la autorización de la primera operación (§4.4).

Antes de **cada** operación, en este orden (el executor auditado; la lógica de cancelación, revalidación y registro no se duplicó):

1. `admit(index, item)`: la posición es exactamente la siguiente admitida (orden y una sola vez), candidate id e identidad del plan iguales a las del permiso. Si no → omitido (`permitMismatch`).
2. `allows(path)`: dentro de la raíz del permiso (y de la del fixture en tests).
3. Apertura relativa por handle con `Access::DeleteWithHeader` (`DELETE | FILE_READ_ATTRIBUTES | FILE_READ_DATA | SYNCHRONIZE`, sin compartir), revalidación de identidad, nombre, ubicación y metadata del plan, y política de simulación.
4. `production_gate`: cabecera leída **por el mismo handle** que eliminará (nadie puede cambiarla mientras está abierto sin compartir), hechos de la raíz re-resueltos desde ese handle, regla estricta de miniaturas, `root_matches` (identidad, NTFS, local fija) y `grants` (el `Grant` vuelve a cubrir el ítem). Cualquier rechazo → omitido (`productionRejected`, con el bloqueo en el veredicto).
5. Eliminación solo por ese handle (`FileDispositionInfoEx` con `FORCE_IMAGE_SECTION_CHECK`), con la verificación previa a la marca existente. Sin recurso a rutas, sin cerrar procesos, sin cambiar permisos ni atributos.

Las mitigaciones de N-01 (verificación inmediatamente antes de marcar y después de marcar, con reversión) **no** hacen atómica la metadata: un handle abierto antes por otro proceso todavía puede cambiar atributos o fechas en la ventana residual (R-1).

### 4.3 Descartado

Flags de entorno, argumentos, features de Cargo o ajustes como frontera; permisos por categoría sin plan; cualquier dato del frontend distinto de `planId` y confirmación.

### 4.4 Vigencias (separadas)

| Vigencia                  | Valor               | Se comprueba                                                                                               | Qué no es                                                  |
| ------------------------- | ------------------- | ---------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Plan antes de confirmar   | 10 min (`PLAN_TTL`) | Al consumir.                                                                                               | No limita la ejecución.                                    |
| Plazo para iniciar        | 60 s (D-9)          | Hasta autorizar la primera operación; lo decide esa autorización. Vencido → nada se elimina, plan gastado. | No es un vencimiento por archivo: no corta operaciones.    |
| Límite total de ejecución | No implementado     | — (propuesto: antes de cada `intent`, nunca durante una operación iniciada).                               | No interrumpe una operación iniciada ni revierte lo hecho. |

**Plazo de inicio, implementado (`START_WINDOW` = 60 s).** Empieza a correr cuando se emite el permiso, inmediatamente después de la transición a `Executing`, y debe cumplirse **hasta que se autoriza la primera operación destructiva**. Se mide con un reloj monotónico (el mismo con el que se fija el plazo del permiso; controlado en tests).

**Decisión (F-03b).** El plazo lo decide `Cancellation::authorize_start`, el punto de linealización donde ya se decidía la cancelación: después de que el `intent` de la operación es durable y antes de marcar el archivo. En una sola sección sincronizada se evalúan la cancelación y, mientras no se autorizó ninguna operación, el plazo. Bajo ese mutex no hay I/O: solo el estado y una lectura del reloj. Si ambas condiciones impiden el inicio, **prevalece la cancelación**: una solicitud aceptada siempre termina la ejecución como `cancelled` (C-01). Si el plazo venció, el archivo no se marca ni se elimina, su `outcome` se registra como `skipped`/`startExpired` (la operación nunca empezó: no queda incertidumbre), los restantes se omiten con el mismo motivo y se escribe un `finish` coherente (`failed`). Si ese `outcome` no se puede escribir, la ejecución se detiene sin actuar sobre nada más: el `intent` queda sin respuesta en el registro y el historial no puede probar más que eso (nunca lo lee como eliminado ni como éxito). Antes, el plazo solo se miraba antes del `intent`: podía vencer mientras se persistía y la operación se autorizaba igual.

Además hay detenciones tempranas, que no son la decisión sino que evitan trabajo:

| Punto                                       | Si venció                                                                                           |
| ------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| En el hilo, antes de crear el registro      | No se crea registro.                                                                                |
| En el executor, antes de escribir `begin`   | Registro vacío (sin `begin`): el historial lo lee como corrupto (`empty`), nunca como éxito.        |
| Inmediatamente después de persistir `begin` | `finish` válido (`failed`), todos los archivos omitidos con `startExpired`; ningún archivo abierto. |
| Antes del `intent` de la primera operación  | `finish` válido; se conservan los `skip` ya registrados; el handle abierto se cierra sin actuar.    |
| **Al autorizar la primera operación**       | **Decisión:** `intent` + `outcome` `skipped`/`startExpired` + `finish` válido; nada marcado.        |

En todos los casos no se elimina nada, el resultado es `failed` con `startExpired` y el plan queda gastado. Una vez autorizada la primera operación, el plazo deja de aplicarse (tampoco a las autorizaciones de los archivos siguientes): nunca corta ni revierte operaciones autorizadas y los resultados parciales se conservan. No hay vencimiento por archivo. `journal_bound` ya cubre el `outcome` nuevo: mide cada `outcome` con el motivo más largo (`productionRejected`), y el `intent` + `outcome` de un archivo es el mismo par que el de una operación iniciada.

---

## 5. Journal persistente (implementado; integrado al consumo productivo, inalcanzable en el ejecutable normal)

### 5.1 Ubicación y apertura

- Base: `FOLDERID_LocalAppData` por `SHGetKnownFolderPath`. Carpeta de la app: `com.woden.cleaner` (el `identifier` de Tauri, ya protegido contra limpieza). Subcarpeta: `cleanup-journal`. Reconocimientos: `cleanup-journal\acknowledged`.
- **No se asume que AppData es segura.** Apertura (`platform::windows::journal_store`):
  1. La base y sus antecesores como las raíces del análisis: unidad local fija, sin reparse, sin compartir borrado, ruta final enlazada.
  2. Cada carpeta propia con `NtCreateFile` relativo al handle del padre y `FILE_OPEN_REPARSE_POINT`; después, desde su handle: directorio, sin reparse ni atributos prohibidos, ruta final exactamente un nivel debajo.
  3. Lectura: `FILE_OPEN` (si la carpeta no existe, no hay historial; nada se crea). Escritura: `FILE_OPEN_IF`.
  4. La carpeta queda sostenida sin compartir borrado durante toda la operación: no puede renombrarse ni reemplazarse.
- Registros: `plan-<32 hex>.jsonl`, creados relativos a la carpeta con `FILE_CREATE` (exclusivo: falla si existe algo con ese nombre, incluido un reparse point), `FILE_NON_DIRECTORY_FILE`, `FILE_WRITE_THROUGH`, compartiendo **solo lectura** (nadie puede escribir, renombrar ni borrar el registro mientras se escribe). Derechos: `GENERIC_WRITE | FILE_READ_ATTRIBUTES | SYNCHRONIZE`; `SYNCHRONIZE` va explícito porque `NtCreateFile` lo exige para E/S sincrónica antes de mapear los derechos genéricos (sin él devuelve `STATUS_INVALID_PARAMETER`) **[Demostrado]** por los tests del store. Tras crear, se exige un solo vínculo.
- Sin cambios de ACL: hereda los permisos de `LocalAppData`.

### 5.2 Escritura y durabilidad

- Cada registro: comprobación de margen libre (≥ 16 MiB) y de tamaño acumulado (≤ 4 MiB), `WriteFile` completo y `FlushFileBuffers` antes de continuar. La metadata queda en caché salvo flush o write-through ([File Caching](https://learn.microsoft.com/en-us/windows/win32/fileio/file-caching), [FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers)) **[Documentado]**: por eso ambos.
- Una escritura parcial, un error de flush, falta de margen o el tope de 4 MiB devuelven error: el executor se detiene antes de la siguiente operación (falla cerrada, comportamiento existente).
- El margen de 16 MiB **no es una reserva**: otro programa puede consumir el espacio después de comprobarlo. Por eso se comprueba antes de crear y antes de **cada** registro.
- No se usa el flush de volumen (requiere administrador **[Documentado]**).

### 5.3 Fallos

| Fallo                                          | Comportamiento                                                                        |
| ---------------------------------------------- | ------------------------------------------------------------------------------------- |
| Carpeta, antecesor o registro inválido/reparse | `create` falla: nada puede registrarse, nada se eliminará.                            |
| Registro existente con el mismo nombre         | `create` falla (exclusivo).                                                           |
| Disco lleno / margen insuficiente              | Error antes de escribir.                                                              |
| Escritura parcial o error de flush             | Error; el registro puede quedar con una última línea cortada → la lectura la rechaza. |
| Tope de 4 MiB                                  | Error antes de superarlo.                                                             |

### 5.4 Garantías reales de durabilidad

- **Garantizado por contrato de la API:** cuando `FlushFileBuffers` devuelve éxito, los datos y la metadata del archivo fueron enviados al dispositivo.
- **No garantizado:** que el hardware no mienta sobre su caché; que la entrada de directorio de un archivo recién creado sobreviva a un corte de energía exactamente en ese instante (depende del registro de metadatos de NTFS) **[Supuesto]**.
- **Consecuencia para la seguridad:** la eliminación espera el flush del `begin` y de cada `intent`. Si un corte pierde el registro, también se perdió la oportunidad de eliminar lo que ese registro no cubría. Lo único que puede quedar sin evidencia es una ejecución cuyo journal entero desaparezca: riesgo R-4.

### 5.5 Límites globales

| Límite                               | Valor            | Al superarlo                                                                                                                                           |
| ------------------------------------ | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Tamaño por registro                  | 4 MiB            | Escritura rechazada; lectura lo informa como corrupto sin leerlo entero.                                                                               |
| Entradas de directorio examinadas    | 1024             | Enumeración detenida; historial marcado incompleto.                                                                                                    |
| Registros considerados               | 512              | Historial marcado incompleto.                                                                                                                          |
| Bytes leídos en total                | 64 MiB           | Lectura detenida; historial marcado incompleto.                                                                                                        |
| Reconocimientos                      | 1024             | No se aceptan más; se informa.                                                                                                                         |
| Registros existentes para crear otro | < 512 y < 64 MiB | `create` rechazado: **almacenamiento agotado**. Se informa al usuario y toda futura operación destructiva queda bloqueada porque no puede registrarse. |

Sin borrado automático de registros en esta etapa (D-4 define la retención; su implementación será una operación destructiva propia, sobre datos de la app, diseñada aparte).

### 5.6 Bloqueo entre instancias

- `cleanup-journal\cleanup.lock`, abierto relativo a la carpeta con `FILE_OPEN_IF`, `FILE_READ_DATA` y **sin compartir**, sostenido junto con la cadena de carpetas durante toda la operación.
- Validado desde su handle: no reparse, no directorio, **un solo vínculo** y tamaño 0. Si no cumple, el bloqueo no se obtiene (falla cerrada).

| Manipulación                                     | Resultado                                                                             |
| ------------------------------------------------ | ------------------------------------------------------------------------------------- |
| Otra instancia (u otro proceso) lo tiene abierto | Apertura con violación de compartición → `lockHeld`.                                  |
| Reemplazo o renombre mientras está tomado        | Imposible: requiere `DELETE` y el handle no comparte; la carpeta no comparte borrado. |
| Hard link hacia otro archivo                     | Vínculos ≠ 1 → rechazado; nunca se retiene un archivo ajeno.                          |
| Junction o reparse con ese nombre                | Se abre el reparse mismo y se rechaza por atributo.                                   |
| Carpeta del journal reemplazada por junction     | Rechazada al abrir la cadena.                                                         |
| Proceso hostil que lo retiene indefinidamente    | Negación de servicio: no hay ejecución posible. Falla cerrada, aceptable.             |

### 5.7 Privacidad e integridad

- Contenido: ids de plan y candidatos, nombres de archivo (no rutas), identidad nativa en `intent` (D-3), categoría, tamaños, resultados, fechas.
- Un proceso del mismo usuario puede borrar o falsificar registros coherentes. El journal **nunca** decide una acción.

---

## 6. Recuperación al iniciar (implementada, solo lectura)

### 6.1 Detección de actividad

Para cada registro:

1. Se abre compartiendo **solo lectura** (niega escritura y borrado). Si se obtiene, ningún escritor lo tiene abierto y ninguno puede abrirlo mientras se lee (los escritores solo crean registros nuevos): el contenido leído es estable y la ejecución **no** está activa.
2. Si la apertura falla por compartición, la actividad es indeterminada. El bloqueo global no identifica qué registro pertenece a quién lo retiene; no se atribuye la ejecución a otra instancia sin evidencia.

### 6.2 Estados y precedencia

De mayor a menor; se informa el primero que aplica:

1. **Actividad indeterminada**: registro bloqueado o no disponible; no se inventa un resultado terminal. El contrato separa la disponibilidad del estado de ejecución: `readable` (leído completo e inspeccionado), `blocked` (retenido por otro), `unavailable` (no se pudo abrir o leer) y `notInspected` (abierto, pero no leído a propósito: varios nombres o tamaño excedido). Solo `readable` significa que el contenido se inspeccionó.
2. **Corrupta**: problema estructural o semántico (campos desconocidos, orden, duplicados, conteos, registros tras `finish`, tamaño excedido, ilegible, vínculos ≠ 1). Un registro **vacío** es corrupto con causa propia (`empty`): el historial dice que está vacío y que no es posible determinar el resultado. No afirma que no se eliminó nada: puede ser un registro existente cuyo contenido se perdió.
3. **Incierta**: algún `intent` sin `outcome` o algún resultado `deleteUncertain`, **aunque** exista un `finish` de cancelación o fallo.
4. **Interrumpida**: sin `finish` (o con la última línea cortada) y sin operaciones inciertas.
5. **Fallida**, **Cancelada**, **Completada**: `finish` coherente.

Además del estado, cada ejecución expone siempre su lista de operaciones inciertas (candidato, nombre, identidad y motivo), también cuando el estado es corrupta o terminal.

Reglas: un `intent` sin `outcome` nunca es éxito ni fallo; nada se reintenta; el journal no autoriza nada.

---

## 7. Historial, reconocimiento e IPC

### 7.1 Comandos

| Comando                   | Tipo                     | Entrada                  | Salida                                             | Estado                          |
| ------------------------- | ------------------------ | ------------------------ | -------------------------------------------------- | ------------------------------- |
| `get_cleanup_history`     | Lectura                  | `page` (número)          | Página de resúmenes, total, avisos, almacenamiento | Implementado                    |
| `acknowledge_cleanup_run` | Escritura no destructiva | `planId`                 | ok                                                 | Implementado                    |
| `execute_cleanup`         | **Destructivo**          | `planId`, `confirmation` | `ExecutionStatus`                                  | Implementado, **no registrado** |

- Páginas de 20; página fuera de rango → vacía.
- `acknowledge_cleanup_run` valida el formato `plan-<32 hex>`, que exista un registro con ese nombre, que necesite atención y que su contenido se haya **leído e inspeccionado** en un listado nuevo hecho al procesar la solicitud (nunca lo que se mostró antes). Un registro bloqueado, no disponible o no inspeccionado se rechaza (`runNotInspected`) sin crear marca, y su aviso sigue visible (PN-04). Crea un archivo vacío `acknowledged\plan-….ack` con `FILE_CREATE` (repetirlo es idempotente). **Nunca modifica el registro original.** No recibe rutas. Solo acepta si las marcas existentes se leyeron completas: con el límite alcanzado responde `acknowledgementsFull`, y con la carpeta ilegible, `journalUnavailable`.
- **Completitud de los reconocimientos.** Solo la ausencia de la carpeta `acknowledged` (`NotFound`) significa "ningún reconocimiento". Un acceso denegado, un reparse point, un conflicto de compartición o un error al listar dan `acknowledgements: "unavailable"`, nunca un conjunto vacío y completo. Las ejecuciones se muestran entonces como no revisadas (siguen contando como avisos) y no se aceptan reconocimientos nuevos.
- **Una sola apertura de `acknowledged`.** Antes se abría dos veces: un handle para listar y otro para validar cada marca, porque el listado toma prestado el primero. El segundo no aportaba identidad: el primero se sostiene sin compartir borrado, así que la carpeta no puede renombrarse ni reemplazarse mientras está abierta, y la misma ruta resuelve al mismo objeto. Ahora se juntan los nombres (acotados por los límites) y cada marca se valida relativa **al mismo handle que se listó**. Es la misma garantía, con un vínculo más directo entre lo listado y lo validado. Un test de sustitución tras listar sigue rechazando la marca reemplazada.
- El test de superficie IPC admite exactamente los comandos registrados; sigue prohibiendo `delete`, `remove`, `execute`, `purge`, `erase` y `path`. Otro test verifica que `execute_cleanup` no tiene `#[tauri::command]` y que `lib.rs` no lo menciona.

### 7.3 Frontend (implementado)

- `src/features/history`: `HistoryPage` (contenedor) con `useHistory` (solo conserva la respuesta a la última solicitud) y `RunEntry` (presentacional). Muestra estado con su explicación, fecha, conteos, tamaño estimado antes de actuar y tamaño registrado como eliminado por separado, espacio libre observado, problema del registro, operaciones inciertas (siempre visibles, también bajo un estado terminal), referencia del plan, paginación y el botón «Marcar como revisado» solo para ejecuciones que Rust declara reconocibles (`acknowledgeable`: necesitan atención y se inspeccionaron); para las demás explica por qué no se ofrece. El frontend no decide: Rust vuelve a verificarlo al recibir la solicitud.
- Avisos: almacenamiento agotado (no se podrá iniciar ninguna limpieza real), listado incompleto por límites y, aparte, el estado de los reconocimientos (`limitReached`: no se guardan más revisiones; `unavailable`: no se pudieron leer). `storage.recordable` significa solo "se puede crear un registro de ejecución nuevo", y vale exactamente `storage.problem == null`. El límite de reconocimientos ya no aparece como problema de almacenamiento: antes quedaba `problem` con `recordable = true` y el aviso nunca se mostraba.
- `HistoryNotice` en Inicio: discreto, solo si hay ejecuciones con atención sin reconocer o el almacenamiento no admite registros. Si el historial no se puede leer, **muestra un aviso visible de incertidumbre** (`unavailable`, con acceso a Historial): una falla de lectura nunca se oculta como si no hubiera nada que revisar.
- La simulación informa que no garantiza disponibilidad exclusiva ni predice todos los archivos en uso, y muestra el veredicto de la regla estricta (cumple / motivo de bloqueo), aclarando que la eliminación real no está habilitada.
- Textos en `src/shared/i18n/messages.es.ts`; IPC tipado en `src/shared/ipc/history.ts` y `commands.ts`.

### 7.2 `execute_cleanup` (implementado, no registrado)

`commands::cleanup::execute_cleanup(planId, confirmation)`: sin `#[tauri::command]` y fuera de `generate_handler!`. El frontend no puede invocarlo y no tiene botón de eliminación. No recibe rutas, tamaños, categorías, identidades ni permisos. Aun llamado directamente, el ejecutable normal responde `categoryNotEnabled` **sin consumir el plan**, porque ninguna categoría tiene `Grant`.

Consumo (`CleanupManager::execute` → `execute_granted`):

1. Longitudes de `planId` y confirmación.
2. Pre-validación sin cambios de estado, bajo el lock del registro y en el orden pedido: plan existente, `Ready` y no vencido → confirmación → sesión actual → `Grant` (categoría habilitada) → regla estricta (ubicación, profundidad, lista cerrada de nombres) → raíz con identidad registrada → una sola categoría y una sola raíz (D-6) → el registro del peor caso del plan entra en 4 MiB. Se suelta el lock: el orden de locks prohíbe tomar el de instancia sosteniendo el registro.
3. Capacidad del journal (sin crear ni leer registros) → `cleanup.lock` → **capacidad otra vez, bajo el lock** (autoritativa: otra instancia pudo llenar el journal entre la primera comprobación y el lock; mientras se sostiene el lock ninguna otra instancia crea registros) → `Gate`. Bloqueantes, sin locks propios tomados. Lo único que todavía puede cambiar antes de `create` es el espacio libre del volumen por otros programas: `create` y cada escritura lo vuelven a comprobar y fallan cerrado.
4. Bajo el lock del registro, **de nuevo** la validación completa (decisiva) y, en la misma sección, `Ready → Executing`, copia del plan y emisión del permiso. Consumo atómico y único: un segundo intento ve el plan en `Executing` (`planConsumed`) o el `Gate`/lock tomado.
5. Hilo de ejecución: plazo de inicio → creación exclusiva del registro → executor. Al publicar el resultado: plan `Executed` y retirado, luego se sueltan `Gate` y `cleanup.lock`. El registro y el permiso mueren con el hilo.

| Situación                                       | Respuesta                                                                                             | Plan                 |
| ----------------------------------------------- | ----------------------------------------------------------------------------------------------------- | -------------------- |
| Confirmación incorrecta                         | `confirmationMismatch`                                                                                | Intacto              |
| Plan vencido / sesión obsoleta                  | `planExpired` / `staleSession`                                                                        | Retirado, como antes |
| Categoría sin `Grant` / fuera de la regla       | `categoryNotEnabled` / `productionRuleNotMet`                                                         | Intacto              |
| Categorías o raíces mezcladas                   | `mixedCategories`                                                                                     | Intacto              |
| Raíz sin identidad registrada o distinta        | `rootUnverified`                                                                                      | Intacto              |
| Journal no disponible / agotado                 | `journalUnavailable` / `journalExhausted`                                                             | Intacto              |
| Otra instancia con `cleanup.lock`               | `otherInstanceRunning`                                                                                | Intacto              |
| Otra ejecución o análisis                       | `cleanupRunning` / `scanRunning`                                                                      | Intacto              |
| Confirmación repetida o concurrente             | Exactamente una consume; las demás `planConsumed` u ocupado.                                          | Gastado una vez      |
| No se puede crear el hilo                       | `failed`, `workerUnavailable`; sin registro, nada eliminado; recursos liberados al descartar el hilo. | Gastado              |
| No se puede crear el registro                   | `failed`, `journalUnavailable`; nada eliminado.                                                       | Gastado              |
| Plazo de inicio vencido                         | `failed`, `startExpired`; nada eliminado.                                                             | Gastado              |
| Fallo al escribir `begin`, `intent` u `outcome` | Se detiene antes de la siguiente eliminación; resultados parciales conservados.                       | Gastado              |
| Respuesta IPC perdida                           | `get_cleanup_execution`; tras reiniciar, el historial.                                                | —                    |

**Registro productivo.** Mismas reglas de lectura que PN-01..04, con dos extensiones que solo acepta `begin.mode = "production"`:

- `begin.mode = "production"`.
- `skip`: un archivo rechazado **antes** de que empiece su operación (sin `intent`), con `index`, candidato, nombre, categoría, `reason`, `blocked` y, solo cuando `reason` es `productionRejected`, `productionBlocked` con la causa específica de la regla estricta. Antes, esos rechazos solo quedaban como contador en `finish.skipped` y su causa se perdía al reiniciar.

Validación estricta: solo en modo productivo; en orden y una sola vez por candidato (como los `intent`); sin operación pendiente; solo motivos posibles antes de actuar (nunca `cancelled`, `deleteUncertain`, `deleteRefused`, `journalUnavailable`, `startExpired` ni `workerUnavailable`); `productionBlocked` presente si y solo si el motivo es `productionRejected`; `finish.skipped` no puede ser menor que los `skip`. Si un `skip` no puede escribirse, la ejecución se detiene antes del siguiente archivo (falla cerrada). Compatibilidad: los registros existentes no tienen `skip` y se leen igual; el esquema de `outcome` no cambió (el veredicto en memoria no se escribe ahí). El historial expone los rechazos de cada ejecución con su causa.

**Capacidad de registro.** Se distinguen tres límites:

- **Tamaño del registro (almacenamiento por ejecución):** antes de consumir se calcula la cota superior del registro de ese plan (`journal_bound`: `begin`, un `intent` y un `outcome` por ítem con sus valores reales y el motivo más largo, `finish` con contadores máximos). Si supera 4 MiB, se rechaza sin consumir. El peor plan autorizado (1000 ítems, ids de 64 bytes, nombres de 255 caracteres de 4 bytes) entra: lo verifica un test.
- **Espacio libre:** el margen de 16 MiB se comprueba antes de crear y antes de cada registro; no es una reserva. Si falta a mitad de camino, la ejecución se detiene antes de la siguiente eliminación (falla cerrada, resultados parciales registrados).
- **Presupuesto de lectura (64 MiB) y memoria:** limitan la lectura del historial, no la escritura. No son memoria residente estricta.

## 8. Validación previa a producción

### 8.1 La dependencia circular y el procedimiento de validación aislada (definido; no construido ni ejecutado)

Validar el camino productivo exige ejecutarlo; mantenerlo deshabilitado exige que el ejecutable normal no pueda ejecutarlo. Resolución:

- **El arnés es un test**, no un binario: un test `#[ignore]` dentro de `cargo test`, que solo existe en builds de test y nunca se distribuye.
- Recorre **el mismo código productivo** (pre-validación, consumo atómico, permiso productivo, executor, adaptador Windows, `JournalStore` real en `LocalAppData`) con una variante `#[cfg(test)]` de `Grant` (`Grant::Validation`, a agregar en ese paso), **nunca** una variante de `ProductionCategory`.
- Procedimiento previsto:
  1. Preparación dentro de la máquina virtual (o la cuenta dedicada): Woden abierto una vez para crear la carpeta de la app; un centinela con nombre y contenido aleatorios en la raíz del Explorador y fuera de ella; inventario (identidad y hash) de `thumbcache_idx.db` y de todos los archivos de la carpeta.
  2. `cargo test --release -- --ignored production_validation`. El test exige el centinela del paso 1 (si no está, no hace nada), analiza con el motor real, arma el plan con el planner real y llama a `execute` con `Grant::Validation`.
  3. Verificaciones: centinelas e índice idénticos; solo se eliminaron archivos del plan; el registro se lee completo en el historial; las pruebas de §8.4.
- **Diferencias con el ejecutable final**, que la validación no cubre: el `Grant` proviene de una variante de test y no de `ProductionCategory`; el comando no pasa por IPC ni por el frontend; el binario es de test (otro perfil de compilación, sin empaquetado ni WebView); la sesión de análisis la crea el test. El PR de habilitación debe limitarse a la variante, el registro del comando y una fila de la tabla para que esa diferencia siga siendo mínima.
- El ejecutable normal no contiene ese código (`cfg(test)`), ni flags, ni variables, ni comandos ocultos.

### 8.2 Entorno

Esta máquina es Windows 11 Home **[Observado]**: sin Windows Sandbox ni Hyper-V.

| Opción                                   | Uso                                                                                   |
| ---------------------------------------- | ------------------------------------------------------------------------------------- |
| A. Máquina virtual (hipervisor gratuito) | **Preferida (D-7)** para toda validación destructiva.                                 |
| B. Cuenta local estándar dedicada        | Alternativa. La crea el usuario como administrador; Woden y el agente nunca lo hacen. |
| C. Fixtures (tests nativos)              | Obligatoria en cada PR; no valida la carpeta real ni la regeneración.                 |

Nunca sobre el perfil del responsable.

### 8.3 Automatizado (opción C)

Implementado en esta etapa (`cleanup::production::tests`, `cleanup::tests`, `cleanup::journal::tests`, `platform::windows::journal_store::tests`, `commands::cleanup::tests`, `src/features/history/history.test.tsx`): política productiva inaccesible, cabeceras válidas/desconocidas/truncadas, nombres, `thumbcache_idx.db`, raíz/identidad/volumen, journal con reparse, creación exclusiva, bloqueo entre procesos, fallos de persistencia, límites, estados superpuestos, registros retenidos con actividad indeterminada, reconocimiento sin modificar el journal y solo de registros inspeccionados (bloqueado, no inspeccionado, cambio de disponibilidad entre consulta y solicitud, PN-04), superficie IPC. Con el executor productivo (`cleanup::production_tests` sobre el sistema de archivos y el journal en memoria, y `cleanup::tests::real` sobre el adaptador Windows y el store reales en directorios temporales): consumo con confirmación incorrecta, vencido, sesión obsoleta, concurrente y repetido; precedencia de errores; planes mixtos, sin `Grant` y fuera de la regla; raíz sin identidad o cambiada; fallo al crear el hilo; fallos del journal en capacidad, lock, creación y en `begin`/`intent`/`outcome`; lock tomado por otra instancia (también entre dos stores reales); identidad cambiada; cabecera desconocida o truncada; reparse; hard link (real); archivo en uso; centinelas fuera del plan; plazo vencido antes y durante la creación del registro, y plazo que no corta una ejecución iniciada; cancelación antes y después de iniciar una operación; resultados parciales e inciertos; ejecución interrumpida leída como incierta; exclusión con el análisis; peor plan dentro del tope del registro; rechazos persistidos con su causa y releídos tras reiniciar (dos causas distintas), validación estricta de `skip` y falla cerrada si no se puede escribir; plazo vencido tras `begin` y antes del primer `intent` con `finish` válido; F-03b con reloj controlado y sin esperas: plazo vencido mientras se persiste el primer `intent` (reproducción de la auditoría), alcanzado justo en la lectura de la autorización, cancelación y vencimiento simultáneos (prevalece la cancelación), `intent` seguido de `skipped`/`startExpired` con journal válido y sin incertidumbre, ejecución iniciada que continúa tras el vencimiento y fallo al persistir el `outcome` de una operación no iniciada; capacidad agotada por otra instancia entre la primera comprobación y el lock; registro vacío; reconocimientos con carpeta ausente, junction, archivo en su lugar y retenida sin compartir; límite de reconocimientos separado del almacenamiento. Pendiente: archivos mapeados y sustituciones concurrentes reales sobre el adaptador productivo, e interrupción real con `TerminateProcess` (§8.4, en la máquina virtual).

### 8.4 Específico de miniaturas (en la máquina virtual)

| Prueba                           | Procedimiento                                                                                                                                                 | Esperado                                                                  |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| Regeneración completa            | Cerrar sesión y volver a entrar (Explorer sin bases abiertas al inicio no está garantizado: se registra), ejecutar, navegar carpetas con imágenes sintéticas. | Bases recreadas con cabecera `CMMM` v32 y miniaturas visibles.            |
| Eliminación parcial del conjunto | Con Explorer activo, ejecutar: algunas bases se omiten por `inUse`.                                                                                           | Omitidas intactas; eliminadas recreadas; Explorer sin errores visibles.   |
| `thumbcache_idx.db` excluido     | Verificar que nunca entra en el plan productivo y que su identidad y hash no cambian tras ejecutar.                                                           | Intacto, aun cuando todas las demás se eliminen.                          |
| Índice desalineado               | Tras una eliminación parcial, reiniciar sesión y navegar.                                                                                                     | Explorer regenera sin miniaturas incorrectas. **[Supuesto]** a confirmar. |
| Espacio                          | Comparar bytes asignados informados con la variación de espacio libre.                                                                                        | Dentro de la tolerancia documentada.                                      |
| Interrupción                     | Terminar el proceso tras un `intent`; reiniciar.                                                                                                              | Historial: incierta; nada reintentado.                                    |

---

## 9. Modelo de concurrencia

- Dentro del proceso: `Gate` compartido y una ejecución a la vez. Orden de locks (implementado en el consumo productivo): `cleanup.lock` → `Gate` → registro de planes → locks del análisis. Ningún lock propio se sostiene durante la comprobación de capacidad ni la toma de `cleanup.lock`; la creación del registro ocurre en el hilo, sin el lock del registro.
- Entre procesos: `cleanup.lock` sin compartir durante la ejecución real; registros compartiendo solo lectura mientras se escriben.
- Con el resto del sistema: handle sin compartir por archivo, antecesores sin compartir borrado, ningún bloqueo global, ningún cierre de procesos.
- La recuperación nunca bloquea a un escritor: solo abre registros existentes y los escritores nunca reabren.

---

## 10. Riesgos residuales

| Id   | Riesgo                                                                                            | Estado                                                                   |
| ---- | ------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| R-1  | N-01: atributos, fechas (y quizá vínculos) cambiados por un handle previo tras la última lectura. | Demostrado; impacto bajo en miniaturas. **Sin aceptar** (D-1).           |
| R-2  | Archivo sensible con un nombre de la lista, cabecera válida y en la carpeta del Explorador.       | Mitigado, no eliminado: la cabecera no prueba legitimidad.               |
| R-3  | N-02 en builds o filesystems no probados.                                                         | Validar por build.                                                       |
| R-4  | Pérdida o manipulación del journal.                                                               | Mitigado; el journal no autoriza nada.                                   |
| R-5  | Regeneración y eliminación parcial del conjunto.                                                  | **[Supuesto]**; validar en §8.4.                                         |
| R-6  | Otros builds con otra versión de formato u otros nombres.                                         | Bloqueados (falla cerrada) hasta nueva evidencia.                        |
| R-7  | Invariantes de cabecera observados en un solo equipo.                                             | Falla cerrada si difieren; ampliar solo con evidencia.                   |
| R-8  | Negación de servicio por retención de `cleanup.lock` o agotamiento del almacenamiento.            | Aceptable (falla cerrada); se informa.                                   |
| R-9  | Un reconocimiento válido no queda ligado al contenido inspeccionado (ver abajo).                  | Abierto para modificación externa; propuesta documentada.                |
| R-10 | Interrupción del proceso entre el marcado de eliminación y su verificación (ver abajo).           | **Bloqueante de habilitación.** Sin resolver ni validar en forma nativa. |

---

## 11. Criterios GO / NO-GO

**GO** para habilitar la caché de miniaturas solo si **todos** se cumplen:

1. D-1 aprobada explícitamente por el responsable, por escrito en el PR de habilitación.
2. Los siete checks en verde.
3. §8.3 completo (incluidos los pendientes del executor) en CI.
4. §8.1 y §8.4 ejecutados en la máquina virtual (o la cuenta dedicada), con resultados registrados.
5. Cero archivos modificados fuera del plan en todas las pruebas.
6. Auditoría independiente sin hallazgos abiertos.
7. El PR de habilitación solo agrega la variante, registra `execute_cleanup` y cambia una fila.
8. Checklist de [criterios de aceptación](SECURITY.md#criterios-de-aceptación-para-funcionalidades-destructivas) completa y documentos actualizados.
9. R-10 resuelto y validado en forma nativa (interrupción real durante la ventana de marcado), con la decisión sobre el perfil de compilación tomada y documentada.

**NO-GO** inmediato: un centinela modificado; un resultado incierto informado como éxito o fallo; cualquier camino que construya un permiso fuera del consumo atómico; un comando destructivo con más entrada que `planId` y confirmación; necesidad de elevación, ACL, cierre de procesos o servicios; validación sobre datos reales del responsable.

---

## 12. Implementación incremental

| Paso | Alcance                                                                                                    | Estado                                          |
| ---- | ---------------------------------------------------------------------------------------------------------- | ----------------------------------------------- |
| 1    | `CategoryMode`, `ProductionCategory` sin variantes, tabla cerrada, autorizaciones separadas.               | Implementado                                    |
| 2    | Regla estricta de miniaturas y cabecera, como veredicto informativo en la simulación.                      | Implementado                                    |
| 3    | Journal en la carpeta de la app, bloqueo entre instancias, límites.                                        | Implementado (sin uso productivo)               |
| 4    | Recuperación al iniciar, historial, reconocimiento, aviso en Inicio.                                       | Implementado                                    |
| 5    | Forma productiva de `DestructivePermit`, vigencias, D-6, `execute_cleanup` implementado **sin registrar**. | Implementado; auditoría independiente pendiente |
| 6    | Arnés §8.1 y validación §8.4 en máquina virtual; auditoría.                                                | Pendiente                                       |
| 7    | PR mínimo de habilitación, solo con D-1 y GO.                                                              | Pendiente                                       |

### Límites de las garantías PN

El presupuesto de 64 MiB limita bytes leídos, no memoria residente estricta ni espacio en disco. La retención D-4 sigue pendiente y no se implementa en esta etapa. La validación estructural por handle de PN-02 verifica el objeto, pero no autentica su contenido frente a un proceso malicioso del mismo usuario.

**PN-04 y evidencia posterior a un reconocimiento válido (R-9).** Impedir reconocer registros no inspeccionados resuelve el caso auditado: lo que el usuario reconoce es siempre un contenido leído completo mientras ningún escritor lo tenía abierto. Para los registros que escribe la app, ese contenido ya es definitivo: los escritores solo crean registros nuevos con `FILE_CREATE` y nunca reabren uno existente, así que la app no puede agregar evidencia después. Queda abierto un caso: un proceso **externo** del mismo usuario (o una restauración de copias) que modifica el registro después del reconocimiento. La marca vacía, ligada solo al id del plan, seguiría ocultando el aviso. La corrección mínima propuesta, no implementada en esta etapa porque cambia el formato del reconocimiento, es ligar la marca al contenido inspeccionado: guardar en ella el tamaño y un hash del registro leído, y considerarla vigente solo si coinciden con la lectura actual. Aun así no autenticaría el contenido frente a un proceso malicioso del mismo usuario, que también puede reescribir la marca.

### R-10: aborto durante el marcado de eliminación (bloqueante de habilitación)

**El hallazgo.** El adaptador marca el handle para eliminación (`FileDispositionInfoEx` con `DELETE | FORCE_IMAGE_SECTION_CHECK`, semántica clásica), vuelve a leer el archivo por ese handle y, si algo cambió, retira la marca (`DO_NOT_DELETE`). Con semántica clásica, el archivo se elimina **al cerrarse el último handle**. Ningún guard retira la marca si el proceso se interrumpe entre el marcado y la verificación. El perfil `release` tiene `panic = "abort"` **[Observado en `Cargo.toml`]**: no se modifica en esta etapa.

| Escenario                                                                     | Qué ocurre con el archivo marcado                                                                                                                                                                                                                       | Qué queda en el journal                                                             |
| ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| **Pánico recuperable** (`panic = unwind`, builds de desarrollo y test)        | El desenrollado ejecuta `Drop` del objetivo, que **cierra el handle sin retirar la marca**: el archivo se elimina sin que la verificación posterior haya terminado. `catch_unwind` del hilo convierte la ejecución en `Panicked`, pero no deshace nada. | `intent` durable sin `outcome` → **incierta**.                                      |
| **Pánico con abort** (`panic = "abort"`, perfil `release`)                    | No hay desenrollado ni `Drop`. El proceso termina y el sistema cierra sus handles: el archivo marcado se elimina. `catch_unwind` no interviene.                                                                                                         | `intent` sin `outcome` → **incierta**.                                              |
| **Terminación inesperada** (`TerminateProcess`, fallo nativo, cierre forzado) | Igual que el abort: el sistema cierra los handles al destruir el proceso y la eliminación pendiente se completa.                                                                                                                                        | `intent` sin `outcome` → **incierta** (si el `intent` era durable).                 |
| **Cierre automático de handles por el sistema**                               | Es el mecanismo de los dos casos anteriores: el kernel cierra todo handle al terminar el proceso y aplica la disposición vigente. No hay código de la app que se ejecute en ese momento.                                                                | —                                                                                   |
| **Verificación posterior al marcado**                                         | Solo corre si el proceso continúa con normalidad. Reduce la ventana de N-01, pero **no** protege contra ninguno de los casos anteriores.                                                                                                                | `outcome` con el resultado real, o `deleteUncertain` si la marca no pudo retirarse. |
| **Resultado incierto registrado**                                             | El `intent` se escribe y sincroniza **antes** de marcar. Por eso cualquier interrupción en la ventana deja evidencia de una operación con resultado desconocido, que el historial muestra como incierta y nunca reintenta.                              | Es la mitigación actual: hace visible el caso, no lo evita.                         |
| Corte de energía                                                              | La disposición es estado en memoria del objeto de archivo; sin cierre ordenado, no hay garantía documentada de que la eliminación se complete o no **[Supuesto]**.                                                                                      | `intent` sin `outcome` → **incierta**.                                              |

**Lo que no resuelve el problema.** `panic = unwind` no lo resuelve: el `Drop` actual cierra el handle y completa la eliminación, y un guard que retire la marca en `Drop` tampoco cubre el abort, la terminación externa ni el corte de energía. Ningún `Drop` corre cuando el proceso muere.

**Antes de habilitar producción** (no se hace en esta etapa):

1. Elegir el diseño: por ejemplo, minimizar y hacer infalible el código entre marcado y verificación, evaluar alternativas de disposición y decidir el perfil de compilación con su justificación.
2. Validarlo en forma nativa en la máquina virtual (§8.4, "Interrupción"), con terminación real del proceso dentro de la ventana de marcado.
3. Confirmar que el historial informa esas operaciones como inciertas.
