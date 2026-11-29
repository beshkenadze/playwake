import CoreVideo
import Testing
@testable import Playwake

/// Frames wait for the screen; the core's rule picks what a refresh shows.
struct FrameQueueTests {
    private func buffer() -> CVPixelBuffer {
        var made: CVPixelBuffer?
        CVPixelBufferCreate(nil, 16, 16, kCVPixelFormatType_32BGRA, nil, &made)
        return made!
    }

    /// At the screen's own rate two bunched frames both go out, one a
    /// refresh; a third is dropped.
    @Test func theLowestLatencyShowsBunchedFramesOneARefresh() {
        let queue = FrameQueue<CVPixelBuffer>(limit: 3)
        let frames = (0..<3).map { _ in buffer() }
        frames.prefix(2).forEach { queue.push($0) }
        #expect(queue.take(smoothest: false, streamFps: 120, displayHz: 120) === frames[0])
        #expect(queue.take(smoothest: false, streamFps: 120, displayHz: 120) === frames[1])
        #expect(queue.snapshotLost() == 0)
        frames.forEach { queue.push($0) }
        #expect(queue.take(smoothest: false, streamFps: 120, displayHz: 120) === frames[1])
        #expect(queue.snapshotLost() == 1)
    }

    /// On a screen slower than the stream only the newest frame is shown.
    @Test func theLowestLatencyShowsTheNewestOnASlowScreen() {
        let queue = FrameQueue<CVPixelBuffer>(limit: 3)
        let frames = (0..<2).map { _ in buffer() }
        frames.forEach { queue.push($0) }
        #expect(queue.take(smoothest: false, streamFps: 120, displayHz: 60) === frames[1])
        #expect(queue.snapshotLost() == 1)
    }

    @Test func smoothestKeepsOneFrameBack() {
        let queue = FrameQueue<CVPixelBuffer>(limit: 3)
        let first = buffer(), second = buffer()
        queue.push(first, at: 1.000)
        #expect(queue.take(smoothest: true, streamFps: 60, displayHz: 60, now: 1.005) == nil)
        queue.push(second, at: 1.010)
        #expect(queue.take(smoothest: true, streamFps: 60, displayHz: 60, now: 1.012) === first)
        #expect(queue.count == 1)
        // No newer frame within a frame interval: the reserve goes out.
        #expect(queue.take(smoothest: true, streamFps: 60, displayHz: 60, now: 1.030) === second)
    }

    @Test func aFastStreamOnASlowScreenLosesTheExtraFrames() {
        let queue = FrameQueue<CVPixelBuffer>(limit: 3)
        let frames = (0..<2).map { _ in buffer() }
        frames.forEach { queue.push($0) }
        #expect(queue.take(smoothest: true, streamFps: 120, displayHz: 60) === frames[1])
        #expect(queue.snapshotLost() == 1)
    }

    @Test func aFullQueueLosesItsOldestAndClearEmptiesIt() {
        let queue = FrameQueue<Int>(limit: 2)
        for frame in 1...3 { queue.push(frame, at: 1.0) }
        #expect(queue.snapshotLost() == 1)
        #expect(queue.take(smoothest: true, streamFps: 60, displayHz: 60, now: 1.001) == 2)
        queue.clear()
        #expect(queue.count == 0)
    }
}
