//! Video/audio branch construction and pad probes.

use crate::{clock, probe, protocol, state::{State, Timing}};
use playwake_core::decoder::{self, Decoder, Hardware};
use gamestream::Codec;
use gstreamer as gst;
use gstreamer::glib;
use gstreamer::prelude::*;
use gstreamer_video::prelude::*;
use serde_json::json;
use std::sync::{Arc, Mutex};

pub struct VideoBranch {
    pub bin: gst::Bin,
    pub sink: gst::Element,
    pub queue: Option<gst::Element>,
    pub decoder: String,
    pub renderer: String,
    pub conversion: Option<String>,
    lanczos: Option<LanczosScale>,
}

impl VideoBranch {
    pub fn resize_lanczos(&mut self, window: (u32, u32)) {
        if let Some(scale) = self.lanczos.as_mut() { scale.resize(window); }
    }
}

const LANCZOS_STAGE: &str =
    "videoscale name=lanczos method=lanczos n-threads=2 add-borders=true ! \
     capsfilter name=lanczos_size caps=video/x-raw caps-change-mode=delayed ! ";

struct LanczosScale {
    source: gst::Pad,
    filter: gst::Element,
    size: Option<(u32, u32, gst::Fraction)>,
}

impl LanczosScale {
    fn resize(&mut self, mut window: (u32, u32)) {
        let Some(caps) = self.source.current_caps() else { return };
        let Ok(input) = gstreamer_video::VideoInfo::from_caps(&caps) else { return };
        // Keep P010 sizes even for the Vulkan presenter's chroma-plane copy.
        if input.format() == gstreamer_video::VideoFormat::P01010le {
            window = (window.0 & !1, window.1 & !1);
        }
        let size = lanczos_size(input.width(), input.height(), input.par(), window)
            .map_or((input.width(), input.height(), input.par()), |(width, height)| {
                (width, height, gst::Fraction::new(1, 1))
            });
        if self.size == Some(size) { return; }
        let (width, height, par) = size;
        let caps = gst::Caps::builder("video/x-raw").field("width", width as i32).field("height", height as i32)
            .field("pixel-aspect-ratio", par).build();
        self.filter.set_property("caps", caps);
        self.size = Some(size);
    }
}

/// Report the sizes negotiated for buffers actually leaving the filter.
fn track_lanczos_output(scaler: &gst::Element, state: Arc<Mutex<State>>) {
    let sink = scaler.static_pad("sink").unwrap();
    scaler.static_pad("src").unwrap().add_probe(gst::PadProbeType::BUFFER, move |src, _| {
        let video = |pad: &gst::Pad| {
            let caps = pad.current_caps()?;
            gstreamer_video::VideoInfo::from_caps(&caps).ok()
        };
        let enlarged = video(&sink).zip(video(src)).and_then(|(input, output)| {
            lanczos_size(input.width(), input.height(), input.par(), (output.width(), output.height()))
        });
        state.lock().unwrap().lanczos_output = enlarged;
        gst::PadProbeReturn::Ok
    });
}

/// Set a square-pixel canvas only if the picture inside its borders grows.
fn lanczos_size(width: u32, height: u32, par: gst::Fraction, window: (u32, u32)) -> Option<(u32, u32)> {
    let grows = u64::from(window.0) * par.denom() as u64 > u64::from(width) * par.numer() as u64
        && window.1 > height;
    grows.then_some(window)
}

/// The parser of a codec, its hardware decoders best first and its software
/// one. VA-API decodes on AMD and Intel GPUs, NVDEC on NVIDIA ones.
fn elements(codec: Codec) -> Result<(&'static str, [&'static str; 2], &'static str), String> {
    match codec {
        Codec::H264 => Ok(("h264parse", ["vah264dec", "nvh264dec"], "avdec_h264")),
        Codec::Hevc => Ok(("h265parse", ["vah265dec", "nvh265dec"], "avdec_h265")),
        Codec::Av1 => Err("AV1 streams are not supported".into()),
    }
}

/// Whether the GPU decodes `codec`: one of its hardware decoders is there,
/// on AMD, Intel or NVIDIA.
pub fn decodes_in_hardware(codec: Codec) -> bool {
    elements(codec).is_ok_and(|(_, candidates, _)|
        !hardware_decoders(candidates, |name| gst::ElementFactory::find(name).is_some()).is_empty())
}

