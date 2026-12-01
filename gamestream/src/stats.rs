//! What a stream's statistics show, for a PC stream and an Xbox stream
//! alike: the core counts a PC stream itself, and an Xbox stream's WebRTC
//! numbers are put into the same fields. The overlay and the log take their
//! text from here, so every platform shows the same.

use std::time::{Duration, Instant};

/// One stream's numbers. Counts run from the start of the stream; a time
/// below zero is not known for this stream.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StreamStats {
    /// The stream's picture size and the frame rate the host was asked for;
    /// 0 when not known.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// `Codec::code`: 0 not known, 1 H.264, 2 HEVC, 3 AV1.
    pub codec: u32,
    /// 1 when the host sends HDR now.
    pub hdr: u32,
    /// Frames a second that arrived whole, were decoded, were handed to the
    /// screen.
    pub received_fps: f32,
    pub decoded_fps: f32,
    pub shown_fps: f32,
    pub bitrate_mbps: f32,
    /// The bitrate the host was asked for; 0 when not known.
    pub requested_mbps: f32,
    /// Packets lost on the network over the last second, of those sent;
    /// below zero when not known.
    pub loss_percent: f32,
    /// Variation in the packets' arrival, ms.
    pub jitter_ms: f32,
    /// Round trip to the host, ms.
    pub rtt_ms: f32,
    /// Host time from capture to send, ms.
    pub host_ms: f32,
    /// The client's time from arrival to the screen, in its parts, ms: the
    /// video jitter buffer, the decoder, the hand-off to the renderer, the
    /// renderer's submit to the screen's layer, and the wait for the screen.
    /// `client_ms` adds them up.
    pub jitter_buffer_ms: f32,
    pub decode_ms: f32,
    pub hold_ms: f32,
    pub submit_ms: f32,
    pub present_ms: f32,
    /// Sound waiting to play, ms.
    pub audio_buffer_ms: f32,
    /// 0 unknown, 1 Wi-Fi, 2 Ethernet, 3 cellular.
    pub network: u32,
    pub packets: u64,
    pub packets_lost: u64,
    /// Lost packets rebuilt from parity.
    pub packets_recovered: u64,
    /// Frames the picture lost: they never arrived whole, or came while the
    /// decoder waited for a key frame, or were dropped before the screen.
    pub frames_lost: u64,
    /// Sound packets that came after their turn.
    pub audio_late: u64,
    /// Sound slots concealed: a packet missing at its turn, or nothing to play.
    pub audio_concealed: u64,
    /// Sound packets left out to bring the delay back down.
    pub audio_skipped: u64,
    /// The output size of the latest frame enlarged by Lanczos, or 0 when inactive.
    pub lanczos_width: u32,
    pub lanczos_height: u32,
}

/// Packets lost of those sent over an interval, from how many were lost and
/// received in it. Counts that went back (a stream replaced) show no loss.
pub fn loss_percent(lost: f64, received: f64) -> f32 {
    if lost > 0.0 && received >= 0.0 { (lost / (lost + received) * 100.0) as f32 } else { 0.0 }
}

fn percent(value: f32) -> String {
    if value < 0.0 { "—".to_owned() } else { format!("{value:.1}%") }
}

impl crate::Codec {
    pub fn code(self) -> u32 {
        match self { Self::H264 => 1, Self::Hevc => 2, Self::Av1 => 3 }
    }

    /// The codec WebRTC names, as `video/H264` or `H265`.
    pub fn from_webrtc(name: &str) -> Option<Self> {
        let name = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
        match name.as_str() {
            "H264" => Some(Self::H264),
            "H265" | "HEVC" => Some(Self::Hevc),
            "AV1" => Some(Self::Av1),
            _ => None,
        }
    }
}

fn codec_name(code: u32) -> Option<&'static str> {
    match code { 1 => Some("H.264"), 2 => Some("HEVC"), 3 => Some("AV1"), _ => None }
}

/// Mb/s with a decimal below 10, where it still tells something.
fn mbps(value: f32) -> String {
    if value < 10.0 { format!("{value:.1}") } else { format!("{value:.0}") }
}

fn ms(value: f32) -> String {
    if value < 0.0 { "—".to_owned() } else { format!("{value:.0} ms") }
}

