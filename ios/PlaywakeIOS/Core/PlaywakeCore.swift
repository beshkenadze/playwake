import Foundation

struct XboxConsole: Decodable, Identifiable, Equatable {
    let id: String
    let name: String
    let model: String
    let power: String
}

/// A game a library grid shows: its cover, or while that is missing the same
/// letter, monogram and hue as on SteamOS, all from the core.
protocol LibraryItem: Identifiable where ID == String {
    var name: String { get }
    var letter: String { get }
    var monogram: String { get }
    var hue: Double { get }
    /// Whether a cover is on its way; false shows the placeholder for good.
    var hasCover: Bool { get }
    func cover(width: Int) -> URL?
}

/// A cloud game in the core's letter order.
struct CloudGame: Decodable, LibraryItem, Equatable {
    let id: String
    let name: String
    /// The core sizes the cover for the phone, in the image's proportions.
    let cover: URL?
    /// The cover in the core's disk cache, once it is there.
    let coverFile: String?
    let letter: String
    let monogram: String
    let hue: Double

    var hasCover: Bool { cover != nil }

    /// The cached file, else the store's URL; the core chose the size.
    func cover(width _: Int) -> URL? {
        coverFile.map { URL(fileURLWithPath: $0) } ?? cover
    }
}

/// A PC with Sunshine as the core found it.
struct PcComputer: Decodable, Identifiable, Equatable {
    enum State: String, Decodable { case paired, unpaired, offline }
    let id: String
    let name: String
    /// The saved or discovered address of this PC.
    let address: String?
    let state: State
}

/// An app of a paired PC, in the core's letter order.
struct PcGame: Decodable, LibraryItem, Equatable {
    let id: String
    let name: String
    /// The ID of its PC.
    let pc: String
    let running: Bool
    /// The cover the PC keeps, once the core has it on disk.
    let cover: String?
    let letter: String
    let monogram: String
    let hue: Double
    /// Where the core files it.
    var shelf: PcShelf = .all

    var hasCover: Bool { cover != nil }
    func cover(width: Int) -> URL? { cover.map { URL(fileURLWithPath: $0) } }
}

/// A part of a PC's library: the game the PC runs, or all the others.
enum PcShelf: String, Decodable { case running, all }

/// An app a PC runs and would end for a start, which needs the user's
/// consent; `name` is empty when the PC does not list it.
struct PcOtherApp: Decodable, Equatable {
    let app: UInt32
    let name: String
}

enum CoreEvent {
    case device(url: URL?, code: String, prefilled: Bool)
    case account
    case signedOut
    case error(String)
    case consoles([XboxConsole])
    case cloud(games: [CloudGame], cached: Bool)
    case status(String)
    /// `bitrateKbps`: what the offer asks for, 0 for nothing (a cloud stream).
    case ready(stun: [String], heartbeatMs: UInt64, session: UInt64, bitrateKbps: UInt32)
    case done
    case pcs(computers: [PcComputer], games: [PcGame])
    case pcPin(pin: String, name: String)
    case pcPaired(name: String)
    case pcStreaming(session: UInt64, hevc: Bool, hdr: Bool)
    /// Whether the host sends HDR now, with its display's metadata, if any,
    /// in the bytes VideoToolbox takes.
    case pcHdr(session: UInt64, hdr: Bool, mastering: Data?, light: Data?)
    /// `other`: the PC runs this app, and the start may not end it.
    case pcEnded(session: UInt64, error: String?, other: PcOtherApp?)
    case pcError(String)
}

struct Handshake {
    struct Message {
        let label: String
        let json: String
    }
    let open: String
    let messages: [Message]
}

enum CoreError: Error, Equatable {
    case message(String)
}

/// Swift face of the portable Rust protocol core (`ios-core` crate).
///
/// All catalogue/stream calls are asynchronous: the Rust side spawns a worker
/// and reports progress through `onEvent`, which is delivered on the main
/// queue. SDP/ICE helpers are synchronous because they only touch the active
/// session.
final class PlaywakeCore {
    static let shared = PlaywakeCore()

