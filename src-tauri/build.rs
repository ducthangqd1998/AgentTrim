fn main() {
    let commands = tauri_build::AppManifest::new().commands(&[
        "get_settings",
        "pick_source",
        "save_settings",
        "start_scan",
        "cancel_scan",
        "get_snapshot",
        "list_entries",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands))
        .expect("Tauri build configuration must be valid");
}
