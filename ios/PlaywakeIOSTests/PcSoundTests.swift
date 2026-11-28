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
