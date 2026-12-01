//! stats / hud-stats / video-timing emission, mirroring the Python worker's
//! cadence and field names (host journal mapping in src/media.rs).

use crate::{clock, pipeline::VideoBranch, protocol, state::State};
use gstreamer::prelude::*;
use gstreamer_base::prelude::BaseSinkExt;
use serde_json::json;
use std::sync::{Arc, Mutex};

pub fn emit_stats(state: &mut State, queue: Option<&gstreamer::Element>, webrtc: Option<&gstreamer::Element>) {
    if state.capture_diagnostics {
        if let Some(webrtc) = webrtc {
            crate::transport::request_transport_stats(webrtc, &state.transport);
        }
    }
    if !state.stage_profile.is_empty() || !state.motion_profile.is_empty() {
        protocol::event("vulkan-stage-profile", json!({
            "time": clock::now_ms(),
            "width": state.width,
            "height": state.height,
            "samples": state.stage_profile.iter()
                .map(|(a, b, c, d, e)| json!([a, b, c, d, e])).collect::<Vec<_>>(),
            "motion": state.motion_profile,
        }));
        state.stage_profile.clear();
        state.motion_profile.clear();
    }
    let depth = state.queue_depth(queue);
    protocol::event("stats", json!({
        "time": clock::now_ms(),
        "width": state.width,
        "height": state.height,
        "encodedFrames": state.encoded_frames,
        "encodedBytes": state.encoded_bytes,
        "decodedFrames": state.decoded_frames,
        "renderedFrames": state.rendered_frames,
        "sinkDropped": state.sink_dropped,
        "queueInput": state.queue_in,
        "queueOutput": state.queue_out,
        "queueDepth": depth,
    }));
}

pub fn emit_video_timing(state: &mut State, pts: u64, sink_at: f64) {
    if !state.benchmark { return; }
    if sink_at - state.last_video_timing_emit < 250.0 { return; }
    let Some(timing) = state.frame_timing.get(&pts) else { return };
    state.last_video_timing_emit = sink_at;
    protocol::event("video-timing", json!({
        "receivedAt": timing.received_at,
        "sinkAt": sink_at,
        "preJitter": timing.pre_jitter,
        "captureAt": timing.capture_at,
        "srWallGapMs": timing.sr_wall_gap_ms,
    }));
}

pub(crate) struct HudSample {
    time: f64,
    encoded: u64,
    decoded: u64,
    presented: Option<u64>,
    rendered: u64,
    bytes: u64,
    output_drops: u64,
}

