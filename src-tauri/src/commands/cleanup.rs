//! Cleanup commands. They accept only opaque ids (scan session, candidates,
//! plan) and the plan's confirmation code: never paths, names, sizes or
//! flags. There is no command that deletes: the only execution offered is a
//! simulation, and the real deletion path needs a `DestructivePermit` that
//! production builds cannot create (`docs/CLEANUP.md`). The history commands
//! read the journal folder and store acknowledgements apart from it.

use std::sync::Arc;

use tauri::State;

use super::CommandError;
use super::scan::Manager as ScanManager;
use crate::activity::Gate;
use crate::cleanup::history::{self, HistoryPage};
use crate::cleanup::{CleanupError, CleanupManager, ExecutionStatus, PlanPreview};
use crate::platform::windows::{
    JournalStore, StoreError, WindowsCleanupPlatform, WindowsScanPlatform,
};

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
            CleanupError::CategoryNotEnabled => (
                "categoryNotEnabled",
                "La eliminación real no está habilitada para esta categoría.",
            ),
            CleanupError::ProductionRuleNotMet => (
                "productionRuleNotMet",
                "Algún archivo del plan no cumple la regla estricta de eliminación real.",
            ),
            CleanupError::MixedCategories => (
                "mixedCategories",
                "Un plan de eliminación real debe contener una sola categoría y ubicación.",
            ),
            CleanupError::RootUnverified => (
                "rootUnverified",
                "No se pudo verificar la carpeta del plan: generá uno nuevo.",
            ),
            CleanupError::OtherInstanceRunning => (
                "otherInstanceRunning",
                "Otra instancia de Woden Cleaner está ejecutando una limpieza.",
            ),
            CleanupError::JournalUnavailable => (
                "journalUnavailable",
                "No se puede registrar la limpieza de forma segura.",
            ),
            CleanupError::JournalExhausted => (
                "journalExhausted",
                "El historial de limpiezas alcanzó su límite.",
            ),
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

/// Future contract of the real deletion command
/// (`docs/CLEANUP-PRODUCTION-DESIGN.md`, "Futuro `execute_cleanup`").
///
/// Deliberately **not** a `#[tauri::command]` and not registered: the
/// frontend cannot call it, and no flag or setting changes that. Enabling it
/// is the reviewed change that adds a `ProductionCategory` variant, this
/// attribute and its line in `generate_handler!`. Even called directly, the
/// normal binary refuses with `categoryNotEnabled` before consuming the plan.
///
/// Inputs are the plan id and its confirmation code only: never paths,
/// sizes, categories, identities or permits. A lost reply is recovered with
/// `get_cleanup_execution` (and, after a restart, the history).
// Unused in every build until the reviewed enabling change registers it.
#[allow(dead_code)]
pub async fn execute_cleanup(
    manager: State<'_, Manager>,
    journal: State<'_, JournalStore>,
    plan_id: String,
    confirmation: String,
) -> Result<ExecutionStatus, CommandError> {
    Ok(manager.execute(&plan_id, &confirmation, journal.inner().clone())?)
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

impl From<StoreError> for CommandError {
    fn from(error: StoreError) -> Self {
        let (code, message) = match error {
            StoreError::InvalidId => ("invalidArgument", "La solicitud no es válida."),
            StoreError::UnknownRun => (
                "unknownRun",
                "No hay una ejecución con ese identificador que requiera atención.",
            ),
            StoreError::NotInspected => (
                "runNotInspected",
                "El registro no se pudo leer y revisar; no se puede marcar como revisado.",
            ),
            StoreError::Exhausted(_) => (
                "journalExhausted",
                "El historial de limpiezas alcanzó su límite.",
            ),
            StoreError::AcknowledgementsFull => (
                "acknowledgementsFull",
                "No se pueden guardar más avisos revisados; los avisos siguen visibles.",
            ),
            StoreError::Unavailable(_) | StoreError::LockHeld => (
                "journalUnavailable",
                "No se pudo acceder al historial de limpiezas.",
            ),
        };
        CommandError {
            code,
            message: message.to_owned(),
        }
    }
}

/// Read-only history and recovery report built from the journal folder.
/// Nothing is repaired, retried or deleted.
#[tauri::command]
pub async fn get_cleanup_history(
    store: State<'_, JournalStore>,
    page: u32,
) -> Result<HistoryPage, CommandError> {
    Ok(history::page(&store.listing(), page))
}

/// Hides a problematic run from the notices. Stored apart from its record,
/// which is never modified. Only a run id is accepted, never a path.
#[tauri::command]
pub async fn acknowledge_cleanup_run(
    store: State<'_, JournalStore>,
    plan_id: String,
) -> Result<(), CommandError> {
    Ok(store.acknowledge(&plan_id)?)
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
        let store_cases = [
            (StoreError::InvalidId, "invalidArgument"),
            (StoreError::UnknownRun, "unknownRun"),
            (StoreError::NotInspected, "runNotInspected"),
            (StoreError::AcknowledgementsFull, "acknowledgementsFull"),
            (
                StoreError::Exhausted(history::StorageProblem::StorageFull),
                "journalExhausted",
            ),
            (StoreError::LockHeld, "journalUnavailable"),
            (
                StoreError::Unavailable(crate::scanner::FsError::ReparsePoint),
                "journalUnavailable",
            ),
        ];
        for (error, code) in store_cases {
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
                "get_cleanup_history",
                "acknowledge_cleanup_run",
            ]
        );
        for name in commands {
            for forbidden in ["delete", "remove", "execute", "purge", "erase", "path"] {
                assert!(!name.contains(forbidden), "{name}");
            }
        }
    }

    /// The prepared real-deletion function is not a Tauri command: without
    /// the attribute it cannot be registered, even by mistake.
    #[test]
    fn the_prepared_execute_cleanup_is_not_a_command() {
        let source = include_str!("cleanup.rs");
        let function = source
            .find("pub async fn execute_cleanup(")
            .expect("prepared function");
        let previous = source[..function]
            .rfind("pub async fn ")
            .expect("a function before it");
        let between = &source[previous..function];
        let body_end = between.find("\n}\n").expect("end of previous function");
        let attributed = between[body_end..]
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .any(|line| line.contains("tauri::command"));
        assert!(
            !attributed,
            "execute_cleanup must not be a #[tauri::command]"
        );
        assert!(!include_str!("../lib.rs").contains("execute_cleanup"));
    }
}
