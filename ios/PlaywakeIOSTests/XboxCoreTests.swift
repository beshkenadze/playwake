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
