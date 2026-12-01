//! The statistics of a stream through the C ABI: one model for a PC stream
//! and an Xbox stream, and the text the overlay and the log show.

use crate::bridge::json_pointer;
use playwake_core::gamestream::StreamStats;
use std::os::raw::c_char;

/// The size of `pw_stream_stats`, so the app can check its header against it.
#[unsafe(no_mangle)]
pub extern "C" fn pw_stream_stats_size() -> usize {
    std::mem::size_of::<StreamStats>()
}

/// Fills `out` with each field's number, counting from 1 in order, so the
/// app's tests can check that its header puts every field where the core does.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_stream_stats_probe(out: *mut StreamStats) {
    let Some(out) = (unsafe { out.as_mut() }) else { return };
    *out = StreamStats {
        width: 1, height: 2, fps: 3, codec: 4, hdr: 5, received_fps: 6.0, decoded_fps: 7.0, shown_fps: 8.0,
        bitrate_mbps: 9.0, requested_mbps: 10.0, loss_percent: 11.0, jitter_ms: 12.0, rtt_ms: 13.0, host_ms: 14.0,
        jitter_buffer_ms: 15.0, decode_ms: 16.0, hold_ms: 17.0, submit_ms: 18.0, present_ms: 19.0,
        audio_buffer_ms: 20.0, network: 21, packets: 22, packets_lost: 23, packets_recovered: 24, frames_lost: 25,
        audio_late: 26, audio_concealed: 27, audio_skipped: 28, lanczos_width: 29, lanczos_height: 30,
    };
}

/// `StreamStats::codec` for the codec WebRTC names (`Codec::from_webrtc`);
/// 0 for one the core does not know.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_video_codec(webrtc_name: *const c_char) -> u32 {
    if webrtc_name.is_null() { return 0; }
    let name = unsafe { std::ffi::CStr::from_ptr(webrtc_name) }.to_string_lossy();
    playwake_core::gamestream::Codec::from_webrtc(&name).map_or(0, playwake_core::gamestream::Codec::code)
}

/// The overlay's pills for `stats`, as a JSON array of strings. Free the
/// result with `pw_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_stats_pills(stats: *const StreamStats) -> *mut c_char {
    let pills = unsafe { stats.as_ref() }.map(StreamStats::pills).unwrap_or_default();
    json_pointer(pills.into())
}

/// Packets lost of those sent over an interval (`gamestream::loss_percent`).
#[unsafe(no_mangle)]
pub extern "C" fn pw_loss_percent(lost: f64, received: f64) -> f32 {
    playwake_core::gamestream::loss_percent(lost, received)
}

/// The compact overlay's one line for `stats`. Free the result with
/// `pw_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_stats_compact(stats: *const StreamStats) -> *mut c_char {
    let line = unsafe { stats.as_ref() }.map(StreamStats::compact).unwrap_or_default();
    std::ffi::CString::new(line).unwrap_or_default().into_raw()
}

/// One log line: what changed from `before` to `now`, and the numbers now.
/// Free the result with `pw_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_stats_log(now: *const StreamStats, before: *const StreamStats) -> *mut c_char {
    let (Some(now), Some(before)) = (unsafe { now.as_ref() }, unsafe { before.as_ref() }) else {
        return json_pointer("".into());
    };
    std::ffi::CString::new(now.log_line(before)).unwrap_or_default().into_raw()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pw_free_string;
    use std::ffi::CStr;

    fn taken(pointer: *mut c_char) -> String {
        let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
        pw_free_string(pointer);
        text
    }

    #[test]
    fn hands_the_overlay_its_pills_and_the_log_its_line() {
        let stats = StreamStats { height: 720, shown_fps: 30.0, rtt_ms: -1.0, host_ms: -1.0, decode_ms: -1.0,
            jitter_ms: -1.0, audio_buffer_ms: -1.0, ..StreamStats::default() };
        let pills: Vec<String> = serde_json::from_str(&taken(unsafe { pw_stats_pills(&stats) })).unwrap();
        assert_eq!(pills, stats.pills());
        assert_eq!(taken(unsafe { pw_stats_compact(&stats) }), stats.compact());
        assert_eq!(taken(unsafe { pw_stats_log(&stats, &StreamStats::default()) }), stats.log_line(&StreamStats::default()));
    }

    #[test]
    fn names_the_codec_webrtc_names() {
        assert_eq!(unsafe { pw_video_codec(c"video/H264".as_ptr()) }, 1);
        assert_eq!(unsafe { pw_video_codec(c"video/VP8".as_ptr()) }, 0);
        assert_eq!(unsafe { pw_video_codec(std::ptr::null()) }, 0);
    }
}