/// The hardware decoders this machine has, best first, with what their frames
/// need on the way to the screen: a VA frame goes through vapostproc, which a
/// driver without video processing lacks. `has` says whether GStreamer has an
/// element.
fn hardware_decoders(candidates: [&'static str; 2], has: impl Fn(&str) -> bool) -> Vec<&'static str> {
    candidates.into_iter().filter(|name| has(name) && (!name.starts_with("va") || has("vapostproc"))).collect()
}

/// The decoders to try for a codec, best first, as the core's rule orders
/// them for what `hardware_decoder` does. `preferred` (ALLY_DECODER, set by
/// hand for debugging) goes first when it decodes this codec.
fn decoders(codec: Codec, hardware_decoder: Option<&str>, hardware: Hardware, preferred: Option<&str>)
    -> Result<Vec<String>, String> {
    let (_, _, software_decoder) = elements(codec)?;
    let mut choices: Vec<String> = decoder::order(hardware).iter().filter_map(|kind| match kind {
        Decoder::Hardware => hardware_decoder.map(str::to_owned),
        Decoder::Software => Some(software_decoder.to_owned()),
    }).collect();
    let family = if codec == Codec::Hevc { "h265" } else { "h264" };
    if let Some(preferred) = preferred.filter(|name| name.contains(family)) {
        choices.retain(|choice| choice != preferred);
        choices.insert(0, preferred.to_owned());
    }
    Ok(choices)
}

/// A decoder's options unless ALLY_DECODER_OPTS names others (an empty value
/// counts). libav on one thread hands each frame on as soon as it is decoded;
/// its frame threads would hold frames back.
fn default_options(decoder: &str) -> &'static str {
    if decoder.starts_with("avdec_") { "max-threads=1" } else { "" }
}

/// The audio branch's depayloader and sink options. Audio in step with the
/// video plays by the clock; otherwise it plays as it comes. Only
/// PulseAudio's sink has the buffer sizes; the fallback sink would refuse them.
fn audio_output(rtp: bool, sync: bool, sink: &str) -> (&'static str, &'static str) {
    let depay = if rtp { "rtpopusdepay ! " } else { "" };
    match (sync, sink) {
        (true, _) => (depay, "sync=true"),
        // A PC can start the video without sending audio. Do not make the
        // video wait for the first audio buffer to preroll the audio sink.
        (false, "pulsesink") if !rtp => (depay, "sync=false async=false buffer-time=100000 latency-time=10000"),
        (false, "pulsesink") => (depay, "sync=false buffer-time=100000 latency-time=10000"),
        (false, _) => (depay, "sync=false"),
    }
}

const SOFTWARE_WINDOW_OUTPUT: &str = "videoscale ! videoconvert ! video/x-raw,format=BGRx ! ximagesink";

/// The chain from `decoder` into an X11 window, and where the frame is
/// scaled. ximagesink does not scale, so the chain fits the frame to the
/// window: a 1080p Xbox stream on a 1280×800 screen, or a PC stream's window
/// above the on-screen keyboard. A VA decoder's frame stays on the GPU, where
/// vapostproc scales it and converts its colour; only the small frame comes
/// to memory. Otherwise videoscale scales before the colour conversion,
/// which then handles the smaller frame. Both keep the frame's shape in a
/// window of another, with black borders: videoscale does by default,
/// vapostproc only with add-borders.
fn window_output(decoder: &str) -> (&'static str, &'static str) {
    if decoder.starts_with("va") {
        ("vapostproc add-borders=true ! video/x-raw,format=BGRx ! ximagesink", "gpu_scale")
    } else if decoder == "vulkanh264dec" {
        ("vulkandownload ! videoscale ! videoconvert ! video/x-raw,format=BGRx ! ximagesink", "cpu_scale")
    } else {
        (SOFTWARE_WINDOW_OUTPUT, "cpu_scale")
    }
}

/// The decoder for a codec, its options and what the hardware decoder does.
pub fn choose_decoder(codec: Codec) -> Result<(String, String, Hardware), String> {
    let (parser, candidates, _) = elements(codec)?;
    let started = std::time::Instant::now();
    // The first one that decodes: a GPU the worker cannot reach probes as missing.
    let (hardware_decoder, hardware) = hardware_decoders(candidates, |name| gst::ElementFactory::find(name).is_some())
        .into_iter()
        .map(|name| (Some(name), probe::hardware(codec, parser, name)))
        .find(|(_, hardware)| *hardware != Hardware::Missing)
        .unwrap_or((None, Hardware::Missing));
    eprintln!("decoder probe: {hardware_decoder:?} {hardware:?} in {} ms", started.elapsed().as_millis());
    let choices = decoders(codec, hardware_decoder, hardware, std::env::var("ALLY_DECODER").ok().as_deref())?;
    let name = choices.iter()
        .find(|c| gst::ElementFactory::find(c).is_some())
        .ok_or(format!("GStreamer {codec:?} decoder unavailable"))?
        .clone();
    let mut opts = std::env::var("ALLY_DECODER_OPTS").unwrap_or_else(|_| default_options(&name).to_owned());
    if !opts.is_empty() {
        let factory = gst::ElementFactory::find(&name);
        opts = opts.split_whitespace()
            .filter(|part| factory.as_ref().is_some_and(|f| f.find_property(part.split('=').next().unwrap_or("")).is_some()))
            .collect::<Vec<_>>()
            .join(" ");
    }
    Ok((name, opts, hardware))
}

pub fn attach_video(
    pipeline: &gst::Pipeline,
    pad: &gst::Pad,
    state: Arc<Mutex<State>>,
    renderer: &str,
    window_id: Option<u64>,
    lsfg: bool,
    lanczos_upscale: bool,
    quit: glib::MainLoop,
    rtp: bool,
    codec: Codec,
    // A 10-bit stream, which only the worker's own presenter can show.
    deep: bool,
) -> Result<VideoBranch, String> {
    let (decoder, decoder_opts, hardware) = choose_decoder(codec)?;
    let parser = elements(codec)?.0;
    // A VA decoder leaves the frame on the GPU; these sinks take it from memory.
    let va = decoder.starts_with("va");
    let vulkan = renderer == "vulkan";
    let lanczos = lanczos_upscale && window_id.is_some();
    // Work in the decoded format. Asking the decoder for system memory
    // keeps VA post-processing from scaling before Lanczos sees the frame.
    let scale = if lanczos {
        let download = if decoder == "vulkanh264dec" { "vulkandownload ! " } else { "" };
        format!("{download}{LANCZOS_STAGE}")
    } else {
        String::new()
    };
    let mut conversion: Option<String> = None;
    let video_output = if deep {
        conversion = Some("vk_p010".into());
        format!("{scale}video/x-raw,format=P010_10LE ! appsink max-buffers=1 drop=true")
    } else if vulkan {
        let queue = "queue name=video_queue max-size-buffers=2 max-size-bytes=0 max-size-time=0 leaky=downstream ! ";
        let download = if va && !lanczos { "vapostproc ! video/x-raw,format=NV12 ! " } else { "" };
        let mut raw = "";
        let chain = if decoder == "vulkanh264dec" && !lanczos {
            conversion = Some("vk_zero_copy".into());
            "vulkancolorconvert ! video/x-raw(memory:VulkanImage),format=BGRA ! vulkansink"
        } else if va
            && std::env::var("ALLY_VULKAN_CONVERSION").as_deref() != Ok("cpu")
            && gst::ElementFactory::find("vulkancolorconvert").is_some()
        {
            conversion = Some("gpu_nv12".into());
            if lanczos { raw = "videoconvert ! video/x-raw,format=NV12 ! "; }
            "vulkanupload name=upload ! vulkancolorconvert ! video/x-raw(memory:VulkanImage),format=BGRA ! vulkansink"
        } else {
            conversion = Some("cpu_bgra".into());
            "videoconvert ! video/x-raw,format=BGRA ! vulkanupload name=upload ! vulkansink"
        };
        format!("{queue}{download}{scale}{raw}{chain}")
    } else if lanczos {
        conversion = Some("cpu_scale".into());
        format!("{scale}{SOFTWARE_WINDOW_OUTPUT}")
    } else if window_id.is_some() {
        let (chain, scaled) = window_output(&decoder);
        conversion = Some(scaled.into());
        chain.to_string()
    } else {
        "videoconvert ! autovideosink".to_string()
    };
    let options = if !deep && (vulkan || window_id.is_some()) { "sync=false force-aspect-ratio=true" } else { "sync=false" };
    // An Xbox sends RTP; a PC stream arrives as whole frames.
    let depay = if rtp { "rtph264depay name=depay ! " } else { "" };
    let description = format!(
        "{depay}{parser} name=parser ! {decoder} {decoder_opts} name=decoder ! \
         {video_output} name=video_sink {options}");
    let bin = gst::parse::bin_from_description(&description, true)
        .map_err(|e| format!("video branch: {e}"))?;
    let sink = bin.by_name("video_sink").ok_or("video sink missing")?;
    let queue = bin.by_name("video_queue");
    let renderer_name = sink.factory().map(|f| f.name().to_string()).unwrap_or_default();
    if deep {
        present_frames(&sink, window_id.ok_or("A 10-bit stream needs the video window")?, state.clone(), quit.clone(), lsfg)?;
    } else if let Some(xid) = window_id {
        let overlay = sink.clone().dynamic_cast::<gstreamer_video::VideoOverlay>()
            .map_err(|_| "sink does not implement VideoOverlay")?;
        unsafe { overlay.set_window_handle(xid as usize) };
    }
    {
        let mut st = state.lock().unwrap();
        st.decoder_name = decoder.clone();
        st.renderer_name = renderer_name.clone();
        st.conversion = conversion.clone();
        st.vulkan_presented = deep.then_some(0);
        st.lanczos_output = None;
    }

    // Branch entry: first observation of each frame, by RTP timestamp for RTP.
    let depay = bin.by_name(if rtp { "depay" } else { "parser" }).ok_or("branch entry missing")?;
    let st = state.clone();
    depay.static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
        let Some(buffer) = info.buffer() else { return gst::PadProbeReturn::Ok };
        let Some(pts) = buffer.pts().map(|t| t.nseconds()) else { return gst::PadProbeReturn::Ok };
        let now = clock::now_ms();
        let rtp_key = if rtp && buffer.size() >= 12 {
            buffer.map_readable().ok().map(|map| {
                let data = map.as_slice();
                u64::from_be_bytes([data[4], data[5], data[6], data[7], data[8], data[9], data[10], data[11]])
            })
        } else {
            None
        };
        let mut st = st.lock().unwrap();
        let first_packet = rtp_key.and_then(|key| st.ingress.get(&key).copied());
        let received_at = first_packet.unwrap_or(now);
        let mut capture_at = None;
        let mut sr_wall_gap_ms = None;
        if rtp && st.capture_diagnostics {
            if let Ok(map) = buffer.map_readable() {
                let mut transport = st.transport.lock().unwrap();
                capture_at = transport.observe_rtp(map.as_slice(), now, clock::wall_ms());
                sr_wall_gap_ms = transport.sr_wall_gap_ms();
            }
        }
        st.remember_timing(pts, Timing { received_at, post_jitter_at: now, pre_jitter: first_packet.is_some(),
            decoded_at: None, sink_at: None, capture_at, sr_wall_gap_ms });
        gst::PadProbeReturn::Ok
    });

    // parser src: encoded frame/byte counters (Python `encoded` probe).
    let parser = bin.by_name("parser").ok_or("parser missing")?;
    let st = state.clone();
    parser.static_pad("src").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
        if let Some(buffer) = info.buffer() {
            let mut st = st.lock().unwrap();
            st.encoded_frames += 1;
            st.encoded_bytes += buffer.size() as u64;
        }
        gst::PadProbeReturn::Ok
    });

    // decoder src: decodedAt + resolution-change video event.
    let decoder_el = bin.by_name("decoder").ok_or("decoder missing")?;
    let st = state.clone();
    let decoder_name = decoder.clone();
    let hardware_label = match hardware {
        Hardware::Immediate => "immediate",
        Hardware::HoldsFrame => "holds_frame",
        Hardware::Missing => "missing",
    };
    let renderer_label = renderer_name.clone();
    let conversion_label = conversion.clone();
    decoder_el.static_pad("src").unwrap().add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
        let Some(buffer) = info.buffer() else { return gst::PadProbeReturn::Ok };
        let now = clock::now_ms();
        let mut st = st.lock().unwrap();
        st.decoded_frames += 1;
        if let Some(pts) = buffer.pts().map(|t| t.nseconds()) {
            if let Some(timing) = st.frame_timing.get_mut(&pts) { timing.decoded_at = Some(now); }
        }
        if let Some(caps) = pad.current_caps() {
            if let Some(s) = caps.structure(0) {
                let (Ok(w), Ok(h)) = (s.get::<i32>("width"), s.get::<i32>("height")) else {
                    return gst::PadProbeReturn::Ok;
                };
                let (w, h) = (w as u32, h as u32);
                if st.last_video_dims != Some((w, h)) {
                    st.last_video_dims = Some((w, h));
                    st.width = w;
                    st.height = h;
                    protocol::event("video", json!({
                        "width": w, "height": h,
                        "decoder": decoder_name,
                        "hardwareDecoder": hardware_label,
                        "renderer": renderer_label,
                        "conversion": conversion_label,
                        "motionProbe": null,
                    }));
                }
            }
        }
        gst::PadProbeReturn::Ok
    });

    // queue counters (vulkan path).
    if let Some(queue) = queue.clone() {
        let st = state.clone();
        queue.static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
            let mut st = st.lock().unwrap();
            st.queue_in += 1;
            if st.benchmark {
                if let Some(pts) = info.buffer().and_then(|b| b.pts()).map(|t| t.nseconds()) {
                    st.queue_times.insert(pts, crate::state::Stage { entered: clock::now_ms(), ..Default::default() });
                    if st.queue_times.len() > 180 {
                        let oldest = st.queue_times.keys().next().copied();
                        if let Some(key) = oldest { st.queue_times.remove(&key); }
                    }
                }
            }
            gst::PadProbeReturn::Ok
        });
        let st = state.clone();
        queue.static_pad("src").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
            let mut st = st.lock().unwrap();
            st.queue_out += 1;
            if st.benchmark {
                if let Some(pts) = info.buffer().and_then(|b| b.pts()).map(|t| t.nseconds()) {
                    if let Some(stage) = st.queue_times.get_mut(&pts) {
                        stage.dequeued = Some(clock::now_ms());
                    }
                }
            }
            gst::PadProbeReturn::Ok
        });
    }
    if vulkan && state.lock().unwrap().benchmark {
        if let Some(upload) = bin.by_name("upload") {
            let st = state.clone();
            upload.static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
                let mut st = st.lock().unwrap();
                if let Some(pts) = info.buffer().and_then(|b| b.pts()).map(|t| t.nseconds()) {
                    if let Some(stage) = st.queue_times.get_mut(&pts) {
                        stage.pre_upload = Some(clock::now_ms());
                    }
                }
                gst::PadProbeReturn::Ok
            });
        }
    }

    // sink pad: rendered counter, sinkAt timing, LSFG layer check.
    let st = state.clone();
    let sink_for_probe = sink.clone();
    let has_stats = sink.factory().is_some_and(|f| f.find_property("stats").is_some());
    let quit_for_lsfg = quit.clone();
    // The worker's own presenter checks once it has made its Vulkan instance.
    let lsfg_checked = std::sync::atomic::AtomicBool::new(!lsfg || deep);
    sink.static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
        let Some(buffer) = info.buffer() else { return gst::PadProbeReturn::Ok };
        let now = clock::now_ms();
        if !lsfg_checked.swap(true, std::sync::atomic::Ordering::Relaxed) {
            if let Err(error) = lsfg_loaded() {
                protocol::error(error);
                quit_for_lsfg.quit();
                return gst::PadProbeReturn::Drop;
            }
        }
        let mut st = st.lock().unwrap();
        st.rendered_frames += 1;
        if has_stats {
            let stats = sink_for_probe.property::<gst::Structure>("stats");
            if let Ok(dropped) = stats.get::<u64>("dropped") { st.sink_dropped = dropped; }
        }
        let pts = buffer.pts().map(|t| t.nseconds());
        if let Some(pts) = pts {
            let hud_enabled = st.hud_enabled;
            let latency = st.frame_timing.get_mut(&pts).and_then(|timing| {
                timing.sink_at = Some(now);
                (timing.post_jitter_at > 0.0).then(|| now - timing.post_jitter_at)
            });
            // The worker's own presenter measures up to its present call instead.
            if hud_enabled && !deep {
                if let Some(ms) = latency.filter(|ms| *ms >= 0.0 && *ms < 10_000.0) {
                    st.hud_video_latency.push_back(ms);
                    while st.hud_video_latency.len() > 60 { st.hud_video_latency.pop_front(); }
                }
            }
            if st.benchmark && vulkan {
                if let Some(stage) = st.queue_times.remove(&pts) {
                    if let (Some(dequeued), Some(pre_upload)) = (stage.dequeued, stage.pre_upload) {
                        st.stage_profile.push((dequeued - stage.entered, pre_upload - dequeued,
                            now - pre_upload, 0.0, false));
                    }
                }
            }
            if st.benchmark {
                if let Some(caps) = sink_for_probe.static_pad("sink").and_then(|p| p.current_caps()) {
                    crate::trial::observe_sink_frame(&mut st, buffer, &caps, now, pts);
                }
            }
            crate::hud::emit_video_timing(&mut st, pts, now);
        }
        gst::PadProbeReturn::Ok
    });

    if let Some(scaler) = bin.by_name("lanczos") { track_lanczos_output(&scaler, state.clone()); }
    let lanczos = bin.by_name("lanczos_size").map(|filter| LanczosScale {
        source: decoder_el.static_pad("src").unwrap(), filter, size: None,
    });
    let branch = VideoBranch { bin: bin.clone(), sink, queue, decoder, renderer: renderer_name, conversion, lanczos };
    pipeline.add(&bin).map_err(|e| format!("video add: {e}"))?;
    pad.link(&bin.static_pad("sink").ok_or("branch sink pad missing")?)
        .map_err(|e| format!("video link: {e}"))?;
    bin.sync_state_with_parent().map_err(|e| format!("video state: {e}"))?;
    Ok(branch)
}

