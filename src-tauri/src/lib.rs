mod commands;
mod platform;
mod system;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::system::get_system_overview
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
