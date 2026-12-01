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
    /// Frames go out on the next refresh, one waiting at most; on a screen
    /// slower than the stream only the newest.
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

/// The screen keeps up with a stream when it refreshes at least this share
/// of the stream's frame rate.
const KEEPS_UP: f64 = 0.9;

/// On a refresh with `queued` frames waiting, the oldest for `waited_ms`.
///
/// Lowest latency on a screen that keeps up with the stream shows the oldest
/// frame and lets one more wait for the next refresh: frames at the screen's
/// own rate that arrive around the refresh bunch up two to a refresh after
/// one with none, and dropping the older would lose a frame each time. A
/// third is dropped, so a burst adds at most a refresh of delay. On a screen
/// slower than the stream only the newest frame is shown.
///
/// Smoothest keeps the newest frame back, as Moonlight does, but only while
/// the screen refreshes at least at 90% of the stream's rate (a slower
/// screen, in low power mode or a 60 Hz monitor for 120 fps, would fall
/// further behind every frame) and while frames keep coming: a lone frame
/// that waited a whole frame interval goes out, or a still picture, which a
/// PC stops sending, would keep its last change off the screen.
pub fn tick(queued: usize, pacing: FramePacing, stream_fps: f64, display_hz: f64, waited_ms: f64) -> Tick {
    let keeps_up = display_hz >= stream_fps * KEEPS_UP;
    let stranded = queued == 1 && stream_fps > 0.0 && waited_ms >= 1000.0 / stream_fps;
    let reserve = pacing == FramePacing::Smoothest && keeps_up && !stranded;
    let keep = usize::from(reserve);
    if queued <= keep { return Tick { drop: 0, show: false }; }
    let behind = usize::from(pacing == FramePacing::LowestLatency && keeps_up);
    Tick { drop: queued.saturating_sub(keep + 1 + behind), show: true }
}

/// A stall: no new frame for more than one and a half frame intervals.
pub fn is_stall(gap_ms: f64, stream_fps: f64) -> bool {
    stream_fps > 0.0 && gap_ms > 1.5 * 1000.0 / stream_fps
}

pub const INTERPOLATION_SOURCE_FPS: u32 = 30;

/// A 60 FPS stream needs a 120 Hz refresh to give its intermediate frames a
/// slot. Allow small variations from the nominal refresh rate.
pub fn interpolation_refresh_supported(source_fps: u32, display_hz: f64) -> bool {
    match source_fps {
        INTERPOLATION_SOURCE_FPS => true,
        XBOX_FPS => display_hz >= f64::from(XBOX_FPS) * 1.9,
        _ => false,
    }
}

