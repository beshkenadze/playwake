import Foundation

/// The settings this app kept in UserDefaults before the core kept them for
/// every client. They move to the core once: only the keys that were saved,
/// removed only after the core saved them. Launch arguments, which also read
/// as UserDefaults, are not saved settings and stay out.
enum OldSettings {
    /// The UserDefaults keys and the core's `OldSettings` fields they fill.
    static let integerKeys = [("streamHeight", "xbox_height"), ("playoutMs", "jitter_ms"),
                              ("pcStreamHeight", "pc_stream_height"), ("pcStreamFps", "pc_fps"),
                              ("pcStreamBitrate", "pc_bitrate_mbps")]
    static let keys = integerKeys.map(\.0) + ["statsMode", "showStats", "pcStreamHdrOff"]

    /// The saved `values` as the core's `OldSettings`.
    static func read(_ values: [String: Any]) -> [String: Any] {
        var old: [String: Any] = [:]
        for (key, field) in integerKeys {
            if let value = values[key] as? NSNumber { old[field] = value.intValue }
        }
        // The earlier on/off switch reads as detailed.
        if let mode = (values["statsMode"] as? String).flatMap(StatsMode.init(rawValue:)) {
            old["stats"] = mode.rawValue
        } else if let on = values["showStats"] as? NSNumber {
            old["stats"] = on.boolValue ? StatsMode.detailed.rawValue : StatsMode.off.rawValue
        }
        if let off = values["pcStreamHdrOff"] as? NSNumber { old["pc_hdr_off"] = off.boolValue }
        return old
    }

    /// The UserDefaults keys that kept the core's preference `field`.
    static func keys(of field: String) -> [String] {
        switch field {
        case "height": ["streamHeight"]
        case "jitter_ms": ["playoutMs"]
        case "stats": ["statsMode", "showStats"]
        case "pc_stream_height": ["pcStreamHeight"]
        case "pc_fps": ["pcStreamFps"]
        case "pc_bitrate": ["pcStreamBitrate"]
        case "pc_hdr": ["pcStreamHdrOff"]
        default: []
        }
    }

    /// Forgets the old copy of the core's preference `field`, once a newer
    /// value is saved there.
    static func forget(_ field: String, in defaults: UserDefaults = .standard) {
        keys(of: field).forEach(defaults.removeObject(forKey:))
    }

    /// Hands the settings saved in `domain` of `defaults` to `adopt` (the
    /// core) and forgets them once it took them; true when nothing is left.
    /// A `-stateDir` run (`state`) takes none: its state is thrown away.
    @discardableResult
    static func move(_ defaults: UserDefaults = .standard, domain: String = Bundle.main.bundleIdentifier ?? "",
                     state: StateDirectory = .current,
                     adopt: (String) -> Int32 = { pw_adopt_old_settings($0) }) -> Bool {
        guard state.migratesDocuments else { return true }
        let saved = defaults.persistentDomain(forName: domain) ?? [:]
        let old = read(saved)
        guard !old.isEmpty else { return true }
        guard let data = try? JSONSerialization.data(withJSONObject: old),
              let text = String(data: data, encoding: .utf8), adopt(text) == 0 else { return false }
        keys.forEach(defaults.removeObject(forKey:))
        return true
    }
}