pub fn refresh_hud(state: &Arc<Mutex<State>>, webrtc: Option<&gstreamer::Element>, video: Option<&VideoBranch>) {
    let now = clock::now_ms();
    let sink_presented = video
        .and_then(|video| video.sink.dynamic_cast_ref::<gstreamer_base::BaseSink>())
        .and_then(|sink| sink.stats().get::<u64>("rendered").ok());
    let mut st = state.lock().unwrap();
    let presented = st.vulkan_presented.or(sink_presented);
    let depth = st.queue_depth(video.and_then(|video| video.queue.as_ref()));
    let drops = st.queue_drops(depth);
    let sink_drops = st.sink_dropped;
    let sample = HudSample { time: now, encoded: st.encoded_frames, decoded: st.decoded_frames,
        presented, rendered: st.rendered_frames, bytes: st.encoded_bytes, output_drops: drops + sink_drops };
    let Some(previous) = st.hud_snapshot.replace(sample) else {
        drop(st);
        request_hud_transport(state, webrtc);
        return;
    };
    let elapsed_ms = (now - previous.time).max(1e-3);
    let per_second = |count, before| interval_rate(count, before, elapsed_ms);
    let fps = per_second(st.decoded_frames, previous.decoded).unwrap_or_default();
    let encoded_fps = per_second(st.encoded_frames, previous.encoded).unwrap_or_default();
    let present_fps = presented.zip(previous.presented).and_then(|(count, before)| per_second(count, before));
    let mbps = per_second(st.encoded_bytes, previous.bytes).unwrap_or_default() * 8.0 / 1e6;
    let output_drops = (drops + sink_drops).saturating_sub(previous.output_drops);
    let (width, height, viewport) = (st.width, st.height, st.viewport);
    let transport = &st.hud_transport;
    let (rtt, jitter, lost) = (transport.rtt_ms, transport.jitter_ms, transport.rtp_lost);
    let client_ms = median(st.hud_video_latency.iter().copied());
    {
        let ms = |value: Option<f64>| match value {
            None => "—".to_string(),
            Some(v) if v < 1.0 => format!("{v:.2} ms"),
            Some(v) => format!("{v:.0} ms"),
        };
        let loss = lost.map(|v| v.to_string()).unwrap_or_else(|| "—".to_string());
        let russian = st.russian;
        // The compact line is the core's, as on the iPhone.
        // Both counts of one WebRTC report: a reply between two reads would pair counts of two.
        let (now_lost, now_received) = (st.hud_transport.rtp_lost, st.hud_transport.rtp_received);
        let interval = interval_loss(now_lost, now_received, st.hud_loss_base);
        st.hud_loss_base = now_lost.zip(now_received);
        // The decoder's picture once it has one, not the size the worker started with.
        let xbox = (st.xbox_codec, limit_kbps().map_or(0.0, |limit| limit as f32 / 1000.0));
        let shown = present_fps.unwrap_or_else(|| per_second(st.rendered_frames, previous.rendered).unwrap_or_default());
        let mut stats = hud_stats(st.pc_stats, xbox, st.decoded_size(), (fps, shown), mbps, rtt, interval);
        (stats.lanczos_width, stats.lanczos_height) = st.lanczos_output.unwrap_or_default();
        st.hud_compact_rate = stats.compact();
        st.hud_compact = String::new();
        // The worker's own presenter measures up to the present call.
        let latency_line = match (st.present_stages.is_empty(), russian) {
            (true, true) => format!("Видео: после джиттер-буфера → вход видеовывода {}", ms(client_ms)),
            (true, false) => format!("Video: after jitter buffer → sink input {}", ms(client_ms)),
            (false, true) => format!("Видео: приход кадра → передан экрану {}", ms(client_ms)),
            (false, false) => format!("Video: frame arrival → given to the screen {}", ms(client_ms)),
        };
        let hdr = st.hdr_peak_nits.map(|nits| if russian { format!("HDR10 · пик кадра ~{nits:.0} нит") }
            else { format!("HDR10 · frame peak ~{nits:.0} nits") });
        st.hud_metrics = vec![
            frame_rate_line(russian, encoded_fps, fps, present_fps),
            format!("Viewport {}×{} · {} · LSFG {}", viewport.0, viewport.1, st.decoder_name,
                if st.lsfg { "on" } else { "off" }),
            format!("Video {}", stats.bitrate()),
            transport_line(rtt.map(|_| ms(rtt)), &ms(jitter), &loss),
            latency_line,
            if russian { format!("Пропуски на выводе +{output_drops} · всего ~{} · очередь {depth}", drops + sink_drops) }
            else { format!("Output drops +{output_drops} · total ~{} · queue {depth}", drops + sink_drops) },
        ];
        st.hud_metrics.extend(hdr);
        if let Some(((screen_width, screen_height), filter)) = st.scaled_to {
            st.hud_metrics.push(if russian {
                format!("Поток {width}×{height} → экран {screen_width}×{screen_height} · SteamOS {filter}")
            } else {
                format!("Stream {width}×{height} → screen {screen_width}×{screen_height} · SteamOS {filter}")
            });
        }
        if !st.present_stages.is_empty() {
            let stage = |index: usize| median(st.present_stages.iter().map(|stages| stages[index])).unwrap_or(0.0);
            let line = format!("Decode {:.1} · wait {:.1} · copy {:.1} · present {:.1} ms",
                stage(0), stage(1), stage(2), stage(3));
            st.hud_metrics.push(line);
        }
        if let Some(title) = st.preview.clone() {
            st.hud_compact_rate = title;
            st.hud_compact = if russian {
                format!("{height}p · источник {fps:.0} FPS · A сравнить · B назад")
            } else {
                format!("{height}p · source {fps:.0} FPS · A compare · B back")
            };
            st.hud_metrics.clear();
        }
    }
    let fields = json!({
        "width": width,
        "height": height,
        "viewportWidth": viewport.0,
        "viewportHeight": viewport.1,
        "decodedFps": fps,
        "encodedFps": encoded_fps,
        "presentFps": present_fps,
        "videoMbps": mbps,
        "encodedBytes": st.encoded_bytes,
        "encodedFrames": st.encoded_frames,
        "limitKbps": limit_kbps(),
        "rttMs": rtt,
        "jitterMs": jitter,
        "rtpLost": lost,
        "videoClientMs": client_ms,
        "queueDepth": depth,
        "queueDrops": drops,
        "sinkDrops": sink_drops,
        "outputDropsInSample": output_drops,
    });
    drop(st);
    protocol::event("hud-stats", fields);
    request_hud_transport(state, webrtc);
}

