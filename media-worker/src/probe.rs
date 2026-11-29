//! What a hardware decoder does, for the core's decoder rule: the worker
//! decodes a two-frame clip with it from a live source, as a stream comes,
//! and looks for the first frame before it gives the second one.

use gamestream::Codec;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSrc};
use playwake_core::decoder::Hardware;

/// How long one small frame may take to come out of the decoder.
const WAIT: gst::ClockTime = gst::ClockTime::from_mseconds(300);

/// Two access units of a 128×128 clip made like a game stream: no B-frames,
/// one reference frame, and a VUI that says no frame is reordered.
fn clip(codec: Codec) -> Option<(&'static str, [&'static [u8]; 2])> {
    match codec {
        Codec::H264 => Some(("video/x-h264,stream-format=byte-stream,alignment=au",
            [include_bytes!("../probe/h264-1.bin"), include_bytes!("../probe/h264-2.bin")])),
        Codec::Hevc => Some(("video/x-h265,stream-format=byte-stream,alignment=au",
            [include_bytes!("../probe/hevc-1.bin"), include_bytes!("../probe/hevc-2.bin")])),
        Codec::Av1 => None,
    }
}

pub fn hardware(codec: Codec, parser: &str, decoder: &str) -> Hardware {
    let Some((caps, frames)) = clip(codec) else { return Hardware::Missing };
    if gst::ElementFactory::find(decoder).is_none() { return Hardware::Missing; }
    let launch = format!("appsrc name=src is-live=true format=time caps={caps} ! {parser} ! {decoder} \
        ! appsink name=sink sync=false");
    let Some(pipeline) = gst::parse::launch(&launch).ok()
        .and_then(|element| element.downcast::<gst::Pipeline>().ok()) else { return Hardware::Missing };
    let src = pipeline.by_name("src").and_then(|element| element.downcast::<AppSrc>().ok());
    let sink = pipeline.by_name("sink").and_then(|element| element.downcast::<AppSink>().ok());
    let found = match (src, sink, pipeline.set_state(gst::State::Playing)) {
        (Some(src), Some(sink), Ok(_)) => decode(&src, &sink, frames),
        _ => Hardware::Missing,
    };
    let _ = pipeline.set_state(gst::State::Null);
    found
}

fn decode(src: &AppSrc, sink: &AppSink, frames: [&'static [u8]; 2]) -> Hardware {
    let push = |index: u64| {
        let mut buffer = gst::Buffer::from_slice(frames[index as usize]);
        buffer.get_mut().unwrap().set_pts(gst::ClockTime::from_mseconds(index * 16));
        src.push_buffer(buffer).is_ok()
    };
    if !push(0) { return Hardware::Missing; }
    if sink.try_pull_sample(WAIT).is_some() {
        return Hardware::Immediate;
    }
    if push(1) && sink.try_pull_sample(WAIT).is_some() {
        Hardware::HoldsFrame
    } else {
        Hardware::Missing
    }
}
