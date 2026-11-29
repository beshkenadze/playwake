import Foundation
import GameController

/// Polls the first connected controller and maps it to the Xbox wire masks
/// used by the desktop evdev worker.
final class Gamepad: ObservableObject {
    struct Snapshot {
        var buttons: UInt16 = 0
        var axes: [Int16] = [0, 0, 0, 0]
        var lt: UInt16 = 0
        var rt: UInt16 = 0
    }

    /// The wire bits from the core's button table (`input::Button`), by the
    /// core's labels: the top face button is Y, the left one X.
    enum Button {
        static let south = bit("A")
        static let east = bit("B")
        static let north = bit("Y")
        static let west = bit("X")
        static let view = bit("View")
        static let menu = bit("Menu")
        static let guide = bit("Guide")
        static let leftShoulder = bit("LB")
        static let rightShoulder = bit("RB")
        static let leftThumb = bit("LS")
        static let rightThumb = bit("RS")
        static let dpadUp = bit("Up")
        static let dpadDown = bit("Down")
        static let dpadLeft = bit("Left")
        static let dpadRight = bit("Right")

        private static func bit(_ label: String) -> UInt16 { pw_button_bit(label) }
    }

    /// The system on-screen pad (`GCVirtualController`) is `touch`; a
    /// physical pad keeps priority over it.
    enum Kind {
        case physical, touch

        init(_ controller: GCController) {
            self = controller.productCategory == "Touch Controller" ? .touch : .physical
        }
    }

    /// Whether a newly connected pad replaces the current one: the last
    /// physical pad wins, the on-screen pad only fills an empty slot.
    static func prefers(current: Kind?, new: Kind) -> Bool {
        current == nil || new == .physical || current == .touch
    }

    /// The pad to fall back to when the current one goes away.
    static func fallback<T>(_ candidates: [T], kind: (T) -> Kind) -> T? {
        candidates.first { kind($0) == .physical } ?? candidates.first
    }

    /// A physical pad in use, as the screens show it. Another pad of the
    /// same model is another value, so the menus forget what was held.
    struct Connected: Equatable {
        let name: String
        let id: ObjectIdentifier
    }

    static let shared = Gamepad()

    /// The physical pad in use; the on-screen pad is not shown. Changes on
    /// the main queue, where pads connect.
    @Published private(set) var connected: Connected?

    private let lock = NSLock()
    private let kind: (GCController) -> Kind
    private var current: GCController?
    private var changeHandler: (() -> Void)?
    private var overlay: UInt16 = 0
    /// Controller events arrive here instead of the main queue, which UI
    /// work can hold up.
    private let handlerQueue = DispatchQueue(label: "io.playwake.gamepad", qos: .userInteractive)

    /// Called on every controller input change, so input can be sent at once.
    var onChange: (() -> Void)? {
        get { lock.lock(); defer { lock.unlock() }; return changeHandler }
        set { lock.lock(); changeHandler = newValue; lock.unlock() }
    }
    /// Buttons pressed on screen outside the controller (the on-screen
    /// View and Menu), merged into every snapshot.
    var overlayButtons: UInt16 {
        get { lock.lock(); defer { lock.unlock() }; return overlay }
        set {
            lock.lock()
            let changed = overlay != newValue
            overlay = newValue
            lock.unlock()
            if changed { self.changed() }
        }
    }

    /// Input outside the controller changed (the on-screen pad in the core):
    /// the stream sends at once instead of at its next tick.
    func changed() {
        handlerQueue.async { [weak self] in self?.onChange?() }
    }
    private var observing = false
    private var discoveryTimer: DispatchSourceTimer?

    /// `kind` is replaceable for tests, which cannot make a touch controller.
    init(kind: @escaping (GCController) -> Kind = Kind.init) {
        self.kind = kind
    }

