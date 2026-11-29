import AVFoundation
import VideoToolbox
import WebRTC

/// Plays a stream from a PC. The core runs the stream; this decodes its
/// frames with VideoToolbox into the shared renderer, plays its Opus sound
/// and sends the pad through the same input route as an Xbox stream.
final class PcPlayer {
    let renderer: LowLatencyVideoRenderer
    /// The first decoded frame, on the main queue.
    var onFirstFrame: (() -> Void)?
    /// Stream-menu events from the input route, on the main queue.
    var onMenu: ((UInt32) -> Void)?

    /// The core's session of this stream; 0 until it starts.
    var session: UInt64 = 0
    private var format: CMVideoFormatDescription?
    private var decoder: VTDecompressionSession?
    private var decoded = false
    /// Frames decoded, from the decoder's thread.
    private let counter = NSLock()
    private var decodedFrames: UInt64 = 0
    /// Frames the renderer had shown when this stream started.
    private var shownBefore: UInt64 = 0
    /// Decode times, submit to image, since the last `stats()`.
    private var decodeSum = 0.0
    private var decodeCount = 0
    /// Decode-finish times, so the renderer measures the hand-off as for an Xbox stream.
    private let clock = DecodeClock()
    private var nextStamp: Int32 = 0
    private let sound = OpusPlayer()
    private let route = pw_route_new()
    private let inputQueue = DispatchQueue(label: "io.playwake.pc.input", qos: .userInteractive)
    private var inputTimer: DispatchSourceTimer?
    private let rangeLock = NSLock()
    private var range = HostRange.unknown

    init(renderer: LowLatencyVideoRenderer) {
        self.renderer = renderer
    }

    deinit {
        pw_route_free(route)
    }

    /// False when the core refused the stream. `endOther`: the app the user
    /// agreed to end on the PC, or 0.
    func start(game id: String, options: pw_pc_options, endOther: UInt32) -> Bool {
        Self.playing = self
        shownBefore = renderer.snapshotShown()
        renderer.setDecodeClock(clock)
        sound.start()
        Gamepad.shared.start()
        startInput()
        session = PlaywakeCore.shared.streamPc(game: id, options: options, endOther: endOther,
                                     video: { data, length, sets, lengths, count, hevc, _ in
                                         guard let data else { return }
                                         PcPlayer.playing?.decode(data, length, sets: sets, lengths: lengths,
                                                                  count: count, hevc: hevc)
                                     })
        if session == 0 { stop() }
        return session != 0
    }

    func stop() {
        // Returns once the stream's thread is done, so no frame or sound follows.
        pw_pc_stop()
        inputQueue.sync {
            inputTimer?.cancel()
            inputTimer = nil
        }
        sound.stop()
        renderer.setDecodeClock(nil)
        if let decoder {
            VTDecompressionSessionWaitForAsynchronousFrames(decoder)
            VTDecompressionSessionInvalidate(decoder)
        }
        decoder = nil
        format = nil
        if Self.playing === self { Self.playing = nil }
    }

    /// What the host's last `pcHdr` said; frames sent to the decoder from then on are tagged with it.
    var hostRange: HostRange {
        get { rangeLock.lock(); defer { rangeLock.unlock() }; return range }
        set { rangeLock.lock(); range = newValue; rangeLock.unlock() }
    }

    /// Takes the playing stream's `pcHdr` on the stream's thread, where it
    /// comes between the frames it applies to; other events are left alone.
    static func hostSaid(_ event: CoreEvent) {
        guard case .pcHdr(let session, let hdr, let mastering, let light) = event,
              let player = playing, player.session == session else { return }
        player.hostRange = hdr ? .hdr(mastering: mastering, light: light) : .sdr
    }

    func openMenu() {
        inputQueue.async { [weak self] in
            guard let self else { return }
            self.report(pw_route_open(self.route))
        }
    }

    /// `guide` presses the PC's Guide button once the pad is released.
    func closeMenu(guide: Bool) {
        inputQueue.async { [weak self] in
            guard let self else { return }
            self.report(pw_route_close(self.route, guide))
        }
    }

    // MARK: - Video

    /// The player the core's C callbacks reach: one PC stream at a time.
    private static let lock = NSLock()
    nonisolated(unsafe) private static var current: PcPlayer?
    static var playing: PcPlayer? {
        get { lock.lock(); defer { lock.unlock() }; return current }
        set { lock.lock(); current = newValue; lock.unlock() }
    }