/// Holds the newest value for a taker that can be slower than the giver.
struct Latest<T> {
    slot: Mutex<Option<T>>,
    given: std::sync::Condvar,
}

impl<T> Latest<T> {
    fn new() -> Self {
        Self { slot: Mutex::new(None), given: std::sync::Condvar::new() }
    }

    /// Puts `value` in place of one that was not taken. Returns whether
    /// there was one.
    fn put(&self, value: T) -> bool {
        let replaced = self.slot.lock().unwrap().replace(value).is_some();
        self.given.notify_one();
        replaced
    }

    /// Takes the value, waiting up to `limit` for one.
    fn take(&self, limit: std::time::Duration) -> Option<T> {
        let (mut slot, _) = self.given.wait_timeout_while(self.slot.lock().unwrap(), limit, |slot| slot.is_none()).unwrap();
        slot.take()
    }
}

/// Shows the frames that reach `sink` in the window `xid` with the worker's
/// own presenter, on a thread of its own. Showing a frame can wait for the
/// screen. Frames that come in a burst after a network stall must not each
/// take that wait, or the picture stays behind for good: the newest frame
/// replaces one that is not shown yet. A frame that cannot be shown ends the
/// worker.
/// Whether Vulkan loaded the lsfg-vk layer into the worker.
fn lsfg_loaded() -> Result<(), String> {
    if std::fs::read_to_string("/proc/self/maps").is_ok_and(|maps| maps.contains("liblsfg-vk-layer.so")) {
        protocol::event("lsfg-ready", json!({}));
        Ok(())
    } else {
        Err("The lsfg-vk 2.x layer was not loaded by Vulkan".into())
    }
}

