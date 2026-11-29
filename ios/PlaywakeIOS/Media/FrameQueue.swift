import Foundation
import QuartzCore

/// Decoded frames waiting for the screen. On each refresh the core's pacing
/// rule picks the frame to show; this only holds them.
final class FrameQueue<Frame> {
    private let lock = NSLock()
    private var frames: [(frame: Frame, at: CFTimeInterval)] = []
    private var lost = 0
    private let limit: Int

    init(limit: Int = Int(pw_pacing_queue_limit())) {
        self.limit = max(limit, 1)
    }

    var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return frames.count
    }

    /// Adds a frame; a full queue loses its oldest.
    func push(_ frame: Frame, at time: CFTimeInterval = CACurrentMediaTime()) {
        lock.lock()
        defer { lock.unlock() }
        frames.append((frame, time))
        if frames.count > limit {
            frames.removeFirst(frames.count - limit)
            lost += 1
        }
    }

    /// The frame a refresh shows, if any; the frames it passes over are lost.
    func take(smoothest: Bool, streamFps: Double, displayHz: Double,
              now: CFTimeInterval = CACurrentMediaTime()) -> Frame? {
        lock.lock()
        defer { lock.unlock() }
        var drop: UInt32 = 0
        let waitedMs = frames.first.map { (now - $0.at) * 1000 } ?? 0
        let show = pw_pacing_tick(UInt32(frames.count), smoothest ? 1 : 0, streamFps, displayHz, waitedMs, &drop) == 1
        let passed = min(Int(drop), frames.count)
        frames.removeFirst(passed)
        lost += passed
        return show && !frames.isEmpty ? frames.removeFirst().frame : nil
    }

    func clear() {
        lock.lock()
        defer { lock.unlock() }
        frames.removeAll()
    }

    /// Frames lost since the last call.
    func snapshotLost() -> Int {
        lock.lock()
        defer { lock.unlock() }
        defer { lost = 0 }
        return lost
    }
}