/// Target display times, in host-clock seconds, for 2× interpolation. A gap
/// restarts the schedule and has no midpoint.
pub fn interpolation_times(received: f64, previous_received: f64, previous_display: f64,
                           source_fps: u32, fast_refresh: bool) -> (f64, f64) {
    let (initial_hold, minimum_hold, maximum_hold) = match source_fps {
        // Reserve two source intervals for a midpoint on 60 FPS input. Longer jobs
        // miss their display slot without holding back the real endpoint.
        XBOX_FPS => (2.0, 1.9, 2.15),
        INTERPOLATION_SOURCE_FPS => (1.0, 0.9, if fast_refresh { 1.1 } else { 1.35 }),
        _ => return (received, 0.0),
    };
    let fps = f64::from(source_fps);
    let interval = 1.0 / fps;
    let gap = received - previous_received;
    if previous_display == 0.0 || gap < interval * 0.5 || is_stall(gap * 1000.0, fps) {
        return (received + interval * initial_hold, 0.0);
    }
    // On a faster display the next chance to present comes sooner. Bound
    // accumulated jitter more tightly there, leaving the 60 Hz path enough
    // time for a synthesized frame to make its only refresh slot.
    let real = (previous_display + interval).clamp(received + interval * minimum_hold, received + interval * maximum_hold);
    (real, (previous_display + real) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames at `fps` arriving `offsets_ms` (in turn) after each frame
    /// interval starts, shown on a screen refreshing at `hz` for one second:
    /// the frames decoded, shown, and the most that waited at once.
    fn simulate(pacing: FramePacing, fps: f64, hz: f64, offsets_ms: &[f64]) -> (usize, usize, usize) {
        let arrivals: Vec<f64> = (0..fps as usize)
            .map(|k| k as f64 * 1000.0 / fps + offsets_ms[k % offsets_ms.len()]).collect();
        let (mut queue, mut next, mut shown, mut most) = (Vec::new(), 0, 0, 0);
        for refresh in 1..=(hz as usize + 3) {
            let now = refresh as f64 * 1000.0 / hz;
            while next < arrivals.len() && arrivals[next] <= now { queue.push(arrivals[next]); next += 1; }
            most = most.max(queue.len());
            if queue.is_empty() { continue; }
            let tick = tick(queue.len(), pacing, fps, hz, now - queue[0]);
            queue.drain(..tick.drop);
            if tick.show && !queue.is_empty() { queue.remove(0); shown += 1; }
        }
        (arrivals.len(), shown, most)
    }

    #[test]
    fn frames_at_the_screens_rate_are_all_shown_however_they_straddle_the_refresh() {
        // 120 fps on 120 Hz, each frame a little before or after its refresh.
        let offsets = [8.2, 8.5, 8.1, 8.6, 8.4, 8.2, 8.7, 8.3];
        let (decoded, shown, most) = simulate(FramePacing::LowestLatency, 120.0, 120.0, &offsets);
        assert_eq!(shown, decoded);
        assert!(most <= 2, "{most} frames waited");
        let (decoded, shown, _) = simulate(FramePacing::LowestLatency, 60.0, 60.0, &[16.5, 16.8, 16.4, 17.0]);
        assert_eq!(shown, decoded);
    }

    #[test]
    fn a_stream_ahead_of_the_screen_shows_only_its_newest_frames() {
        // 120 fps on 60 Hz: no refresh is empty, so the older frame of two goes.
        let (decoded, shown, most) = simulate(FramePacing::LowestLatency, 120.0, 60.0, &[1.0]);
        assert_eq!((decoded, shown), (120, 60));
        assert!(most <= 2);
    }

    #[test]
    fn bunched_frames_go_out_one_a_refresh_and_a_burst_keeps_one_waiting() {
        assert_eq!(tick(2, FramePacing::LowestLatency, 120.0, 120.0, 9.0), Tick { drop: 0, show: true });
        assert_eq!(tick(3, FramePacing::LowestLatency, 120.0, 120.0, 9.0), Tick { drop: 1, show: true });
        assert_eq!(tick(2, FramePacing::LowestLatency, 120.0, 60.0, 9.0), Tick { drop: 1, show: true });
    }

    #[test]
    fn lowest_latency_drops_frames_that_would_wait_too_long() {
        assert_eq!(tick(0, FramePacing::LowestLatency, 60.0, 60.0, 0.0), Tick { drop: 0, show: false });
        assert_eq!(tick(1, FramePacing::LowestLatency, 60.0, 60.0, 0.0), Tick { drop: 0, show: true });
        assert_eq!(tick(3, FramePacing::LowestLatency, 60.0, 60.0, 0.0), Tick { drop: 1, show: true });
        assert_eq!(tick(3, FramePacing::LowestLatency, 120.0, 60.0, 0.0), Tick { drop: 2, show: true });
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

    #[test]
    fn interpolation_keeps_its_phase_through_jitter_and_skips_a_stall() {
        let interval = 1.0 / 30.0;
        let (first, no_midpoint) = interpolation_times(1.0, 0.0, 0.0, INTERPOLATION_SOURCE_FPS, false);
        assert_eq!(no_midpoint, 0.0);
        let (second, midpoint) = interpolation_times(1.0 + interval + 0.002, 1.0, first, INTERPOLATION_SOURCE_FPS, false);
        assert!((second - first - interval).abs() < 1e-9);
        assert!((midpoint - first - interval / 2.0).abs() < 1e-9);
        let (after_stall, no_midpoint) = interpolation_times(2.0, 1.0 + interval + 0.002, second, INTERPOLATION_SOURCE_FPS, false);
        assert_eq!(after_stall, 2.0 + interval);
        assert_eq!(no_midpoint, 0.0);
    }

    #[test]
    fn a_fast_display_bounds_arrival_jitter_more_tightly() {
        let interval = 1.0 / 30.0;
        let (first, _) = interpolation_times(1.0, 0.0, 0.0, INTERPOLATION_SOURCE_FPS, false);
        let received_early = 1.0 + interval - 0.007;
        let (second, midpoint) = interpolation_times(received_early, 1.0, first, INTERPOLATION_SOURCE_FPS, true);
        assert!((second - received_early - interval * 1.1).abs() < 1e-9);
        assert!((midpoint - (first + second) / 2.0).abs() < 1e-9);
        let (at_sixty_hz, _) = interpolation_times(received_early, 1.0, first, INTERPOLATION_SOURCE_FPS, false);
        assert!((at_sixty_hz - first - interval).abs() < 1e-9);
    }

    #[test]
    fn xbox_interpolation_keeps_real_frames_at_sixty_with_room_for_a_midpoint() {
        assert!(interpolation_refresh_supported(XBOX_FPS, 119.88));
        assert!(!interpolation_refresh_supported(XBOX_FPS, 60.0));
        let (first, _) = interpolation_times(1.0, 0.0, 0.0, XBOX_FPS, true);
        let interval = 1.0 / f64::from(XBOX_FPS);
        let (second, midpoint) = interpolation_times(1.0 + interval, 1.0, first, XBOX_FPS, true);
        assert!((first - 1.0 - 2.0 * interval).abs() < 1e-9);
        assert!((second - first - interval).abs() < 1e-9);
        assert!((midpoint - first - interval / 2.0).abs() < 1e-9);
    }
}