    static let version: String = {
        guard let pointer = pw_core_version() else { return "unknown" }
        return String(cString: pointer)
    }()

    private let events = DispatchQueue(label: "io.playwake.core.events")
    private var handler: ((CoreEvent) -> Void)?

    var onEvent: ((CoreEvent) -> Void)? {
        get { events.sync { handler } }
        set { events.sync { handler = newValue } }
    }

    private init() {
        let state = StateDirectory.current
        do {
            try state.prepare()
        } catch {
            NSLog("playwake-core: state directory %@: %@", state.url.path, "\(error)")
        }
        guard pw_init(state.sessionFile.path) == 0 else {
            NSLog("playwake-core: pw_init failed")
            return
        }
        // A `-stateDir` run must not take the state of older builds.
        guard state.migratesDocuments else { return }
        let source = StateDirectory.migrationSource.path
        let kept = pw_migrate_state(source)
        if kept < 0 {
            NSLog("playwake-core: the state in %@ could not be moved", source)
        } else if kept > 0 {
            NSLog("playwake-core: %d state file(s) in %@ could not be read and stayed there", kept, source)
        }
        // Before anything reads the preferences: the settings and WebRTC's trials.
        if !OldSettings.move() {
            NSLog("playwake-core: the settings in UserDefaults could not be moved to the core")
        }
    }

    // MARK: - Preferences

    /// The preferences every client shares, kept by the core within what the
    /// settings offer. Only the fields this app shows.
    struct Preferences: Decodable, Equatable {
        /// The Xbox stream's height and bitrate in Mbit/s.
        var height: UInt32
        var bitrateMbps: UInt32
        /// Smoothing: how long Xbox video waits for late packets.
        var jitterMs: Int
        var stats: StatsMode
        var lanczosUpscale: Bool
        /// The PC stream's height, frame rate and bitrate in Mbit/s, each 0 for Auto.
        var pcStreamHeight: UInt32
        var pcFps: UInt32
        var pcBitrateMbps: UInt32
        var pcHdr: Bool
        var frameInterpolation = false
        var lsfgEnabled = false
        var lsfgPerformance = true
        var lsfgFlowPercent: UInt32 = 100
        var streamShortcuts: [Shortcut?] = []

        var interpolationMode: FrameInterpolationMode {
            if lsfgEnabled && LSFGPack.isSupported && LSFGPack.isInstalled {
                return lsfgPerformance ? .lsfgPerformance : .lsfgQuality
            }
            return frameInterpolation && VideoFrameInterpolation.videoToolboxSupported ? .videoToolbox : .off
        }

        var interpolationBackend: VideoFrameInterpolation.Backend? {
            switch interpolationMode {
            case .off: nil
            case .videoToolbox: .videoToolbox
            case .lsfgPerformance, .lsfgQuality:
                .lsfg(performance: lsfgPerformance, flowScale: lsfgFlowPercent == 75 ? 0.75 : 1)
            }
        }

        func shortcut(_ action: Int) -> Shortcut? {
            streamShortcuts.indices.contains(action) ? streamShortcuts[action] : nil
        }

        enum CodingKeys: String, CodingKey {
            case height, stats
            case lanczosUpscale = "lanczos_upscale"
            case frameInterpolation = "frame_interpolation"
            case lsfgEnabled = "lsfg_enabled", lsfgPerformance = "lsfg_performance", lsfgFlowPercent = "lsfg_flow_percent"
            case streamShortcuts = "stream_shortcuts"
            case bitrateMbps = "bitrate_mbps", jitterMs = "jitter_ms", pcStreamHeight = "pc_stream_height"
            case pcFps = "pc_fps", pcBitrateMbps = "pc_bitrate", pcHdr = "pc_hdr"
        }
    }

    var preferences: Preferences {
        guard let raw = pw_preferences() else { preconditionFailure("core preferences") }
        defer { pw_free_string(raw) }
        guard let prefs = try? JSONDecoder().decode(Preferences.self, from: Data(String(cString: raw).utf8)) else {
            preconditionFailure("core preferences: \(String(cString: raw))")
        }
        return prefs
    }