fn interval_rate(count: u64, before: u64, elapsed_ms: f64) -> Option<f64> {
    Some(count.checked_sub(before)? as f64 * 1000.0 / elapsed_ms)
}

fn frame_rate_line(russian: bool, encoded: f64, decoded: f64, presented: Option<f64>) -> String {
    let output = presented.map_or_else(|| "—".into(), |fps| format!("{fps:.0}"));
    if russian { format!("FPS · вход {encoded:.0} · декодер {decoded:.0} · вывод {output}") }
    else { format!("FPS · input {encoded:.0} · decode {decoded:.0} · output {output}") }
}

fn median(samples: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<f64> = samples.filter(|v| v.is_finite()).collect();
    if values.is_empty() { return None; }
    values.sort_by(|a, b| a.total_cmp(b));
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 0 { (values[mid - 1] + values[mid]) / 2.0 } else { values[mid] })
}

/// `None` for a stream without a limit.
fn limit_kbps() -> Option<u32> {
    Some(crate::LIMIT_KBPS.load(std::sync::atomic::Ordering::Relaxed)).filter(|&limit| limit != 0)
}

/// The HUD's numbers: a PC stream's from the core, an Xbox stream's from
/// WebRTC (`xbox`: its codec and the bitrate its offer asked for; `loss`
/// over the last interval), with the
/// picture `size`, the frames decoded and shown and the bitrate the worker
/// counts.
pub fn hud_stats(pc: Option<gamestream::StreamStats>, (xbox_codec, xbox_requested): (u32, f32), size: (u32, u32), (decoded_fps, shown_fps): (f64, f64),
    mbps: f64, rtt: Option<f64>, loss: Option<f32>) -> gamestream::StreamStats
{
    let base = pc.unwrap_or(gamestream::StreamStats { fps: playwake_core::pacing::XBOX_FPS, codec: xbox_codec,
        requested_mbps: xbox_requested,
        rtt_ms: -1.0, loss_percent: -1.0,
        ..Default::default() });
    // The decoder's picture, once it has one.
    let (width, height) = if size.0 > 0 && size.1 > 0 { size } else { (base.width, base.height) };
    gamestream::StreamStats {
        width,
        height,
        shown_fps: shown_fps as f32,
        decoded_fps: decoded_fps as f32,
        bitrate_mbps: mbps as f32,
        rtt_ms: rtt.map_or(base.rtt_ms, |rtt| rtt as f32),
        loss_percent: loss.unwrap_or(base.loss_percent),
        ..base
    }
}

/// Packets lost of those sent since the last sample, from WebRTC's running
/// counts; unknown without both counts now and before.
pub fn interval_loss(lost: Option<i64>, received: Option<i64>, before: Option<(i64, i64)>) -> Option<f32> {
    let ((lost, received), (lost_before, received_before)) = (lost.zip(received)?, before?);
    Some(gamestream::loss_percent((lost - lost_before) as f64, (received - received_before) as f64))
}

