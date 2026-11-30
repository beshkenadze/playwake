import SwiftUI

extension SessionController: PadHost {
    var padScope: PadNavigator.Scope? {
        if streaming { return nil }
        if account == .signingIn { return .signIn }
        switch screen {
        case .splash: return nil
        case .welcome: return .welcome
        case .home: return .section(section)
        }
    }

    var streamConnecting: Bool { streaming && !firstFrame && !menuOpen }
}

extension View {
    /// Describes the screen's items to the controller while it is on show.
    func padPage(_ scope: PadNavigator.Scope, _ page: PadNavigator.Page) -> some View {
        modifier(PadPage(scope: scope, page: page))
    }

    /// Frames the item while the controller selects it; scrolls to it inside
    /// `padScroll`. The frame is drawn inside the item's edge, which should be
    /// visible: a frame over empty space would change the item's visible size.
    /// `ring: false` leaves the frame to the item itself.
    /// `color` contrasts with the item: dark on a mint button.
    func padFocus(_ id: String, cornerRadius: CGFloat = 14, ring: Bool = true, color: Color = Theme.mint) -> some View {
        modifier(PadFocus(id: id, cornerRadius: cornerRadius, row: false, ring: ring, color: color))
    }

    /// `padFocus` for a Form row: the row lights up instead of a frame.
    func padRow(_ id: String) -> some View {
        modifier(PadFocus(id: id, cornerRadius: 0, row: true, ring: false, color: Theme.mint))
    }

    /// Keeps the selected item of the scroll view inside whole on screen.
    func padScroll(_ axis: Axis = .vertical) -> some View {
        modifier(PadScroll(axis: axis))
    }

    /// Shows all of this view, `id`, when the controller selects one of the
    /// items `ids` inside it: a row with its buttons.
    func padArea(_ id: String, for ids: [String]) -> some View {
        modifier(PadArea(id: id, ids: ids))
    }

    /// A system alert or sheet the controller answers: A runs `accept` and
    /// closes it, B closes it (nothing for a nil `cancel`).
    func padDialog(_ id: String, isPresented: Binding<Bool>, accept: (() -> Void)?,
                   cancel: (() -> Void)? = {}, guarded: Bool = false) -> some View {
        onChange(of: isPresented.wrappedValue, initial: true) { _, shown in
            guard shown else { return PadNavigator.shared.hideDialog(id) }
            PadNavigator.shared.showDialog(id, .init(
                accept: accept.map { accept in { accept(); isPresented.wrappedValue = false } },
                cancel: cancel.map { cancel in { cancel(); isPresented.wrappedValue = false } },
                guarded: guarded))
        }
        .onDisappear { PadNavigator.shared.hideDialog(id) }
    }
}

private struct PadPage: ViewModifier {
    @State private var owner = UUID()
    let scope: PadNavigator.Scope
    let page: PadNavigator.Page

    func body(content: Content) -> some View {
        content
            .onAppear { PadNavigator.shared.set(scope, page, owner: owner) }
            .onChange(of: page.signature) { PadNavigator.shared.set(scope, page, owner: owner) }
            .onDisappear { PadNavigator.shared.remove(scope, owner: owner) }
    }
}

/// The next value after `current` in `values`: `step` along and kept at the
/// ends, or round from the last to the first for a press.
func padCycle<Value: Equatable>(_ values: [Value], _ current: Value, _ step: Int, wraps: Bool = false) -> Value {
    guard !values.isEmpty else { return current }
    let index = (values.firstIndex(of: current) ?? 0) + step
    return wraps ? values[(index % values.count + values.count) % values.count]
                 : values[min(max(index, 0), values.count - 1)]
}

private struct PadFocus: ViewModifier {
    @ObservedObject private var navigator = PadNavigator.shared
    let id: String
    let cornerRadius: CGFloat
    let row: Bool
    let ring: Bool
    let color: Color

    func body(content: Content) -> some View {
        let focused = navigator.focused == id
        Group {
            if row {
                content.listRowBackground(focused ? Theme.mint.opacity(0.22) : nil)
            } else if !ring {
                content
            } else {
                // Every item has the same frame at the same place; the focus
                // only colours it, so nothing changes size when it moves.
                content.overlay {
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .strokeBorder(focused ? color : Color.clear, lineWidth: PadReveal.ring)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                        .animation(.easeOut(duration: 0.12), value: focused)
                }
            }
        }
        .id(id)
        .accessibilityAddTraits(focused ? .isSelected : [])
        .background {
            GeometryReader { geometry in
                Color.clear.preference(key: PadFrameKey.self,
                                       value: focused ? [id: PadTarget(frame: geometry.frame(in: .global), view: id)] : [:])
            }
            .accessibilityHidden(true)
        }
    }
}