    /// Saves the fields `patch` names, by the core's JSON keys; the core keeps
    /// them within what the settings offer. False when it could not save.
    @discardableResult
    func updatePreferences(_ patch: [String: Any]) -> Bool {
        guard let data = try? JSONSerialization.data(withJSONObject: patch),
              let text = String(data: data, encoding: .utf8) else { return false }
        return pw_update_preferences(text) == 0
    }

    enum ShortcutAction: Int {
        case menu, end, reconnect, statistics, guide
    }

    struct Shortcut: Decodable, Hashable, Sendable {
        var key: String
        var shift: Bool

        var code: UInt32 { key.unicodeScalars.first?.value ?? 0 }
    }

    /// What the settings offer, from the core.
    struct Choices: Decodable {
        struct Labeled: Decodable, Hashable {
            var value: Int
            var label: String
        }
        var jitterMs: [Labeled]
        var xboxHeights: [UInt32]
        var pcHeights: [UInt32]
        var pcFps: [UInt32]
        struct ShortcutChoice: Decodable {
            var chord: Shortcut
            var label: String
        }
        var streamShortcutActions: [Labeled]
        var streamShortcutChoices: [[ShortcutChoice]]

        enum CodingKeys: String, CodingKey {
            case jitterMs = "jitter_ms", xboxHeights = "xbox_heights", pcHeights = "pc_heights", pcFps = "pc_fps"
            case streamShortcutActions = "stream_shortcut_actions", streamShortcutChoices = "stream_shortcut_choices"
        }
    }

    static let choices: Choices = {
        guard let raw = pw_settings_choices() else { preconditionFailure("core settings choices") }
        defer { pw_free_string(raw) }
        guard let choices = try? JSONDecoder().decode(Choices.self, from: Data(String(cString: raw).utf8)) else {
            preconditionFailure("core settings choices: \(String(cString: raw))")
        }
        return choices
    }()

    static func nextXboxBitrate(_ current: UInt32, steps: Int) -> UInt32 {
        pw_next_xbox_bitrate(current, Int32(steps))
    }

    /// 0 is Auto.
    static func nextPcBitrate(_ current: UInt32, steps: Int) -> UInt32 {
        pw_next_pc_bitrate(current, Int32(steps))
    }

    /// A controller chord as help names it: 0 opens the stream menu, 1 ends
    /// the stream, 2 steps the statistics.
    static func chordLabel(_ chord: UInt32) -> String {
        guard let raw = pw_chord_label(pw_route_chord(chord)) else { return "" }
        defer { pw_free_string(raw) }
        return String(cString: raw)
    }

    /// The width and height of the Xbox stream `height` pixels high.
    static func xboxDimensions(height: UInt32) -> (width: UInt32, height: UInt32) {
        var width: UInt32 = 0, tall: UInt32 = 0
        pw_xbox_dimensions(height, &width, &tall)
        return (width, tall)
    }

    // MARK: - Account

    func restore() { pw_restore(trampoline) }
    func signIn() { pw_sign_in(trampoline) }
    func cancelSignIn() { pw_cancel_sign_in() }
    func signOut() { pw_sign_out(trampoline) }

    // MARK: - Catalogues

    func consoles() { pw_consoles(trampoline) }
    func cloudCatalog() { pw_cloud_catalog(trampoline) }

    // MARK: - Streaming

    func streamHome(console index: Int, height: UInt32) {
        pw_stream_home(trampoline, index, height)
    }

    func streamCloud(game id: String, height: UInt32) {
        pw_stream_cloud(trampoline, id, height)
    }

    // MARK: - PCs

    func pcCatalog() { pw_pc_catalog(trampoline) }
    var hasPairedPc: Bool { pw_pc_has_paired() }
    func pairPc(address: String) { pw_pc_pair(trampoline, address) }
    func addPc(address: String) { pw_pc_add(trampoline, address) }