    /// Called on the stream's thread, one frame after another.
    private func decode(_ data: UnsafePointer<UInt8>, _ length: Int, sets: UnsafePointer<UnsafePointer<UInt8>?>?,
                        lengths: UnsafePointer<Int>?, count: Int, hevc: Bool) {
        if count > 0, let sets, let lengths {
            describe((0..<count).compactMap { sets[$0] }, sizes: (0..<count).map { lengths[$0] }, hevc: hevc)
        }
        // Until the first key frame there is nothing to decode against.
        guard let format, let decoder else { return }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: length,
                                                 blockAllocator: kCFAllocatorDefault, customBlockSource: nil,
                                                 offsetToData: 0, dataLength: length, flags: 0,
                                                 blockBufferOut: &block) == noErr, let block,
              CMBlockBufferReplaceDataBytes(with: data, blockBuffer: block, offsetIntoDestination: 0,
                                            dataLength: length) == noErr else { return }
        var sample: CMSampleBuffer?
        var size = length
        guard CMSampleBufferCreateReady(allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format,
                                        sampleCount: 1, sampleTimingEntryCount: 0, sampleTimingArray: nil,
                                        sampleSizeEntryCount: 1, sampleSizeArray: &size,
                                        sampleBufferOut: &sample) == noErr, let sample else { return }
        // The host's picture as this frame left it, also if the decode finishes after a change.
        let range = hostRange
        let stamp = nextStamp
        nextStamp &+= 1
        let submitted = CACurrentMediaTime()
        // Asynchronous, so a slow decode does not hold up the sound behind it.
        VTDecompressionSessionDecodeFrame(decoder, sampleBuffer: sample, flags: [._EnableAsynchronousDecompression],
                                          infoFlagsOut: nil) {
            [weak self] status, _, image, _, _ in
            guard status == noErr, let image, let self else { return }
            let finished = CACurrentMediaTime()
            self.counter.lock()
            self.decodeSum += finished - submitted
            self.decodeCount += 1
            self.counter.unlock()
            self.clock.finished(stamp)
            self.show(image, range, stamp: stamp)
        }
    }

    /// A key frame's parameter sets: a new decoder when they describe a new format.
    private func describe(_ sets: [UnsafePointer<UInt8>], sizes: [Int], hevc: Bool) {
        var described: CMVideoFormatDescription?
        let status = sets.withUnsafeBufferPointer { sets in
            sizes.withUnsafeBufferPointer { sizes in
                hevc
                    ? CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                        allocator: kCFAllocatorDefault, parameterSetCount: sets.count,
                        parameterSetPointers: sets.baseAddress!, parameterSetSizes: sizes.baseAddress!,
                        nalUnitHeaderLength: 4, extensions: nil, formatDescriptionOut: &described)
                    : CMVideoFormatDescriptionCreateFromH264ParameterSets(
                        allocator: kCFAllocatorDefault, parameterSetCount: sets.count,
                        parameterSetPointers: sets.baseAddress!, parameterSetSizes: sizes.baseAddress!,
                        nalUnitHeaderLength: 4, formatDescriptionOut: &described)
            }
        }
        guard status == noErr, let described else {
            LabLog.write("pc: parameter sets rejected (\(status))")
            return
        }
        if let format, CMFormatDescriptionEqual(format, otherFormatDescription: described) { return }
        if let decoder {
            VTDecompressionSessionWaitForAsynchronousFrames(decoder)
            VTDecompressionSessionInvalidate(decoder)
        }
        // Until a decoder for the new format exists, nothing decodes: the
        // next key frame tries again, also if it brings the old format back.
        decoder = nil
        format = nil
        let attributes: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: Self.pixelFormat(for: described),
            kCVPixelBufferMetalCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [CFString: Any](),
        ]
        var made: VTDecompressionSession?
        let created = VTDecompressionSessionCreate(allocator: kCFAllocatorDefault, formatDescription: described,
                                                   decoderSpecification: nil,
                                                   imageBufferAttributes: attributes as CFDictionary,
                                                   outputCallback: nil, decompressionSessionOut: &made)
        guard created == noErr, let made else {
            LabLog.write("pc: no decoder for the stream (\(created))")
            return
        }
        VTSessionSetProperty(made, key: kVTDecompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        format = described
        decoder = made
        let size = CMVideoFormatDescriptionGetDimensions(described)
        LabLog.write("pc: decoding \(hevc ? "HEVC" : "H.264") \(size.width)x\(size.height)"
                     + (Self.pixelFormat(for: described) == Self.tenBit ? " 10-bit" : ""))
        DispatchQueue.main.async { [renderer] in
            renderer.setSize(CGSize(width: Int(size.width), height: Int(size.height)))
        }
    }

    /// The speaker's side of the sound since the last call, for the log.
    func speaker() -> (starved: Int, fewestAheadMs: Double) { sound.speaker() }

    /// The stream's numbers now, from the core; nil without a stream.
    func stats() -> pw_stream_stats? {
        counter.lock()
        let decoded = decodedFrames
        let decodeMs = decodeCount > 0 ? decodeSum / Double(decodeCount) * 1000 : nil
        (decodeSum, decodeCount) = (0, 0)
        counter.unlock()
        var stats = pw_stream_stats()
        guard pw_pc_stats(decoded, renderer.snapshotShown() - shownBefore, &stats) else { return nil }
        return Self.withClientTimes(stats, decodeMs: decodeMs, holdMs: renderer.snapshotHold(),
                                    submitMs: renderer.snapshotSubmit(), presentMs: renderer.snapshotPresent())
    }

    /// The client's parts of a PC stream, as an Xbox stream has them: the
    /// core adds them up. A PC's frames go to the decoder as they arrive, with
    /// no jitter buffer.
    static func withClientTimes(_ stats: pw_stream_stats, decodeMs: Double?, holdMs: Double, submitMs: Double,
                                presentMs: Double) -> pw_stream_stats {
        var stats = stats
        // No frame decoded since the last call: nothing to measure.
        guard let decodeMs else {
            (stats.jitter_buffer_ms, stats.decode_ms, stats.hold_ms, stats.submit_ms, stats.present_ms) = (-1, -1, -1, -1, -1)
            return stats
        }
        stats.jitter_buffer_ms = 0
        stats.decode_ms = Float(decodeMs)
        stats.hold_ms = Float(holdMs)
        stats.submit_ms = Float(submitMs)
        stats.present_ms = Float(presentMs)
        return stats
    }

    private func show(_ image: CVPixelBuffer, _ range: HostRange, stamp: Int32) {
        Self.tag(image, range)
        counter.lock()
        decodedFrames += 1
        counter.unlock()
        let frame = RTCVideoFrame(buffer: RTCCVPixelBuffer(pixelBuffer: image), rotation: ._0,
                                  timeStampNs: Int64(CACurrentMediaTime() * 1_000_000_000))
        frame.timeStamp = stamp
        renderer.renderFrame(frame)
        if !decoded {
            decoded = true
            DispatchQueue.main.async { [weak self] in self?.onFirstFrame?() }
        }
    }

    // MARK: - Colour

    static let tenBit = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange

    /// 10-bit buffers for a 10-bit stream (HEVC Main10), 8-bit otherwise.
    static func pixelFormat(for format: CMFormatDescription) -> OSType {
        let bits = CMFormatDescriptionGetExtension(format, extensionKey: kCMFormatDescriptionExtension_BitsPerComponent)
        return (bits as? NSNumber)?.intValue ?? 8 > 8 ? tenBit : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
    }

    /// The host's picture: not said yet, SDR, or HDR with its display's metadata.
    enum HostRange: Equatable {
        case unknown
        case sdr
        case hdr(mastering: Data?, light: Data?)
    }

    /// Tags a 10-bit frame with the colours the host sends: PQ and BT.2020
    /// with the host's metadata for HDR, BT.709 for SDR. A host in SDR still
    /// sends 10-bit to a client that asked for HDR. 8-bit frames and frames
    /// before the host said keep the stream's own tags.
    static func tag(_ image: CVPixelBuffer, _ range: HostRange) {
        guard CVPixelBufferGetPixelFormatType(image) == tenBit, range != .unknown else { return }
        let set = { (key: CFString, value: CFTypeRef?) in
            if let value { CVBufferSetAttachment(image, key, value, .shouldPropagate) }
            else { CVBufferRemoveAttachment(image, key) }
        }
        switch range {
        case .hdr(let mastering, let light):
            set(kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_2020)
            set(kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ)
            set(kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_2020)
            set(kCVImageBufferMasteringDisplayColorVolumeKey, mastering as CFData?)
            set(kCVImageBufferContentLightLevelInfoKey, light as CFData?)
        case .sdr, .unknown:
            set(kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2)
            set(kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2)
            set(kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2)
            set(kCVImageBufferMasteringDisplayColorVolumeKey, nil)
            set(kCVImageBufferContentLightLevelInfoKey, nil)
        }
    }

    // MARK: - Input

    private func startInput() {
        inputQueue.async { [weak self] in
            guard let self, self.inputTimer == nil else { return }
            let timer = DispatchSource.makeTimerSource(queue: self.inputQueue)
            timer.schedule(deadline: .now(), repeating: .milliseconds(8), leeway: .milliseconds(0))
            timer.setEventHandler { [weak self] in self?.sendPad() }
            timer.resume()
            self.inputTimer = timer
        }
    }

    private func sendPad() {
        let pad = Gamepad.shared.snapshot()
        var wire = pw_pad(axes: (pad.axes[0], pad.axes[1], pad.axes[2], pad.axes[3]),
                          buttons: pad.buttons, lt: pad.lt, rt: pad.rt)
        let now = CACurrentMediaTime() * 1000
        // The on-screen pad joins here, so the menu pauses it too.
        pw_input_pad(&wire, now)
        let events = pw_route_input(route, &wire, now)
        pw_pc_gamepad(&wire)
        report(events)
    }

    private func report(_ events: UInt32) {
        guard events != 0 else { return }
        DispatchQueue.main.async { [weak self] in self?.onMenu?(events) }
    }
}

