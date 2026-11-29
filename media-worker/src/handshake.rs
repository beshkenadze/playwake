//! Sends the Xbox control handshake from playwake_core::handshake over the
//! webrtcbin data channels.

use crate::protocol;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_webrtc as gst_webrtc;
use playwake_core::{handshake, wire};
use serde_json::{json, Value};
use std::collections::HashMap;

pub type Channels = HashMap<String, gst_webrtc::WebRTCDataChannel>;

pub fn send_json(channels: &Channels, label: &str, data: &Value) {
    if let Some(channel) = channels.get(label) {
        let text = serde_json::to_string(data).unwrap_or_default();
        channel.emit_by_name::<()>("send-data", &[&gst::glib::Bytes::from(text.as_bytes())]);
    }
}

pub fn handshake_open(channels: &Channels) {
    send_json(channels, "message", &handshake::open_message());
}

pub fn handshake_ack(channels: &Channels, width: u32, height: u32, start_time: f64) {
    for (label, message) in handshake::messages(width, height) {
        send_json(channels, label, &message);
    }
    if let Some(channel) = channels.get("input") {
        channel.emit_by_name::<()>("send-data", &[&gst::glib::Bytes::from(&wire::connect_packet(start_time))]);
    }
    protocol::event("input-ready", json!({}));
}
