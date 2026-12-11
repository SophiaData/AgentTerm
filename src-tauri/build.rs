#[cfg(windows)]
#[path = "windows_manifest_plan.rs"]
mod windows_manifest_plan;

fn main() {
    #[cfg(windows)]
    embed_windows_manifest();

    #[cfg(not(windows))]
    tauri_build::build();
}

#[cfg(windows)]
fn embed_windows_manifest() {
    use windows_manifest_plan::{WindowsManifestPlan, windows_manifest_plan};

    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let plan = windows_manifest_plan(&target_env);
    let mut attributes = tauri_build::Attributes::new();
    if plan == WindowsManifestPlan::LinkerEmbed {
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
    }
    tauri_build::try_build(attributes).expect("failed to run tauri-build");

    if plan != WindowsManifestPlan::LinkerEmbed {
        return;
    }

    let manifest = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"),
    )
    .join("windows-app-manifest.xml");
    if !manifest.is_file() {
        panic!(
            "Windows manifest {} is missing; without Common Controls v6 the executable exits 0xC0000139",
            manifest.display()
        );
    }
    let path = manifest
        .to_str()
        .expect("windows manifest path must be unicode");
    println!("cargo:rerun-if-changed={path}");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{path}");
}
