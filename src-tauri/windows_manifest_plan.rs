//! How a Windows build receives the Common Controls v6 manifest.
//!
//! Exit code `0xC0000139` (`STATUS_ENTRYPOINT_NOT_FOUND`) is the loader
//! failing `TaskDialogIndirect` when that manifest is missing, so the
//! process ends before any window exists. Tauri's resource manifest is
//! linked only into application binaries. MSVC therefore replaces it with
//! a linker embed that also covers unit-test executables. Every other
//! Windows target keeps Tauri's default manifest: stripping it without the
//! MSVC linker flags leaves the GUI executable unable to start.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsManifestPlan {
    /// Leave `tauri-build`'s default application manifest on the binary.
    KeepTauriDefault,
    /// Drop the resource manifest and embed `windows-app-manifest.xml`.
    LinkerEmbed,
}

pub fn windows_manifest_plan(target_env: &str) -> WindowsManifestPlan {
    if target_env == "msvc" {
        WindowsManifestPlan::LinkerEmbed
    } else {
        WindowsManifestPlan::KeepTauriDefault
    }
}

pub fn manifest_declares_common_controls_v6(xml: &str) -> bool {
    xml.contains("name=\"Microsoft.Windows.Common-Controls\"")
        && xml.contains("version=\"6.0.0.0\"")
}

#[cfg(test)]
mod tests {
    use super::{WindowsManifestPlan, manifest_declares_common_controls_v6, windows_manifest_plan};

    #[test]
    fn msvc_embeds_and_other_windows_targets_keep_the_default() {
        assert_eq!(
            windows_manifest_plan("msvc"),
            WindowsManifestPlan::LinkerEmbed
        );
        assert_eq!(
            windows_manifest_plan("gnu"),
            WindowsManifestPlan::KeepTauriDefault
        );
        assert_eq!(
            windows_manifest_plan(""),
            WindowsManifestPlan::KeepTauriDefault
        );
    }

    #[test]
    fn checked_in_manifest_requests_common_controls_v6() {
        let xml = include_str!("windows-app-manifest.xml");
        assert!(manifest_declares_common_controls_v6(xml));
    }

    #[test]
    fn build_script_strips_the_resource_manifest_only_after_choosing_msvc() {
        let source = include_str!("build.rs");
        let gate = source
            .find("WindowsManifestPlan::LinkerEmbed")
            .expect("build.rs must branch on the manifest plan");
        let strip = source
            .find("new_without_app_manifest")
            .expect("msvc still replaces the resource manifest");
        assert!(
            gate < strip,
            "the resource manifest must stay in place until the MSVC embed is selected"
        );
        assert!(source.contains("windows_manifest_plan("));
    }
}
