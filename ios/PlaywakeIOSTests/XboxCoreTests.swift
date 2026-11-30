import Foundation
import Testing
@testable import Playwake

/// The Xbox stream's WebRTC choices come from the core.
struct XboxCoreTests {
    @Test func dataChannelsComeFromTheCoreInOrder() {
        let channels = PlaywakeCore.shared.xboxChannels()
        #expect(channels.map(\.label) == ["input", "control", "message", "chat"])
        #expect(channels.map(\.proto) == ["1.0", "controlV1", "messageV1", "chatV1"])
    }

    @Test func baselineIsTheCoresProfileRule() {
        #expect(PlaywakeCore.shared.isH264Baseline(profileLevelId: "42e01f"))
        #expect(!PlaywakeCore.shared.isH264Baseline(profileLevelId: "640c1f"))
    }
}

extension XboxCoreTests {
    @Test func readyCarriesTheCoresIceServers() {
        let event = PlaywakeCore.event(
            #"{"event":"ready","session":7,"iceServers":["stun:stun.example.org:3478"],"heartbeatMs":20000,"bitrateKbps":25000}"#)
        guard case .ready(let stun, let heartbeatMs, let session, let bitrateKbps) = event else {
            Issue.record("not a ready event")
            return
        }
        #expect(stun == ["stun:stun.example.org:3478"])
        #expect(heartbeatMs == 20000)
        #expect(session == 7)
        #expect(bitrateKbps == 25000)
    }
}

extension XboxCoreTests {
    @Test func audioVideoSyncIsTheCoresPreference() {
        let core = PlaywakeCore.shared
        let saved = core.audioVideoSync
        defer { core.audioVideoSync = saved }
        core.audioVideoSync = true
        #expect(core.audioVideoSync)
        core.audioVideoSync = false
        #expect(!core.audioVideoSync)
    }
}

/// Cloud covers: the core sizes them and keeps them on disk.
struct CloudCoverTests {
    private func game(_ fields: String) -> CloudGame? {
        try? JSONDecoder().decode(CloudGame.self, from: Data(
            #"{"id":"1","name":"Halo","letter":"H","monogram":"HA","hue":0.5,\#(fields)}"#.utf8))
    }

    @Test func theCachedFileComesFirst() throws {
        let game = try #require(game(#""cover":"https://store-images.s-microsoft.com/a?w=360&h=360","coverFile":"/tmp/covers/a""#))
        #expect(game.cover(width: 360) == URL(fileURLWithPath: "/tmp/covers/a"))
    }

    @Test func withoutAFileTheCoresURLStaysAsItIs() throws {
        let game = try #require(game(#""cover":"https://store-images.s-microsoft.com/a?w=360&h=360""#))
        #expect(game.cover(width: 360) == URL(string: "https://store-images.s-microsoft.com/a?w=360&h=360"))
    }
}
