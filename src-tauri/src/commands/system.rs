use super::CommandError;
use crate::platform::windows::WindowsProbe;
use crate::system::{self, SystemOverview};

/// Read-only snapshot of the machine. The Win32 queries run on a blocking
/// thread so the UI and the async runtime are never held up.
#[tauri::command]
pub async fn get_system_overview() -> Result<SystemOverview, CommandError> {
    tauri::async_runtime::spawn_blocking(|| system::collect(&WindowsProbe))
        .await
        .map_err(|_| CommandError::internal())
}