/// HUD rtt/jitter/loss of a PC stream, from the numbers the core counts
/// (`gamestream::StreamStats`, the model the iPhone shows too).
pub fn pc_transport(transport: &mut crate::state::HudTransport, stats: &gamestream::StreamStats) {
    transport.rtt_ms = (stats.rtt_ms >= 0.0).then_some(stats.rtt_ms as f64);
    transport.jitter_ms = Some(stats.jitter_ms as f64);
    transport.rtp_lost = Some(stats.packets_lost as i64);
}

/// HUD rtt/jitter/loss from get-stats (Python hud_transport_reply). Report
/// fields are keyed by candidate/pair id, not by an inner "id" field.
pub fn request_hud_transport(state: &Arc<Mutex<State>>, webrtc: Option<&gstreamer::Element>) {
    let Some(webrtc) = webrtc else { return };
    {
        let mut st = state.lock().unwrap();
        if st.hud_transport.pending { return; }
        st.hud_transport.pending = true;
    }
    let state = state.clone();
    let promise = gstreamer::Promise::with_change_func(move |reply| {
        let mut st = state.lock().unwrap();
        st.hud_transport.pending = false;
        let Ok(Some(reply)) = reply else { return };
        let records: Vec<(String, gstreamer::Structure)> = reply.iter()
            .filter_map(|(name, value)| value.get::<gstreamer::Structure>().ok().map(|s| (name.to_string(), s)))
            .collect();
        let selected = records.iter()
            .find_map(|(_, s)| s.get::<String>("selected-candidate-pair-id").ok());
        let pair = selected.as_deref()
            .and_then(|id| records.iter().find(|(name, _)| name == id).map(|(_, s)| s))
            .or_else(|| records.iter().find(|(_, s)| s.get::<bool>("selected") == Ok(true)).map(|(_, s)| s));
        if let Some(pair) = pair {
            if let Some(rtt) = number(pair, "current-round-trip-time") {
                st.hud_transport.rtt_ms = Some(rtt * 1000.0);
            }
        }
        if let Some((_, inbound)) = records.iter().find(|(_, s)| {
            s.name().as_str() == "inbound-rtp" && s.get::<String>("kind").as_deref() == Ok("video")
        }) {
            if let Some(jitter) = number(inbound, "jitter") {
                st.hud_transport.jitter_ms = Some(jitter * 1000.0);
            }
            if let Some(lost) = signed(inbound, "packets-lost") {
                st.hud_transport.rtp_lost = Some(lost);
            }
            if let Some(received) = signed(inbound, "packets-received") {
                st.hud_transport.rtp_received = Some(received);
            }
        }
    });
    webrtc.emit_by_name::<()>("get-stats", &[&None::<gstreamer::Pad>, &promise]);
}

fn number(structure: &gstreamer::Structure, key: &str) -> Option<f64> {
    structure.get::<f64>(key).ok()
        .or_else(|| structure.get::<u64>(key).ok().map(|v| v as f64))
        .or_else(|| structure.get::<i64>(key).ok().map(|v| v as f64))
        .or_else(|| structure.get::<u32>(key).ok().map(|v| v as f64))
        .or_else(|| structure.get::<i32>(key).ok().map(|v| v as f64))
}

fn signed(structure: &gstreamer::Structure, key: &str) -> Option<i64> {
    structure.get::<i64>(key).ok()
        .or_else(|| structure.get::<i32>(key).ok().map(|v| v as i64))
        .or_else(|| structure.get::<u64>(key).ok().map(|v| v as i64))
        .or_else(|| structure.get::<u32>(key).ok().map(|v| v as i64))
        .or_else(|| structure.get::<f64>(key).ok().map(|v| v as i64))
}

