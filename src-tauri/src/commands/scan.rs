//! Scan commands. They accept only known category codes, opaque session ids
//! and bounded pagination numbers: never paths, patterns or commands. All
//! validation happens here or in `ScanManager`, before anything is read.

use std::sync::Arc;

use tauri::State;

use super::CommandError;
use crate::activity::Gate;
use crate::platform::windows::WindowsScanPlatform;
use crate::scanner::{
    CandidatePage, CandidateQuery, CategoryId, Limits, ScanError, ScanManager, ScanStatus,
    ScanSummary,
};

/// Shared with the cleanup manager, which resolves candidate ids through it.
pub type Manager = Arc<ScanManager<WindowsScanPlatform>>;

pub fn new_manager(gate: Arc<Gate>) -> Manager {
    Arc::new(ScanManager::with_gate(
        WindowsScanPlatform,
        Limits::default(),
        gate,
    ))
}

impl From<ScanError> for CommandError {
    fn from(error: ScanError) -> Self {
        let (code, message) = match error {
            ScanError::AlreadyRunning => ("scanAlreadyRunning", "Ya hay un análisis en curso."),
            ScanError::StaleSession => (
                "staleSession",
                "El análisis solicitado ya no está disponible.",
            ),
            ScanError::InvalidArgument => ("invalidArgument", "La solicitud no es válida."),
            ScanError::InProgress => (
                "scanInProgress",
                "Los resultados estarán disponibles cuando termine el análisis.",
            ),
            ScanError::CleanupRunning => (
                "cleanupRunning",
                "Hay una limpieza en curso: el análisis podrá iniciarse cuando termine.",
            ),
            ScanError::Internal => return CommandError::internal(),
        };
        CommandError {
            code,
            message: message.to_owned(),
        }
    }
}

/// Parses the requested categories: 1 to 4 known codes, duplicates ignored,
/// always run in the canonical order.
fn parse_categories(codes: &[String]) -> Result<Vec<CategoryId>, ScanError> {
    if codes.is_empty() || codes.len() > CategoryId::ALL.len() {
        return Err(ScanError::InvalidArgument);
    }
    let mut selected = Vec::with_capacity(codes.len());
    for code in codes {
        selected.push(CategoryId::from_code(code).ok_or(ScanError::InvalidArgument)?);
    }
    Ok(CategoryId::ALL
        .into_iter()
        .filter(|id| selected.contains(id))
        .collect())
}

fn parse_category(code: &str) -> Result<CategoryId, ScanError> {
    CategoryId::from_code(code).ok_or(ScanError::InvalidArgument)
}

/// Starts a read-only scan on a dedicated worker thread and returns at once.
#[tauri::command]
pub async fn start_scan(
    manager: State<'_, Manager>,
    categories: Vec<String>,
) -> Result<ScanStatus, CommandError> {
    let categories = parse_categories(&categories)?;
    Ok(manager.start(categories)?)
}

/// Cheap snapshot: progress counters are atomics, no file-system access.
#[tauri::command]
pub async fn get_scan_status(manager: State<'_, Manager>) -> Result<ScanStatus, CommandError> {
    Ok(manager.status())
}

#[tauri::command]
pub async fn cancel_scan(
    manager: State<'_, Manager>,
    session_id: String,
) -> Result<ScanStatus, CommandError> {
    Ok(manager.cancel(&session_id)?)
}

#[tauri::command]
pub async fn get_scan_summary(
    manager: State<'_, Manager>,
    session_id: String,
) -> Result<ScanSummary, CommandError> {
    Ok(manager.summary(&session_id)?)
}

/// One page of results. Search, eligibility filter and order are applied by
/// the backend to the whole category, never only to the visible page.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn get_scan_candidates(
    manager: State<'_, Manager>,
    session_id: String,
    category: String,
    search: Option<String>,
    eligibility: Option<String>,
    sort: String,
    order: String,
    offset: u32,
    limit: u32,
) -> Result<CandidatePage, CommandError> {
    let category = parse_category(&category)?;
    let query = parse_query(search.as_deref(), eligibility.as_deref(), &sort, &order)?;
    Ok(manager.candidates(&session_id, category, &query, offset, limit)?)
}

fn parse_query(
    search: Option<&str>,
    eligibility: Option<&str>,
    sort: &str,
    order: &str,
) -> Result<CandidateQuery, ScanError> {
    CandidateQuery::parse(search, eligibility, sort, order).ok_or(ScanError::InvalidArgument)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(list: &[&str]) -> Vec<String> {
        list.iter().map(|code| (*code).to_owned()).collect()
    }

    #[test]
    fn categories_are_parsed_deduplicated_and_ordered() {
        assert_eq!(
            parse_categories(&codes(&["error-reports", "user-temp", "user-temp"])),
            Ok(vec![CategoryId::UserTemp, CategoryId::ErrorReports])
        );
        assert_eq!(
            parse_categories(&codes(&[
                "user-temp",
                "windows-temp",
                "thumbnail-cache",
                "error-reports"
            ]))
            .map(|ids| ids.len()),
            Ok(4)
        );
    }

    #[test]
    fn anything_but_known_codes_is_rejected() {
        for bad in [
            codes(&[]),
            codes(&[
                "user-temp",
                "user-temp",
                "user-temp",
                "user-temp",
                "user-temp",
            ]),
            codes(&[r"C:\Windows"]),
            codes(&["browsers"]),
            codes(&["user-temp", "docker"]),
            codes(&["cmd /c del"]),
        ] {
            assert_eq!(
                parse_categories(&bad),
                Err(ScanError::InvalidArgument),
                "{bad:?}"
            );
        }
        assert_eq!(parse_category("wsl"), Err(ScanError::InvalidArgument));
        assert_eq!(
            parse_category("thumbnail-cache"),
            Ok(CategoryId::ThumbnailCache)
        );
    }

    #[test]
    fn queries_accept_only_known_values_and_bounded_text() {
        let query = parse_query(Some("  Swap.VHDX "), Some("protected"), "age", "asc")
            .expect("valid query");
        assert_eq!(query.search, "swap.vhdx");
        assert!(!query.descending);
        assert!(parse_query(None, None, "size", "desc").is_ok());
        let too_long = "a".repeat(201);
        for (search, eligibility, sort, order) in [
            (None, Some("all"), "size", "desc"),
            (None, Some("Protected"), "size", "desc"),
            (None, None, "name", "desc"),
            (None, None, "size", "random"),
            (Some(too_long.as_str()), None, "size", "desc"),
            (Some("a\u{0}b"), None, "size", "desc"),
            (Some("line\nbreak"), None, "size", "desc"),
        ] {
            assert_eq!(
                parse_query(search, eligibility, sort, order),
                Err(ScanError::InvalidArgument),
                "{search:?} {eligibility:?} {sort} {order}"
            );
        }
        assert!(parse_query(Some(&"á".repeat(200)), None, "risk", "desc").is_ok());
    }

    #[test]
    fn scan_errors_map_to_stable_codes() {
        let cases = [
            (ScanError::AlreadyRunning, "scanAlreadyRunning"),
            (ScanError::StaleSession, "staleSession"),
            (ScanError::InvalidArgument, "invalidArgument"),
            (ScanError::InProgress, "scanInProgress"),
            (ScanError::CleanupRunning, "cleanupRunning"),
            (ScanError::Internal, "internal"),
        ];
        for (error, code) in cases {
            let command = CommandError::from(error);
            assert_eq!(command.code, code);
            assert!(!command.message.is_empty());
        }
    }
}
