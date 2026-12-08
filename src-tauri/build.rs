fn main() {
    let commands = &[
        "bootstrap",
        "start_job",
        "cancel_job",
        "confirm_close",
        "pick_folder",
        "open_output",
        "forget_token",
        "renderer_init",
        "renderer_ready",
        "renderer_frame",
        "renderer_fail",
    ];
    let manifest = tauri_build::AppManifest::new().commands(commands);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("Tauri build configuration");
}