private struct PadArea: ViewModifier {
    @ObservedObject private var navigator = PadNavigator.shared
    let id: String
    let ids: [String]

    func body(content: Content) -> some View {
        content
            .id(id)
            .background {
                GeometryReader { geometry in
                    let selected = navigator.focused.flatMap { ids.contains($0) ? $0 : nil }
                    Color.clear.preference(key: PadFrameKey.self, value: selected.map {
                        [$0: PadTarget(frame: geometry.frame(in: .global), view: id)]
                    } ?? [:])
                }
                .accessibilityHidden(true)
            }
    }
}

/// What to show for a selection: its frame on screen and the view to scroll to.
private struct PadTarget: Equatable {
    let frame: CGRect
    let view: String
}

/// Where the selected item is on screen, for the scroll view around it.
private struct PadFrameKey: PreferenceKey {
    static var defaultValue: [String: PadTarget] = [:]

    /// An item inside an area reports both: the area, the larger, is shown.
    static func reduce(value: inout [String: PadTarget], nextValue: () -> [String: PadTarget]) {
        value.merge(nextValue()) { $0.frame.height * $0.frame.width >= $1.frame.height * $1.frame.width ? $0 : $1 }
    }
}

/// How far a selection must scroll to be seen whole.
enum PadReveal {
    /// The selection frame's width, drawn inside the item.
    static let ring: CGFloat = 3
    /// Room kept between a revealed item and the bars.
    static let margin: CGFloat = 8

    /// The `scrollTo` anchor along one axis that puts an item spanning
    /// `item` just inside the nearer end of `visible`, the part of the scroll
    /// view between its bars; nil while it lies whole inside.
    static func anchor(item: ClosedRange<CGFloat>, visible: ClosedRange<CGFloat>) -> CGFloat? {
        let size = item.upperBound - item.lowerBound
        let room = visible.upperBound - visible.lowerBound - size
        if item.lowerBound >= visible.lowerBound + margin && item.upperBound <= visible.upperBound - margin { return nil }
        // Too little room for a margin at both ends: the middle.
        guard room > 2 * margin else { return 0.5 }
        // `scrollTo` lines the item's anchor point up with the same point of
        // the visible part: an item `a` of the way along starts at a * room.
        return item.lowerBound < visible.lowerBound + margin ? margin / room : (room - margin) / room
    }
}

/// Scrolls the selected item inside into view when the controller moves
/// it and it is not already seen whole, below the navigation bar and above
/// the tab bar: no scroll for an item on screen, else just enough.
private struct PadScroll: ViewModifier {
    @ObservedObject private var navigator = PadNavigator.shared
    let axis: Axis
    /// The scroll view's frame, which is what the bars leave: its content
    /// runs on under them.
    @State private var visible: CGRect = .zero
    /// The view shown for the selection: its item, or the area around it
    /// once that reports its frame.
    @State private var shown: String?

    func body(content: Content) -> some View {
        ScrollViewReader { proxy in
            content
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: {
                    // Turned or resized: the selection is placed again.
                    visible = $0
                    shown = nil
                }
                .onPreferenceChange(PadFrameKey.self) { frames in
                    guard let id = navigator.focused, let target = frames[id], target.view != shown else { return }
                    shown = target.view
                    reveal(target.view, target.frame, proxy)
                }
                .onChange(of: navigator.focused, initial: true) { _, id in
                    shown = nil
                    // An item the lazy grid has not laid out yet has no frame:
                    // bring it near, and its frame then places it exactly.
                    guard let id else { return }
                    DispatchQueue.main.async {
                        if navigator.focused == id, shown == nil { proxy.scrollTo(id) }
                    }
                }
        }
    }

    private func reveal(_ id: String, _ frame: CGRect, _ proxy: ScrollViewProxy) {
        let point: UnitPoint
        switch axis {
        case .vertical:
            guard let y = PadReveal.anchor(item: frame.minY...frame.maxY, visible: visible.minY...visible.maxY) else { return }
            point = UnitPoint(x: 0.5, y: y)
        case .horizontal:
            guard let x = PadReveal.anchor(item: frame.minX...frame.maxX, visible: visible.minX...visible.maxX) else { return }
            point = UnitPoint(x: x, y: 0.5)
        }
        withAnimation(.easeOut(duration: 0.15)) { proxy.scrollTo(id, anchor: point) }
    }
}

/// The physical controller in use, or nothing: a mint pad, small enough
/// for a bar with any name; Settings and VoiceOver give the name.
struct ControllerBadge: View {
    @ObservedObject private var gamepad = Gamepad.shared

    var body: some View {
        if let connected = gamepad.connected {
            Image(systemName: "gamecontroller.fill")
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Theme.mint)
                .accessibilityLabel("Controller: \(connected.name)")
                .accessibilityIdentifier("controllerBadge")
        }
    }
}
