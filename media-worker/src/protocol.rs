//! JSON-lines stdio protocol shared with the host (`src/media.rs`).
//! Commands arrive one object per line on stdin; events leave one object per
//! line on stdout with a top-level `event` tag.

use serde::Deserialize;
pub use playwake_core::pc::StreamRequest as Pc;
use serde_json::{Value, json};
use std::io::Write;

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum Command {
    Start {
        /// The video limit in kbit/s; a cloud stream has none.
        #[serde(default)]
        bitrate: Option<u32>,
        #[serde(default = "default_width")]
        width: u32,
        #[serde(default = "default_height")]
        height: u32,
        #[serde(default)]
        benchmark: bool,
        #[serde(default)]
        capture_diagnostics: bool,
        #[serde(default = "default_renderer")]
        renderer: String,
        #[serde(default)]
        lsfg: bool,
        #[serde(default)]
        lanczos_upscale: bool,
        #[serde(default)]
        interactive: bool,
        #[serde(default)]
        russian: bool,
        #[serde(default)]
        xbox_palette: bool,
        #[serde(default)]
        compact_stats: bool,
        #[serde(default = "default_volume")]
        volume: u32,
        #[serde(default = "default_console_name")]
        console_name: String,
        /// The jitter buffer the user chose; absent for measurement runs.
        #[serde(default)]
        jitter_ms: Option<u32>,
        /// The cloud session's STUN server, `stun://host:port`.
        #[serde(default)]
        stun: Option<String>,
        /// Whether Xbox audio plays by the clock, in step with the video.
        #[serde(default)]
        av_sync: bool,
        /// Present for a stream from a PC instead of an Xbox.
        #[serde(default)]
        pc: Option<Pc>,
    },
    Answer {
        sdp: String,
    },
    Ice {
        candidates: Vec<playwake_core::xbox::IceCandidate>,
    },
    Pulse {
        #[serde(default)]
        axis: f64,
        #[serde(default)]
        buttons: u16,
        #[serde(default = "default_pulse_duration")]
        duration: u64,
        #[serde(default)]
        trial: bool,
    },
    Trial {
        #[serde(default)]
        restore_view: bool,
    },
    Gamepad {
        axes: Vec<i16>,
        buttons: u16,
        #[serde(default)]
        lt: u16,
        #[serde(default)]
        rt: u16,
    },
    OverlayHint,
    OverlayOpen,
    OverlayClose,
    XboxGuide,
    DiagnosticsToggle,
    OverlaySelection {
        index: usize,
    },
    /// Text typed on this device, for a PC stream.
    Type {
        text: String,
    },
    /// A key pressed and released, as a Windows virtual-key code, for a PC stream.
    Key {
        code: u8,
    },
    InputFocus {
        active: bool,
    },
    /// Switches the PC mouse between game and desktop mode.
    MouseModeToggle,
    Stats,
    Stop,
    /// The LSFG preview: a made-up scene in the video window, no stream.
    Preview {
        width: u32,
        height: u32,
        /// The scene's rate; LSFG shows twice as many frames.
        #[serde(default = "default_preview_fps")]
        fps: u32,
        #[serde(default)]
        lsfg: bool,
        #[serde(default)]
        performance: bool,
        #[serde(default)]
        flow_scale: String,
        #[serde(default)]
        russian: bool,
        #[serde(default)]
        xbox_palette: bool,
    },
}

fn default_width() -> u32 { 1920 }
fn default_height() -> u32 { 1080 }
fn default_renderer() -> String { "auto".into() }
fn default_volume() -> u32 { 100 }
fn default_console_name() -> String { "Xbox".into() }
fn default_pulse_duration() -> u64 { 230 }
fn default_preview_fps() -> u32 { 30 }

pub fn parse(line: &str) -> Option<Command> {
    serde_json::from_str(line).ok()
}

