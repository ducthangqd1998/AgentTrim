fn main() {
    let commands = tauri_build::AppManifest::new().commands(&[
        "get_settings",
        "pick_source",
        "save_settings",
        "start_scan",
        "cancel_scan",
        "get_snapshot",
        "list_entries",
        "plan_cleanup",
        "run_cleanup",
        "plan_retention",
        "review_retention",
        "run_retention",
        "simulate_retention",
        "save_retention",
        "save_project_rule",
        "save_automation",
        "save_pin",
        "run_auto_cleanup",
        "get_storage_history",
        "clear_storage_history",
        "list_cleanup_runs",
        "reveal_cleanup_backup",
        "get_recommendations",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands))
        .expect("Tauri build configuration must be valid");
}
