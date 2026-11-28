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

    /// Frames the item while the controller selects it; scrolls to it inside `padScroll`.
    func padFocus(_ id: String, cornerRadius: CGFloat = 14) -> some View {
        modifier(PadFocus(id: id, cornerRadius: cornerRadius, row: false))
    }

    /// `padFocus` for a Form row: the row lights up instead of a frame.
    func padRow(_ id: String) -> some View {
        modifier(PadFocus(id: id, cornerRadius: 0, row: true))
    }

    /// Keeps the selected item of the scroll view inside on screen.
    func padScroll() -> some View {
        modifier(PadScroll())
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

    func body(content: Content) -> some View {
        let focused = navigator.focused == id
        Group {
            if row {
                content.listRowBackground(focused ? Theme.mint.opacity(0.22) : nil)
            } else {
                content.overlay {
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .strokeBorder(Theme.mint, lineWidth: focused ? 3 : 0)
                        .padding(-5)
                        .allowsHitTesting(false)
                }
            }
        }
        .id(id)
        .accessibilityAddTraits(focused ? .isSelected : [])
    }
}

private struct PadScroll: ViewModifier {
    @ObservedObject private var navigator = PadNavigator.shared

    func body(content: Content) -> some View {
        ScrollViewReader { proxy in
            content.onChange(of: navigator.focused) { _, id in
                guard let id else { return }
                withAnimation(.easeOut(duration: 0.15)) { proxy.scrollTo(id) }
            }
        }
    }
}

/// The physical controller in use, or nothing: a mint pad and its name.
struct ControllerBadge: View {
    @ObservedObject private var gamepad = Gamepad.shared

    var body: some View {
        // Not a Label: a toolbar shows only a Label's icon.
        if let connected = gamepad.connected {
            HStack(spacing: 6) {
                Image(systemName: "gamecontroller.fill")
                Text(connected.name).lineLimit(1)
            }
            .font(.system(size: 13, weight: .semibold))
            .foregroundStyle(Theme.mint)
            .fixedSize()
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("controllerBadge")
        }
    }
}