/// Plays the PC's sound. The core decides what each 5 ms slot holds (an
/// Opus packet, a concealed loss or silence); this decodes it with Core Audio
/// and keeps a few slots scheduled ahead of the speaker, taking the next one
/// each time the speaker has played one, so the speaker's clock paces the
/// sound.
final class OpusPlayer {
    private let engine = AVAudioEngine()
    private let node = AVAudioPlayerNode()
    private let pcm = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2)!
    private let opus: AVAudioFormat = {
        var description = AudioStreamBasicDescription(mSampleRate: 48_000, mFormatID: kAudioFormatOpus,
                                                      mFormatFlags: 0, mBytesPerPacket: 0, mFramesPerPacket: 240,
                                                      mBytesPerFrame: 0, mChannelsPerFrame: 2, mBitsPerChannel: 0,
                                                      mReserved: 0)
        return AVAudioFormat(streamDescription: &description)!
    }()
    private lazy var converter = AVAudioConverter(from: opus, to: pcm)
    /// Every call into the core and the decoder happens here, one at a time.
    private let queue = DispatchQueue(label: "io.playwake.pc.sound", qos: .userInteractive)
    private static let slot: AVAudioFrameCount = 240
    private var packet = [UInt8](repeating: 0, count: 1500)
    private var running = false
    /// Where the 5 ms slots come from: the core (`pw_pc_sound`), or a test.
    private let source: (UnsafeMutablePointer<UInt8>?, Int) -> Int32
    /// Since the last `speaker()`: times the player ran out of sound, and the
    /// least sound it still had scheduled when asked for more.
    private var starved = 0
    private var fewestAhead: AVAudioFramePosition?
    /// Slots scheduled whose speaker has not taken them yet.
    private var pending = 0
    /// Frames handed to the player since it started.
    private var scheduled: AVAudioFramePosition = 0
    /// Frames to keep scheduled beyond what the player has played: two
    /// hardware buffers (the one being rendered is not counted as played
    /// yet) and a slot to spare.
    private var lead: AVAudioFramePosition = 3 * AVAudioFramePosition(slot)

    init(source: @escaping (UnsafeMutablePointer<UInt8>?, Int) -> Int32 = { pw_pc_sound($0, $1) }) {
        self.source = source
    }

    /// The speaker's side of the sound since the last call, for the log.
    func speaker() -> (starved: Int, fewestAheadMs: Double) {
        queue.sync {
            defer { (starved, fewestAhead) = (0, nil) }
            return (starved, Double(fewestAhead ?? 0) / 48)
        }
    }

    func start() {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .moviePlayback)
        // Small hardware buffers keep the sound close to the picture.
        try? session.setPreferredIOBufferDuration(0.005)
        try? session.setActive(true)
        let hardware = AVAudioFramePosition((session.ioBufferDuration * 48_000).rounded(.up))
        lead = max(3 * AVAudioFramePosition(Self.slot), 2 * hardware + AVAudioFramePosition(Self.slot))
        LabLog.write("pc: sound buffer \(Int(session.ioBufferDuration * 1000)) ms, \(lead / 48) ms ahead, " +
                     "output \(Int(session.outputLatency * 1000)) ms")
        #endif
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: pcm)
        do { try engine.start() } catch { LabLog.write("pc: no sound (\(error))") }
        node.play()
        queue.sync {
            running = true
            scheduled = 0
            pending = 0
            fill()
        }
    }

    func stop() {
        queue.sync { running = false }
        node.stop()
        engine.stop()
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
    }

    /// Schedules slots until the player has `lead` frames ahead of it.
    private func fill() {
        guard running else { return }
        let played = node.lastRenderTime.flatMap { node.playerTime(forNodeTime: $0) }?.sampleTime ?? 0
        let plan = Self.plan(scheduled: scheduled, played: played, lead: lead, pending: pending)
        if plan.starved { starved += 1 }
        fewestAhead = min(fewestAhead ?? .max, plan.ahead)
        scheduled = plan.start
        for _ in 0..<plan.slots {
            let buffer = nextSlot()
            scheduled += AVAudioFramePosition(buffer.frameLength)
            pending += 1
            node.scheduleBuffer(buffer, completionCallbackType: .dataConsumed) { [weak self] _ in
                guard let self else { return }
                self.queue.async {
                    self.pending -= 1
                    self.fill()
                }
            }
        }
    }

    /// Where scheduling goes on from, how many slots it takes to have `lead`
    /// frames ahead of what the player has played, whether the player ran out,
    /// and how much it had ahead. The player's clock runs on while it has
    /// nothing to play; what it missed is not made up, or the delay would grow
    /// by it for good. With nothing `pending` the whole lead goes in, whatever
    /// the clock says, so the slots never stop coming.
    static func plan(scheduled: AVAudioFramePosition, played: AVAudioFramePosition, lead: AVAudioFramePosition,
                     pending: Int) -> (start: AVAudioFramePosition, slots: Int, starved: Bool, ahead: AVAudioFramePosition) {
        // Before its first render the player's clock can read below zero.
        let played = max(played, 0)
        let start = max(scheduled, played)
        let missing = played + lead - start
        let slot = AVAudioFramePosition(Self.slot)
        var slots = missing > 0 ? Int((missing + slot - 1) / slot) : 0
        if pending == 0 { slots = max(slots, Int((lead + slot - 1) / slot)) }
        let starved = played > scheduled || (pending == 0 && scheduled > 0)
        return (start, slots, starved, pending == 0 ? 0 : max(scheduled - played, 0))
    }

    /// The next 5 ms from the core, decoded: always exactly one slot long.
    private func nextSlot() -> AVAudioPCMBuffer {
        let out = AVAudioPCMBuffer(pcmFormat: pcm, frameCapacity: 960)!
        let length = packet.withUnsafeMutableBufferPointer { source($0.baseAddress, $0.count) }
        // 0 is a lost packet: decoding no data makes the decoder conceal it.
        if length >= 0 { decode(Int(length), into: out) }
        let decoded = Int(min(out.frameLength, Self.slot))
        for channel in 0..<Int(pcm.channelCount) {
            guard let samples = out.floatChannelData?[channel] else { continue }
            for frame in decoded..<Int(Self.slot) { samples[frame] = 0 }
        }
        out.frameLength = Self.slot
        return out
    }

    private func decode(_ length: Int, into out: AVAudioPCMBuffer) {
        guard let converter else { return }
        let compressed = AVAudioCompressedBuffer(format: opus, packetCapacity: 1, maximumPacketSize: max(length, 1))
        packet.withUnsafeBytes { compressed.data.copyMemory(from: $0.baseAddress!, byteCount: length) }
        compressed.byteLength = UInt32(length)
        compressed.packetCount = 1
        compressed.packetDescriptions?[0] = AudioStreamPacketDescription(mStartOffset: 0, mVariableFramesInPacket: 0,
                                                                         mDataByteSize: UInt32(length))
        var given = false
        var error: NSError?
        converter.convert(to: out, error: &error) { _, status in
            if given {
                status.pointee = .noDataNow
                return nil
            }
            given = true
            status.pointee = .haveData
            return compressed
        }
    }
}