fn present_frames(sink: &gst::Element, xid: u64, state: Arc<Mutex<State>>, quit: glib::MainLoop, lsfg: bool) -> Result<(), String> {
    let sink = sink.clone().downcast::<gstreamer_app::AppSink>().map_err(|_| "the 10-bit sink is not an appsink")?;
    let latest = Arc::new(Latest::new());
    let (decoded, stale) = (latest.clone(), state.clone());
    sink.set_callbacks(gstreamer_app::AppSinkCallbacks::builder().new_sample(move |sink| {
        let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
        if decoded.put((sample, sink.current_running_time())) { stale.lock().unwrap().sink_dropped += 1; }
        Ok(gst::FlowSuccess::Ok)
    }).build());
    // The thread lasts as long as the worker, which plays one stream; it must
    // not be what keeps the sink alive.
    let sink = sink.downgrade();
    std::thread::Builder::new().name("present".into()).spawn(move || {
        let mut presenter = None::<crate::present::Presenter>;
        let mut peak_read = std::time::Instant::now();
        loop {
            // The wait for the screen comes first, so the frame taken after it is the newest.
            if let Some(Err(error)) = presenter.as_mut().map(|presenter| presenter.ready()) {
                protocol::error(error);
                quit.quit();
                break;
            }
            let sample = latest.take(std::time::Duration::from_millis(500));
            let Some(sink) = sink.upgrade() else { break };
            let Some((sample, decoded_at)) = sample else { continue };
            let taken_at = sink.current_running_time();
            let mut show = || -> Result<(bool, [f64; 2]), String> {
                let info = gstreamer_video::VideoInfo::from_caps(sample.caps().ok_or("frame without a format")?)
                    .map_err(|error| format!("frame format: {error}"))?;
                let frame = gstreamer_video::VideoFrameRef::from_buffer_ref_readable(sample.buffer().ok_or("empty frame")?, &info)
                    .map_err(|error| format!("frame: {error}"))?;
                let (display, layer) = { let state = state.lock().unwrap(); (state.hdr_display, state.overlay_layer.clone()) };
                if presenter.is_none() {
                    presenter = Some(crate::present::Presenter::new(xid)?);
                    // Vulkan loads the layer with the presenter, not before.
                    if lsfg { lsfg_loaded()?; }
                }
                let presented = presenter.as_mut().unwrap().show(&frame, display, layer)?;
                // Once a second is enough for the stats.
                if peak_read.elapsed() >= std::time::Duration::from_secs(1) {
                    peak_read = std::time::Instant::now();
                    state.lock().unwrap().hdr_peak_nits = crate::present::hdr_peak(&frame);
                }
                Ok((presented, presenter.as_ref().unwrap().steps))
            };
            let steps = match show() {
                Ok((true, steps)) => steps,
                Ok((false, _)) => {
                    state.lock().unwrap().sink_dropped += 1;
                    continue;
                }
                Err(error) => { protocol::error(error); quit.quit(); break; }
            };
            // A frame is stamped with the pipeline's time when it arrives, so
            // the time since then is how long it took to reach the screen.
            let arrived = sample.buffer().and_then(|buffer| buffer.pts());
            let shown_at = sink.current_running_time();
            let mut state = state.lock().unwrap();
            if let Some(count) = &mut state.vulkan_presented { *count += 1; }
            if let (Some(arrived), Some(decoded), Some(taken), Some(now)) = (arrived, decoded_at, taken_at, shown_at) {
                let between = |from: gst::ClockTime, to: gst::ClockTime| (to.nseconds() as f64 - from.nseconds() as f64) / 1e6;
                let ms = between(arrived, now);
                if state.hud_enabled && (0.0..10_000.0).contains(&ms) {
                    state.hud_video_latency.push_back(ms);
                    while state.hud_video_latency.len() > 60 { state.hud_video_latency.pop_front(); }
                    state.present_stages.push_back([between(arrived, decoded), between(decoded, taken), steps[0], steps[1]]);
                    while state.present_stages.len() > 60 { state.present_stages.pop_front(); }
                }
            }
        }
    }).map_err(|error| format!("presenter thread: {error}"))?;
    Ok(())
}

