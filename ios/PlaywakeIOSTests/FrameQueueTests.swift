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

    @Test func theLowestLatencyShowsTheNewestFrame() {
        let queue = FrameQueue<CVPixelBuffer>(limit: 3)
        let frames = (0..<3).map { _ in buffer() }
        frames.forEach(queue.push)
        #expect(queue.take(smoothest: false, streamFps: 60, displayHz: 60) === frames[2])
        #expect(queue.take(smoothest: false, streamFps: 60, displayHz: 60) == nil)
        #expect(queue.snapshotLost() == 2)
    }

    @Test func smoothestKeepsOneFrameBack() {
        let queue = FrameQueue<CVPixelBuffer>(limit: 3)
        let first = buffer(), second = buffer()
        queue.push(first)
        #expect(queue.take(smoothest: true, streamFps: 60, displayHz: 60) == nil)
        queue.push(second)
        #expect(queue.take(smoothest: true, streamFps: 60, displayHz: 60) === first)
        #expect(queue.count == 1)
    }

    @Test func aFastStreamOnASlowScreenLosesTheExtraFrames() {
        let queue = FrameQueue<CVPixelBuffer>(limit: 3)
        let frames = (0..<2).map { _ in buffer() }
        frames.forEach(queue.push)
        #expect(queue.take(smoothest: true, streamFps: 120, displayHz: 60) === frames[1])
        #expect(queue.snapshotLost() == 1)
    }

    @Test func aFullQueueLosesItsOldestAndClearEmptiesIt() {
        let queue = FrameQueue<Int>(limit: 2)
        (1...3).forEach(queue.push)
        #expect(queue.snapshotLost() == 1)
        #expect(queue.take(smoothest: true, streamFps: 60, displayHz: 60) == 2)
        queue.clear()
        #expect(queue.count == 0)
    }
}