    func editPc(id: String, name: String, address: String) -> String? {
        pcSaveError(pw_pc_edit(id, name, address))
    }

    func forgetPc(id: String) -> String? {
        pcSaveError(pw_pc_forget(id))
    }

    private func pcSaveError(_ error: UnsafeMutablePointer<CChar>?) -> String? {
        guard let error else { return nil }
        defer { pw_free_string(error) }
        return String(cString: error)
    }
    func quitPc(game id: String) { pw_pc_quit(trampoline, id) }

    /// The stream's session, or 0 when it could not start. `endOther`: the
    /// app the user agreed to end (`PcOtherApp.app`), or 0.
    func streamPc(game id: String, options: pw_pc_options, endOther: UInt32, video: pw_pc_video) -> UInt64 {
        var options = options
        return pw_pc_stream(trampoline, id, &options, endOther, video)
    }

    /// The statistics overlay's pills, the same for every stream.
    func statsPills(_ stats: pw_stream_stats) -> [String] {
        var stats = stats
        guard let raw = pw_stats_pills(&stats) else { return [] }
        defer { pw_free_string(raw) }
        return (try? JSONDecoder().decode([String].self, from: Data(String(cString: raw).utf8))) ?? []
    }

    /// The compact statistics overlay's one line, the same for every stream.
    func statsCompact(_ stats: pw_stream_stats) -> String {
        var stats = stats
        guard let raw = pw_stats_compact(&stats) else { return "" }
        defer { pw_free_string(raw) }
        return String(cString: raw)
    }

    /// A log line: what changed since `before`, and the numbers now.
    func statsLog(_ now: pw_stream_stats, since before: pw_stream_stats) -> String {
        var (now, before) = (now, before)
        guard let raw = pw_stats_log(&now, &before) else { return "" }
        defer { pw_free_string(raw) }
        return String(cString: raw)
    }

    /// The positions of `names` that match `query`, best first.
    /// The position of the first name of the next (1) or previous (-1)
    /// letter from `position` in `names` (letter order); `position` if none.
    func letterJump(_ names: [String], from position: Int, direction: Int) -> Int {
        guard let data = try? JSONEncoder().encode(names) else { return position }
        return Int(pw_library_letter_jump(String(decoding: data, as: UTF8.self), position, Int32(direction)))
    }

    func search(_ names: [String], query: String) -> [Int] {
        guard let data = try? JSONEncoder().encode(names),
              let raw = pw_library_search(String(decoding: data, as: UTF8.self), query) else { return [] }
        defer { pw_free_string(raw) }
        return (try? JSONDecoder().decode([Int].self, from: Data(String(cString: raw).utf8))) ?? []
    }

    func stop() { pw_stop() }
    func keepalive() { pw_keepalive() }

    func answer(offer: String) -> Result<String, CoreError> {
        guard let raw = pw_sdp(offer) else { return .failure(.message("No answer")) }
        defer { pw_free_string(raw) }
        let object = Self.object(raw)
        if let error = object?["error"] as? String { return .failure(.message(error)) }
        guard let sdp = object?["sdp"] as? String else { return .failure(.message("Malformed answer")) }
        LabLog.write("answer streams: \(object?["consoleStreams"] as? String ?? "?") audio-video sync \(audioVideoSync ? "on" : "off")")
        return .success(sdp)
    }

    /// Whether Xbox audio waits for its video: the preference all clients share.
    var audioVideoSync: Bool {
        get { pw_audio_video_sync() == 1 }
        set { _ = pw_set_audio_video_sync(newValue ? 1 : 0) }
    }

    /// A console candidate the core already cleaned: `candidate:…` alone.
    struct RemoteCandidate {
        let candidate: String
        let mid: String?
        let line: Int
    }

    /// The console's answer is set. The core's ICE gate decides whether the
    /// candidates go now; `nil` means not yet.
    func iceAnswerSet(session: UInt64) -> Result<[RemoteCandidate]?, CoreError> {
        Self.iceStep(pw_ice_answer_set(session))
    }

