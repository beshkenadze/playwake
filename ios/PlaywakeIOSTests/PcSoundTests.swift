import AVFoundation
import Testing
@testable import Playwake

struct PcSoundTests {
    @Test func schedulesSlotsUpToTheLead() {
        let plan = OpusPlayer.plan(scheduled: 480, played: 240, lead: 720, pending: 1)
        #expect(plan.start == 480)
        #expect(plan.slots == 2)
        #expect(!plan.starved)
    }

    /// Before its first render the player's clock reads below zero; the
    /// player must still get its lead, or nothing ever plays.
    @Test func aPlayerThatHasNotRenderedYetGetsItsLead() {
        let plan = OpusPlayer.plan(scheduled: 0, played: -100_000, lead: 720, pending: 0)
        #expect(plan.start == 0)
        #expect(plan.slots == 3)
        #expect(plan.ahead == 0)
    }

    /// The speaker took every slot while its clock still lagged: with nothing
    /// pending, the lead goes in anyway, or no slot would ever come again.
    @Test func nothingPendingAlwaysGetsTheLead() {
        let plan = OpusPlayer.plan(scheduled: 720, played: 0, lead: 720, pending: 0)
        #expect(plan.slots == 3)
        #expect(plan.starved)
    }

    @Test func schedulesNothingWhenTheLeadIsFull() {
        #expect(OpusPlayer.plan(scheduled: 1200, played: 240, lead: 720, pending: 4).slots == 0)
    }

    /// The player's clock runs on through a gap: 100 ms with nothing to play
    /// must not be made up, or the sound would lag 100 ms behind for good.
    @Test func aGapInThePlayerIsNotMadeUp() {
        let plan = OpusPlayer.plan(scheduled: 480, played: 480 + 4800, lead: 720, pending: 0)
        #expect(plan.start == 5280)
        #expect(plan.slots == 3)
        #expect(plan.starved)
    }

    /// The player keeps asking the core for 5 ms slots at the speaker's pace,
    /// silence included, and stops when told.
    @Test(.timeLimit(.minutes(1))) func thePlayerPullsSlotsAtTheSpeakersPace() async throws {
        final class Count: @unchecked Sendable {
            private let lock = NSLock()
            private var value = 0
            func add() { lock.withLock { value += 1 } }
            var now: Int { lock.withLock { value } }
        }
        let count = Count()
        let player = OpusPlayer { _, _ in
            count.add()
            return -1
        }
        player.start()
        try await Task.sleep(for: .milliseconds(500))
        let half = count.now
        try await Task.sleep(for: .milliseconds(500))
        player.stop()
        let pulled = count.now
        try await Task.sleep(for: .milliseconds(200))
        // 100 slots each half second; a loaded machine may lag, a stalled
        // loop would not pull, and a stopped player pulls no more.
        #expect(half > 25, "pulled \(half) in the first 0.5 s")
        #expect(pulled - half > 25, "pulled \(pulled - half) in the second 0.5 s")
        #expect(count.now == pulled)
        #expect(pulled < 400)
    }
}

struct StreamStatsTests {
    /// The C header and the core agree on the model's layout.
    @Test func theHeaderMatchesTheCore() {
        #expect(MemoryLayout<pw_stream_stats>.size == pw_stream_stats_size())
        var probe = pw_stream_stats()
        pw_stream_stats_probe(&probe)
        let integers: [UInt64] = [UInt64(probe.width), UInt64(probe.height), UInt64(probe.fps), UInt64(probe.codec),
                                  UInt64(probe.hdr), UInt64(probe.network), probe.packets, probe.packets_lost,
                                  probe.packets_recovered, probe.frames_lost, probe.audio_late, probe.audio_concealed,
                                  probe.audio_skipped]
        #expect(integers == [1, 2, 3, 4, 5, 21, 22, 23, 24, 25, 26, 27, 28])
        let floats: [Float] = [probe.received_fps, probe.decoded_fps, probe.shown_fps, probe.bitrate_mbps,
                               probe.requested_mbps, probe.loss_percent, probe.jitter_ms, probe.rtt_ms, probe.host_ms,
                               probe.jitter_buffer_ms, probe.decode_ms, probe.hold_ms, probe.submit_ms,
                               probe.present_ms, probe.audio_buffer_ms]
        #expect(floats == [6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20])
    }

    /// An Xbox stream's WebRTC numbers go into the same model and pills.
    @Test func xboxNumbersShowInTheSamePills() {
        var lab = LabStats()
        lab.width = 1920
        lab.height = 1080
        lab.codec = "video/H264"
        lab.requestedMbps = 20
        lab.renderFps = 59.6
        lab.decodeFps = 60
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
            "H.264 · 1920×1080@60 · 60 fps", "Wi-Fi · RTT 3 ms", "18/20 Mb/s · loss 0.2%",
            "Jitter 2 ms · host — · client 12 ms", "Sound 40 ms · 3 gaps",
        ])
    }

    /// The renderer keeps its last rate while the picture is frozen.
    @Test func aFrozenXboxPictureShowsNoFrames() {
        var lab = LabStats()
        lab.renderFps = 60
        lab.decodeFps = 0
        #expect(lab.streamStats.shown_fps == 0)
    }

    /// A PC stream's client time comes from the same parts as an Xbox one.
    @Test func aPcStreamShowsItsClientTime() {
        // Leaving any part out changes the sum.
        let stats = PcPlayer.withClientTimes(pw_stream_stats(), decodeMs: 3, holdMs: 2, submitMs: 1, presentMs: 7)
        #expect(PlaywakeCore.shared.statsPills(stats)[3].hasSuffix("client 13 ms"))
    }

    /// No frame decoded in the last second: the client time is not known.
    @Test func aPcStreamWithoutFramesShowsNoClientTime() {
        let stats = PcPlayer.withClientTimes(pw_stream_stats(), decodeMs: nil, holdMs: 0, submitMs: 0, presentMs: 0)
        #expect(PlaywakeCore.shared.statsPills(stats)[3].hasSuffix("client —"))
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

struct StatsModeTests {
    /// The old on/off switch becomes the detailed overlay; nothing set is off.
    @Test func theOldSwitchCarriesOver() {
        let defaults = UserDefaults(suiteName: "StatsModeTests")!
        defer { defaults.removePersistentDomain(forName: "StatsModeTests") }
        #expect(StatsMode.stored(defaults) == .off)
        defaults.set(true, forKey: "showStats")
        #expect(StatsMode.stored(defaults) == .detailed)
        defaults.set(StatsMode.compact.rawValue, forKey: StatsMode.key)
        #expect(StatsMode.stored(defaults) == .compact)
    }

    /// The stream menu's Statistics row steps through the three.
    @Test func theMenuStepsOffCompactDetailed() {
        #expect(StatsMode.off.next == .compact)
        #expect(StatsMode.compact.next == .detailed)
        #expect(StatsMode.detailed.next == .off)
    }

    /// The compact overlay's line comes from the core, for an Xbox stream too.
    @Test func theCompactLineComesFromTheCore() {
        var lab = LabStats()
        lab.width = 1280
        lab.height = 720
        lab.codec = "video/H264"
        lab.renderFps = 59.6
        lab.decodeFps = 60
        lab.rttMs = 3.2
        lab.lossPercent = 0.25
        lab.bitrateMbps = 18.46
        #expect(StatsOverlay(lab.streamStats, core: .shared).compact
            == "H.264 · 1280×720@60 · 60 fps · RTT 3 ms · loss 0.2% · 18 Mb/s")
    }
}
