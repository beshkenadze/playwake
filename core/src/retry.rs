//! When a PC stream that broke off is started again, the same on every
//! client: a Wi-Fi link that drops for a few seconds comes back by then, and
//! the game still runs on the PC.

/// How many times a stream is started again before the error is shown.
pub const RETRIES: u32 = 3;
/// The pause before each try.
pub const PAUSE_MS: u64 = 3000;
/// A stream that played this long broke off rather than failed to start, so
/// it gets its tries anew.
pub const STABLE_MS: u64 = 30_000;

/// Whether a PC stream that ended with an error is started again: not one
/// the user stopped, and only one that played or is already being retried.
/// `asks`: the PC refused to end another app; the user is asked instead.
pub fn tries_again(cancelled: bool, had_video: bool, retries: u32, asks: bool) -> bool {
    !cancelled && !asks && (had_video || retries > 0) && retries < RETRIES
}

/// How long a transport interruption waits before the next retry on SteamOS.
pub fn delay(cancelled: bool, had_video: bool, retries: u32) -> Option<std::time::Duration> {
    const DELAYS_SECS: [u64; RETRIES as usize] = [1, 3, 7];
    if !tries_again(cancelled, had_video, retries, false) { return None; }
    DELAYS_SECS.get(retries as usize).copied().map(std::time::Duration::from_secs)
}

/// What the client shows while try `attempt` (from 1) waits.
pub fn status(attempt: u32, russian: bool) -> String {
    let text = if russian { "Связь с ПК прервалась · переподключение" } else { "Lost the PC · reconnecting" };
    format!("{text} {attempt}/{RETRIES}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_the_user_stopped_is_not_tried_again() {
        assert!(tries_again(false, true, 0, false));
        assert!(!tries_again(true, true, 0, false));
        assert!(!tries_again(true, false, 1, false));
        // A stream that never played is not retried, and tries run out.
        assert!(!tries_again(false, false, 0, false));
        assert!(!tries_again(false, true, RETRIES, false));
    }

    #[test]
    fn a_pc_that_asks_to_end_another_app_is_not_tried_again() {
        // A second launch would confirm the end on a Vibeshine PC.
        assert!(!tries_again(false, true, 0, true));
        assert!(!tries_again(false, false, 1, true));
    }

    #[test]
    fn retries_have_a_bounded_backoff() {
        let seconds = |value| Some(std::time::Duration::from_secs(value));
        assert_eq!(delay(false, true, 0), seconds(1));
        assert_eq!(delay(false, false, 1), seconds(3));
        assert_eq!(delay(false, false, 2), seconds(7));
        assert_eq!(delay(false, true, 3), None);
        assert_eq!(delay(true, true, 0), None);
    }

    #[test]
    fn the_status_counts_the_tries() {
        assert_eq!(status(2, false), "Lost the PC · reconnecting 2/3…");
        assert_eq!(status(1, true), "Связь с ПК прервалась · переподключение 1/3…");
    }
}