    /// Local gathering is complete; `nil` means the answer is not set yet.
    func iceGathered(_ candidates: [[String: Any]], session: UInt64) -> Result<[RemoteCandidate]?, CoreError> {
        guard let data = try? JSONSerialization.data(withJSONObject: candidates),
              let text = String(data: data, encoding: .utf8) else {
            return .failure(.message("Invalid candidates"))
        }
        return Self.iceStep(pw_ice_gathered(session, text))
    }

    private static func iceStep(_ raw: UnsafeMutablePointer<CChar>?) -> Result<[RemoteCandidate]?, CoreError> {
        guard let raw else { return .failure(.message("Invalid candidates")) }
        defer { pw_free_string(raw) }
        let object = object(raw)
        if let error = object?["error"] as? String { return .failure(.message(error)) }
        guard let list = object?["candidates"] as? [[String: Any]] else { return .success(nil) }
        return .success(list.compactMap { entry in
            guard let candidate = entry["candidate"] as? String else { return nil }
            return RemoteCandidate(
                candidate: candidate,
                mid: entry["sdpMid"] as? String,
                line: entry["sdpMLineIndex"] as? Int ?? 0)
        })
    }

    // MARK: - Media helpers

    /// Smoothest video rather than the lowest latency: the preference all
    /// clients share.
    var smoothestPacing: Bool {
        get { pw_frame_pacing() == 1 }
        set { _ = pw_set_frame_pacing(newValue ? 1 : 0) }
    }

    /// The data channels of an Xbox stream, in the order to create them.
    func xboxChannels() -> [(label: String, proto: String)] {
        guard let raw = pw_xbox_channels() else { return [] }
        defer { pw_free_string(raw) }
        let list = (try? JSONSerialization.jsonObject(with: Data(String(cString: raw).utf8))) as? [[String: String]] ?? []
        return list.compactMap { entry in
            guard let label = entry["label"], let proto = entry["protocol"] else { return nil }
            return (label, proto)
        }
    }

    func isH264Baseline(profileLevelId: String) -> Bool {
        pw_is_h264_baseline(profileLevelId) == 1
    }

    func mungeOffer(_ sdp: String, bitrate: UInt32, captureTime: Bool) -> (sdp: String, captureExtension: UInt8?)? {
        guard let raw = pw_munge_offer(sdp, bitrate, captureTime ? 1 : 0) else { return nil }
        defer { pw_free_string(raw) }
        guard let object = Self.object(raw), let text = object["sdp"] as? String else { return nil }
        let capture = (object["captureExtension"] as? NSNumber).map { UInt8(truncatingIfNeeded: $0.intValue) }
        return (text, capture)
    }

    func handshake(width: UInt32, height: UInt32) -> Handshake? {
        guard let raw = pw_handshake(width, height) else { return nil }
        defer { pw_free_string(raw) }
        guard let object = Self.object(raw),
              let open = object["open"] as? String,
              let messages = object["messages"] as? [[String: Any]] else { return nil }
        return Handshake(open: open, messages: messages.compactMap { entry in
            guard let label = entry["label"] as? String, let json = entry["json"] as? String else { return nil }
            return Handshake.Message(label: label, json: json)
        })
    }

    func isHandshakeAck(_ json: String) -> Bool {
        pw_is_handshake_ack(json) != 0
    }

    func connectPacket(startTime: Double) -> Data {
        var buffer = [UInt8](repeating: 0, count: pw_connect_packet(startTime, nil, 0))
        let size = pw_connect_packet(startTime, &buffer, buffer.count)
        return Data(buffer.prefix(size))
    }

    func inputPacket(sequence: UInt32, time: Double, buttons: UInt16,
                     left: (Int16, Int16), right: (Int16, Int16),
                     triggers: (UInt16, UInt16)) -> Data {
        var buffer = [UInt8](repeating: 0, count: pw_input_packet(
            sequence, time, buttons, left.0, left.1, right.0, right.1,
            triggers.0, triggers.1, nil, 0))
        let size = pw_input_packet(
            sequence, time, buttons, left.0, left.1, right.0, right.1,
            triggers.0, triggers.1, &buffer, buffer.count)
        return Data(buffer.prefix(size))
    }

