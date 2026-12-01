use serde::{Deserialize, Serialize};
use std::{env, fs, io::{self, Write}, path::{Path, PathBuf}};

#[derive(Deserialize, Serialize)]
pub struct Session {
    client_id: String,
    pub refresh_token: String,
    #[serde(default)]
    pub catalog_key: Option<String>,
}

/// The extensions of the files kept next to the session file.
pub(super) const PREFERENCES: &str = "preferences.json";
pub(super) const PCS: &str = "pc.json";
pub(super) const CLOUD_CATALOG: &str = "cloud-catalog.json";
/// The marks of a move from an older directory: done, and signed out while
/// it waits to be tried again, so the older sign-in must not come back.
const MIGRATED: &str = "migrated";
const SIGNED_OUT: &str = "signed-out";

/// A move from an older directory failed in this run and waits for the next.
static MIGRATION_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn path() -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("ALLY_SESSION_FILE").filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    let root = if cfg!(target_os = "windows") {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        env::var_os("XDG_STATE_HOME").filter(|root| !root.is_empty()).map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
    };
    root.map(|root| root.join("ally-remote-play/session.json"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Application state directory unavailable"))
}

/// The directory of Playwake's state files, the session file's directory.
pub fn state_dir() -> io::Result<PathBuf> {
    path()?.parent().map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Application state directory unavailable"))
}

pub fn load(client_id: &str) -> io::Result<Option<Session>> {
    let path = path()?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || metadata.len() > 64 * 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid session file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Session file is accessible to other users"));
        }
    }
    let session: Session = serde_json::from_reader(fs::File::open(path)?)?;
    Ok((session.client_id == client_id && !session.refresh_token.is_empty()).then_some(session))
}

pub fn save(client_id: &str, refresh_token: &str, catalog_key: &str) -> io::Result<()> {
    write_json(path()?, &Session { client_id: client_id.into(), refresh_token: refresh_token.into(),
        catalog_key: Some(catalog_key.into()) })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    System,
    English,
    Russian,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub lsfg_enabled: bool,
    pub lsfg_performance: bool,
    pub lsfg_flow_percent: u8,
    pub lanczos_upscale: bool,
    /// Client-side interpolation of a PC stream on supported Apple hardware.
    pub frame_interpolation: bool,
    pub height: u32,
    pub bitrate_mbps: u32,
    /// The bitrate asked from a PC, in Mbit/s, 0 for Auto (see
    /// `pc::bitrate_kbps`). A PC is on the local network, which carries far
    /// more than a cloud stream needs.
    #[serde(rename = "pc_bitrate")]
    pub pc_bitrate_mbps: u32,
    /// The PC bitrate as files from before Auto saved it: 20 for anyone who
    /// never changed it. Read, never written.
    #[serde(rename = "pc_bitrate_mbps", skip_serializing)]
    old_pc_bitrate_mbps: Option<u32>,
    /// The PC stream's frame rate, 0 for the screen's own (Auto).
    pub pc_fps: u32,
    /// What the statistics overlay shows when a stream starts.
    pub stats: StatsMode,
    /// The on/off switch files from before `stats` saved: on is Compact.
    /// Read, never written.
    #[serde(rename = "compact_stats", skip_serializing)]
    old_compact_stats: Option<bool>,
    pub auto_connect: bool,
    pub xbox_palette: bool,
    pub language: Language,
    pub volume: u32,
    pub mute: bool,
    /// How long incoming media waits for late packets, in milliseconds.
    pub jitter_ms: u32,
    /// HDR for PC streams, where the screen shows it and the PC encodes it.
    pub pc_hdr: bool,
    /// The height of a PC stream, 0 for the screen's own. A smaller stream is
    /// scaled up to the screen by SteamOS, with the filter chosen there.
    pub pc_stream_height: u32,
    /// Whether Xbox audio waits for the video it belongs to. Off, the audio
    /// plays as it arrives, as in Moonlight: no wait, lips may lead or lag.
    pub audio_video_sync: bool,
    /// When a client shows decoded frames, the same on every client.
    pub frame_pacing: crate::pacing::FramePacing,
    pub stream_shortcuts: crate::shortcuts::Bindings,
}

/// What the statistics overlay shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatsMode {
    #[default]
    Off,
    Compact,
    Detailed,
}

/// The PC frame rates the settings offer, 0 for the screen's own.
pub const PC_FPS_CHOICES: [u32; 3] = [0, 60, 120];

/// The stream heights besides the screen's that the settings offer for a PC.
/// The PC's virtual display takes any of them.
pub const PC_STREAM_HEIGHTS: [u32; 9] = [2160, 1440, 1200, 1080, 900, 800, 720, 600, 540];

/// The PC stream height one step down (`direction` 1) or up (-1) on a screen
/// `screen` pixels high, stopping at the ends; 0 is the screen's own height.
pub fn next_pc_stream_height(current: u32, direction: isize, screen: u32) -> u32 {
    // From the largest picture to the smallest, with the screen in its place.
    let mut choices: Vec<(u32, u32)> = PC_STREAM_HEIGHTS.into_iter().filter(|height| *height != screen)
        .map(|height| (height, height)).chain([(screen, 0)]).collect();
    choices.sort_by(|a, b| b.0.cmp(&a.0));
    let index = choices.iter().position(|(_, choice)| *choice == current)
        .unwrap_or_else(|| choices.iter().position(|(_, choice)| *choice == 0).unwrap_or(0));
    choices[(index as isize + direction).clamp(0, choices.len() as isize - 1) as usize].1
}

