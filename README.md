# Woden Cleaner

Aplicación de escritorio **gratuita, local y open source** para limpieza y mantenimiento de Windows 11, pensada tanto para usuarios comunes como para desarrolladores.

> **Estado:** fundación del proyecto (pre-MVP). Todavía **no** implementa escaneo, limpieza ni ninguna modificación del sistema. Ver [docs/ROADMAP.md](docs/ROADMAP.md).

## Principios

- **Seguridad antes que espacio recuperado.** Todo escaneo es de solo lectura y nada se elimina sin un plan previsualizado y confirmado por el usuario.
- **El motor Rust decide.** La interfaz nunca envía rutas para eliminar: trabaja con identificadores de candidatos y planes generados y revalidados por el backend.
- **Local y privada.** Sin telemetría, sin cuentas, sin servicios externos.
- **Honesta.** Distingue el espacio _estimado_ como recuperable del espacio _realmente_ recuperado, y reporta errores y elementos omitidos.
- **Sin humo.** No hay "optimizadores" de RAM, limpieza indiscriminada del registro ni cambios automáticos de servicios.

## Stack

| Capa                | Tecnología                                            |
| ------------------- | ----------------------------------------------------- |
| Shell de escritorio | Tauri 2                                               |
| Frontend            | React 19, TypeScript, Vite, Tailwind CSS 4            |
| Backend             | Rust (edición 2024, toolchain MSVC)                   |
| Calidad             | ESLint, Prettier, Vitest, Rustfmt, Clippy, Cargo Test |
| Paquetes            | pnpm                                                  |

## Requisitos

- Windows 11.
- [Node.js](https://nodejs.org/) LTS y [pnpm](https://pnpm.io/).
- [Rust](https://www.rust-lang.org/tools/install) con el toolchain `stable-x86_64-pc-windows-msvc`.
- Microsoft C++ Build Tools y WebView2 (ver [prerrequisitos de Tauri](https://v2.tauri.app/start/prerequisites/)).

## Desarrollo

```powershell
pnpm install
pnpm tauri dev
```

### Comandos

| Comando                  | Descripción                          |
| ------------------------ | ------------------------------------ |
| `pnpm tauri dev`         | App de escritorio en modo desarrollo |
| `pnpm dev`               | Solo el frontend (Vite, puerto 1420) |
| `pnpm build`             | Type-check y build del frontend      |
| `pnpm tauri build`       | Build del instalador                 |
| `pnpm format`            | Formatear con Prettier               |
| `pnpm format:check`      | Verificar formato                    |
| `pnpm lint`              | ESLint sin warnings permitidos       |
| `pnpm test`              | Tests del frontend (Vitest)          |
| `pnpm test:coverage`     | Tests con cobertura                  |
| `pnpm rust:format:check` | Verificar formato Rust               |
| `pnpm rust:check`        | `cargo check`                        |
| `pnpm rust:lint`         | Clippy con `-D warnings`             |
| `pnpm rust:test`         | Tests Rust                           |

## Documentación

- [Arquitectura](docs/ARCHITECTURE.md): módulos, límites de confianza, contrato IPC y flujo de limpieza.
- [Seguridad](docs/SECURITY.md): políticas obligatorias, modelo de amenazas y criterios de aceptación.
- [Roadmap](docs/ROADMAP.md): ramas, MVP y fases posteriores.
- [AGENTS.md](AGENTS.md): instrucciones para agentes de IA y colaboradores.

## Licencia

[MIT](LICENSE).
