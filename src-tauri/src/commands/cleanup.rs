//! Cleanup commands. They accept only opaque ids (scan session, candidates,
//! plan) and the plan's confirmation code: never paths, names, sizes or
//! flags. There is no command that deletes: the only execution offered is a
//! simulation, and the real deletion path needs a `DestructivePermit` that
//! production builds cannot create (`docs/CLEANUP.md`).

use std::sync::Arc;

use tauri::State;

use super::CommandError;
use super::scan::Manager as ScanManager;
use crate::activity::Gate;
use crate::cleanup::{CleanupError, CleanupManager, ExecutionStatus, PlanPreview};
use crate::platform::windows::{WindowsCleanupPlatform, WindowsScanPlatform};

pub type Manager =
    CleanupManager<WindowsCleanupPlatform, crate::scanner::ScanManager<WindowsScanPlatform>>;

pub fn new_manager(scans: &ScanManager, gate: Arc<Gate>) -> Manager {
    CleanupManager::new(WindowsCleanupPlatform, Arc::clone(scans), gate)
}

impl From<CleanupError> for CommandError {
    fn from(error: CleanupError) -> Self {
        let (code, message) = match error {
            CleanupError::InvalidArgument => ("invalidArgument", "La solicitud no es válida."),
            CleanupError::StaleSession => (
                "staleSession",
                "El análisis cambió: volvé a seleccionar los archivos.",
            ),
            CleanupError::ScanInProgress => (
                "scanInProgress",
                "Esperá a que termine el análisis para preparar una limpieza.",
            ),
            CleanupError::ScanRunning => (
                "scanRunning",
                "Hay un análisis en curso: la limpieza podrá ejecutarse cuando termine.",
            ),
            CleanupError::AlreadyRunning => (
                "cleanupRunning",
                "Ya hay una ejecución de limpieza en curso.",
            ),
            CleanupError::NothingAuthorized => (
                "nothingAuthorized",
                "Ninguno de los archivos seleccionados puede incluirse en un plan.",
            ),
            CleanupError::UnknownPlan => ("unknownPlan", "El plan solicitado no existe."),
            CleanupError::PlanExpired => (
                "planExpired",
                "El plan venció: generá uno nuevo para revisar el estado actual.",
            ),
            CleanupError::PlanConsumed => ("planConsumed", "El plan ya fue utilizado."),
            CleanupError::PlanInvalidated => ("planInvalidated", "El plan fue descartado."),
            CleanupError::PlanSuperseded => (
                "planSuperseded",
                "El plan fue reemplazado por uno más reciente.",
            ),
            CleanupError::ConfirmationMismatch => (
                "confirmationMismatch",
                "La confirmación no corresponde a este plan.",
            ),
            CleanupError::NoExecution => ("noExecution", "No hay una ejecución para este plan."),
            CleanupError::Internal => return CommandError::internal(),
        };
        CommandError {
            code,
            message: message.to_owned(),
        }
    }
}

/// Builds an immutable plan from candidate ids of a finished scan session.
/// Every id is resolved and authorized by the backend.
#[tauri::command]
pub async fn create_cleanup_plan(
    manager: State<'_, Manager>,
    session_id: String,
    candidate_ids: Vec<String>,
) -> Result<PlanPreview, CommandError> {
    Ok(manager.create_plan(&session_id, &candidate_ids)?)
}

#[tauri::command]
pub async fn get_cleanup_plan(
    manager: State<'_, Manager>,
    plan_id: String,
) -> Result<PlanPreview, CommandError> {
    Ok(manager.plan(&plan_id)?)
}

#[tauri::command]
pub async fn invalidate_cleanup_plan(
    manager: State<'_, Manager>,
    plan_id: String,
) -> Result<(), CommandError> {
    Ok(manager.invalidate(&plan_id)?)
}

/// Consumes the plan and revalidates every file without deleting anything.
#[tauri::command]
pub async fn simulate_cleanup(
    manager: State<'_, Manager>,
    plan_id: String,
    confirmation: String,
) -> Result<ExecutionStatus, CommandError> {
    Ok(manager.simulate(&plan_id, &confirmation)?)
}

#[tauri::command]
pub async fn get_cleanup_execution(
    manager: State<'_, Manager>,
    plan_id: String,
) -> Result<ExecutionStatus, CommandError> {
    Ok(manager.execution(&plan_id)?)
}

#[tauri::command]
pub async fn cancel_cleanup(
    manager: State<'_, Manager>,
    plan_id: String,
) -> Result<ExecutionStatus, CommandError> {
    Ok(manager.cancel(&plan_id)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_errors_map_to_stable_codes() {
        let cases = [
            (CleanupError::InvalidArgument, "invalidArgument"),
            (CleanupError::StaleSession, "staleSession"),
            (CleanupError::ScanInProgress, "scanInProgress"),
            (CleanupError::ScanRunning, "scanRunning"),
            (CleanupError::AlreadyRunning, "cleanupRunning"),
            (CleanupError::NothingAuthorized, "nothingAuthorized"),
            (CleanupError::UnknownPlan, "unknownPlan"),
            (CleanupError::PlanExpired, "planExpired"),
            (CleanupError::PlanConsumed, "planConsumed"),
            (CleanupError::PlanInvalidated, "planInvalidated"),
            (CleanupError::PlanSuperseded, "planSuperseded"),
            (CleanupError::ConfirmationMismatch, "confirmationMismatch"),
            (CleanupError::NoExecution, "noExecution"),
            (CleanupError::Internal, "internal"),
        ];
        for (error, code) in cases {
            let command = CommandError::from(error);
            assert_eq!(command.code, code);
            assert!(!command.message.is_empty());
        }
    }

    /// The IPC surface is the contract: no registered command may delete,
    /// execute for real or receive a path. Checked against the handler list
    /// the app actually registers.
    #[test]
    fn no_registered_command_can_run_a_real_cleanup() {
        let source = include_str!("../lib.rs");
        let start = source.find("generate_handler![").expect("handler list");
        let end = source[start..].find(']').expect("end of handler list") + start;
        let commands: Vec<&str> = source[start..end]
            .split(|c: char| c == ',' || c.is_whitespace() || c == '[')
            .filter_map(|token| token.rsplit("::").next())
            .filter(|name| !name.is_empty() && *name != "generate_handler!")
            .collect();
        let cleanup: Vec<&str> = commands
            .iter()
            .copied()
            .filter(|name| name.contains("cleanup"))
            .collect();
        assert_eq!(
            cleanup,
            [
                "create_cleanup_plan",
                "get_cleanup_plan",
                "invalidate_cleanup_plan",
                "simulate_cleanup",
                "get_cleanup_execution",
                "cancel_cleanup",
            ]
        );
        for name in commands {
            for forbidden in ["delete", "remove", "execute", "purge", "erase", "path"] {
                assert!(!name.contains(forbidden), "{name}");
            }
        }
    }
}