    // MARK: - Events

    /// Called on the core's thread that emitted the event.
    func ingest(_ json: String) {
        guard let event = Self.event(json) else { return }
        // Before the stream's next frame, which comes on this thread too.
        PcPlayer.hostSaid(event)
        let handler = events.sync { self.handler }
        DispatchQueue.main.async { handler?(event) }
    }

    static func event(_ json: String) -> CoreEvent? {
        guard let object = Self.object(json), let name = object["event"] as? String else { return nil }
        let event: CoreEvent?
        switch name {
        case "device":
            event = .device(
                url: (object["url"] as? String).flatMap(URL.init(string:)),
                code: object["code"] as? String ?? "",
                prefilled: object["prefilled"] as? Bool ?? false)
        case "account":
            event = .account
        case "signedOut":
            event = .signedOut
        case "error":
            event = .error(object["message"] as? String ?? "Unknown error")
        case "consoles":
            event = .consoles(Self.decode([XboxConsole].self, from: object["consoles"]) ?? [])
        case "cloud":
            event = .cloud(
                games: Self.decode([CloudGame].self, from: object["games"]) ?? [],
                cached: object["cached"] as? Bool ?? false)
        case "status":
            event = .status(object["message"] as? String ?? "")
        case "ready":
            event = .ready(
                stun: object["iceServers"] as? [String] ?? [],
                heartbeatMs: (object["heartbeatMs"] as? NSNumber)?.uint64Value ?? 0,
                session: (object["session"] as? NSNumber)?.uint64Value ?? 0,
                bitrateKbps: (object["bitrateKbps"] as? NSNumber)?.uint32Value ?? 0)
        case "done":
            event = .done
        case "pcs":
            event = .pcs(computers: Self.decode([PcComputer].self, from: object["pcs"]) ?? [],
                         games: Self.decode([PcGame].self, from: object["games"]) ?? [])
        case "pcPin":
            event = .pcPin(pin: object["pin"] as? String ?? "", name: object["name"] as? String ?? "")
        case "pcPaired":
            event = .pcPaired(name: object["name"] as? String ?? "")
        case "pcStreaming":
            event = .pcStreaming(session: (object["session"] as? NSNumber)?.uint64Value ?? 0,
                                 hevc: object["hevc"] as? Bool ?? false, hdr: object["hdr"] as? Bool ?? false)
        case "pcHdr":
            let bytes = { (key: String) in (object[key] as? [NSNumber]).map { Data($0.map(\.uint8Value)) } }
            event = .pcHdr(session: (object["session"] as? NSNumber)?.uint64Value ?? 0,
                           hdr: object["hdr"] as? Bool ?? false, mastering: bytes("mastering"), light: bytes("light"))
        case "pcEnded":
            event = .pcEnded(session: (object["session"] as? NSNumber)?.uint64Value ?? 0,
                             error: object["error"] as? String,
                             other: Self.decode(PcOtherApp.self, from: object["other"]))
        case "pcError":
            event = .pcError(object["message"] as? String ?? "Unknown error")
        default:
            event = nil
        }
        return event
    }

    private static func object(_ raw: UnsafePointer<CChar>) -> [String: Any]? {
        object(String(cString: raw))
    }

    private static func object(_ json: String) -> [String: Any]? {
        guard let data = json.data(using: .utf8) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    private static func decode<T: Decodable>(_ type: T.Type, from value: Any?) -> T? {
        guard let value, JSONSerialization.isValidJSONObject(value),
              let data = try? JSONSerialization.data(withJSONObject: value) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }
}

private func trampoline(_ json: UnsafePointer<CChar>?) {
    guard let json else { return }
    PlaywakeCore.shared.ingest(String(cString: json))
}