/// Reports a pipeline error and ends the worker. The watch lasts as long as
/// the returned guard.
pub fn watch_errors(pipeline: &gst::Pipeline, quit: glib::MainLoop) -> Result<gst::bus::BusWatchGuard, String> {
    pipeline.bus().ok_or("pipeline bus missing")?.add_watch_local(move |_bus, message| {
        if let gst::MessageView::Error(error) = message.view() {
            protocol::error(error.error().to_string());
            quit.quit();
        }
        glib::ControlFlow::Continue
    }).map_err(|error| format!("bus watch: {error}"))
}

pub fn attach_audio(pipeline: &gst::Pipeline, pad: &gst::Pad, volume: u32, rtp: bool, sync: bool) -> Result<(), String> {
    let sink = if gst::ElementFactory::find("pulsesink").is_some() { "pulsesink" } else { "autoaudiosink" };
    // RTP from an Xbox has passed a jitter buffer and plays by its clock. A PC
    // sends bare packets stamped on arrival: played by the clock, a sound
    // server that takes 90 ms at a time (more over Bluetooth) finds most of
    // them late and drops them. They are played as they come instead, and a
    // backlog over 100 ms is dropped so the delay cannot grow.
    let (depay, output) = audio_output(rtp, sync, sink);
    let backlog = if rtp { "" } else { "queue max-size-buffers=0 max-size-bytes=0 max-size-time=100000000 leaky=downstream ! " };
    let description = format!(
        "{depay}opusdec ! audioconvert ! audioresample ! volume volume={} ! {backlog}{sink} {output}",
        volume as f64 / 100.0);
    let bin = gst::parse::bin_from_description(&description, true)
        .map_err(|e| format!("audio branch: {e}"))?;
    pipeline.add(&bin).map_err(|e| format!("audio add: {e}"))?;
    pad.link(&bin.static_pad("sink").ok_or("audio sink pad missing")?)
        .map_err(|e| format!("audio link: {e}"))?;
    bin.sync_state_with_parent().map_err(|e| format!("audio state: {e}"))?;
    Ok(())
}

