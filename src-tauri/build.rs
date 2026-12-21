fn main() {
    // Command allowlist is declared here as well as in capabilities.
    // Only `app_version` may be invoked by the frontend; there is no
    // shell, arbitrary filesystem, or arbitrary URL command.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["app_version"])),
    )
    .expect("failed to run tauri build script");
}
