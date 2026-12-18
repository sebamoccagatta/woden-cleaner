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
      emptyTitle: "Limpieza con plan y confirmación",
      emptyDescription:
        "Cuando el análisis esté disponible, vas a revisar acá lo que encuentre y a confirmar un plan antes de eliminar algo.",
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
  dashboard: {
    engine: {
      label: "Motor de análisis",
      unavailable: "No disponible",
    },
    scan: {
      eyebrow: "Análisis de solo lectura",
      title: "Analizar este equipo",
      description:
        "Busca archivos temporales, cachés y restos de instalaciones sin modificar nada. Vos decidís qué se limpia.",
      action: "Iniciar análisis",
      actionUnavailable: "El motor de análisis llega en una próxima versión.",
      stepsLabel: "Flujo de limpieza",
      steps: ["Analizar", "Revisar", "Confirmar", "Limpiar"],
    },
    metrics: {
      label: "Resumen del último análisis",
      reclaimable: {
        label: "Espacio recuperable",
        hint: "Se estima cuando se haga un análisis",
      },
      detected: {
        label: "Archivos detectados",
        hint: "Se cuentan cuando se haga un análisis",
      },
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
