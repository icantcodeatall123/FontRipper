// Without this, Windows opens a console next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod failure;
mod payload;
mod state;

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // Opens links in the user's browser, because they would otherwise do nothing.
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let folder = match std::env::var_os("FONTRIPPER_DATA") {
                Some(folder) => folder.into(),
                None => app.path().app_data_dir()?,
            };
            app.manage(state::State::open(&folder));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_bases,
            commands::list_glyphs,
            commands::license_text,
            commands::base_font,
            commands::upload_font,
            commands::analyze_reference,
            commands::match_bases,
            commands::fit_axes,
            commands::edited_font,
            commands::check_font,
            commands::export_font,
            commands::list_projects,
            commands::save_project,
            commands::delete_project,
            commands::confirm_discard,
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