/// The jitter buffer lengths the settings offer, in milliseconds, 0 for none:
/// how long an Xbox stream's media waits for late packets.
pub const JITTER_CHOICES: [u32; 10] = [0, 5, 10, 15, 20, 25, 30, 50, 100, 150];
/// Live on an iPhone XS and 15 Pro, 10 ms cost ~0.3 ms over none and cut
/// render stalls by a third; 50 ms added ~33 ms and still froze up to ~0.5 s.
pub const DEFAULT_JITTER_MS: u32 = 10;
/// The Xbox stream height when none is saved.
pub const DEFAULT_XBOX_HEIGHT: u32 = 1080;

impl Default for Preferences {
    fn default() -> Self {
        Self { lsfg_enabled: false, lsfg_performance: true, lsfg_flow_percent: 100,
            lanczos_upscale: false, frame_interpolation: false,
            height: DEFAULT_XBOX_HEIGHT, bitrate_mbps: 20, pc_bitrate_mbps: 0, old_pc_bitrate_mbps: None, pc_fps: 0,
            stats: StatsMode::Off, old_compact_stats: None,
            auto_connect: false, xbox_palette: false, language: Language::System, volume: 100, mute: false,
            jitter_ms: DEFAULT_JITTER_MS, pc_hdr: true, pc_stream_height: 0, audio_video_sync: false,
            frame_pacing: crate::pacing::FramePacing::LowestLatency,
            stream_shortcuts: crate::shortcuts::Bindings::default() }
    }
}

impl Preferences {
    /// The console's answer as the client applies it: with the audio in a
    /// stream of its own unless audio waits for video.
    pub fn xbox_answer(self, answer: &str) -> String {
        if self.audio_video_sync { answer.to_string() } else { crate::sdp::separate_audio_stream(answer) }
    }

    /// The bitrate an Xbox stream asks for: a console's at most the setting,
    /// a cloud stream's none, as the cloud picks its own.
    pub fn xbox_bitrate_kbps(self, cloud: bool) -> Option<u32> {
        (!cloud).then_some(self.bitrate_mbps * 1000)
    }