/// The journal's view of sync: rtpbin aligns streams of one RTCP CNAME by
/// the jitter buffers' ts-offset, which matters only to a sink on the clock.
pub fn emit_av_sync(webrtc: &gst::Element, audio_sync: bool) {
    let Some(rtpbin) = webrtc.clone().dynamic_cast::<gst::Bin>().ok().and_then(|bin| bin.by_name("rtpbin"))
        .and_then(|rtpbin| rtpbin.dynamic_cast::<gst::Bin>().ok()) else { return };
    let buffers: Vec<_> = rtpbin.iterate_recurse().into_iter().flatten()
        .filter(|element| element.factory().is_some_and(|factory| factory.name() == "rtpjitterbuffer"))
        .map(|buffer| json!({
            "name": buffer.name().as_str(),
            "tsOffsetMs": buffer.property::<i64>("ts-offset") as f64 / 1e6,
            "latencyMs": buffer.property::<u32>("latency"),
        })).collect();
    protocol::event("av-sync", json!({ "audioSync": audio_sync, "jitterBuffers": buffers }));
}

pub fn wire_rtcp(webrtc: &gst::Element, state: Arc<Mutex<State>>) {
    let Some(rtpbin) = webrtc.clone().dynamic_cast::<gst::Bin>().ok().and_then(|bin| bin.by_name("rtpbin")) else { return };
    let st = state.clone();
    rtpbin.connect_pad_added(move |_bin, pad| {
        if !pad.name().starts_with("recv_rtcp_sink_") { return; }
        let st = st.clone();
        pad.add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
            let Some(buffer) = info.buffer() else { return gst::PadProbeReturn::Ok };
            if let Ok(map) = buffer.map_readable() {
                st.lock().unwrap().transport.lock().unwrap()
                    .observe_rtcp(map.as_slice(), clock::wall_ms());
            }
            gst::PadProbeReturn::Ok
        });
    });
}

pub fn wire_ingress(webrtc: &gst::Element, state: Arc<Mutex<State>>) {
    let Some(rtpbin) = webrtc.clone().dynamic_cast::<gst::Bin>().ok().and_then(|bin| bin.by_name("rtpbin")) else { return };
    let st = state.clone();
    rtpbin.connect("new-jitterbuffer", false, move |values| {
        let Ok(jitter) = values[1].get::<gst::Element>() else { return None };
        let st = st.clone();
        if let Some(pad) = jitter.static_pad("sink") {
            pad.add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
                let Some(buffer) = info.buffer() else { return gst::PadProbeReturn::Ok };
                if buffer.size() >= 12 {
                    if let Ok(map) = buffer.map_readable() {
                        let data = map.as_slice();
                        let key = u64::from_be_bytes([data[4], data[5], data[6], data[7], data[8], data[9], data[10], data[11]]);
                        st.lock().unwrap().remember_ingress(key, clock::now_ms());
                    }
                }
                gst::PadProbeReturn::Ok
            });
        }
        None
    });
}
#[cfg(test)]
mod tests {
    #[test]
    fn the_fallback_audio_sink_gets_no_pulseaudio_options() {
        assert!(super::audio_output(false, false, "pulsesink").1.contains("buffer-time"));
        assert!(super::audio_output(false, false, "pulsesink").1.contains("async=false"));
        assert_eq!(super::audio_output(false, false, "autoaudiosink").1, "sync=false");
        assert_eq!(super::audio_output(true, true, "autoaudiosink"), ("rtpopusdepay ! ", "sync=true"));
        // Xbox audio on its own plays as it comes, like a PC's.
        assert_eq!(super::audio_output(true, false, "pulsesink"),
            ("rtpopusdepay ! ", "sync=false buffer-time=100000 latency-time=10000"));
    }

    #[test]
    fn lanczos_only_enlarges_the_picture_inside_the_borders() {
        let square = gst::Fraction::new(1, 1);
        assert_eq!(lanczos_size(1280, 720, square, (1280, 800)), None);
        assert_eq!(lanczos_size(1280, 720, square, (1024, 800)), None);
        assert_eq!(lanczos_size(1280, 720, square, (1920, 1200)), Some((1920, 1200)));
        let wide = gst::Fraction::new(4, 3);
        assert_eq!(lanczos_size(960, 720, wide, (1280, 800)), None);
    }

