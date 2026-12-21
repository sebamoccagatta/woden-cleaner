mod activity;
mod cleanup;
mod commands;
mod platform;
mod safety;
mod scanner;
mod system;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Scans and cleanup executions share one gate: they never overlap.
    let gate = activity::Gate::new();
    let scans = commands::scan::new_manager(std::sync::Arc::clone(&gate));
    let cleanups = commands::cleanup::new_manager(&scans, gate);
    tauri::Builder::default()
        .manage(scans)
        .manage(cleanups)
        .manage(platform::windows::JournalStore::new())
        .invoke_handler(tauri::generate_handler![
            commands::system::get_system_overview,
            commands::scan::start_scan,
            commands::scan::get_scan_status,
            commands::scan::cancel_scan,
            commands::scan::get_scan_summary,
            commands::scan::get_scan_candidates,
            commands::cleanup::create_cleanup_plan,
            commands::cleanup::get_cleanup_plan,
            commands::cleanup::invalidate_cleanup_plan,
            commands::cleanup::simulate_cleanup,
            commands::cleanup::get_cleanup_execution,
            commands::cleanup::cancel_cleanup,
            commands::cleanup::get_cleanup_history,
            commands::cleanup::acknowledge_cleanup_run,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