    pub fn lsfg_flow_scale(self) -> &'static str {
        if self.lsfg_flow_percent == 75 { "0.75" } else { "1.0" }
    }

    pub fn russian(self) -> bool {
        match self.language {
            Language::Russian => true,
            Language::English => false,
            Language::System => {
                #[cfg(target_os = "linux")]
                let steam = steam_interface_language();
                #[cfg(not(target_os = "linux"))]
                let steam = None;
                let locales = ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"].into_iter()
                    .filter_map(|var| env::var(var).ok());
                system_is_russian(steam, locales)
            }
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn steam_language(registry: &str) -> Option<&str> {
    registry.lines().find_map(|line| {
        let (key, rest) = line.trim_start().strip_prefix('"')?.split_once('"')?;
        if !key.eq_ignore_ascii_case("language") {
            return None;
        }
        let (language, _) = rest.trim_start().strip_prefix('"')?.split_once('"')?;
        (!language.is_empty()).then_some(language)
    })
}

fn system_is_russian(steam: Option<&str>, locales: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
    if let Some(language) = steam {
        return language.eq_ignore_ascii_case("russian");
    }
    locales.into_iter().find(|value| !value.as_ref().is_empty())
        .is_some_and(|value| value.as_ref().split(['_', '-', '.', '@', ':'])
            .next().is_some_and(|language| language.eq_ignore_ascii_case("ru")))
}

#[cfg(target_os = "linux")]
fn steam_interface_language() -> Option<&'static str> {
    // The UI reads this preference while rendering. Steam's language is read
    // once per process; relaunch Playwake after changing it in Steam.
    static STEAM_LANGUAGE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    STEAM_LANGUAGE.get_or_init(|| {
        let home = PathBuf::from(env::var_os("HOME").filter(|home| !home.is_empty())?);
        let registry = steam_registry_path(&home)?;
        let contents = fs::read(registry).ok()?;
        let contents = String::from_utf8_lossy(&contents);
        steam_language(&contents).map(str::to_owned)
    }).as_deref()
}

#[cfg(any(target_os = "linux", test))]
fn steam_registry_path(home: &Path) -> Option<PathBuf> {
    [".steam/registry.vdf", ".local/share/Steam/registry.vdf"]
        .map(|registry| home.join(registry))
        .into_iter().find(|path| path.is_file())
}

pub fn load_preferences() -> Preferences {
    normalized(path().ok()
        .and_then(|path| fs::File::open(path.with_extension(PREFERENCES)).ok())
        .and_then(|file| serde_json::from_reader(file).ok())
        .unwrap_or_default())
}

/// Saved preferences brought within what the settings offer.
fn normalized(mut prefs: Preferences) -> Preferences {
    if let Some(old) = prefs.old_pc_bitrate_mbps.take() { prefs.pc_bitrate_mbps = if old == 20 { 0 } else { old }; }
    if prefs.old_compact_stats.take() == Some(true) && prefs.stats == StatsMode::Off { prefs.stats = StatsMode::Compact; }
    if !PC_FPS_CHOICES.contains(&prefs.pc_fps) { prefs.pc_fps = 0; }
    prefs.height = supported_stream_height(prefs.height);
    prefs.bitrate_mbps = next_xbox_bitrate(prefs.bitrate_mbps, 0);
    prefs.pc_bitrate_mbps = next_pc_bitrate(prefs.pc_bitrate_mbps, 0);
    if !PC_STREAM_HEIGHTS.contains(&prefs.pc_stream_height) { prefs.pc_stream_height = 0; }
    prefs.volume = prefs.volume.min(100);
    prefs.jitter_ms = nearest_jitter(prefs.jitter_ms);
    prefs.stream_shortcuts = prefs.stream_shortcuts.normalized();
    prefs
}

/// The jitter buffer one step up (`direction` 1) or down (-1), stopping at the ends.
pub fn next_jitter(current: u32, direction: isize) -> u32 {
    let index = JITTER_CHOICES.iter().position(|choice| *choice == current)
        .unwrap_or_else(|| JITTER_CHOICES.iter().position(|choice| *choice == DEFAULT_JITTER_MS).unwrap_or(0));
    JITTER_CHOICES[(index as isize + direction).clamp(0, JITTER_CHOICES.len() as isize - 1) as usize]
}

/// The Xbox bitrates the settings offer, in Mbit/s: from the lowest to the
/// highest in steps.
pub const XBOX_BITRATE_MIN: u32 = 5;
pub const XBOX_BITRATE_MAX: u32 = 40;
pub const XBOX_BITRATE_STEP: u32 = 5;

/// The Xbox bitrate `steps` steps up or down, within what the settings offer.
pub fn next_xbox_bitrate(current: u32, steps: isize) -> u32 {
    (current as isize + XBOX_BITRATE_STEP as isize * steps)
        .clamp(XBOX_BITRATE_MIN as isize, XBOX_BITRATE_MAX as isize) as u32
}

/// The PC bitrate `steps` steps of 5 Mbit/s up or down, within 5 to 150,
/// with Auto (0) below 5.
pub fn next_pc_bitrate(current: u32, steps: isize) -> u32 {
    match (current as isize + 5 * steps).clamp(0, 150) as u32 {
        0 => 0,
        set => set.max(5),
    }
}

/// The offered jitter buffer length closest to `saved`.
pub fn nearest_jitter(saved: u32) -> u32 {
    JITTER_CHOICES.into_iter().min_by_key(|choice| choice.abs_diff(saved)).unwrap_or(DEFAULT_JITTER_MS)
}

/// The jitter buffer as the settings show it.
pub fn jitter_label(ms: u32, russian: bool) -> String {
    match (ms, russian) {
        (0, true) => "Выкл".into(),
        (0, false) => "Off".into(),
        (ms, true) => format!("{ms} мс"),
        (ms, false) => format!("{ms} ms"),
    }
}

fn supported_stream_height(saved: u32) -> u32 {
    // The retired 800p and 900p aliases could leave Xbox at 1440p.
    match saved {
        720 | 800 | 900 => 720,
        1440 => 1440,
        _ => DEFAULT_XBOX_HEIGHT,
    }
}

/// Settings a client kept outside the core before, each `None` when it was
/// never set there; see [`adopt`].
/// A field this does not know is refused, so a client never forgets a
/// setting the core did not take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OldSettings {
    pub xbox_height: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub stats: Option<StatsMode>,
    pub pc_stream_height: Option<u32>,
    pub pc_fps: Option<u32>,
    pub pc_bitrate_mbps: Option<u32>,
    pub pc_hdr_off: Option<bool>,
}

impl OldSettings {
    /// `prefs` with each setting that was set, brought within what the
    /// settings offer; the others stay.
    pub fn applied(self, mut prefs: Preferences) -> Preferences {
        if let Some(height) = self.xbox_height { prefs.height = height; }
        if let Some(ms) = self.jitter_ms { prefs.jitter_ms = ms; }
        if let Some(stats) = self.stats { prefs.stats = stats; }
        if let Some(height) = self.pc_stream_height { prefs.pc_stream_height = height; }
        if let Some(fps) = self.pc_fps { prefs.pc_fps = fps; }
        if let Some(mbps) = self.pc_bitrate_mbps { prefs.pc_bitrate_mbps = mbps; }
        if let Some(off) = self.pc_hdr_off { prefs.pc_hdr = !off; }
        normalized(prefs)
    }
}

/// `prefs` with the fields `patch` names set to its values, brought within
/// what the settings offer; `None` when `patch` is no object or a value does
/// not fit its field.
pub fn patched(prefs: Preferences, patch: &serde_json::Value) -> Option<Preferences> {
    let mut value = serde_json::to_value(prefs).ok()?;
    let (Some(fields), Some(changes)) = (value.as_object_mut(), patch.as_object()) else { return None };
    for (key, change) in changes {
        fields.insert(key.clone(), change.clone());
    }
    serde_json::from_value(value).ok().map(normalized)
}

/// Saves the saved preferences with `patch` (see [`patched`]) applied.
pub fn update(patch: &serde_json::Value) -> io::Result<Preferences> {
    let prefs = patched(load_preferences(), patch)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "preferences patch"))?;
    save_preferences(prefs)?;
    Ok(prefs)
}

/// Saves the saved preferences with `old` taken in. The client forgets its
/// own copies only once this succeeds, so a failed save loses nothing.
pub fn adopt(old: OldSettings) -> io::Result<()> {
    save_preferences(old.applied(load_preferences()))
}

