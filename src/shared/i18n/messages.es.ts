/**
 * Spanish UI copy. All user-facing text lives here so components stay free of
 * hard-coded strings and a future locale only needs a sibling file with the
 * same shape (`Messages`).
 */
export const es = {
  app: {
    name: "Woden",
    product: "Cleaner",
    skipToContent: "Saltar al contenido",
    navigationLabel: "Secciones",
    version: (version: string) => `v${version}`,
    versionLabel: (version: string) => `Versión ${version}`,
  },
  common: {
    noValue: "—",
    noValueLabel: "Sin datos",
  },
  /** Reading the machine (OS, CPU, memory, volumes): shared by Inicio and Almacenamiento. */
  overview: {
    loading: "Leyendo información del sistema…",
    loadingDrives: "Leyendo unidades…",
    refresh: "Actualizar",
    refreshing: "Actualizando…",
    refreshLabel: "Actualizar información del sistema",
    lastUpdated: (time: string) => `Actualizado a las ${time}`,
    retry: "Reintentar",
    sections: {
      os: "Windows",
      cpu: "Procesador",
      memory: "Memoria",
      device: "Equipo",
      storage: "Unidades",
    },
    notice: {
      errorTitle: "No se pudo leer la información del sistema",
      errorDescription: "No se modificó nada en el equipo. Podés volver a intentarlo.",
      staleTitle: "No se pudo actualizar",
      staleDescription: (time: string) => `Se muestran los datos leídos a las ${time}.`,
      partialTitle: "Información parcial",
      partialDescription: (sections: string) => `No se pudo leer: ${sections}.`,
    },
  },
  /**
   * The three reasons a panel can have nothing to show. They must never be
   * mixed: "not implemented" is about the product, "not analyzed" is about the
   * user's data, "no results" means an analysis ran and found nothing.
   */
  states: {
    notImplemented: { label: "Próximamente" },
    notAnalyzed: { label: "Sin analizar" },
    noResults: { label: "Sin resultados" },
  },
  sections: {
    home: {
      label: "Inicio",
      description: "Estado del equipo y punto de partida para analizar.",
    },
    cleanup: {
      label: "Limpieza",
      description: "Revisá lo encontrado, armá un plan y confirmalo antes de limpiar.",
      emptyTitle: "Todavía no hay resultados para revisar",
      emptyDescription:
        "Iniciá un análisis desde Inicio. Lo que encuentre aparece acá, agrupado por categoría, para que lo revises. Analizar nunca modifica archivos.",
      capabilities: [
        "Revisión de cada elemento antes de incluirlo",
        "Plan con vista previa del espacio estimado",
        "Resultado real: eliminado, omitido y fallido",
      ],
    },
    applications: {
      label: "Aplicaciones",
      description: "Programas instalados e instalaciones incompletas.",
      emptyTitle: "Aplicaciones instaladas",
      emptyDescription:
        "Acá vas a ver los programas instalados y los restos de instalaciones incompletas, sin desinstalar nada automáticamente.",
      capabilities: [
        "Lista de programas con su tamaño en disco",
        "Detección de instalaciones incompletas",
        "Restos verificados antes de ofrecer su limpieza",
      ],
    },
    storage: {
      label: "Almacenamiento",
      description: "Qué ocupa espacio en cada unidad.",
      emptyTitle: "Análisis de carpetas y archivos",
      emptyDescription:
        "Hoy podés ver el uso de cada unidad. Las carpetas que más ocupan, los archivos pesados y los duplicados llegan con el motor de análisis, siempre de solo lectura.",
      capabilities: [
        "Uso por carpeta de cada unidad",
        "Los archivos más grandes, ordenados",
        "Archivos duplicados",
        "Sin modificar nada durante el análisis",
      ],
    },
    developer: {
      label: "Desarrollo",
      description: "Cachés y artefactos regenerables de tus herramientas.",
      emptyTitle: "Limpieza para desarrolladores",
      emptyDescription:
        "Detectará artefactos como node_modules o carpetas target. Docker y WSL tendrán protección propia.",
      capabilities: [
        "Artefactos regenerables por herramienta",
        "Volúmenes de Docker protegidos por defecto",
        "Discos virtuales de WSL nunca eliminados",
      ],
    },
    history: {
      label: "Historial",
      description: "Registro de limpiezas y sus resultados reales.",
      emptyTitle: "Historial de limpiezas",
      emptyDescription:
        "Registrará cada limpieza con lo eliminado, lo omitido y el espacio realmente recuperado.",
      capabilities: [
        "Espacio estimado frente a espacio recuperado",
        "Motivo de cada elemento omitido",
        "Registro guardado solo en este equipo",
      ],
    },
    settings: {
      label: "Configuración",
      description: "Preferencias de la aplicación.",
      emptyTitle: "Preferencias de la aplicación",
      emptyDescription:
        "Se guardarán solo en este equipo. Woden Cleaner no usa cuentas ni telemetría.",
      capabilities: [
        "Conservación del historial",
        "Elementos excluidos del análisis",
        "Apariencia y accesibilidad",
      ],
    },
  },
  storagePage: {
    summaryLabel: "Resumen de almacenamiento",
    total: "Capacidad total",
    used: "Usado",
    free: "Libre",
    volumes: (count: number) => (count === 1 ? "1 unidad local" : `${count} unidades locales`),
    excluded: (count: number) =>
      count === 1
        ? "1 unidad sin capacidad legible, no incluida en los totales"
        : `${count} unidades sin capacidad legible, no incluidas en los totales`,
    note: "Cada unidad es un volumen de Windows: dos letras pueden estar en el mismo disco físico. Los valores son los accesibles para tu usuario.",
    drivesTitle: "Unidades",
  },
  /** Read-only scan engine: categories, progress, results and candidates. */
  scan: {
    categoriesLabel: "Categorías a analizar",
    categories: {
      "user-temp": {
        label: "Temporales del usuario",
        description: "Archivos temporales de tu cuenta con más de 7 días.",
      },
      "windows-temp": {
        label: "Temporales de Windows",
        description: "Carpeta temporal del sistema, solo lo accesible sin administrador.",
      },
      "thumbnail-cache": {
        label: "Caché de miniaturas",
        description: "Bases de miniaturas del Explorador que Windows regenera.",
      },
      "error-reports": {
        label: "Informes de errores",
        description: "Informes de Windows archivados o en cola, con más de 7 o 14 días.",
      },
    },
    progress: {
      label: "Progreso del análisis",
      indeterminate: "Analizando: el total se conoce al terminar",
      current: "Categoría actual",
      files: "Archivos examinados",
      candidates: "Candidatos",
      reclaimable: "Potencialmente recuperable (elegibles)",
      duration: "Duración",
    },
    outcome: {
      completed: "Análisis completo",
      partial: "Análisis finalizado con omisiones",
      cancelled: "Análisis cancelado: los resultados son parciales",
      failed: "El análisis no pudo completarse",
      failedDescription: "No se modificó nada en el equipo. Podés volver a intentarlo.",
      nothingFound: "No se encontraron archivos para revisar en las categorías elegidas.",
    },
    incomplete: {
      title: "Resultados incompletos",
      cancelled: "Se canceló antes de terminar.",
      entryLimit: (max: string) => `Se alcanzó el límite de ${max} elementos examinados.`,
      candidateLimit: (max: string) => `Se alcanzó el límite de ${max} candidatos en memoria.`,
      depthLimit: "Algunas carpetas eran demasiado profundas y no se examinaron.",
      inaccessibleLocations: "Algunas ubicaciones no se pudieron abrir con permisos de usuario.",
      skippedItems:
        "Algunos archivos no se pudieron verificar (en uso, sin acceso, con datos dudosos o cambiaron): figuran como no verificables o se omitieron, y no suman espacio.",
    },
    categoryStatus: {
      pending: "Pendiente",
      running: "Analizando",
      completed: "Completa",
      partial: "Parcial",
      unavailable: "No disponible",
      cancelled: "Cancelada",
      skipped: "No analizada",
    },
    rootLocation: {
      userTemp: "Temporales de tu cuenta",
      windowsTemp: "Temporales de Windows",
      explorerCache: "Caché del Explorador",
      userReportArchive: "Informes archivados de tu cuenta",
      userReportQueue: "Informes en cola de tu cuenta",
      systemReportArchive: "Informes archivados del sistema",
      systemReportQueue: "Informes en cola del sistema",
    },
    rootStatus: {
      pending: "No analizada",
      scanned: "Analizada",
      partial: "Analizada en parte",
      missing: "No existe",
      inaccessible: "Sin acceso con permisos de usuario",
      unverifiable: "No se pudo verificar como segura",
      protected: "Ubicación protegida",
      cancelled: "Cancelada",
    },
    skipped: {
      title: "Omitidos",
      recent: "Recientes",
      notAllowlisted: "Fuera de la categoría",
      reparsePoint: "Enlaces o puntos de montaje",
      cloudOrOffline: "En la nube o sin conexión",
      protected: "Solo lectura, de sistema o en carpeta protegida",
      invalidName: "Nombre no válido",
      uncertainMetadata: "Tamaño dudoso",
      vanished: "Desaparecieron",
      changedDuringScan: "Cambiaron durante el análisis",
      duplicate: "Duplicados (mismo archivo)",
      unsupported: "No soportados",
    },
    stats: {
      candidates: (count: number) => (count === 1 ? "1 candidato" : `${count} candidatos`),
      examined: (count: number) =>
        count === 1 ? "1 archivo examinado" : `${count} archivos examinados`,
      reclaimable: (bytes: string) => `${bytes} potencialmente recuperables (elegibles)`,
      review: (bytes: string) => `${bytes} más en archivos que requieren revisión`,
      excluded: (count: number, bytes: string) =>
        count === 1
          ? `1 archivo protegido o no verificable (${bytes}) que no suma espacio`
          : `${count} archivos protegidos o no verificables (${bytes}) que no suman espacio`,
    },
    reason: {
      staleTemporaryFile: "Temporal del usuario",
      staleSystemTemporaryFile: "Temporal del sistema",
      thumbnailCacheFile: "Caché de miniaturas",
      archivedErrorReport: "Informe de error archivado",
      queuedErrorReport: "Informe de error en cola",
    },
    age: (days: number) =>
      days === 1 ? "sin cambios hace 1 día" : `sin cambios hace ${days} días`,
    ageUnknown: "antigüedad desconocida",
    risk: {
      low: "Riesgo bajo",
      medium: "Riesgo medio",
      high: "Riesgo alto",
    },
    eligibility: {
      eligible: "Elegible",
      needsReview: "Requiere revisión",
      protected: "Protegido",
      notVerifiable: "No verificable",
    },
    eligibilityReason: {
      virtualDisk: "Disco virtual: puede contener un sistema o los datos de una máquina virtual.",
      database: "Base de datos que esta categoría no reconoce.",
      credential: "Puede contener credenciales, certificados o claves privadas.",
      sensitiveConfig: "Archivo de configuración sensible.",
      executable: "Programa, biblioteca o script: una aplicación puede necesitarlo.",
      nativeModule: "Módulo nativo (por ejemplo de Node.js) que carga una aplicación.",
      installer:
        "Instalador o recurso de instalación: puede hacer falta para reparar o desinstalar.",
      unrecognizedType: "Tipo de archivo no reconocido como temporal: revisalo antes de decidir.",
      hardLinked: "Tiene otros vínculos físicos: eliminar este nombre no libera espacio.",
      inaccessible: "No se pudo abrir para verificarlo (en uso o sin acceso).",
      uncertainTimestamps: "Sus fechas no son confiables: no se puede saber su antigüedad.",
      unknownAllocation: "No se pudo determinar cuánto ocupa en disco.",
      unreadableMetadata: "No se pudieron leer sus metadatos.",
    },
    candidate: {
      logical: "Tamaño",
      allocated: "En disco",
      reclaimable: "Recuperable",
      modified: "Modificado",
      unknown: "Desconocido",
      excluded: "No suma",
    },
    list: {
      title: (category: string) => `Archivos encontrados: ${category}`,
      loading: "Cargando resultados…",
      error: "No se pudieron cargar los resultados.",
      retry: "Reintentar",
      empty: "Esta categoría no tiene archivos para revisar.",
      noMatches: "Ningún archivo coincide con la búsqueda o el filtro.",
      clearFilters: "Quitar búsqueda y filtro",
      range: (from: number, to: number, total: number) => `${from}–${to} de ${total}`,
      previous: "Anterior",
      next: "Siguiente",
      pagination: "Paginación de resultados",
      paginationTop: "Paginación de resultados (arriba)",
      paginationBottom: "Paginación de resultados (abajo)",
      controls: "Buscar, filtrar y ordenar resultados",
      search: "Buscar por nombre o ruta",
      searchPlaceholder: "Buscar por nombre o ruta…",
      filter: "Filtrar por elegibilidad",
      filterAll: "Todos",
      filterOption: (label: string, count: string) => `${label} (${count})`,
      sort: "Ordenar",
      sortOptions: {
        "size-desc": "Más grandes primero",
        "size-asc": "Más chicos primero",
        "age-desc": "Más antiguos primero",
        "age-asc": "Más recientes primero",
        "risk-desc": "Mayor riesgo primero",
        "risk-asc": "Menor riesgo primero",
      },
    },
    errors: {
      start: "No se pudo iniciar el análisis.",
      cancel: "No se pudo cancelar el análisis.",
      status: "No se pudo leer el estado del análisis.",
    },
    disclaimer:
      "La clasificación usa nombre, ubicación, atributos y metadatos; no lee el contenido, así que un archivo sensible renombrado podría parecer temporal. «Elegible» no autoriza a eliminarlo: la limpieza aplica reglas propias, más estrictas, y vuelve a verificar cada elemento antes de actuar.",
  },
  cleanupPage: {
    resultsTitle: "Resultados del último análisis",
    categoriesLabel: "Categorías analizadas",
    cleanAction: "Eliminar archivos",
    cleanUnavailable:
      "La eliminación real está deshabilitada en esta versión: podés seleccionar archivos, preparar un plan y simularlo. Nada se elimina.",
    startedAt: (time: string) => `Análisis de las ${time}`,
    selection: {
      title: "Selección para limpiar",
      select: (name: string) => `Seleccionar ${name}`,
      blocked: (reason: string) => `No se puede incluir: ${reason}`,
      count: (count: number) =>
        count === 1 ? "1 archivo seleccionado" : `${count} archivos seleccionados`,
      estimate: (bytes: string) => `${bytes} estimados en disco`,
      partial: "algunos tamaños son desconocidos",
      none: "Ningún archivo seleccionado. Nada está preseleccionado: marcá los archivos que quieras incluir, en cualquier categoría.",
      hint: "Solo se pueden marcar los archivos que el motor autoriza; el resto indica por qué no.",
      full: (max: string) => `Llegaste al máximo de ${max} archivos por plan.`,
      prepare: "Preparar plan",
      clear: "Quitar selección",
    },
    rule: {
      userTempFile: "Temporal del usuario (.tmp de 14 días o más)",
      thumbnailCache: "Caché de miniaturas de Explorer",
      archivedErrorReport: "Informe de error archivado",
    },
    blocked: {
      needsReview: "requiere revisión",
      protected: "está protegido",
      notVerifiable: "no se pudo verificar",
      categoryDeferred: "esta categoría todavía no se limpia",
      queuedReport: "el informe sigue en cola y podría no haberse enviado",
      sharedLocation: "está en una ubicación compartida por todas las cuentas",
      typeNotAuthorized: "su tipo no está autorizado por las reglas de limpieza",
      outsideRuleScope: "está fuera de la ubicación que la regla permite",
      tooRecent: "es demasiado reciente para las reglas de limpieza",
      tooLarge: "supera el tamaño máximo que la regla permite",
      hardLinked: "tiene otros vínculos físicos",
      attributesNotAllowed: "tiene atributos que impiden eliminarlo",
      unknownMetadata: "no se pudieron confirmar su tamaño, atributos o antigüedad",
      unknownCandidate: "ya no forma parte del análisis",
    },
    plan: {
      title: "Plan de limpieza",
      reference: (id: string) => `Referencia del plan: ${id}`,
      expires: (time: string) => `Válido hasta las ${time}`,
      expired:
        "El plan venció sin confirmarse. Prepará uno nuevo para revisar el estado actual de los archivos.",
      outdated:
        "La selección cambió después de preparar este plan. Los planes no se modifican: prepará uno nuevo.",
      files: (count: number) => (count === 1 ? "1 archivo" : `${count} archivos`),
      recoverable: (bytes: string) => `${bytes} potencialmente recuperables (estimación)`,
      categoriesTitle: "Por categoría",
      categoryLine: (label: string, files: string, bytes: string) =>
        `${label}: ${files} · ${bytes}`,
      itemsTitle: "Archivos incluidos",
      rejectedTitle: "Archivos excluidos",
      unknownName: "Elemento desconocido",
      duplicates: (count: number) =>
        count === 1
          ? "1 selección repetida se contó una sola vez."
          : `${count} selecciones repetidas se contaron una sola vez.`,
      warning:
        "Eliminar estos archivos será irreversible: no pasan por la Papelera de reciclaje. Antes de actuar se vuelve a verificar cada archivo y se omite cualquiera que haya cambiado.",
      disabled:
        "La eliminación real todavía está deshabilitada: este plan solo puede simularse. La simulación verifica cada archivo y no elimina nada.",
      simulate: "Simular limpieza",
      discard: "Descartar plan",
      renew: "Preparar plan nuevo",
      deleteAction: "Eliminar archivos",
    },
    run: {
      title: "Simulación de limpieza",
      running: "Verificando archivos…",
      cancelling: "Cancelando…",
      progress: "Progreso de la simulación",
      progressText: (done: string, total: string) => `${done} de ${total} archivos verificados`,
      cancel: "Cancelar simulación",
      state: {
        running: "En curso",
        cancelling: "Cancelando",
        completed: "Simulación completada",
        cancelled: "Simulación cancelada",
        failed: "La simulación falló",
      },
      nothingDeleted: "Es una simulación: no se eliminó ningún archivo.",
      limits:
        "La simulación verifica cada archivo en este momento: no garantiza que sigan disponibles ni detecta todos los que otro programa pueda estar usando cuando se limpie.",
      production: {
        title: "Regla estricta de producción",
        satisfied: (count: number) =>
          count === 1
            ? "1 archivo cumple la regla estricta, pero la eliminación real no está habilitada."
            : `${count} archivos cumplen la regla estricta, pero la eliminación real no está habilitada.`,
        blockedLine: (name: string, reason: string) => `${name}: ${reason}`,
        block: {
          categoryNotEnabled: "la eliminación real no está habilitada para esta categoría",
          outsideRuleScope: "está fuera de la carpeta exacta que la regla permite",
          nameNotAuthorized: "su nombre no está en la lista cerrada de la regla",
          identityChanged: "ya no es el mismo archivo",
          hardLinked: "tiene otros vínculos físicos",
          attributesNotAllowed: "tiene atributos que la regla no admite",
          unknownMetadata: "no se pudieron confirmar su tamaño, atributos o antigüedad",
          tooRecent: "tiene menos de 7 días",
          tooLarge: "supera el tamaño máximo de la regla",
          rootUnverified: "no se pudo verificar la carpeta",
          rootIdentityMismatch: "la carpeta no es la misma que se verificó al preparar el plan",
          unsupportedVolume: "no está en un disco local NTFS",
          headerUnreadable: "no se pudo leer su encabezado",
          headerTruncated: "su encabezado está incompleto",
          formatNotRecognized: "su formato no es el de una caché de miniaturas conocida",
        },
      },
      wouldDelete: (count: number) =>
        count === 1 ? "1 archivo se eliminaría" : `${count} archivos se eliminarían`,
      skipped: (count: number) =>
        count === 1 ? "1 archivo se omitiría" : `${count} archivos se omitirían`,
      failed: (count: number) => (count === 1 ? "1 falló" : `${count} fallaron`),
      estimate: (bytes: string) =>
        `${bytes} ocupan hoy en disco los archivos que se eliminarían: es una estimación, no espacio medido.`,
      failedWithoutReport: "La simulación terminó inesperadamente y no produjo resultados.",
      skippedTitle: "Archivos que se omitirían",
      back: "Volver a la selección",
      reason: {
        cancelled: "La simulación se canceló antes de verificarlo.",
        vanished: "Ya no existe.",
        inUse: "Está en uso por otro programa.",
        accessDenied: "No hay permiso para acceder.",
        reparsePoint: "Es un vínculo o punto de reanálisis.",
        changedSincePlan: "Cambió desde que se preparó el plan.",
        identityChanged: "Ya no es el mismo archivo.",
        pathChanged: "Su ubicación cambió.",
        rootChanged: "La carpeta autorizada cambió o no pudo verificarse.",
        hardLinked: "Tiene otros vínculos físicos.",
        attributesNotAllowed: "Tiene atributos que impiden eliminarlo.",
        policyRejected: "Las reglas de limpieza ya no lo autorizan.",
        notLocal: "No está en un disco local.",
        unverifiable: "No pudo verificarse.",
        outsideFixture: "Fuera del entorno de prueba autorizado.",
        journalUnavailable: "No se pudo escribir el registro de la operación.",
        permitMismatch: "No forma parte de la autorización de esta ejecución.",
        productionRejected: "La regla estricta de eliminación no lo autoriza.",
        startExpired: "Venció el plazo para iniciar la operación.",
        workerUnavailable: "No se pudo iniciar la operación.",
        deleteRefused: "El sistema rechazó la eliminación.",
        deleteUncertain:
          "Cambió mientras estaba marcado y la marca no pudo retirarse: puede haberse eliminado.",
      },
    },
    errors: {
      create: "No se pudo preparar el plan.",
      discard: "No se pudo descartar el plan.",
      simulate: "No se pudo iniciar la simulación.",
      cancel: "No se pudo cancelar la simulación.",
      status: "No se pudo leer el estado de la simulación.",
      codes: {
        staleSession: "El análisis cambió: volvé a seleccionar los archivos.",
        scanInProgress: "Esperá a que termine el análisis.",
        scanRunning: "Hay un análisis en curso: esperá a que termine.",
        cleanupRunning: "Ya hay una simulación en curso.",
        nothingAuthorized: "Ninguno de los archivos seleccionados puede incluirse en un plan.",
        planExpired: "El plan venció: prepará uno nuevo.",
        planConsumed: "El plan ya fue utilizado: prepará uno nuevo.",
        planInvalidated: "El plan fue descartado.",
        planSuperseded: "El plan fue reemplazado por uno más reciente.",
        confirmationMismatch: "La confirmación no corresponde a este plan.",
      } as Record<string, string>,
    },
  },
  historyPage: {
    listLabel: "Limpiezas registradas",
    loading: "Leyendo el historial…",
    error: "No se pudo leer el historial.",
    retry: "Reintentar",
    refresh: "Actualizar",
    readOnly:
      "El historial solo lee los registros guardados en este equipo: nunca reintenta, repara ni elimina nada.",
    emptyTitle: "Todavía no hay limpiezas registradas",
    emptyDescription:
      "Las simulaciones no se registran. Cuando la eliminación real esté habilitada, cada limpieza quedará anotada acá con su resultado real.",
    incomplete: "Se alcanzó un límite de lectura: puede haber registros que no se muestran.",
    storage: {
      title: "No se pueden registrar nuevas limpiezas",
      description:
        "Hasta resolverlo no se iniciará ninguna limpieza real. Los registros existentes no se borran automáticamente.",
      problem: {
        unavailable: "La carpeta del historial no se pudo abrir o verificar.",
        tooManyRecords: "Se alcanzó la cantidad máxima de registros.",
        storageFull: "Los registros alcanzaron el espacio máximo reservado.",
        lowDiskSpace: "Queda poco espacio libre en el disco.",
      },
    },
    acknowledgements: {
      limitReached:
        "No se pueden guardar más avisos revisados. Los avisos nuevos seguirán visibles; los registros de limpieza no se ven afectados.",
      unavailable:
        "No se pudieron leer las marcas de revisión: todas las limpiezas se muestran como no revisadas y no se pueden guardar revisiones nuevas.",
    },
    status: {
      activityUnknown: "Actividad desconocida",
      corrupt: "Registro dañado",
      uncertain: "Resultado incierto",
      interrupted: "Interrumpida",
      failed: "Falló",
      cancelled: "Cancelada",
      completed: "Completada",
    },
    availability: {
      blocked: "El registro está bloqueado; no se puede determinar su actividad.",
      unavailable: "El registro no está disponible para lectura.",
      notInspected: "El contenido del registro no se leyó ni se revisó.",
    },
    notAcknowledgeable:
      "Podrás marcarlo como revisado cuando su contenido pueda leerse y revisarse.",
    statusHint: {
      activityUnknown:
        "El registro está en uso pero no se pudo confirmar quién lo usa: el estado es incierto.",
      corrupt: "El registro no se pudo validar: su contenido no es confiable.",
      uncertain: "Hay operaciones cuyo resultado se desconoce. Nunca se reintentan.",
      interrupted: "Terminó sin cerrarse (cierre inesperado o corte de energía).",
      failed: "",
      cancelled: "",
      completed: "",
    },
    terminal: (state: string) => `Estado registrado: ${state}`,
    terminalState: {
      completed: "completada",
      cancelled: "cancelada",
      failed: "fallida",
    },
    startedAt: (date: string, time: string) => `${date} · ${time}`,
    noDate: "Fecha desconocida",
    files: (count: number) =>
      count === 1 ? "1 archivo en el plan" : `${count} archivos en el plan`,
    counts: (deleted: string, skipped: string, failed: string) =>
      `Eliminados ${deleted} · Omitidos ${skipped} · Fallidos ${failed}`,
    estimated: (bytes: string) => `Estimado antes de actuar: ${bytes} en disco`,
    observed: (bytes: string) => `Registrado como eliminado: ${bytes} en disco`,
    freeSpace: (before: string, after: string) =>
      `Espacio libre observado: ${before} antes, ${after} después`,
    sizesNote:
      "La estimación y el tamaño registrado no son espacio medido: el espacio libre observado depende también de otros programas.",
    uncertainTitle: "Operaciones con resultado incierto",
    rejectionsTitle: "Archivos omitidos antes de actuar",
    uncertainReason: {
      noOutcome: "Se registró la intención pero no el resultado.",
      deleteUncertain: "Cambió mientras estaba marcado: puede haberse eliminado.",
    },
    problem: (text: string) => `Problema del registro: ${text}`,
    problemText: {
      unfinished: "no se registró el cierre",
      unreadable: "no se pudo leer",
      tooLarge: "supera el tamaño máximo",
      linked: "el archivo tiene más de un nombre",
      truncated: "la última línea está cortada",
      invalidRecord: "contiene una línea inválida",
      empty:
        "el registro está vacío: no es posible determinar el resultado de la limpieza (su contenido pudo haberse perdido)",
      missingBegin: "falta el inicio",
      duplicateBegin: "el inicio está repetido",
      planMismatch: "corresponde a otro plan",
      outOfOrder: "las operaciones están fuera de orden",
      duplicateOperation: "una operación está repetida",
      outcomeWithoutIntent: "un resultado no corresponde a ninguna operación",
      intentWithoutOutcome: "una operación quedó sin resultado",
      countMismatch: "los totales no coinciden con las operaciones",
      recordAfterFinish: "hay datos después del cierre",
    } as Record<string, string>,
    acknowledge: "Marcar como revisado",
    acknowledging: "Guardando…",
    acknowledged: "Revisado",
    acknowledgeError: "No se pudo guardar la revisión.",
    reference: (id: string) => `Referencia: ${id}`,
    range: (from: number, to: number, total: number) => `${from}–${to} de ${total}`,
    previous: "Anterior",
    next: "Siguiente",
    pagination: "Paginación del historial",
  },
  dashboard: {
    historyNotice: {
      attention: (count: number) =>
        count === 1
          ? "1 limpieza registrada necesita tu revisión."
          : `${count} limpiezas registradas necesitan tu revisión.`,
      unavailable: "No se pudo consultar el historial: el estado de las limpiezas es desconocido.",
      incomplete:
        "La consulta del historial está incompleta; puede haber registros pendientes de revisión.",
      storage: "No se pueden registrar nuevas limpiezas.",
      open: "Ver historial",
    },
    engine: {
      label: "Motor de análisis",
      ready: "Listo",
      running: "Analizando",
      cancelling: "Cancelando",
    },
    scan: {
      eyebrow: "Análisis de solo lectura",
      title: "Analizar este equipo",
      description:
        "Busca archivos temporales, cachés y restos de instalaciones sin modificar nada. Vos decidís qué se limpia.",
      action: "Iniciar análisis",
      cancel: "Cancelar análisis",
      cancelling: "Cancelando…",
      review: "Revisar resultados",
      helper: "Solo lee archivos. No pide permisos de administrador ni modifica nada.",
      noCategory: "Elegí al menos una categoría para analizar.",
      stepsLabel: "Flujo de limpieza",
      steps: ["Analizar", "Revisar", "Confirmar", "Limpiar"],
    },
    metrics: {
      label: "Resumen del último análisis",
      reclaimable: {
        label: "Espacio recuperable",
        hint: "Se estima cuando se haga un análisis",
        value: "Estimado sobre archivos elegibles: se confirma al revisar cada uno",
      },
      detected: {
        label: "Archivos detectados",
        hint: "Se cuentan cuando se haga un análisis",
        value: (needsReview: number) =>
          needsReview === 0
            ? "Candidatos elegibles"
            : `Candidatos · ${needsReview} requieren revisión individual`,
      },
      partial: "Último análisis incompleto",
      lastCleanup: {
        label: "Última limpieza",
        hint: "Se mostrará con el historial",
      },
    },
    storage: {
      title: "Unidades",
      emptyTitle: "No se detectaron unidades locales",
      emptyDescription: "No hay discos fijos ni extraíbles con medio disponible para mostrar.",
      usage: (used: string, total: string) => `${used} de ${total}`,
      free: (free: string) => `${free} libres`,
      percentUsed: (percent: string) => `${percent} ocupado`,
      unnamed: "Disco local",
      driveName: (label: string, letter: string) => `${label} (${letter})`,
      systemBadge: "Sistema",
      removableBadge: "Extraíble",
      kind: { ssd: "SSD", hdd: "HDD" },
      levelWarning: "Ocupación alta",
      levelCritical: "Ocupación crítica",
      capacityUnavailable: "No se pudo leer la capacidad de esta unidad.",
      volumeFree: (free: string) =>
        `${free} libres en todo el volumen; tu usuario tiene un límite menor (cuota de disco).`,
    },
    system: {
      title: "Sistema",
      fields: {
        os: "Windows",
        cpu: "Procesador",
        memory: "Memoria",
        device: "Equipo",
      },
      loadingValue: "Leyendo…",
      os: {
        release: (release: string) => `Versión ${release}`,
        build: (build: number) => `compilación ${build}`,
        architecture: { x64: "64 bits (x64)", arm64: "64 bits (ARM64)", x86: "32 bits (x86)" },
      },
      cpu: {
        physicalCores: (count: number) =>
          count === 1 ? "1 núcleo físico" : `${count} núcleos físicos`,
        logicalProcessors: (count: number) =>
          count === 1 ? "1 procesador lógico" : `${count} procesadores lógicos`,
      },
      memory: {
        usage: (used: string, usable: string) => `${used} en uso de ${usable} utilizables`,
        detail: (percent: string, available: string) =>
          `${percent} de uso · ${available} disponibles`,
        installed: (installed: string) => `${installed} instalados`,
        reserved: (reserved: string) => `${reserved} reservados por hardware y firmware`,
      },
    },
    activity: {
      title: "Actividad reciente",
      emptyTitle: "Registro de actividad",
      emptyDescription: "Los análisis y las limpiezas se anotarán acá.",
    },
    safety: {
      label: "Garantías",
      items: [
        { title: "Solo lectura", description: "Analizar nunca modifica archivos." },
        {
          title: "Nada sin confirmar",
          description: "Toda limpieza requiere un plan revisado y aprobado.",
        },
        {
          title: "Sin administrador",
          description: "La aplicación se ejecuta con permisos de usuario.",
        },
        { title: "Sin telemetría", description: "Ningún dato sale de este equipo." },
      ],
    },
  },
} as const;

export type Messages = typeof es;
