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
      emptyTitle: "Mapa de espacio por unidad",
      emptyDescription:
        "Mostrará las carpetas que más ocupan en cada unidad. El análisis será siempre de solo lectura.",
      capabilities: [
        "Uso por unidad y por carpeta",
        "Los archivos más grandes, ordenados",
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
      emptyTitle: "Lectura de unidades",
      emptyDescription: "Cada disco del equipo aparecerá acá con su espacio libre.",
      usage: (used: string, total: string) => `${used} de ${total}`,
      free: (free: string) => `${free} libres`,
      usageLabel: (label: string) => `Espacio usado en ${label}`,
    },
    system: {
      title: "Sistema",
      fields: {
        os: "Windows",
        cpu: "Procesador",
        memory: "Memoria",
        device: "Equipo",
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
