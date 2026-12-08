// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use soapdb_core::ProfileStore;
use tauri::Manager;

mod commands;
mod secrets;
mod state;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let file = app.path().app_data_dir()?.join("connections.json");
            app.manage(state::AppState::new(ProfileStore::new(file)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_profiles,
            commands::save_profile,
            commands::delete_profile,
            commands::test_connection,
            commands::parse_connection_string,
            commands::format_connection_string,
            commands::connect,
            commands::disconnect,
            commands::databases,
            commands::objects,
            commands::columns,
            commands::indexes,
            commands::foreign_keys,
            commands::definition,
            commands::completion,
            commands::open_session,
            commands::close_session,
            commands::cancel,
            commands::set_database,
            commands::run,
            commands::table_page,
            commands::table_count,
            commands::preview_changes,
            commands::apply_changes,
            commands::compare,
            commands::compare_script,
            commands::compare_apply,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start soapdb");
}