/// The detail line of the transport: a round trip not known is left out, as
/// a SteamOS Xbox stream's WebRTC reports none.
fn transport_line(rtt: Option<String>, jitter: &str, lost: &str) -> String {
    [rtt.map(|rtt| format!("RTT {rtt}")), Some(format!("jitter {jitter} · RTP lost {lost}"))]
        .into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn diagnostics_use_measured_frame_rates_and_leave_unknown_output_blank() {
        use super::{frame_rate_line, interval_rate};
        let input = interval_rate(120, 0, 2_000.0).unwrap();
        let decoded = interval_rate(180, 60, 2_000.0).unwrap();
        let output = interval_rate(160, 80, 2_000.0);
        assert_eq!(frame_rate_line(false, input, decoded, output), "FPS · input 60 · decode 60 · output 40");
        assert_eq!(frame_rate_line(true, input, decoded, None), "FPS · вход 60 · декодер 60 · вывод —");
        assert_eq!(interval_rate(5, 10, 1_000.0), None);
    }

    #[test]
    fn the_transport_line_leaves_an_unknown_round_trip_out() {
        assert_eq!(super::transport_line(None, "0.40 ms", "0"), "jitter 0.40 ms · RTP lost 0");
        assert_eq!(super::transport_line(Some("4 ms".into()), "—", "—"), "RTT 4 ms · jitter — · RTP lost —");
    }

    #[test]
    fn the_compact_line_shows_what_the_iphone_shows() {
        // A PC stream: the core's loss and round trip.
        let pc = gamestream::StreamStats { width: 2552, height: 1178, fps: 120, codec: 2, hdr: 1, requested_mbps: 45.0,
            rtt_ms: 4.0, loss_percent: 0.5, ..Default::default() };
        let stats = super::hud_stats(Some(pc), (0, 0.0), (2552, 1178), (60.0, 59.6), 29.4, Some(4.0), None);
        assert_eq!(stats.compact(), "HEVC HDR · 2552×1178@120 · 60 fps · RTT 4 ms · loss 0.5% · 29/45 Mb/s");
        // Before the decoder has a picture, the size the PC was asked for.
        assert_eq!(super::hud_stats(Some(pc), (0, 0.0), (0, 0), (0.0, 0.0), 0.0, None, None).video(), pc.video());
        // The frames shown, not those decoded: a sink that drops half shows 30.
        let stats = super::hud_stats(Some(pc), (0, 0.0), (2552, 1178), (60.0, 30.0), 29.4, Some(4.0), None);
        assert!(stats.compact().contains(" · 30 fps · "), "{}", stats.compact());
        // An Xbox stream before its second sample: loss not known yet; its
        // codec from WebRTC, its picture from the decoder.
        let stats = super::hud_stats(None, (1, 20.0), (1280, 720), (60.0, 60.0), 10.0, None, None);
        assert_eq!(stats.compact(), "H.264 · 1280×720@60 · 60 fps · loss — · 10/20 Mb/s");
    }

    #[test]
    fn xbox_loss_comes_from_the_change_in_webrtcs_counts() {
        assert_eq!(super::interval_loss(Some(11), Some(1099), Some((10, 1000))), Some(1.0));
        assert_eq!(super::interval_loss(Some(11), Some(1099), None), None);
        assert_eq!(super::interval_loss(Some(11), None, Some((10, 1000))), None);
    }

    #[test]
    fn a_pc_stream_fills_the_transport_line_from_the_core() {
        let mut transport = crate::state::HudTransport::default();
        let stats = gamestream::StreamStats { rtt_ms: 4.5, jitter_ms: 1.25, packets_lost: 7, ..Default::default() };
        super::pc_transport(&mut transport, &stats);
        assert_eq!((transport.rtt_ms, transport.jitter_ms, transport.rtp_lost), (Some(4.5), Some(1.25), Some(7)));
        // A round trip not measured yet shows as unknown.
        super::pc_transport(&mut transport, &gamestream::StreamStats { rtt_ms: -1.0, ..Default::default() });
        assert_eq!(transport.rtt_ms, None);
    }

    #[test]
    fn median_handles_empty_odd_even_and_invalid() {
        assert_eq!(super::median(std::iter::empty()), None);
        assert_eq!(super::median([30.0, 10.0, 20.0].into_iter()), Some(20.0));
        assert_eq!(super::median([40.0, 10.0, 30.0, 20.0].into_iter()), Some(25.0));
        assert_eq!(super::median([f64::NAN, 12.0, f64::INFINITY].into_iter()), Some(12.0));
    }
}