impl StreamStats {
    /// The client's time from arrival to the screen: the parts measured,
    /// added up; below zero when none was.
    pub fn client_ms(&self) -> f32 {
        let parts = [self.jitter_buffer_ms, self.decode_ms, self.hold_ms, self.submit_ms, self.present_ms];
        let known: Vec<f32> = parts.into_iter().filter(|part| *part >= 0.0).collect();
        if known.is_empty() { -1.0 } else { known.iter().sum() }
    }

    /// What the stream is: codec, HDR, picture and frame rate, as
    /// `HEVC HDR · 2552×1178@120`; the parts not known are left out.
    pub fn video(&self) -> String {
        let mut kind = codec_name(self.codec).unwrap_or_default().to_owned();
        if self.hdr != 0 { kind = format!("{kind} HDR").trim_start().to_owned(); }
        let mut picture = if self.width > 0 && self.height > 0 { format!("{}×{}", self.width, self.height) }
            else { String::new() };
        if self.fps > 0 && !picture.is_empty() { picture += &format!("@{}", self.fps); }
        let scaling = if self.lanczos_width > 0 && self.lanczos_height > 0 {
            format!("Lanczos → {}×{}", self.lanczos_width, self.lanczos_height)
        } else {
            String::new()
        };
        [kind, picture, scaling].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
    }

    /// The bitrate that comes, and the one asked for when known:
    /// `29/45 Mb/s`.
    pub fn bitrate(&self) -> String {
        if self.requested_mbps > 0.0 { format!("{}/{} Mb/s", mbps(self.bitrate_mbps), mbps(self.requested_mbps)) }
            else { format!("{} Mb/s", mbps(self.bitrate_mbps)) }
    }

    /// `video` and then `rest`, without a separator when the video is not known.
    fn after_video(&self, rest: String) -> String {
        let video = self.video();
        if video.is_empty() { rest } else { format!("{video} · {rest}") }
    }

    /// `RTT 3 ms`, or nothing where the round trip is not known: a SteamOS
    /// Xbox stream's WebRTC reports none, and a dash there would never go.
    fn rtt(&self) -> Option<String> {
        (self.rtt_ms >= 0.0).then(|| format!("RTT {}", ms(self.rtt_ms)))
    }