    func start() {
        lock.lock()
        let already = observing
        observing = true
        lock.unlock()
        guard !already else { return }

        NotificationCenter.default.addObserver(forName: .GCControllerDidConnect, object: nil, queue: .main) { [weak self] note in
            self?.adopt(note.object as? GCController)
        }
        NotificationCenter.default.addObserver(forName: .GCControllerDidDisconnect, object: nil, queue: .main) { [weak self] note in
            guard let controller = note.object as? GCController else { return }
            self?.disconnected(controller, remaining: GCController.controllers())
        }
        GCController.startWirelessControllerDiscovery(completionHandler: nil)
        publish()
        let available = GCController.controllers()
        // Often 0: pads already paired connect a moment later.
        LabLog.write("gamepad scan: \(available.count) controller(s) so far")
        adopt(best(available))
        // The HID manager comes up asynchronously, and on macOS a pad already
        // connected is only exposed once the app is focused, so keep looking
        // until one shows up instead of guessing a timeout.
        guard discoveryTimer == nil else { return }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 1, repeating: 1.0)
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            self.lock.lock()
            let adopted = self.current != nil
            self.lock.unlock()
            guard !adopted else {
                self.discoveryTimer?.cancel()
                self.discoveryTimer = nil
                return
            }
            let found = GCController.controllers()
            if !found.isEmpty {
                LabLog.write("gamepad retry: \(found.count) controller(s)")
                self.adopt(self.best(found))
            }
        }
        timer.resume()
        discoveryTimer = timer
    }

    /// macOS only delivers controller input to the focused app by default; a
    /// stream keeps it in the background too. The menus never take it there:
    /// A pressed in another game must not start a stream.
    static func monitorBackground(_ on: Bool) {
        #if os(macOS) || targetEnvironment(macCatalyst)
        GCController.shouldMonitorBackgroundEvents = on
        #endif
    }

    /// Only full gamepads count: `snapshot()` reads the extended profile.
    private func best(_ controllers: [GCController]) -> GCController? {
        Self.fallback(controllers.filter { $0.extendedGamepad != nil }, kind: kind)
    }

    func adopt(_ controller: GCController?) {
        guard let controller, controller.extendedGamepad != nil else { return }
        lock.lock()
        let replace = Self.prefers(current: current.map(kind), new: kind(controller))
        if replace { current = controller }
        lock.unlock()
        if replace { configure(controller) }
        publish()
    }

    /// Falls back to another pad, physical first, when the current one goes.
    /// The swap is one step, so a snapshot never sees no pad in between.
    func disconnected(_ controller: GCController, remaining: [GCController]) {
        lock.lock()
        let wasCurrent = current === controller
        if wasCurrent { current = best(remaining.filter { $0 !== controller }) }
        let next = current
        lock.unlock()
        if wasCurrent, let next { configure(next) }
        publish()
    }

    #if DEBUG
    /// `-fakeController <name>`: UI tests show a connected pad without one.
    private static let fakeName: String? = {
        let arguments = ProcessInfo.processInfo.arguments
        return arguments.firstIndex(of: "-fakeController").flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil }
    }()
    #endif

    private func publish() {
        #if DEBUG
        if let name = Self.fakeName, self === Gamepad.shared {
            connected = Connected(name: name, id: ObjectIdentifier(self))
            return
        }
        #endif
        lock.lock()
        let controller = current
        lock.unlock()
        let shown = controller.flatMap {
            kind($0) == .physical ? Connected(name: $0.vendorName ?? "Controller", id: ObjectIdentifier($0)) : nil
        }
        if connected != shown { connected = shown }
    }

    private func configure(_ controller: GCController) {
        controller.playerIndex = .index1
        controller.handlerQueue = handlerQueue
        controller.extendedGamepad?.valueChangedHandler = { [weak self] _, _ in self?.onChange?() }
        LabLog.write("gamepad connected: \(controller.vendorName ?? "unknown")")
    }

    func snapshot() -> Snapshot {
        lock.lock()
        let controller = current
        let overlay = overlay
        lock.unlock()
        var snap = Snapshot(buttons: overlay)
        guard let pad = controller?.extendedGamepad else { return snap }

        if pad.buttonA.isPressed { snap.buttons |= Button.south }
        if pad.buttonB.isPressed { snap.buttons |= Button.east }
        if pad.buttonY.isPressed { snap.buttons |= Button.north }
        if pad.buttonX.isPressed { snap.buttons |= Button.west }
        if pad.leftShoulder.isPressed { snap.buttons |= Button.leftShoulder }
        if pad.rightShoulder.isPressed { snap.buttons |= Button.rightShoulder }
        if pad.buttonMenu.isPressed { snap.buttons |= Button.menu }
        if pad.buttonOptions?.isPressed == true { snap.buttons |= Button.view }
        if pad.buttonHome?.isPressed == true { snap.buttons |= Button.guide }
        if pad.leftThumbstickButton?.isPressed == true { snap.buttons |= Button.leftThumb }
        if pad.rightThumbstickButton?.isPressed == true { snap.buttons |= Button.rightThumb }
        if pad.dpad.up.isPressed { snap.buttons |= Button.dpadUp }
        if pad.dpad.down.isPressed { snap.buttons |= Button.dpadDown }
        if pad.dpad.left.isPressed { snap.buttons |= Button.dpadLeft }
        if pad.dpad.right.isPressed { snap.buttons |= Button.dpadRight }

        func axis(_ value: Float) -> Int16 {
            Int16(clamping: Int((max(-1, min(1, value)) * 32_767).rounded()))
        }
        // evdev reports Y down; the wire packet negates it, so feed the
        // negative of the controller's up-positive axis.
        snap.axes = [axis(pad.leftThumbstick.xAxis.value), axis(-pad.leftThumbstick.yAxis.value),
                     axis(pad.rightThumbstick.xAxis.value), axis(-pad.rightThumbstick.yAxis.value)]
        snap.lt = UInt16(clamping: Int((pad.leftTrigger.value * 65_535).rounded()))
        snap.rt = UInt16(clamping: Int((pad.rightTrigger.value * 65_535).rounded()))
        return snap
    }
}
