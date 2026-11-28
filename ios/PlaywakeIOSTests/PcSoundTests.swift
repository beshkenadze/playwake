import AVFoundation
import Testing
@testable import Playwake

struct PcSoundTests {
    @Test func schedulesSlotsUpToTheLead() {
        let plan = OpusPlayer.plan(scheduled: 480, played: 240, lead: 720)
        #expect(plan.start == 480)
        #expect(plan.slots == 2)
    }

    @Test func schedulesNothingWhenTheLeadIsFull() {
        #expect(OpusPlayer.plan(scheduled: 1200, played: 240, lead: 720).slots == 0)
    }

    /// The player's clock runs on through a gap: 100 ms with nothing to play
    /// must not be made up, or the sound would lag 100 ms behind for good.
    @Test func aGapInThePlayerIsNotMadeUp() {
        let plan = OpusPlayer.plan(scheduled: 480, played: 480 + 4800, lead: 720)
        #expect(plan.start == 5280)
        #expect(plan.slots == 3)
    }
}

struct StreamStatsTests {
    /// The C header and the core agree on the model's layout.
    @Test func theHeaderMatchesTheCore() {
        #expect(MemoryLayout<pw_stream_stats>.size == pw_stream_stats_size())
        var probe = pw_stream_stats()
        pw_stream_stats_probe(&probe)
        let integers: [UInt64] = [UInt64(probe.width), UInt64(probe.height), UInt64(probe.network), probe.packets,
                                  probe.packets_lost, probe.packets_recovered, probe.frames_lost, probe.audio_late,
                                  probe.audio_concealed, probe.audio_skipped]
        #expect(integers == [1, 2, 13, 14, 15, 16, 17, 18, 19, 20])
        let floats: [Float] = [probe.received_fps, probe.decoded_fps, probe.shown_fps, probe.bitrate_mbps,
                               probe.loss_percent, probe.jitter_ms, probe.rtt_ms, probe.host_ms, probe.client_ms,
                               probe.audio_buffer_ms]
        #expect(floats == [3, 4, 5, 6, 7, 8, 9, 10, 11, 12])
    }

    /// An Xbox stream's WebRTC numbers go into the same model and pills.
    @Test func xboxNumbersShowInTheSamePills() {
        var lab = LabStats()
        lab.height = 1080
        lab.renderFps = 59.6
        lab.network = "wifi"
        lab.rttMs = 3.2
        lab.bitrateMbps = 18.46
        lab.lossPercent = 0.25
        lab.jitterMs = 1.6
        lab.decodeMs = 4
        lab.presentMs = 8
        lab.audioBufferMs = 40
        lab.audioConcealed = 3
        let stats = lab.streamStats
        #expect(stats.network == 1)
        #expect(stats.host_ms < 0)
        #expect(PlaywakeCore.shared.statsPills(stats) == [
            "1080p · 60 fps", "Wi-Fi · RTT 3 ms", "18.5 Mb/s · loss 0.2%", "Jitter 2 ms · host — · client 12 ms",
            "Sound 40 ms · 3 gaps",
        ])
    }

    @Test func anUnmeasuredRoundTripShowsAsUnknown() {
        #expect(LabStats().streamStats.rtt_ms < 0)
    }
}

@MainActor
struct PcStatsTickTests {
    final class Count { var value = 0 }

    @Test(.timeLimit(.minutes(1))) func aCancelDuringTheWaitEndsTheTicks() async {
        let count = Count()
        let task = Task { await SessionController.repeating(every: .milliseconds(20)) { count.value += 1; return true } }
        task.cancel()
        await task.value
        #expect(count.value == 0)
    }

    @Test func ticksUntilTheTickSaysStop() async {
        let count = Count()
        await SessionController.repeating(every: .milliseconds(1)) { count.value += 1; return count.value < 3 }
        #expect(count.value == 3)
    }
}

struct XboxLossTests {
    @Test func lossIsTheShareOfPacketsSentThatWereLost() {
        #expect(LabStats.lossPercent(lost: 1, received: 99) == 1)
        #expect(LabStats.lossPercent(lost: 0, received: 100) == 0)
    }

    /// A replaced inbound stream makes the received count go back.
    @Test func countsThatGoBackShowNoLoss() {
        #expect(LabStats.lossPercent(lost: 10, received: -10) == 0)
    }
}