    /// The overlay's pills, in order; the network pill goes when neither the
    /// network nor the round trip is known.
    pub fn pills(&self) -> Vec<String> {
        let network = match self.network { 1 => Some("Wi-Fi"), 2 => Some("Ethernet"), 3 => Some("Cellular"), _ => None };
        let link = [network.map(str::to_owned), self.rtt()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        [
            Some(self.after_video(format!("{:.0} fps", self.shown_fps))),
            (!link.is_empty()).then_some(link),
            Some(format!("{} · loss {}", self.bitrate(), percent(self.loss_percent))),
            Some(format!("Jitter {} · host {} · client {}", ms(self.jitter_ms), ms(self.host_ms), ms(self.client_ms()))),
            Some(format!("Sound {} · {} gaps", ms(self.audio_buffer_ms), self.audio_concealed)),
        ].into_iter().flatten().collect()
    }

    /// The compact overlay: one line with what matters most, for every
    /// platform alike.
    pub fn compact(&self) -> String {
        let parts = [Some(format!("{:.0} fps", self.shown_fps)), self.rtt(),
            Some(format!("loss {}", percent(self.loss_percent))), Some(self.bitrate())];
        self.after_video(parts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
    }

    /// One log line: what changed since `before`, and the numbers now.
    pub fn log_line(&self, before: &Self) -> String {
        let more = |now: u64, then: u64| now.saturating_sub(then);
        format!(
            "{} rx {:.1} dec {:.1} shown {:.1} fps {} | net +{} pkts lost +{} ({:.1}%) fixed +{} frames lost +{} \
             jitter {:.1} ms rtt {} host {} client {} | sound {} late +{} concealed +{} skipped +{}",
            self.video(), self.received_fps, self.decoded_fps, self.shown_fps, self.bitrate(),
            more(self.packets, before.packets), more(self.packets_lost, before.packets_lost), self.loss_percent,
            more(self.packets_recovered, before.packets_recovered), more(self.frames_lost, before.frames_lost),
            self.jitter_ms, ms(self.rtt_ms), ms(self.host_ms), ms(self.client_ms()), ms(self.audio_buffer_ms),
            more(self.audio_late, before.audio_late), more(self.audio_concealed, before.audio_concealed),
            more(self.audio_skipped, before.audio_skipped))
    }
}

/// Packets lost by their sequence numbers: those between the first and the
/// newest that never came. A repeat is counted once.
pub(crate) struct Losses {
    first: Option<i64>,
    newest: i64,
    received: u64,
    /// The last sequence numbers seen, by their low bits.
    recent: Box<[i64; RECENT]>,
}

const RECENT: usize = 1024;

impl Default for Losses {
    fn default() -> Self { Self { first: None, newest: 0, received: 0, recent: Box::new([-1; RECENT]) } }
}

impl Losses {
    pub(crate) fn push(&mut self, sequence: u16) {
        let unwrapped = match self.first {
            None => {
                let first = (1 << 20) + sequence as i64;
                self.first = Some(first);
                first
            }
            Some(_) => self.newest + sequence.wrapping_sub(self.newest as u16) as i16 as i64,
        };
        // Older than what is remembered: a repeat cannot be told, so skip it.
        if unwrapped <= self.newest - RECENT as i64 { return; }
        self.first = self.first.map(|first| first.min(unwrapped));
        let slot = &mut self.recent[unwrapped as usize % RECENT];
        if *slot == unwrapped { return; }
        *slot = unwrapped;
        self.received += 1;
        self.newest = self.newest.max(unwrapped);
    }

    pub(crate) fn lost(&self) -> u64 {
        self.first.map_or(0, |first| (self.newest - first + 1).max(0) as u64).saturating_sub(self.received)
    }

    pub(crate) fn received(&self) -> u64 { self.received }
}

/// The variation in the packets' arrival, as RTP measures it (RFC 3550):
/// how far each packet's spacing on arrival is from its spacing when sent.
#[derive(Default)]
pub(crate) struct Jitter {
    last: Option<(u32, Instant)>,
    jitter_ms: f64,
}

impl Jitter {
    /// `timestamp` in milliseconds, as the host stamps its sound.
    pub(crate) fn push(&mut self, timestamp: u32, at: Instant) {
        if let Some((last_timestamp, last_at)) = self.last {
            let arrival = if at >= last_at { (at - last_at).as_secs_f64() } else { -(last_at - at).as_secs_f64() };
            let sent = timestamp.wrapping_sub(last_timestamp) as i32 as f64 / 1000.0;
            let difference = ((arrival - sent) * 1000.0).abs();
            self.jitter_ms += (difference - self.jitter_ms) / 16.0;
        }
        self.last = Some((timestamp, at));
    }

    pub(crate) fn ms(&self) -> f32 { self.jitter_ms as f32 }
}

/// Rates over the last whole second of counts that only grow.
pub(crate) struct Rates<const N: usize> {
    since: Option<(Instant, [u64; N])>,
    rates: [f32; N],
}

impl<const N: usize> Default for Rates<N> {
    fn default() -> Self { Self { since: None, rates: [0.0; N] } }
}

impl<const N: usize> Rates<N> {
    /// Takes the counts at `now`; returns the rates a second of them gave.
    pub(crate) fn update(&mut self, now: Instant, counts: [u64; N]) -> [f32; N] {
        match self.since {
            Some((at, before)) if now.duration_since(at) >= SECOND => {
                let seconds = now.duration_since(at).as_secs_f64();
                for (rate, (count, before)) in self.rates.iter_mut().zip(counts.iter().zip(before)) {
                    *rate = (count.saturating_sub(before) as f64 / seconds) as f32;
                }
                self.since = Some((now, counts));
            }
            Some(_) => {}
            None => self.since = Some((now, counts)),
        }
        self.rates
    }
}

const SECOND: Duration = Duration::from_secs(1);

/// What a PC stream's threads count, for its `StreamStats`.
#[derive(Default)]
pub(crate) struct Tally {
    width: u32,
    height: u32,
    fps: u32,
    codec: u32,
    requested_mbps: f32,
    hdr_asked: bool,
    /// Whether the host said it sends HDR; HDR is shown once it says so.
    hdr_sent: bool,
    video: Losses,
    audio: Losses,
    jitter: Jitter,
    video_bytes: u64,
    frames: u64,
    frames_lost: u64,
    last_frame: Option<u32>,
    video_recovered: u64,
    /// Smoothed, once a frame told it.
    host_ms: Option<f32>,
    /// Frames received, video bytes, frames decoded and shown, packets
    /// received and lost.
    rates: Rates<6>,
}

const RTP_HEADER: usize = 12;
const OPUS_DATA: u8 = 97;

impl Tally {
    pub(crate) fn new(config: &crate::Config) -> Self {
        Self { width: config.width, height: config.height, fps: config.fps, codec: config.codec.code(),
            requested_mbps: config.bitrate_kbps as f32 / 1000.0, hdr_asked: config.hdr, ..Self::default() }
    }

    /// The host said whether it sends HDR now.
    pub(crate) fn hdr_sent(&mut self, hdr: bool) {
        self.hdr_sent = hdr;
    }

    /// One video datagram as it arrived.
    pub(crate) fn video_datagram(&mut self, datagram: &[u8]) {
        if datagram.len() < RTP_HEADER { return; }
        self.video.push(u16::from_be_bytes([datagram[2], datagram[3]]));
        self.video_bytes += datagram.len() as u64;
    }

    /// A frame that arrived whole; `recovered` counts the video packets
    /// parity rebuilt so far.
    pub(crate) fn frame(&mut self, frame: &crate::Frame, recovered: u64) {
        self.frames += 1;
        self.video_recovered = recovered;
        if let Some(last) = self.last_frame && frame.index > last { self.frames_lost += (frame.index - last - 1) as u64; }
        self.last_frame = Some(frame.index);
        // In tenths of a millisecond; a host that does not tell sends 0.
        if frame.host_latency > 0 {
            let latency = frame.host_latency as f32 / 10.0;
            self.host_ms = Some(self.host_ms.map_or(latency, |smoothed| smoothed + (latency - smoothed) / 16.0));
        }
    }

    /// One sound datagram as it arrived at `at`.
    pub(crate) fn audio_datagram(&mut self, datagram: &[u8], at: Instant) {
        if datagram.len() <= RTP_HEADER || datagram[1] & 0x7f != OPUS_DATA { return; }
        self.audio.push(u16::from_be_bytes([datagram[2], datagram[3]]));
        self.jitter.push(u32::from_be_bytes(datagram[4..8].try_into().unwrap()), at);
    }

    /// The numbers at `now`, with the frames the player decoded and showed
    /// so far, the sound's playout and the round trip.
    pub(crate) fn snapshot(&mut self, now: Instant, decoded: u64, shown: u64, audio: crate::AudioStats,
        round_trip: Option<Duration>) -> StreamStats
    {
        let received = self.video.received() + self.audio.received();
        let lost = self.video.lost() + self.audio.lost();
        let [received_fps, bytes, decoded_fps, shown_fps, received_rate, lost_rate] =
            self.rates.update(now, [self.frames, self.video_bytes, decoded, shown, received, lost]);
        StreamStats {
            width: self.width,
            height: self.height,
            fps: self.fps,
            codec: self.codec,
            hdr: u32::from(self.hdr_asked && self.hdr_sent),
            received_fps,
            decoded_fps,
            shown_fps,
            bitrate_mbps: bytes * 8.0 / 1e6,
            requested_mbps: self.requested_mbps,
            loss_percent: loss_percent(lost_rate as f64, received_rate as f64),
            jitter_ms: self.jitter.ms(),
            rtt_ms: round_trip.map_or(-1.0, |round_trip| round_trip.as_secs_f32() * 1000.0),
            host_ms: self.host_ms.unwrap_or(-1.0),
            // The player measures the client's parts.
            jitter_buffer_ms: -1.0,
            decode_ms: -1.0,
            hold_ms: -1.0,
            submit_ms: -1.0,
            present_ms: -1.0,
            audio_buffer_ms: audio.depth as f32 * 5.0,
            network: 0,
            packets: received,
            packets_lost: lost,
            packets_recovered: self.video_recovered + audio.recovered,
            frames_lost: self.frames_lost,
            audio_late: audio.late,
            audio_concealed: audio.lost + audio.stretched,
            audio_skipped: audio.skipped,
            lanczos_width: 0,
            lanczos_height: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_applied_lanczos_alongside_the_input_size() {
        let mut stats = StreamStats { width: 1280, height: 720, ..Default::default() };
        assert_eq!(stats.video(), "1280×720");

        (stats.lanczos_width, stats.lanczos_height) = (2560, 1440);
        let video = "1280×720 · Lanczos → 2560×1440";
        assert!(stats.compact().starts_with(video));
        assert!(stats.pills()[0].starts_with(video));
        assert!(stats.log_line(&stats).starts_with(video));
    }

    #[test]
    fn counts_the_packets_that_never_came() {
        let mut losses = Losses::default();
        for sequence in [10, 11, 13, 12, 16] { losses.push(sequence); }
        assert_eq!((losses.received(), losses.lost()), (5, 2));
    }

    #[test]
    fn a_packet_that_overtook_the_first_still_shows_a_later_loss() {
        let mut losses = Losses::default();
        for sequence in [1, 0, 2, 4] { losses.push(sequence); }
        assert_eq!(losses.lost(), 1);
    }

    #[test]
    fn a_repeat_from_long_ago_is_not_counted_again() {
        let mut losses = Losses::default();
        for sequence in 0..=RECENT as u16 { losses.push(sequence); }
        losses.push(0);
        assert_eq!((losses.received(), losses.lost()), (RECENT as u64 + 1, 0));
    }

    #[test]
    fn counts_losses_through_the_wrap_and_ignores_repeats() {
        let mut losses = Losses::default();
        for sequence in [65534, 65535, 65535, 1] { losses.push(sequence); }
        assert_eq!(losses.lost(), 1);
    }

    #[test]
    fn packets_that_arrive_as_they_were_sent_have_no_jitter() {
        let start = Instant::now();
        let mut jitter = Jitter::default();
        for index in 0..50u32 { jitter.push(index * 5, start + Duration::from_millis(index as u64 * 5 + 7)); }
        assert_eq!(jitter.ms(), 0.0);
    }

    #[test]
    fn a_packet_16_ms_late_adds_a_sixteenth_of_it() {
        let start = Instant::now();
        let mut jitter = Jitter::default();
        jitter.push(0, start);
        jitter.push(5, start + Duration::from_millis(5));
        jitter.push(10, start + Duration::from_millis(26));
        assert!((jitter.ms() - 1.0).abs() < 0.01, "{}", jitter.ms());
    }

    #[test]
    fn rates_come_from_whole_seconds() {
        let start = Instant::now();
        let mut rates = Rates::<2>::default();
        assert_eq!(rates.update(start, [0, 0]), [0.0, 0.0]);
        assert_eq!(rates.update(start + Duration::from_millis(500), [30, 1000]), [0.0, 0.0]);
        assert_eq!(rates.update(start + SECOND, [60, 2000]), [60.0, 2000.0]);
        assert_eq!(rates.update(start + SECOND * 3 / 2, [90, 2500]), [60.0, 2000.0]);
        assert_eq!(rates.update(start + SECOND * 3, [150, 2500]), [45.0, 250.0]);
    }

    fn video(sequence: u16, length: usize) -> Vec<u8> {
        let mut datagram = vec![0x90, 96];
        datagram.extend(sequence.to_be_bytes());
        datagram.resize(length, 0);
        datagram
    }

    fn frame(index: u32, host_latency: u16) -> crate::Frame {
        crate::Frame { data: vec![], key: false, index, timestamp: 0, host_latency }
    }

    #[test]
    fn a_pc_stream_counts_its_own_numbers() {
        let start = Instant::now();
        let config = crate::Config { width: 1920, height: 1080, fps: 120, bitrate_kbps: 45_000, codec: crate::Codec::Hevc,
            hdr: true, full_range: false };
        let mut tally = Tally::new(&config);
        let audio = crate::AudioStats { packets: 200, recovered: 2, lost: 1, late: 3, stretched: 4, skipped: 5, depth: 4 };
        assert_eq!(tally.snapshot(start, 0, 0, audio, None).rtt_ms, -1.0);
        // One second: 60 frames of 10 packets of 1250 bytes; packets 7 and 8
        // of the video never came; frame 30 never came whole.
        let mut sequence = 0u16;
        for index in (1..=61).filter(|&index| index != 30) {
            for _ in 0..10 {
                if ![7, 8].contains(&sequence) { tally.video_datagram(&video(sequence, 1250)); }
                sequence += 1;
            }
            tally.frame(&frame(index, 40), 3);
        }
        // Sound every 5 ms, as sent: no jitter; packet 3 is lost.
        for packet in (0..200u16).filter(|&packet| packet != 3) {
            tally.audio_datagram(&crate::audio::tests::data(packet, &[1]), start + Duration::from_millis(packet as u64 * 5));
        }
        let stats = tally.snapshot(start + SECOND, 58, 57, audio, Some(Duration::from_millis(4)));
        assert_eq!(stats, StreamStats {
            width: 1920, height: 1080, fps: 120, codec: 2, hdr: 0,
            received_fps: 60.0, decoded_fps: 58.0, shown_fps: 57.0,
            bitrate_mbps: 598.0 * 1250.0 * 8.0 / 1e6, requested_mbps: 45.0,
            loss_percent: 3.0 / 800.0 * 100.0,
            jitter_ms: 0.0, rtt_ms: 4.0, host_ms: 4.0, jitter_buffer_ms: -1.0, decode_ms: -1.0, hold_ms: -1.0, submit_ms: -1.0, present_ms: -1.0,
            audio_buffer_ms: 20.0, network: 0,
            packets: 598 + 199, packets_lost: 3, packets_recovered: 3 + 2, frames_lost: 1,
            audio_late: 3, audio_concealed: 5, audio_skipped: 5,
            lanczos_width: 0, lanczos_height: 0,
        });
    }

    #[test]
    fn hdr_is_what_the_host_sends() {
        let config = |hdr| crate::Config { width: 2552, height: 1178, fps: 120, bitrate_kbps: 45_000,
            codec: crate::Codec::Hevc, hdr, full_range: false };
        let hdr = |tally: &mut Tally| tally.snapshot(Instant::now(), 0, 0, crate::AudioStats::default(), None).hdr;
        // Asked for: HDR once the host says it sends HDR.
        let mut tally = Tally::new(&config(true));
        assert_eq!(hdr(&mut tally), 0);
        tally.hdr_sent(true);
        assert_eq!(hdr(&mut tally), 1);
        tally.hdr_sent(false);
        assert_eq!(hdr(&mut tally), 0);
        tally.hdr_sent(true);
        assert_eq!(hdr(&mut tally), 1);
        // Not asked for: the stream is SDR whatever the host's display shows.
        let mut tally = Tally::new(&config(false));
        tally.hdr_sent(true);
        assert_eq!(hdr(&mut tally), 0);
    }

    #[test]
    fn the_video_line_says_what_the_stream_is_and_leaves_out_what_is_not_known() {
        let pc = StreamStats { width: 2552, height: 1178, fps: 120, codec: 2, hdr: 1, bitrate_mbps: 29.4,
            requested_mbps: 45.0, ..StreamStats::default() };
        assert_eq!(pc.video(), "HEVC HDR · 2552×1178@120");
        assert_eq!(pc.bitrate(), "29/45 Mb/s");
        // Without a frame rate or a bitrate asked for.
        let xbox = StreamStats { width: 1280, height: 720, codec: 1, bitrate_mbps: 9.46, ..StreamStats::default() };
        assert_eq!(xbox.video(), "H.264 · 1280×720");
        assert_eq!(xbox.bitrate(), "9.5 Mb/s");
        assert_eq!(StreamStats { hdr: 1, ..StreamStats::default() }.video(), "HDR");
        assert_eq!(StreamStats::default().video(), "");
        assert_eq!(StreamStats { width: 1280, fps: 60, ..StreamStats::default() }.video(), "");
    }

    #[test]
    fn webrtc_names_its_codecs_as_the_core_does() {
        assert_eq!(crate::Codec::from_webrtc("video/H264"), Some(crate::Codec::H264));
        assert_eq!(crate::Codec::from_webrtc("H265"), Some(crate::Codec::Hevc));
        assert_eq!(crate::Codec::from_webrtc("video/AV1"), Some(crate::Codec::Av1));
        assert_eq!(crate::Codec::from_webrtc("video/VP8"), None);
        assert_eq!([crate::Codec::H264, crate::Codec::Hevc, crate::Codec::Av1].map(crate::Codec::code), [1, 2, 3]);
    }

    #[test]
    fn the_overlay_shows_every_field_and_a_dash_for_what_is_not_known() {
        let stats = StreamStats {
            width: 1920, height: 1080, fps: 60, codec: 2, hdr: 1, shown_fps: 59.7, network: 1, rtt_ms: 3.2,
            bitrate_mbps: 18.46, requested_mbps: 30.0, loss_percent: 0.25,
            jitter_ms: 1.6, host_ms: -1.0, jitter_buffer_ms: -1.0, decode_ms: 4.0, hold_ms: -1.0, submit_ms: -1.0, present_ms: 8.0,
            audio_buffer_ms: 20.0, audio_concealed: 3,
            ..StreamStats::default()
        };
        assert_eq!(stats.pills(), [
            "HEVC HDR · 1920×1080@60 · 60 fps", "Wi-Fi · RTT 3 ms", "18/30 Mb/s · loss 0.2%",
            "Jitter 2 ms · host — · client 12 ms",
            "Sound 20 ms · 3 gaps",
        ]);
    }

    #[test]
    fn the_client_time_adds_up_the_parts_that_were_measured() {
        let unknown = StreamStats { jitter_buffer_ms: -1.0, decode_ms: -1.0, hold_ms: -1.0, submit_ms: -1.0, present_ms: -1.0, ..StreamStats::default() };
        assert_eq!(unknown.client_ms(), -1.0);
        let all = StreamStats { jitter_buffer_ms: 1.0, decode_ms: 3.5, hold_ms: 0.25, submit_ms: 1.25, present_ms: 8.0,
            ..unknown };
        assert_eq!(all.client_ms(), 14.0);
        assert_eq!(StreamStats { decode_ms: 4.0, present_ms: 2.0, ..unknown }.client_ms(), 6.0);
    }

    #[test]
    fn the_compact_overlay_is_one_line_with_the_main_numbers() {
        let stats = StreamStats { width: 2552, height: 1178, fps: 120, codec: 2, hdr: 1, shown_fps: 59.6, rtt_ms: 3.2,
            loss_percent: 0.25, bitrate_mbps: 29.4, requested_mbps: 45.0, ..StreamStats::default() };
        assert_eq!(stats.compact(), "HEVC HDR · 2552×1178@120 · 60 fps · RTT 3 ms · loss 0.2% · 29/45 Mb/s");
        let unknown = StreamStats { rtt_ms: -1.0, loss_percent: -1.0, ..StreamStats::default() };
        // A round trip not known is left out, not shown as a dash.
        assert_eq!(unknown.compact(), "0 fps · loss — · 0.0 Mb/s");
        assert_eq!(unknown.pills()[1], "0.0 Mb/s · loss —");
        let wifi = StreamStats { network: 1, ..unknown };
        assert_eq!(wifi.pills()[1], "Wi-Fi");
    }

    #[test]
    fn loss_is_the_share_of_packets_sent_that_were_lost() {
        assert_eq!(loss_percent(1.0, 99.0), 1.0);
        assert_eq!(loss_percent(0.0, 100.0), 0.0);
        // A replaced stream makes the received count go back.
        assert_eq!(loss_percent(10.0, -10.0), 0.0);
    }

    #[test]
    fn the_log_line_says_what_changed() {
        let before = StreamStats { packets: 100, packets_lost: 1, audio_concealed: 2, ..StreamStats::default() };
        let now = StreamStats { width: 1920, height: 1080, codec: 1, packets: 1300, packets_lost: 4, audio_concealed: 5,
            rtt_ms: 4.0, host_ms: -1.0, jitter_buffer_ms: -1.0, decode_ms: -1.0, hold_ms: -1.0, submit_ms: -1.0, present_ms: -1.0,
            audio_buffer_ms: 20.0, ..StreamStats::default() };
        let line = now.log_line(&before);
        assert!(line.starts_with("H.264 · 1920×1080 rx "), "{line}");
        assert!(line.contains("net +1200 pkts lost +3 "), "{line}");
        assert!(line.contains("rtt 4 ms host — client —"), "{line}");
        assert!(line.contains("sound 20 ms late +0 concealed +3 skipped +0"), "{line}");
    }
}