pub fn emit(value: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

pub fn event(name: &str, fields: Value) {
    let mut object = match fields {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    object.insert("event".into(), json!(name));
    emit(Value::Object(object));
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn error(message: impl AsRef<str>) {
    event("error", json!({ "message": message.as_ref() }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_command_matches_host_payload() {
        // Exact shape written by src/media.rs play() start command.
        let line = json!({
            "action": "start", "bitrate": 20000, "width": 1920, "height": 1080,
            "benchmark": false, "capture_diagnostics": false, "renderer": "auto",
            "lsfg": false, "interactive": true, "cloud": false, "stun": null,
            "lanczos_upscale": true, "russian": false, "xbox_palette": true,
            "compact_stats": true, "control_layout": "ally", "control_device": "ROG Ally",
            "volume": 100, "console_name": "Xbox"
        });
        let Command::Start { bitrate, width, height, interactive, compact_stats, volume, lanczos_upscale, .. } =
            parse(&line.to_string()).expect("start parses") else { panic!("wrong variant") };
        assert_eq!((bitrate, width, height, volume), (Some(20000), 1920, 1080, 100));
        assert!(interactive && compact_stats && lanczos_upscale);
    }

    #[test]
    fn audio_plays_on_its_own_unless_the_start_asks_for_sync() {
        let Some(Command::Start { av_sync, .. }) = parse(r#"{"action":"start","bitrate":1}"#) else { panic!() };
        assert!(!av_sync);
        let Some(Command::Start { av_sync, .. }) = parse(r#"{"action":"start","bitrate":1,"av_sync":true}"#) else { panic!() };
        assert!(av_sync);
    }

    #[test]
    fn ice_command_carries_clean_candidates() {
        let Some(Command::Ice { candidates }) = parse(r#"{"action":"ice","candidates":[{"candidate":"candidate:1 1 UDP 1 10.0.0.2 9002 typ host","sdpMLineIndex":1}]}"#)
            else { panic!("ice parses") };
        assert_eq!((candidates[0].candidate.as_str(), candidates[0].mline), ("candidate:1 1 UDP 1 10.0.0.2 9002 typ host", 1));
    }

    #[test]
    fn cloud_start_command_parses_with_its_stun_server() {
        // A cloud stream has no bitrate limit: src/media.rs sends null.
        let line = r#"{"action":"start","bitrate":null,"cloud":true,"stun":"stun://stun.example.org:3478"}"#;
        let Some(Command::Start { bitrate, stun, .. }) = parse(line) else { panic!("start parses") };
        assert_eq!((bitrate, stun.as_deref()), (None, Some("stun://stun.example.org:3478")));
        let Some(Command::Start { stun, .. }) = parse(r#"{"action":"start","bitrate":1,"stun":null}"#) else { panic!() };
        assert_eq!(stun, None);
    }

    #[test]
    fn start_defaults_fill_missing_options() {
        let Command::Start { width, height, renderer, volume, console_name, benchmark, lanczos_upscale, .. } =
            parse(r#"{"action":"start","bitrate":10000}"#).expect("minimal start") else { panic!() };
        assert_eq!((width, height, volume), (1920, 1080, 100));
        assert_eq!(renderer, "auto");
        assert_eq!(console_name, "Xbox");
        assert!(!benchmark && !lanczos_upscale);
    }

    #[test]
    fn kebab_case_actions_parse() {
        assert!(matches!(parse(r#"{"action":"overlay-open"}"#), Some(Command::OverlayOpen)));
        assert!(matches!(parse(r#"{"action":"diagnostics-toggle"}"#), Some(Command::DiagnosticsToggle)));
        assert!(matches!(parse(r#"{"action":"input-focus","active":false}"#), Some(Command::InputFocus { active: false })));
        assert!(matches!(parse(r#"{"action":"type","text":"я"}"#), Some(Command::Type { text }) if text == "я"));
        assert!(matches!(parse(r#"{"action":"key","code":13}"#), Some(Command::Key { code: 13 })));
        assert!(matches!(parse(r#"{"action":"start","bitrate":1,"jitter_ms":5}"#), Some(Command::Start { jitter_ms: Some(5), .. })));
        assert!(matches!(parse(r#"{"action":"start","bitrate":1,"jitter_ms":null}"#), Some(Command::Start { jitter_ms: None, .. })));
        assert!(matches!(parse(r#"{"action":"stop"}"#), Some(Command::Stop)));
        assert!(matches!(parse(r#"{"action":"mouse-mode-toggle"}"#), Some(Command::MouseModeToggle)));
    }

    #[test]
    fn unknown_action_is_ignored() {
        assert!(parse(r#"{"action":"does-not-exist"}"#).is_none());
        assert!(parse("not json").is_none());
    }

    #[test]
    fn pulse_defaults() {
        let Some(Command::Pulse { axis, buttons, duration, trial }) = parse(r#"{"action":"pulse"}"#) else { panic!() };
        assert_eq!((axis, buttons, duration, trial), (0.0, 0, 230, false));
    }
}