pub fn save_preferences(prefs: Preferences) -> io::Result<()> {
    write_json(path()?.with_extension(PREFERENCES), &prefs)
}

pub(super) fn write_json(path: PathBuf, data: &impl Serialize) -> io::Result<()> {
    let parent = parent_dir(&path);
    create_private_dir(parent)?;
    let file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(file.as_file(), data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn parent_dir(path: &Path) -> &Path {
    path.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."))
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// What [`migrate_from`] did with the state kept in an older directory.
#[derive(Debug, Default, PartialEq)]
pub struct Migration {
    pub moved: usize,
    /// The files left where they were because they could not be read, such as
    /// one iCloud has moved to the cloud.
    pub kept: Vec<String>,
}

/// Moves the session file and the files kept next to it from `old_dir` to
/// the session's directory, once. A file is copied, checked and only then
/// removed from `old_dir`; a file that cannot be read stays there, and a file
/// already in the session's directory wins. Once done, `old_dir` is not read
/// again, so a file kept there cannot bring back a sign-in later. A file that
/// cannot be written, on a full disk say, stays too, but the migration is not
/// done: it fails, and the next launch tries again.
pub fn migrate_from(old_dir: &Path) -> io::Result<Migration> {
    migrate_remembered(old_dir, &path()?, read_local, write_checked)
}

fn migrate_remembered(old_dir: &Path, session: &Path, read: impl Fn(&Path) -> io::Result<Vec<u8>>,
    write: impl Fn(&Path, &[u8]) -> io::Result<()>) -> io::Result<Migration> {
    let result = migrate(old_dir, session, read, write);
    MIGRATION_PENDING.store(result.is_err(), std::sync::atomic::Ordering::Relaxed);
    result
}

fn migrate(old_dir: &Path, session: &Path, read: impl Fn(&Path) -> io::Result<Vec<u8>>,
    write: impl Fn(&Path, &[u8]) -> io::Result<()>) -> io::Result<Migration> {
    let mut migration = Migration::default();
    let done = session.with_extension(MIGRATED);
    if fs::symlink_metadata(&done).is_ok() {
        return Ok(migration);
    }
    let new_dir = parent_dir(session);
    create_private_dir(new_dir)?;
    if fs::canonicalize(old_dir).ok() == fs::canonicalize(new_dir).ok() {
        return Ok(migration);
    }
    let mut write_error = None;
    let files = [session.to_path_buf(), session.with_extension(PREFERENCES), session.with_extension(PCS),
        session.with_extension(CLOUD_CATALOG)];
    for new in files {
        let Some(name) = new.file_name() else { continue };
        let old = old_dir.join(name);
        let name = name.to_string_lossy().into_owned();
        match fs::symlink_metadata(&old) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            _ => {}
        }
        if new == session && fs::symlink_metadata(session.with_extension(SIGNED_OUT)).is_ok() {
            crate::journal::record("state_migration", serde_json::json!({"file": name, "result": "signed_out"}));
            continue;
        }
        if fs::symlink_metadata(&new).is_ok() {
            // Copied before, by a launch that stopped short of removing it.
            let copied = read(&old).is_ok_and(|bytes| fs::read(&new).is_ok_and(|kept| kept == bytes));
            let removed = copied && fs::remove_file(&old).is_ok();
            crate::journal::record("state_migration", serde_json::json!({"file": name, "result": "superseded",
                "removed": removed}));
            continue;
        }
        let bytes = match read(&old) {
            Ok(bytes) => bytes,
            Err(error) => {
                crate::journal::record("state_migration", serde_json::json!({"file": name, "result": "kept",
                    "error": error.to_string()}));
                migration.kept.push(name);
                continue;
            }
        };
        if let Err(error) = write(&new, &bytes) {
            crate::journal::record("state_migration", serde_json::json!({"file": name, "result": "not_written",
                "error": error.to_string()}));
            write_error.get_or_insert(error);
            continue;
        }
        migration.moved += 1;
        let removed = fs::remove_file(&old);
        crate::journal::record("state_migration", serde_json::json!({"file": name, "result": "moved",
            "removed": removed.is_ok()}));
    }
    if let Some(error) = write_error {
        return Err(error);
    }
    fs::File::create(done)?;
    let _ = fs::remove_file(session.with_extension(SIGNED_OUT));
    Ok(migration)
}

/// Writes `bytes` to `new` through a private temporary file, which replaces
/// nothing and only becomes `new` once it reads back the same.
fn write_checked(new: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(parent_dir(new))?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if fs::read(file.path())? != bytes {
        return Err(io::Error::other("the copy reads back different"));
    }
    file.persist_noclobber(new).map_err(|error| error.error)?;
    Ok(())
}

/// The bytes of a regular file that is on this disk. A file iCloud has moved
/// to the cloud is not read: that would wait for a download, or fail.
fn read_local(path: &Path) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
    }
    if dataless(&metadata) {
        return Err(io::Error::other("only in iCloud (dataless)"));
    }
    fs::read(path)
}

fn dataless(metadata: &fs::Metadata) -> bool {
    const SF_DATALESS: u32 = 0x4000_0000;
    #[cfg(target_os = "macos")]
    return std::os::macos::fs::MetadataExt::st_flags(metadata) & SF_DATALESS != 0;
    #[cfg(target_os = "ios")]
    return std::os::ios::fs::MetadataExt::st_flags(metadata) & SF_DATALESS != 0;
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    {
        let _ = (metadata, SF_DATALESS);
        false
    }
}

