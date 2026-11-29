import Foundation

struct LabStats: Equatable {
    var state = "idle"
    var width = 0
    var height = 0
    /// The video codec as WebRTC names it, as `video/H264`.
    var codec = ""
    var decodeFps = 0.0
    var renderFps = 0.0
    var encodeFps = 0.0
    var bitrateMbps = 0.0
    /// The bitrate the offer asked for (`b=AS`).
    var requestedMbps = 0.0
    var jitterMs = 0.0
    var decodeMs = 0.0
    var encodeMs = 0.0
    var jitterBufferMs = 0.0
    var submitMs = 0.0
    var presentMs = 0.0
    var holdMs = 0.0
    /// Network type of the selected ICE pair ("ethernet", "wifi", ...).
    var network = ""
    var rttMs = 0.0
    var latencyMs = 0.0
    var framesDropped = 0
    var decodable = "waiting"
    /// Video frames that arrived whole, a second.
    var receivedFps = 0.0
    /// Video and sound packets since the start, and those lost.
    var packets = 0
    var packetsLost = 0
    /// Packets lost over the last interval, of those sent.
    var lossPercent = 0.0
    /// Sound waiting in the jitter buffer.
    var audioBufferMs = 0.0
    /// Sound concealed and sped up, in 5 ms slots since the start.
    var audioConcealed = 0
    var audioSkipped = 0

    /// Client share of the latency: jitter buffer, decode, hand-off to the
    /// renderer, enqueue and display.
    var clientMs: Double { jitterBufferMs + decodeMs + holdMs + submitMs + presentMs }

    /// Packets lost of those sent over an interval, from the change in
    /// WebRTC's counts. A replaced stream can make the counts go back: that
    /// interval shows no loss.
    static func lossPercent(lost: Double, received: Double) -> Double {
        Double(pw_loss_percent(lost, received))
    }

    /// These numbers in the model every stream shows (`pw_stream_stats`).
    var streamStats: pw_stream_stats {
        var stats = pw_stream_stats()
        stats.width = UInt32(max(width, 0))
        stats.height = UInt32(max(height, 0))
        stats.codec = pw_video_codec(codec)
        // The frame rate the handshake asks the Xbox for.
        stats.fps = pw_xbox_fps()
        stats.received_fps = Float(receivedFps)
        stats.decoded_fps = Float(decodeFps)
        // The renderer's rate holds its last value while no frame comes: a
        // frozen picture decodes nothing, so it shows nothing either.
        stats.shown_fps = decodeFps > 0 ? Float(renderFps) : 0
        stats.bitrate_mbps = Float(bitrateMbps)
        stats.requested_mbps = Float(requestedMbps)
        stats.loss_percent = Float(lossPercent)
        stats.jitter_ms = Float(jitterMs)
        stats.rtt_ms = rttMs > 0 ? Float(rttMs) : -1
        stats.host_ms = -1
        stats.jitter_buffer_ms = Float(jitterBufferMs)
        stats.decode_ms = Float(decodeMs)
        stats.hold_ms = Float(holdMs)
        stats.submit_ms = Float(submitMs)
        stats.present_ms = Float(presentMs)
        stats.audio_buffer_ms = Float(audioBufferMs)
        stats.network = switch network { case "wifi": 1; case "ethernet": 2; case "cellular": 3; default: 0 }
        stats.packets = UInt64(max(packets, 0))
        stats.packets_lost = UInt64(max(packetsLost, 0))
        stats.frames_lost = UInt64(max(framesDropped, 0))
        stats.audio_concealed = UInt64(max(audioConcealed, 0))
        stats.audio_skipped = UInt64(max(audioSkipped, 0))
        return stats
    }

    var summary: String {
        String(
            format: "%dx%d  dec %.1f  ren %.1f  enc %.1f  %.1f Mb/s\njb %.1f ms  hold %.2f ms  sub %.2f ms  pres %.2f ms  e2e %.2f ms  dec %.1f ms  encT %.1f ms  jit %.1f ms  rtt %.1f ms  drop %d",
            width, height, decodeFps, renderFps, encodeFps, bitrateMbps,
            jitterBufferMs, holdMs, submitMs, presentMs, latencyMs, decodeMs, encodeMs, jitterMs, rttMs, framesDropped)
    }
}

/// Debug-only on-device log. Release builds compile the writes out, so the
/// app does not touch the disk; production wants `SessionEvents` instead.
///
/// The file lives in Documents and is rotated at ``maxBytes``: `lab.log`
/// becomes `lab.log.1` (replacing the previous one) and a fresh file starts,
/// so at most ~4 MiB is kept on disk.
enum LabLog {
    #if DEBUG
    private static let queue = DispatchQueue(label: "io.playwake.lab.log")
    private static let maxBytes = 2 * 1024 * 1024
    private static let directory = FileManager.default.urls(
        for: .documentDirectory, in: .userDomainMask)[0]
    private static var url: URL { directory.appendingPathComponent("lab.log") }
    private static var previousURL: URL { directory.appendingPathComponent("lab.log.1") }
    private static var handle: FileHandle?
    private static var size = 0
    #endif

    static func write(_ line: @autoclosure () -> String) {
        #if DEBUG
        let text = line()
        print("[lab] \(text)")
        guard let data = (text + "\n").data(using: .utf8) else { return }
        queue.async {
            rotateIfNeeded(appending: data.count)
            try? handle?.write(contentsOf: data)
            size += data.count
        }
        #endif
    }

    #if DEBUG
    private static func rotateIfNeeded(appending bytes: Int) {
        if handle == nil {
            open()
        }
        guard size + bytes > maxBytes else { return }
        try? handle?.close()
        handle = nil
        try? FileManager.default.removeItem(at: previousURL)
        try? FileManager.default.moveItem(at: url, to: previousURL)
        size = 0
        open()
    }

    private static func open() {
        if !FileManager.default.fileExists(atPath: url.path) {
            FileManager.default.createFile(atPath: url.path, contents: nil)
        }
        guard let file = try? FileHandle(forWritingTo: url) else { return }
        file.seekToEndOfFile()
        if let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
           let fileSize = attributes[.size] as? NSNumber {
            size = fileSize.intValue
        } else {
            size = 0
        }
        handle = file
    }
    #endif
}
