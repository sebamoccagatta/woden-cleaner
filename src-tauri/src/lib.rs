mod commands;
mod platform;
mod safety;
mod scanner;
mod system;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(commands::scan::new_manager())
        .invoke_handler(tauri::generate_handler![
            commands::system::get_system_overview,
            commands::scan::start_scan,
            commands::scan::get_scan_status,
            commands::scan::cancel_scan,
            commands::scan::get_scan_summary,
            commands::scan::get_scan_candidates,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
