//! A guard for GStreamer's plugin registry. A plugin that failed to load once,
//! for example in a process without the runtime's libraries, stays marked as
//! broken until its file changes. The worker gives such plugins of its own
//! plugin directories one more scan.

use gstreamer as gst;
use std::path::PathBuf;

/// What the rescan did: the plugin files it gave another scan, and those still broken.
pub struct Rescan {
    pub plugins: Vec<String>,
    pub still_broken: Vec<String>,
}

fn broken(dirs: &[PathBuf]) -> Vec<gst::Plugin> {
    gst::Registry::get().plugins().into_iter()
        .filter(|plugin| plugin.plugin_flags().contains(gst::PluginFlags::BLACKLISTED))
        .filter(|plugin| plugin.filename().is_some_and(|file| dirs.iter().any(|dir| file.starts_with(dir))))
        .collect()
}

fn names(plugins: &[gst::Plugin]) -> Vec<String> {
    plugins.iter().filter_map(|plugin| plugin.filename())
        .filter_map(|file| file.file_name().map(|name| name.to_string_lossy().into_owned())).collect()
}

/// Removes the broken entries of plugins in `dirs` and has `scan` look again.
pub fn rescan_broken(dirs: &[PathBuf], scan: impl FnOnce()) -> Option<Rescan> {
    let found = broken(dirs);
    if found.is_empty() { return None; }
    let registry = gst::Registry::get();
    for plugin in &found { registry.remove_plugin(plugin); }
    scan();
    Some(Rescan { plugins: names(&found), still_broken: names(&broken(dirs)) })
}

/// The registry file the app gave the worker, never GStreamer's shared default.
pub fn own_registry() -> Option<PathBuf> {
    ["GST_REGISTRY_1_0", "GST_REGISTRY"].into_iter().find_map(std::env::var_os).map(PathBuf::from)
}

/// The plugin directories the worker was given. GStreamer takes
/// GST_PLUGIN_PATH_1_0 and GST_PLUGIN_PATH both.
pub fn plugin_dirs() -> Vec<PathBuf> {
    ["GST_PLUGIN_PATH_1_0", "GST_PLUGIN_PATH"].into_iter().filter_map(std::env::var_os)
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_that_failed_to_load_gets_one_more_scan() {
        gst::init().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dirs = vec![dir.path().to_path_buf()];
        std::fs::write(dir.path().join("libgstbroken.so"), b"not a library").unwrap();
        gst::Registry::get().scan_path(dir.path());
        let before = broken(&dirs);
        assert_eq!(before.len(), 1);
        let rescan = rescan_broken(&dirs, || { gst::Registry::get().scan_path(dir.path()); }).unwrap();
        assert_eq!(rescan.plugins, ["libgstbroken.so"]);
        // The file is still not a library: a new scan, not the old entry, finds it broken again.
        let after = broken(&dirs);
        assert_eq!(after.len(), 1);
        assert_ne!(after[0], before[0]);
        assert_eq!(rescan.still_broken, rescan.plugins);
        assert!(rescan_broken(&[std::env::temp_dir().join("no-such-plugins")], || {}).is_none());
    }
}
