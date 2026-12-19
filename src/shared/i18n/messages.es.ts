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
      "La clasificación usa nombre, ubicación, atributos y metadatos; no lee el contenido, así que un archivo sensible renombrado podría parecer temporal. «Elegible» no autoriza a eliminarlo: una limpieza futura aplicará reglas adicionales y volverá a verificar cada elemento.",
  },
  cleanupPage: {
    resultsTitle: "Resultados del último análisis",
    categoriesLabel: "Categorías analizadas",
    cleanAction: "Limpiar seleccionados",
    cleanUnavailable:
      "La limpieza todavía no está implementada. Por ahora podés revisar lo encontrado; nada se elimina.",
    startedAt: (time: string) => `Análisis de las ${time}`,
  },
  dashboard: {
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