pub fn clear() -> io::Result<()> {
    clear_remembered(&path()?)
}

fn clear_remembered(session: &Path) -> io::Result<()> {
    clear_at(session, MIGRATION_PENDING.load(std::sync::atomic::Ordering::Relaxed))
}

/// Removes the sign-in. With a move from an older directory still to be
/// tried again, it first marks that the older sign-in must stay there; if
/// the mark cannot be written, the sign-in stays and the error says so.
fn clear_at(session: &Path, migration_pending: bool) -> io::Result<()> {
    if migration_pending && fs::symlink_metadata(session.with_extension(MIGRATED)).is_err() {
        fs::File::create(session.with_extension(SIGNED_OUT))?;
    }
    match fs::remove_file(session) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_interface_language_precedes_the_locale() {
        let russian = r#"
            "Registry"
            {
                "language"      "russian"
            }
        "#;
        let english = r#""Language" "english""#;
        assert!(system_is_russian(steam_language(russian), ["en_US.UTF-8"]));
        assert!(!system_is_russian(steam_language(english), ["ru_RU.UTF-8"]));
        assert!(system_is_russian(None, ["", "", "ru_RU.UTF-8", ""]));
        assert!(!system_is_russian(None, ["", "", "", ""]));
        assert!(system_is_russian(None, ["", "", "", "ru:en"]));
        assert!(!system_is_russian(None, ["C", "ru_RU.UTF-8", "", ""]));
        assert_eq!(steam_language(r#"// "language" "russian""#), None);
        assert_eq!(steam_language(r#""language" """#), None);
    }

    #[test]
    fn steam_registry_has_two_locations_in_priority_order() {
        let home = tempfile::tempdir().unwrap();
        let primary = home.path().join(".steam/registry.vdf");
        let fallback = home.path().join(".local/share/Steam/registry.vdf");
        assert_eq!(steam_registry_path(home.path()), None);
        fs::create_dir_all(fallback.parent().unwrap()).unwrap();
        fs::write(&fallback, "").unwrap();
        assert_eq!(steam_registry_path(home.path()), Some(fallback));
        fs::create_dir_all(primary.parent().unwrap()).unwrap();
        fs::write(&primary, "").unwrap();
        assert_eq!(steam_registry_path(home.path()), Some(primary));
    }

    fn state(names: &[&str]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("Documents");
        fs::create_dir(&old).unwrap();
        for name in names {
            fs::write(old.join(name), format!("old {name}")).unwrap();
        }
        let session = root.path().join("Application Support/app/playwake-session.json");
        (root, old, session)
    }

    fn never_read(path: &Path) -> io::Result<Vec<u8>> {
        panic!("read {}", path.display())
    }

    const STATE: [&str; 4] = ["playwake-session.json", "playwake-session.preferences.json",
        "playwake-session.pc.json", "playwake-session.cloud-catalog.json"];

    #[test]
    fn old_settings_read_the_keys_the_ios_client_sends() {
        // The JSON OldSettings.swift builds (OldSettingsTests): every field.
        let ios = r#"{"xbox_height":1440,"jitter_ms":150,"stats":"detailed","pc_stream_height":720,"pc_fps":120,
            "pc_bitrate_mbps":80,"pc_hdr_off":true}"#;
        let old: OldSettings = serde_json::from_str(ios).unwrap();
        assert_eq!(old, OldSettings { xbox_height: Some(1440), jitter_ms: Some(150), stats: Some(StatsMode::Detailed),
            pc_stream_height: Some(720), pc_fps: Some(120), pc_bitrate_mbps: Some(80), pc_hdr_off: Some(true) });
        assert!(serde_json::from_str::<OldSettings>(r#"{"xbox_heigth":1440}"#).is_err());
    }

    #[test]
    fn a_patch_sets_the_fields_it_names_within_the_settings() {
        let saved = Preferences { jitter_ms: 30, ..Preferences::default() };
        let prefs = patched(saved, &serde_json::json!({"bitrate_mbps": 90, "stats": "compact"})).unwrap();
        assert_eq!((prefs.bitrate_mbps, prefs.stats, prefs.jitter_ms), (40, StatsMode::Compact, 30));
        assert!(patched(saved, &serde_json::json!({"stats": "loud"})).is_none());
        assert!(patched(saved, &serde_json::json!([1])).is_none());
    }

    #[test]
    fn old_settings_take_the_place_of_the_saved_ones_they_name() {
        let saved = Preferences { frame_pacing: crate::pacing::FramePacing::Smoothest, jitter_ms: 30,
            ..Preferences::default() };
        let old = OldSettings { xbox_height: Some(1440), jitter_ms: Some(150), stats: Some(StatsMode::Detailed),
            pc_stream_height: Some(720), pc_fps: Some(120), pc_bitrate_mbps: Some(80), pc_hdr_off: Some(true) };
        let prefs = old.applied(saved);
        assert_eq!((prefs.height, prefs.jitter_ms, prefs.stats), (1440, 150, StatsMode::Detailed));
        assert_eq!((prefs.pc_stream_height, prefs.pc_fps, prefs.pc_bitrate_mbps, prefs.pc_hdr), (720, 120, 80, false));
        // What the old settings do not name stays as saved.
        assert_eq!(prefs.frame_pacing, crate::pacing::FramePacing::Smoothest);
        assert_eq!(OldSettings::default().applied(saved), saved);
        // Values the settings do not offer are brought within them.
        let odd = OldSettings { xbox_height: Some(900), jitter_ms: Some(7), pc_fps: Some(90), ..OldSettings::default() };
        let prefs = odd.applied(saved);
        assert_eq!((prefs.height, prefs.jitter_ms, prefs.pc_fps), (720, 5, 0));
    }

    #[test]
    fn the_old_compact_switch_reads_as_compact_statistics() {
        let prefs = normalized(serde_json::from_str(r#"{"compact_stats":true}"#).unwrap());
        assert_eq!(prefs.stats, StatsMode::Compact);
        let prefs = normalized(serde_json::from_str(r#"{"compact_stats":false}"#).unwrap());
        assert_eq!(prefs.stats, StatsMode::Off);
        let saved = serde_json::to_value(prefs).unwrap();
        assert!(saved.get("compact_stats").is_none() && saved["stats"] == "off");
    }

    #[test]
    fn the_xbox_default_height_is_the_resolution_default() {
        assert_eq!(crate::xbox::Resolution::default().dimensions().1, DEFAULT_XBOX_HEIGHT);
    }

    #[test]
    fn the_xbox_bitrate_steps_within_what_the_settings_offer() {
        assert_eq!(next_xbox_bitrate(20, 1), 25);
        assert_eq!(next_xbox_bitrate(40, 1), 40);
        assert_eq!(next_xbox_bitrate(5, -1), 5);
        assert_eq!(next_xbox_bitrate(3, 0), 5);
        assert_eq!(next_xbox_bitrate(90, 0), 40);
    }

    #[test]
    fn a_cloud_stream_asks_for_no_bitrate() {
        let prefs = Preferences { bitrate_mbps: 30, ..Preferences::default() };
        assert_eq!(prefs.xbox_bitrate_kbps(false), Some(30_000));
        assert_eq!(prefs.xbox_bitrate_kbps(true), None);
    }

    #[test]
    fn audio_plays_on_its_own_unless_synchronized() {
        let answer = "m=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=msid:s a\r\nm=video 9 UDP/TLS/RTP/SAVPF 102\r\na=msid:s v";
        let saved: Preferences = serde_json::from_str("{}").unwrap();
        assert!(!saved.audio_video_sync);
        assert!(saved.xbox_answer(answer).contains("a=msid:playwake-audio a"));
        let synchronized = Preferences { audio_video_sync: true, ..saved };
        assert_eq!(synchronized.xbox_answer(answer), answer);
    }

    #[test]
    fn frame_pacing_defaults_to_the_lowest_latency() {
        let saved: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(saved.frame_pacing, crate::pacing::FramePacing::LowestLatency);
        let saved: Preferences = serde_json::from_str(r#"{"frame_pacing":"smoothest"}"#).unwrap();
        assert_eq!(saved.frame_pacing, crate::pacing::FramePacing::Smoothest);
    }

    #[test]
    fn migration_moves_the_state_files_privately_and_leaves_the_others() {
        let (_root, old, session) = state(&[&STATE[..], &["lab.log", "ui-snapshot.png", "notes.json"]].concat());
        fs::create_dir(old.join("covers")).unwrap();
        let migration = migrate(&old, &session, read_local, write_checked).unwrap();
        assert_eq!(migration, Migration { moved: 4, kept: vec![] });
        let new = session.parent().unwrap();
        for name in STATE {
            assert_eq!(fs::read_to_string(new.join(name)).unwrap(), format!("old {name}"));
            assert!(!old.join(name).exists(), "{name} stayed in the old directory");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(fs::metadata(new.join(name)).unwrap().permissions().mode() & 0o777, 0o600, "{name}");
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(new).unwrap().permissions().mode() & 0o777, 0o700);
        }
        for name in ["lab.log", "ui-snapshot.png", "notes.json", "covers"] {
            assert!(old.join(name).exists(), "{name} was moved");
        }
        let mut left: Vec<_> = fs::read_dir(new).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left.len(), STATE.len() + 1, "{left:?}");
    }

    #[test]
    fn a_file_that_cannot_be_read_stays_and_the_rest_moves() {
        let (_root, old, session) = state(&STATE);
        let read = |path: &Path| if path.ends_with("playwake-session.json") {
            Err(io::Error::from_raw_os_error(11))
        } else {
            fs::read(path)
        };
        let migration = migrate(&old, &session, read, write_checked).unwrap();
        assert_eq!(migration, Migration { moved: 3, kept: vec!["playwake-session.json".into()] });
        assert_eq!(fs::read_to_string(old.join("playwake-session.json")).unwrap(), "old playwake-session.json");
        assert!(!session.exists());
        assert!(session.with_extension(PCS).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed_and_stays() {
        let (root, old, session) = state(&[]);
        fs::write(root.path().join("elsewhere"), "secret").unwrap();
        std::os::unix::fs::symlink(root.path().join("elsewhere"), old.join("playwake-session.pc.json")).unwrap();
        assert_eq!(migrate(&old, &session, read_local, write_checked).unwrap().kept, vec!["playwake-session.pc.json".to_string()]);
        assert!(!session.with_extension(PCS).exists());
        assert_eq!(fs::read_link(old.join("playwake-session.pc.json")).unwrap(), root.path().join("elsewhere"));
    }

    #[test]
    fn the_migration_runs_once_so_a_kept_file_cannot_sign_in_again() {
        let (_root, old, session) = state(&STATE);
        let unreadable = |path: &Path| if path.ends_with("playwake-session.json") {
            Err(io::Error::from_raw_os_error(11))
        } else {
            fs::read(path)
        };
        migrate(&old, &session, unreadable, write_checked).unwrap();
        fs::write(old.join("playwake-session.pc.json"), "later").unwrap();
        assert_eq!(migrate(&old, &session, never_read, write_checked).unwrap(), Migration::default());
        assert!(!session.exists());
        assert_eq!(fs::read_to_string(old.join("playwake-session.pc.json")).unwrap(), "later");
    }

    #[test]
    fn a_file_already_in_the_new_directory_wins_and_the_old_one_goes_only_if_the_same() {
        let (_root, old, session) = state(&["playwake-session.pc.json", "playwake-session.preferences.json"]);
        fs::create_dir_all(session.parent().unwrap()).unwrap();
        fs::write(session.with_extension(PCS), "").unwrap();
        fs::write(session.with_extension(PREFERENCES), "old playwake-session.preferences.json").unwrap();
        assert_eq!(migrate(&old, &session, read_local, write_checked).unwrap(), Migration::default());
        assert_eq!(fs::read_to_string(session.with_extension(PCS)).unwrap(), "");
        assert_eq!(fs::read_to_string(old.join("playwake-session.pc.json")).unwrap(), "old playwake-session.pc.json");
        assert!(!old.join("playwake-session.preferences.json").exists());
    }

    #[test]
    fn a_file_that_cannot_be_written_stays_and_the_next_launch_moves_it() {
        let (_root, old, session) = state(&STATE);
        let disk_full = |path: &Path, bytes: &[u8]| if path.ends_with("playwake-session.pc.json") {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        } else {
            write_checked(path, bytes)
        };
        assert!(migrate(&old, &session, read_local, disk_full).is_err());
        assert_eq!(fs::read_to_string(old.join("playwake-session.pc.json")).unwrap(), "old playwake-session.pc.json");
        assert!(!session.with_extension(PCS).exists());
        assert!(!session.with_extension(MIGRATED).exists());
        assert!(!old.join("playwake-session.json").exists(), "the other files move all the same");

        assert_eq!(migrate(&old, &session, read_local, write_checked).unwrap(), Migration { moved: 1, kept: vec![] });
        assert_eq!(fs::read_to_string(session.with_extension(PCS)).unwrap(), "old playwake-session.pc.json");
        assert!(!old.join("playwake-session.pc.json").exists());
        assert!(session.with_extension(MIGRATED).exists());
    }

    #[test]
    fn signing_out_before_the_move_is_tried_again_keeps_the_older_sign_in_out() {
        let (_root, old, session) = state(&STATE);
        let disk_full = |path: &Path, bytes: &[u8]| if path.ends_with("playwake-session.json") {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        } else {
            write_checked(path, bytes)
        };
        // The only test of the process's memory of a failed move.
        assert!(migrate_remembered(&old, &session, read_local, disk_full).is_err());
        write_json(session.clone(), &"another sign-in").unwrap();
        clear_remembered(&session).unwrap();

        assert_eq!(migrate_remembered(&old, &session, read_local, write_checked).unwrap(), Migration::default());
        assert!(!session.exists(), "the older sign-in came back");
        assert!(old.join("playwake-session.json").exists());
        assert!(session.with_extension(MIGRATED).exists());
        assert!(!session.with_extension(SIGNED_OUT).exists());
    }

    #[test]
    fn a_sign_out_that_cannot_mark_the_older_sign_in_keeps_the_current_one() {
        let root = tempfile::tempdir().unwrap();
        let session = root.path().join("session.json");
        write_json(session.clone(), &"sign-in").unwrap();
        fs::create_dir(session.with_extension(SIGNED_OUT)).unwrap();
        assert!(clear_at(&session, true).is_err());
        assert!(session.exists());
    }

    #[test]
    fn signing_out_with_no_move_pending_leaves_no_mark() {
        let root = tempfile::tempdir().unwrap();
        let session = root.path().join("session.json");
        write_json(session.clone(), &"sign-in").unwrap();
        clear_at(&session, false).unwrap();
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        write_json(session.clone(), &"sign-in").unwrap();
        fs::File::create(session.with_extension(MIGRATED)).unwrap();
        clear_at(&session, true).unwrap();
        assert!(!session.exists() && !session.with_extension(SIGNED_OUT).exists());
    }

    #[test]
    fn migrating_a_directory_into_itself_removes_nothing() {
        let (_root, old, _) = state(&STATE);
        let session = old.join("playwake-session.json");
        assert_eq!(migrate(&old, &session, never_read, write_checked).unwrap(), Migration::default());
        for name in STATE {
            assert!(old.join(name).exists(), "{name}");
        }
    }

    #[test]
    fn a_missing_old_directory_moves_nothing() {
        let (root, _, session) = state(&[]);
        assert_eq!(migrate(&root.path().join("none"), &session, never_read, write_checked).unwrap(), Migration::default());
        assert!(session.with_extension(MIGRATED).exists());
    }

    #[test]
    fn a_saved_jitter_buffer_snaps_to_an_offered_length() {
        assert_eq!(nearest_jitter(20), 20);
        assert_eq!(nearest_jitter(0), 0);
        assert_eq!(nearest_jitter(2), 0);
        assert_eq!(nearest_jitter(42), 50);
        assert_eq!(nearest_jitter(120), 100);
        assert_eq!(nearest_jitter(1000), 150);
        // Preferences saved before the setting existed get the default.
        let prefs: Preferences = serde_json::from_str(r#"{"bitrate_mbps":20}"#).unwrap();
        assert_eq!(prefs.jitter_ms, DEFAULT_JITTER_MS);
        assert_eq!(DEFAULT_JITTER_MS, 10);
    }

    #[test]
    fn no_jitter_buffer_shows_as_off() {
        assert_eq!(jitter_label(0, false), "Off");
        assert_eq!(jitter_label(0, true), "Выкл");
        assert_eq!(jitter_label(25, false), "25 ms");
        assert_eq!(jitter_label(25, true), "25 мс");
    }

    #[test]
    fn the_jitter_setting_steps_through_the_offered_lengths_and_stops_at_the_ends() {
        assert_eq!(next_jitter(20, 1), 25);
        assert_eq!(next_jitter(30, 1), 50);
        assert_eq!(next_jitter(50, 1), 100);
        assert_eq!(next_jitter(150, 1), 150);
        assert_eq!(next_jitter(10, -1), 5);
        assert_eq!(next_jitter(5, -1), 0);
        assert_eq!(next_jitter(0, -1), 0);
        // A value that is not offered starts from the default.
        assert_eq!(next_jitter(17, 1), 15);
    }

    #[test]
    fn the_pc_stream_height_steps_through_heights_around_the_screen() {
        assert_eq!(next_pc_stream_height(0, 1, 800), 720);
        assert_eq!(next_pc_stream_height(720, 1, 800), 600);
        assert_eq!(next_pc_stream_height(540, 1, 800), 540);
        assert_eq!(next_pc_stream_height(720, -1, 800), 0);
        // Above the screen too: the PC's virtual display takes any size.
        assert_eq!(next_pc_stream_height(0, -1, 800), 900);
        assert_eq!(next_pc_stream_height(2160, -1, 800), 2160);
        assert_eq!(next_pc_stream_height(0, 1, 1080), 900);
        assert_eq!(next_pc_stream_height(0, -1, 1080), 1200);
        assert_eq!(next_pc_stream_height(1080, 1, 800), 900);
        // A height that is not offered starts from the screen's own.
        assert_eq!(next_pc_stream_height(1000, 1, 800), 720);
        let prefs: Preferences = serde_json::from_str(r#"{"bitrate_mbps":20}"#).unwrap();
        assert_eq!(prefs.pc_stream_height, 0);
    }

    #[test]
    fn the_pc_bitrate_steps_by_five_from_auto_to_150() {
        assert_eq!(next_pc_bitrate(50, 1), 55);
        assert_eq!(next_pc_bitrate(150, 1), 150);
        // Auto (0) is the step below 5.
        assert_eq!(next_pc_bitrate(5, -1), 0);
        assert_eq!(next_pc_bitrate(0, -1), 0);
        assert_eq!(next_pc_bitrate(0, 1), 5);
        assert_eq!(next_pc_bitrate(0, 0), 0);
        assert_eq!(next_pc_bitrate(3, 0), 5);
        assert_eq!(next_pc_bitrate(4000, 0), 150);
    }

    #[test]
    fn the_pc_bitrate_is_auto_unless_the_user_set_another() {
        let load = |json: &str| normalized(serde_json::from_str(json).unwrap()).pc_bitrate_mbps;
        // Preferences saved before the setting existed, with a low cloud limit.
        assert_eq!(load(r#"{"bitrate_mbps":10}"#), 0);
        // Files from before Auto saved 20 for anyone who never changed it.
        assert_eq!(load(r#"{"pc_bitrate_mbps":20}"#), 0);
        assert_eq!(load(r#"{"pc_bitrate_mbps":50}"#), 50);
        // From then on the saved value stands, 20 too.
        let saved = |mbps| serde_json::to_string(&Preferences { pc_bitrate_mbps: mbps, ..Preferences::default() }).unwrap();
        assert_eq!(load(&saved(20)), 20);
        assert_eq!(load(&saved(0)), 0);
        assert_eq!(Preferences::default().pc_bitrate_mbps, 0);
    }

    #[test]
    fn reads_existing_lsfg_only_preferences() {
        let prefs: Preferences = serde_json::from_str(r#"{"lsfg_enabled":true}"#).unwrap();
        assert!(prefs.lsfg_enabled);
        assert!(prefs.lsfg_performance);
        assert_eq!(prefs.lsfg_flow_scale(), "1.0");
        assert_eq!(prefs.height, 1080);
        assert_eq!(prefs.bitrate_mbps, 20);
        assert_eq!(prefs.volume, 100);
        assert!(!prefs.auto_connect);
    }

    #[test]
    fn old_custom_resolutions_use_the_lower_supported_xbox_preset() {
        for saved in [800, 900] {
            assert_eq!(supported_stream_height(saved), 720);
        }
        for supported in [720, 1080, 1440] {
            assert_eq!(supported_stream_height(supported), supported);
        }
    }
}
