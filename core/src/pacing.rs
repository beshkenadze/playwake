//! When a client shows the frames it decoded, on each refresh of the screen.
//! One rule for every client; only the display hook is platform code.

use serde::{Deserialize, Serialize};

/// The frame rate an Xbox streams at (the handshake's `maxFPS`).
pub const XBOX_FPS: u32 = 60;

/// Decoded frames a client keeps waiting for the screen; a fuller queue
/// loses its oldest frame.
pub const QUEUE_LIMIT: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramePacing {
    /// The newest frame goes out on the next refresh.
    #[default]
    LowestLatency,
    /// One frame waits in reserve against network jitter, a frame of delay.
    Smoothest,
}

/// What a refresh does with the queue: drop the oldest `drop` frames, then
/// show the next one if `show`.
#[derive(Debug, PartialEq, Eq)]
pub struct Tick {
    pub drop: usize,
    pub show: bool,
}

/// On a refresh with `queued` frames waiting, the oldest for `waited_ms`.
/// Smoothest keeps the newest frame back, as Moonlight does, but only while
/// the screen refreshes at least at 90% of the stream's rate (a slower
/// screen, in low power mode or a 60 Hz monitor for 120 fps, would fall
/// further behind every frame) and while frames keep coming: a lone frame
/// that waited a whole frame interval goes out, or a still picture, which a
/// PC stops sending, would keep its last change off the screen.
pub fn tick(queued: usize, pacing: FramePacing, stream_fps: f64, display_hz: f64, waited_ms: f64) -> Tick {
    let stranded = queued == 1 && stream_fps > 0.0 && waited_ms >= 1000.0 / stream_fps;
    let reserve = pacing == FramePacing::Smoothest && display_hz >= stream_fps * 0.9 && !stranded;
    let keep = usize::from(reserve);
    if queued <= keep { return Tick { drop: 0, show: false }; }
    Tick { drop: queued - keep - 1, show: true }
}

/// A stall: no new frame for more than one and a half frame intervals.
pub fn is_stall(gap_ms: f64, stream_fps: f64) -> bool {
    stream_fps > 0.0 && gap_ms > 1.5 * 1000.0 / stream_fps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowest_latency_shows_the_newest_frame() {
        assert_eq!(tick(0, FramePacing::LowestLatency, 60.0, 60.0, 0.0), Tick { drop: 0, show: false });
        assert_eq!(tick(1, FramePacing::LowestLatency, 60.0, 60.0, 0.0), Tick { drop: 0, show: true });
        assert_eq!(tick(3, FramePacing::LowestLatency, 60.0, 60.0, 0.0), Tick { drop: 2, show: true });
    }

    #[test]
    fn smoothest_keeps_one_frame_in_reserve() {
        assert_eq!(tick(1, FramePacing::Smoothest, 60.0, 60.0, 5.0), Tick { drop: 0, show: false });
        assert_eq!(tick(2, FramePacing::Smoothest, 60.0, 60.0, 5.0), Tick { drop: 0, show: true });
        assert_eq!(tick(3, FramePacing::Smoothest, 120.0, 120.0, 5.0), Tick { drop: 1, show: true });
    }

    #[test]
    fn a_slow_screen_gets_the_newest_frame_even_when_smoothest() {
        // 120 fps on a 60 Hz screen: half the frames go, none wait.
        assert_eq!(tick(2, FramePacing::Smoothest, 120.0, 60.0, 5.0), Tick { drop: 1, show: true });
        assert_eq!(tick(1, FramePacing::Smoothest, 60.0, 50.0, 5.0), Tick { drop: 0, show: true });
    }

    #[test]
    fn a_reserve_frame_goes_out_once_no_newer_one_comes() {
        assert_eq!(tick(1, FramePacing::Smoothest, 60.0, 60.0, 16.0), Tick { drop: 0, show: false });
        assert_eq!(tick(1, FramePacing::Smoothest, 60.0, 60.0, 17.0), Tick { drop: 0, show: true });
        // A late frame with a newer one behind it still keeps the reserve.
        assert_eq!(tick(2, FramePacing::Smoothest, 60.0, 60.0, 17.0), Tick { drop: 0, show: true });
    }

    #[test]
    fn a_stall_is_counted_in_frame_intervals() {
        assert!(!is_stall(25.0, 60.0));
        assert!(is_stall(25.5, 60.0));
        assert!(is_stall(13.0, 120.0));
        assert!(!is_stall(1000.0, 0.0));
    }
}