    #[test]
    fn lanczos_resizes_live_sdr_and_hdr_without_changing_format() {
        gst::init().unwrap();
        for (format, colour) in [("NV12", "bt709"), ("P010_10LE", "bt2100-pq")] {
            let pipeline = gst::parse::launch(&format!(
                "appsrc name=in is-live=true format=time ! {LANCZOS_STAGE}appsink name=out sync=false"))
                .unwrap().downcast::<gst::Pipeline>().unwrap();
            let source = pipeline.by_name("in").unwrap().downcast::<gstreamer_app::AppSrc>().unwrap();
            let sink = pipeline.by_name("out").unwrap().downcast::<gstreamer_app::AppSink>().unwrap();
            let caps = format!("video/x-raw,format={format},width=64,height=36,framerate=60/1,colorimetry={colour}")
                .parse::<gst::Caps>().unwrap();
            let input = gstreamer_video::VideoInfo::from_caps(&caps).unwrap();
            source.set_caps(Some(&caps));
            let mut scale = LanczosScale {
                source: source.static_pad("src").unwrap(), filter: pipeline.by_name("lanczos_size").unwrap(), size: None,
            };
            let state = Arc::new(Mutex::new(State::default()));
            track_lanczos_output(&pipeline.by_name("lanczos").unwrap(), state.clone());
            pipeline.set_state(gst::State::Playing).unwrap();

            let mut pixels = vec![128; input.size()];
            if format == "NV12" {
                // A white frame. Check that the added borders are black.
                pixels[..input.offset()[1]].fill(235);
            }
            let sample = || {
                source.push_buffer(gst::Buffer::from_mut_slice(pixels.clone())).unwrap();
                sink.try_pull_sample(gst::ClockTime::from_seconds(3))
            };
            let original = sample();
            assert_eq!(state.lock().unwrap().lanczos_output, None);
            scale.resize((96, 60));
            let larger = sample();
            assert_eq!(state.lock().unwrap().lanczos_output, Some((96, 60)));
            scale.resize((64, 40));
            let smaller = sample();
            assert_eq!(state.lock().unwrap().lanczos_output, None);
            pipeline.set_state(gst::State::Null).unwrap();

            for (output, expected) in [(original, (64, 36)), (larger, (96, 60)), (smaller, (64, 36))] {
                let sample = output.expect("the scaler negotiates");
                let output = gstreamer_video::VideoInfo::from_caps(sample.caps().unwrap()).unwrap();
                assert_eq!((output.width(), output.height()), expected, "{format}");
                assert_eq!(output.format(), input.format());
                assert_eq!(output.colorimetry(), input.colorimetry());
                if format == "NV12" && expected == (96, 60) {
                    let buffer = sample.buffer().unwrap().map_readable().unwrap();
                    assert!(buffer[0] < 32);
                    assert!(buffer[30 * output.stride()[0] as usize] > 220);
                }
            }
        }
    }

    /// A 1080p frame through the window chain, with a 1280×720 window's caps
    /// in place of ximagesink, leaves at the window's size.
    #[test]
    fn the_window_chain_fits_the_frame_to_the_window() {
        gst::init().unwrap();
        let chain = super::window_output("avdec_h264").0
            .replace("ximagesink", "capsfilter caps=\"video/x-raw,width=1280,height=720\" ! appsink name=out");
        let pipeline = gst::parse::launch(&format!(
            "videotestsrc num-buffers=1 ! capsfilter caps=\"video/x-raw,format=I420,width=1920,height=1080\" ! {chain}"))
            .unwrap_or_else(|error| panic!("{chain}: {error}"))
            .downcast::<gst::Pipeline>().unwrap();
        let sink = pipeline.by_name("out").unwrap().downcast::<gstreamer_app::AppSink>().unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let sample = sink.pull_sample().expect("the chain negotiates");
        let caps = sample.caps().unwrap().structure(0).unwrap().to_owned();
        pipeline.set_state(gst::State::Null).unwrap();
        assert_eq!((caps.get::<i32>("width").unwrap(), caps.get::<i32>("height").unwrap()), (1280, 720));
    }

    /// A white 16:9 frame through `decoder`'s window chain into a 16:10
    /// window: the rows the frame leaves free, top and bottom, are black.
    fn borders(decoder: &str) {
        let chain = super::window_output(decoder).0
            .replace("vulkandownload ! ", "")
            // Square pixels, as ximagesink asks for.
            .replace("ximagesink",
                     "capsfilter caps=\"video/x-raw,width=1280,height=800,pixel-aspect-ratio=1/1\" ! appsink name=out");
        let pipeline = gst::parse::launch(&format!(
            "videotestsrc num-buffers=1 pattern=white ! capsfilter caps=\"video/x-raw,format=NV12,width=1280,height=720\" ! {chain}"))
            .unwrap_or_else(|error| panic!("{chain}: {error}"))
            .downcast::<gst::Pipeline>().unwrap();
        let sink = pipeline.by_name("out").unwrap().downcast::<gstreamer_app::AppSink>().unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let sample = sink.pull_sample().expect("the chain negotiates");
        pipeline.set_state(gst::State::Null).unwrap();
        let map = sample.buffer().unwrap().map_readable().unwrap();
        // BGRx, 1280 pixels a row: the first row is a border, the middle one the frame.
        let pixel = |row: usize| map[row * 1280 * 4..row * 1280 * 4 + 3].to_vec();
        // 1280×720 in 1280×800: 40 black rows above and below. White, give or
        // take the colour conversion's rounding.
        let white = |row: usize| pixel(row).iter().all(|value| *value > 240);
        for row in [0, 39, 760, 799] {
            assert_eq!(pixel(row), [0, 0, 0], "{decoder}: row {row} should be a border");
        }
        for row in [40, 400, 759] {
            assert!(white(row), "{decoder}: row {row} should be the frame");
        }
    }

    #[test]
    fn the_window_chain_keeps_the_frames_shape_with_borders() {
        gst::init().unwrap();
        borders("avdec_h264");
        borders("vulkanh264dec");
        // Where the GPU's scaler is there (the Deck), its chain too.
        if gst::ElementFactory::find("vapostproc").is_some() { borders("vah264dec"); }
    }

    /// vapostproc stretches a frame to the window unless it adds borders,
    /// unlike videoscale; the test above runs it only where VA is.
    #[test]
    fn the_gpu_scaler_adds_borders() {
        for decoder in ["vah264dec", "vah265dec"] {
            assert!(super::window_output(decoder).0.starts_with("vapostproc add-borders=true ! "));
        }
    }

