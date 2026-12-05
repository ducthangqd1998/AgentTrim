#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cleanup;
mod retention;
mod scan;
mod settings;

use cleanup::{plan_cleanup, run_cleanup};
use retention::{plan_retention, run_auto_cleanup, run_retention};
use scan::{cancel_scan, get_snapshot, list_entries, start_scan};
use settings::{
    get_settings, pick_source, save_automation, save_project_rule, save_retention, save_settings,
};
use tauri::Manager;

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let path = app.path().app_config_dir()?.join("settings.json");
            let home = app.path().home_dir()?;
            app.manage(settings::Store::new(path, home));
            app.manage(scan::ScanState::default());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            pick_source,
            save_settings,
            start_scan,
            cancel_scan,
            get_snapshot,
            list_entries,
            plan_cleanup,
            run_cleanup,
            plan_retention,
            run_retention,
            save_retention,
            save_project_rule,
            save_automation,
            run_auto_cleanup
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<scan::ScanState>().stop();
            }
        });
    Ok(())
}
