#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cleanup;
mod cleanup_plan;
mod error;
mod history;
mod recommendations;
mod retention;
mod scan;
mod settings;

use cleanup::{plan_cleanup, run_cleanup};
use history::{
    clear_storage_history, get_storage_history, list_cleanup_runs, reveal_cleanup_backup,
};
use recommendations::get_recommendations;
use retention::{
    plan_retention, review_retention, run_auto_cleanup, run_retention, simulate_retention,
};
use scan::{cancel_scan, get_snapshot, list_entries, start_scan};
use settings::{
    get_settings, pick_source, save_automation, save_pin, save_project_rule, save_retention,
    save_settings,
};
use tauri::Manager;

fn main() -> tauri::Result<()> {
    // WebKitGTK's DMABUF renderer can blur or double-composite rows on Ubuntu Wayland.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: Called at the very start of main() before spawning any threads.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let path = app.path().app_config_dir()?.join("settings.json");
            let home = app.path().home_dir()?;
            let store = settings::Store::new(path, home);
            let scans = scan::ScanState::default();
            let sources = store.sources().ok();
            scans.restore(
                app.path().app_cache_dir()?.join("snapshot.json"),
                sources.as_ref().map_or(0, |(revision, _)| *revision),
                sources.as_ref().map(|(_, sources)| sources.as_slice()),
            );
            // Without a usable database, history stays off and everything else works.
            app.manage(history::History::open(
                &app.path().app_data_dir()?.join("history.sqlite"),
            ));
            app.manage(store);
            app.manage(cleanup_plan::Plans::default());
            app.manage(scans);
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
            review_retention,
            run_retention,
            simulate_retention,
            save_retention,
            save_project_rule,
            save_automation,
            save_pin,
            run_auto_cleanup,
            get_storage_history,
            clear_storage_history,
            list_cleanup_runs,
            reveal_cleanup_backup,
            get_recommendations
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<scan::ScanState>().stop();
            }
        });
    Ok(())
}
