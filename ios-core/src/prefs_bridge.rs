//! C ABI for the preferences every client shares (`session_store::Preferences`):
//! what the settings offer, the saved values, and changes to them.

use crate::bridge::{json_pointer, read_string};
use playwake_core::{session_store, shortcuts, xbox};
use serde_json::{Value, json};
use std::ffi::c_char;

/// The saved preferences as JSON; free with `pw_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn pw_preferences() -> *mut c_char {
    json_pointer(serde_json::to_value(session_store::load_preferences()).unwrap_or(Value::Null))
}

/// Sets the fields the JSON object `patch` names, within what the settings
/// offer, and saves them; 0 on success.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_update_preferences(patch: *const c_char) -> i32 {
    let Some(patch) = unsafe { read_string(patch) }.and_then(|text| serde_json::from_str::<Value>(&text).ok()) else {
        return -1;
    };
    session_store::update(&patch).map_or(-1, |_| 0)
}

/// Takes in the settings a client kept itself, a JSON object of
/// `session_store::OldSettings`; 0 once saved, when the client may forget them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_adopt_old_settings(old: *const c_char) -> i32 {
    let Some(old) = unsafe { read_string(old) }
        .and_then(|text| serde_json::from_str::<session_store::OldSettings>(&text).ok()) else { return -1 };
    session_store::adopt(old).map_or(-1, |()| 0)
}

/// What the settings offer, as JSON; free with `pw_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn pw_settings_choices() -> *mut c_char {
    json_pointer(choices())
}

fn choices() -> Value {
    let stream_shortcuts = [false, true].map(|shift| shortcuts::Chord::choices(shift)
        .map(|chord| json!({ "chord": chord, "label": chord.label(true) })).collect::<Vec<_>>());
    json!({
        "jitter_ms": session_store::JITTER_CHOICES.iter()
            .map(|ms| json!({ "value": ms, "label": session_store::jitter_label(*ms, false) })).collect::<Vec<_>>(),
        "xbox_heights": xbox::Resolution::CHOICES.iter().map(|(choice, _)| choice.dimensions().1).collect::<Vec<_>>(),
        "pc_heights": session_store::PC_STREAM_HEIGHTS,
        "pc_fps": session_store::PC_FPS_CHOICES,
        "stream_shortcut_actions": shortcuts::Action::ALL.map(|action| json!({
            "value": action as u32, "label": action.title(false)
        })),
        "stream_shortcut_choices": stream_shortcuts,
    })
}

/// Reassigns a stream shortcut; a key of 0 disables it.
#[unsafe(no_mangle)]
pub extern "C" fn pw_set_stream_shortcut(action: u32, key: u32, shift: bool) -> i32 {
    let Some(action) = shortcuts::Action::from_code(action) else { return -1 };
    let chord = if key == 0 { None } else {
        let Some(chord) = char::from_u32(key).and_then(|key| shortcuts::Chord::new(key, shift))
            else { return -1 };
        Some(chord)
    };
    let mut prefs = session_store::load_preferences();
    prefs.stream_shortcuts.assign(action, chord);
    session_store::save_preferences(prefs).map_or(-1, |()| 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_stream_shortcut_available(action: u32, first_frame: bool) -> bool {
    shortcuts::Action::from_code(action).is_some_and(|action| action.available(first_frame))
}

/// The base key on a physical HID keyboard, or 0 for other keys.
#[unsafe(no_mangle)]
pub extern "C" fn pw_stream_shortcut_hid_key(usage: u16) -> u32 {
    shortcuts::Chord::from_usage(playwake_core::input::Usage::Hid(usage)).map_or(0, u32::from)
}

/// The width and height of the Xbox stream `height` pixels high (one the
/// settings offer, else the default).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_xbox_dimensions(height: u32, width: *mut u32, height_out: *mut u32) {
    let (w, h) = dimensions(height);
    unsafe {
        if let Some(width) = width.as_mut() { *width = w; }
        if let Some(height_out) = height_out.as_mut() { *height_out = h; }
    }
}

fn dimensions(height: u32) -> (u32, u32) {
    xbox::Resolution::CHOICES.iter().map(|(choice, _)| choice.dimensions())
        .find(|(_, h)| *h == height).unwrap_or_else(|| xbox::Resolution::default().dimensions())
}

/// The Xbox bitrate `steps` steps up or down, within what the settings offer.
#[unsafe(no_mangle)]
pub extern "C" fn pw_next_xbox_bitrate(current: u32, steps: i32) -> u32 {
    session_store::next_xbox_bitrate(current, steps as isize)
}

/// The PC bitrate `steps` steps up or down, 0 for Auto below the lowest.
#[unsafe(no_mangle)]
pub extern "C" fn pw_next_pc_bitrate(current: u32, steps: i32) -> u32 {
    session_store::next_pc_bitrate(current, steps as isize)
}

#[cfg(test)]
mod tests {
    use super::{choices, dimensions};

    #[test]
    fn an_xbox_height_names_its_width() {
        assert_eq!(dimensions(1440), (2560, 1440));
        assert_eq!(dimensions(720), (1280, 720));
        assert_eq!(dimensions(900), (1920, 1080));
    }

    #[test]
    fn no_bitrate_leaves_the_offer_without_a_cap() {
        let offer = "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 98\r\na=mid:0\r\n";
        let capped = std::ffi::CString::new(offer).unwrap();
        let read = |pointer: *mut std::ffi::c_char| unsafe { std::ffi::CString::from_raw(pointer) }.into_string().unwrap();
        assert!(read(unsafe { crate::pw_munge_offer(capped.as_ptr(), 20_000, false) }).contains("b=AS:20000"));
        assert!(!read(unsafe { crate::pw_munge_offer(capped.as_ptr(), 0, false) }).contains("b=AS"));
    }

    #[test]
    fn the_choices_name_the_core_lists() {
        let choices = choices();
        assert_eq!(choices["jitter_ms"][0], serde_json::json!({ "value": 0, "label": "Off" }));
        assert_eq!(choices["jitter_ms"][2]["label"], "10 ms");
        assert_eq!(choices["xbox_heights"], serde_json::json!([720, 1080, 1440]));
        assert_eq!(choices["pc_fps"], serde_json::json!([0, 60, 120]));
        assert_eq!(choices["stream_shortcut_actions"][0], serde_json::json!({ "value": 0, "label": "Stream menu" }));
        assert_eq!(choices["stream_shortcut_choices"][1][0], serde_json::json!({
            "chord": { "key": "a", "shift": true }, "label": "⇧⌘A"
        }));
    }
}