    /// The GPU scales a VA decoder's frame: no CPU scaler in its chain.
    #[test]
    fn a_va_frame_is_scaled_on_the_gpu() {
        for decoder in ["vah264dec", "vah265dec"] {
            let (chain, scaled) = super::window_output(decoder);
            assert!(chain.starts_with("vapostproc ") && !chain.contains("videoscale"), "{chain}");
            assert_eq!(scaled, "gpu_scale");
        }
        assert_eq!(super::window_output("avdec_h264").1, "cpu_scale");
    }

    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn a_slow_taker_gets_the_newest_value_only() {
        let latest = Latest::new();
        assert_eq!(latest.take(Duration::ZERO), None::<u32>);
        // Three frames come in a burst before the first is shown: two are late.
        assert_eq!([latest.put(1), latest.put(2), latest.put(3)], [false, true, true]);
        assert_eq!(latest.take(Duration::ZERO), Some(3));
        assert_eq!(latest.take(Duration::ZERO), None);
        // A taker that waits is woken by the next value.
        let latest = Arc::new(latest);
        let giver = latest.clone();
        let given = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(30)); giver.put(4) });
        let waiting = std::time::Instant::now();
        assert_eq!(latest.take(Duration::from_secs(5)), Some(4));
        // Woken, not timed out.
        assert!(waiting.elapsed() < Duration::from_secs(2));
        assert!(!given.join().unwrap());
    }

    #[test]
    fn a_preferred_decoder_goes_first_only_for_its_own_codec() {
        let held = Hardware::HoldsFrame;
        let va = Some("vah264dec");
        assert_eq!(decoders(Codec::H264, va, held, Some("vah264dec")).unwrap(), ["vah264dec", "avdec_h264"]);
        assert_eq!(decoders(Codec::H264, va, held, Some("vulkanh264dec")).unwrap(),
            ["vulkanh264dec", "avdec_h264", "vah264dec"]);
        // An H.264 decoder cannot take an HEVC stream.
        assert_eq!(decoders(Codec::Hevc, Some("vah265dec"), Hardware::Immediate, Some("avdec_h264")).unwrap(),
            ["vah265dec", "avdec_h265"]);
        assert!(decoders(Codec::Av1, None, held, None).is_err());
    }

    /// The elements a machine has.
    fn machine(elements: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |name| elements.contains(&name)
    }

    #[test]
    fn each_gpu_gets_its_own_hardware_decoder() {
        let (_, h264, _) = elements(Codec::H264).unwrap();
        let (_, hevc, _) = elements(Codec::Hevc).unwrap();
        // AMD or Intel: VA-API.
        let va = machine(&["vah264dec", "vah265dec", "vapostproc", "avdec_h264", "avdec_h265"]);
        assert_eq!(hardware_decoders(h264, &va), ["vah264dec"]);
        assert_eq!(hardware_decoders(hevc, &va), ["vah265dec"]);
        let nvidia = machine(&["nvh264dec", "nvh265dec", "avdec_h264", "avdec_h265"]);
        assert_eq!(hardware_decoders(h264, &nvidia), ["nvh264dec"]);
        assert_eq!(hardware_decoders(hevc, &nvidia), ["nvh265dec"]);
        // Intel and NVIDIA in one laptop: NVDEC stays next in line.
        let hybrid = machine(&["vah264dec", "vapostproc", "nvh264dec", "avdec_h264"]);
        assert_eq!(hardware_decoders(h264, &hybrid), ["vah264dec", "nvh264dec"]);
        // VA decode without video processing cannot reach the screen.
        assert_eq!(hardware_decoders(h264, machine(&["vah264dec", "avdec_h264"])), Vec::<&str>::new());
        assert_eq!(hardware_decoders(h264, machine(&["avdec_h264"])), Vec::<&str>::new());
    }

    #[test]
    fn the_core_rule_names_the_worker_decoders() {
        assert_eq!(decoders(Codec::H264, Some("vah264dec"), Hardware::Immediate, None).unwrap(),
            ["vah264dec", "avdec_h264"]);
        assert_eq!(decoders(Codec::H264, Some("vah264dec"), Hardware::HoldsFrame, None).unwrap(),
            ["avdec_h264", "vah264dec"]);
        assert_eq!(decoders(Codec::Hevc, Some("nvh265dec"), Hardware::Immediate, None).unwrap(),
            ["nvh265dec", "avdec_h265"]);
        assert_eq!(decoders(Codec::H264, None, Hardware::Missing, None).unwrap(), ["avdec_h264"]);
    }

    #[test]
    fn libav_decodes_on_one_thread_unless_told_otherwise() {
        assert_eq!(default_options("avdec_h264"), "max-threads=1");
        assert_eq!(default_options("avdec_h265"), "max-threads=1");
        assert_eq!(default_options("vah264dec"), "");
    }

    /// Posts a pipeline error and runs the loop until it quits or `limit` ends.
    /// Returns whether the error ended the loop.
    fn error_quits(pipeline: &gst::Pipeline, main_loop: &glib::MainLoop, limit: Duration) -> bool {
        let timed_out = Arc::new(AtomicBool::new(false));
        let (flag, quit) = (timed_out.clone(), main_loop.clone());
        let timeout = glib::timeout_add_local_once(limit, move || {
            flag.store(true, Ordering::Relaxed);
            quit.quit();
        });
        let error = gst::message::Error::builder(gst::CoreError::Failed, "test error").src(pipeline).build();
        pipeline.bus().unwrap().post(error).unwrap();
        main_loop.run();
        let ended = !timed_out.load(Ordering::Relaxed);
        if ended { timeout.remove(); }
        ended
    }

    #[test]
    fn a_pipeline_error_ends_the_worker_while_the_watch_is_kept() {
        gst::init().unwrap();
        let pipeline = gst::Pipeline::new();
        let main_loop = glib::MainLoop::new(None, false);
        let watch = watch_errors(&pipeline, main_loop.clone()).unwrap();
        assert!(error_quits(&pipeline, &main_loop, Duration::from_secs(5)));
        // Without the guard nothing reports the error.
        drop(watch);
        assert!(!error_quits(&pipeline, &main_loop, Duration::from_millis(200)));
    }
}
