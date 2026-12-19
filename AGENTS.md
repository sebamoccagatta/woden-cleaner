# AGENTS.md

Instrucciones compartidas para agentes de IA (Claude Code, Codex, etc.) y colaboradores. Este archivo es la **fuente principal**; los archivos específicos de cada agente solo lo referencian.

## Proyecto

Woden Cleaner: limpieza y mantenimiento de Windows 11, gratuita, local y open source. Tauri 2 + React/TypeScript/Vite/Tailwind 4 + Rust (MSVC), gestionado con pnpm.

Documentos de referencia (leer el que aplique, no duplicarlos acá):

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): módulos, límites de confianza, contrato IPC, flujo de limpieza.
- [docs/SECURITY.md](docs/SECURITY.md): políticas obligatorias, modelo de amenazas, criterios de aceptación.
- [docs/ROADMAP.md](docs/ROADMAP.md): ramas y fases.
- [docs/SCAN.md](docs/SCAN.md): reglas del motor de análisis (categorías, protección, elegibilidad, límites).
- [docs/CLEANUP.md](docs/CLEANUP.md): motor de limpieza (autorización destructiva, planes, ejecución por handle, registro, condiciones para habilitar la eliminación real).

## Reglas no negociables

- **Seguridad primero.** Cualquier cambio que toque el sistema de archivos, el registro, procesos o capabilities de Tauri debe cumplir [docs/SECURITY.md](docs/SECURITY.md). Ante la duda, no borrar.
- **Nunca** ejecutar código destructivo sobre datos reales del usuario, ni siquiera "para probar". Los tests usan directorios temporales propios.
- El frontend nunca envía rutas para operaciones destructivas ni ejecuta comandos: todo pasa por comandos Rust que reciben IDs opacos.
- No agregar plugins `fs`/`shell`/`process` de Tauri, telemetría, servicios externos ni dependencias sin justificación.
- No crear módulos, carpetas o abstracciones vacías: se crean con la funcionalidad que los necesita.
- No commitear, pushear, mergear ni hacer operaciones Git destructivas sin autorización explícita.

## Comandos

```powershell
pnpm install              # dependencias
pnpm tauri dev            # app en desarrollo
pnpm tauri:icon <png>     # regenera los iconos de la app desde un PNG o SVG cuadrado
pnpm format               # Prettier (escribe)
pnpm format:check
pnpm lint                 # ESLint, 0 warnings
pnpm test                 # Vitest
pnpm build                # tsc + vite build
pnpm rust:format:check    # rustfmt
pnpm rust:check           # cargo check --locked
pnpm rust:lint            # clippy -D warnings
pnpm rust:test            # cargo test --locked
```

## Convenciones de código

**TypeScript/React**

- TypeScript estricto; sin `any` salvo justificación comentada.
- Estructura por funcionalidad (`src/features/*`), compartidos en `src/shared/*`.
- Solo `src/shared/ipc` llama a `invoke`; las features usan funciones tipadas.
- Componentes funcionales, patrón contenedor/presentacional, Tailwind para estilos.

**Rust**

- Edición 2024, `rustfmt` y Clippy sin warnings.
- Lógica de dominio independiente de Tauri y testeable sin la app.
- `unsafe` solo en `platform/`, con comentario `// SAFETY:` por bloque.
- Sin `unwrap()`/`expect()` en caminos alcanzables desde IPC; errores tipados.

**General**

- Identificadores y código en inglés; documentación y mensajes de UI en español.
- Cambios mínimos y enfocados; no reformatear código ajeno al cambio.

## Ramas y commits

- Nunca trabajar sobre `main`. Una rama por funcionalidad según [docs/ROADMAP.md](docs/ROADMAP.md).
- Prefijos: `feat/`, `fix/`, `docs/`, `chore/`, `refactor/`, `test/`.
- [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `chore:`…), sin atribuciones de IA en los mensajes.
- Finales de línea: el repositorio usa LF (Prettier `endOfLine: "lf"`). Sin `.gitattributes`, con `core.autocrlf=true` Git puede listar archivos como modificados sin cambios de contenido (`git diff` vacío): no revertirlos. `git update-index --refresh` no alcanza; si `git hash-object --no-filters <archivo>` coincide con el blob del índice y de `HEAD`, `git add <archivo>` solo renueva la caché de stat (mismo blob, sin diff staged). La normalización propuesta es agregar `.gitattributes` con `* text=auto eol=lf` en una rama `chore/` propia.

## Testing

- Todo cambio de comportamiento lleva tests.
- Rust: unitarios para `safety`, `planner` y reglas de categorías; integración sobre directorios temporales, incluyendo symlinks, junctions y sustituciones de archivos.
- Frontend: Vitest con `invoke` mockeado para servicios IPC, hooks y componentes.
- Funcionalidades destructivas: cumplir la checklist de [criterios de aceptación](docs/SECURITY.md#criterios-de-aceptación-para-funcionalidades-destructivas).

## Herramientas de contexto

- **Serena** (TypeScript y Rust configurados en `.serena/project.yml`): preferir overview de símbolos y búsqueda por símbolo antes de leer archivos completos; usar sus refactors (`rename`, `safe_delete`) cuando aplique.
- **Engram**: consultar solo cuando pueda cambiar una decisión; guardar decisiones, gotchas y bugs resueltos con causa raíz (proyecto `woden-cleaner`). No duplicar documentos completos.
- **Obsidian PARA** (vault Woden-memory): conocimiento duradero del proyecto (objetivo, decisiones, estado). Notas nuevas siempre en `00 - inbox`; no clasificar ni mover sin pedido explícito.
- El repositorio, los tests y Git prevalecen sobre cualquier memoria para conocer el estado del código.
- Context7 para verificar documentación actual de Tauri, React o crates cuando haya dudas.

## Criterios de finalización

Una tarea está terminada cuando:

1. El cambio cumple el alcance pedido, sin funcionalidades extra.
2. Pasan `pnpm format:check`, `pnpm lint`, `pnpm test`, `pnpm build`, `pnpm rust:format:check`, `pnpm rust:check`, `pnpm rust:lint` y `pnpm rust:test` (o se reporta qué no se pudo ejecutar y por qué).
3. Las políticas de seguridad se respetan y, si se tocó una regla, los documentos en `docs/` están actualizados.
4. Las decisiones duraderas quedaron registradas (Engram / Obsidian) sin duplicar documentación.
5. Se informa: archivos modificados, decisiones, resultados de validación, riesgos y pendientes.
