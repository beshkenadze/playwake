import SwiftUI

/// The stream: video from the moment streaming starts (the renderer attaches
/// when the view is created), a connecting screen until the first frame, an
/// optional statistics HUD and the stream menu.
struct StreamView: View {
    @ObservedObject var controller: SessionController
    @ObservedObject private var keyboardMouse = KeyboardMouse.shared
    @ObservedObject private var virtualPad = VirtualPad.shared
    private let touch = TouchInput.shared

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            LowLatencyVideoView(renderer: controller.renderer)
                .ignoresSafeArea()
            if touchActive {
                TouchSurface().ignoresSafeArea()
            }
            // Over the touch surface; fingers pass through it.
            if pointerActive {
                PointerArea().ignoresSafeArea()
            }
            if !controller.firstFrame {
                ConnectingView(title: controller.streamTitle, status: controller.status) { controller.stop() }
            } else if controller.statsMode == .detailed {
                StatsHUD(overlay: controller.overlay)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                    .padding(20)
                    .allowsHitTesting(false)
            } else if controller.statsMode == .compact {
                CompactStatsHUD(overlay: controller.overlay)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                    .padding(8)
                    .allowsHitTesting(false)
            }
            VirtualPadButtons()
            TouchPadView()
            StreamMenuButton(action: tapsTaken ? { controller.openMenu() } : nil)
            SoftKeyboardField().frame(width: 0, height: 0)
            // Shown while connecting too: View+Menu opens the route's menu and
            // pauses the pad, so the menu must be visible whenever it is open.
            if controller.menuOpen {
                LinearGradient(colors: [Color.black.opacity(0.75), Color.black.opacity(0.3), .clear],
                               startPoint: .leading, endPoint: .trailing)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
                StreamMenu(controller: controller)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                    .padding(.vertical, 24)
                    .padding(.leading, 24)
            }
        }
        .contentShape(Rectangle())
        // When the stream or Playwake's pad takes touches, a tap on the video
        // clicks or presses and the menu has its button; a tap gesture here
        // would hold back the fingers' lift.
        .gesture(TapGesture().onEnded {
            // Otherwise Cmd+K and View+Menu open the menu.
            guard controller.firstFrame,
                  KeyboardMouse.tapOpensMenu(pcStream: controller.pcStream, mouseConnected: keyboardMouse.mouseConnected,
                                             pointerLocked: keyboardMouse.pointerLocked)
            else { return }
            controller.menuOpen ? controller.closeMenu() : controller.openMenu()
        }, including: tapsTaken ? .subviews : .all)
        .background { shortcuts }
        .onAppear {
            #if DEBUG && !targetEnvironment(macCatalyst)
            // `-uiLandscape`: UI tests turn the stream sideways; the simulator
            // does not follow `XCUIDevice.orientation` here.
            if ProcessInfo.processInfo.arguments.contains("-uiLandscape") {
                let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
                scene?.requestGeometryUpdate(.iOS(interfaceOrientations: .landscapeRight))
            }
            #endif
            TouchPad.shared.load(game: controller.padGame)
            VirtualPad.shared.setActive(padActive)
            keyboardMouse.setStreamActive(padActive)
            touch.setStreamActive(padActive)
        }
        .onChange(of: padActive) { _, active in
            VirtualPad.shared.setActive(active)
            keyboardMouse.setStreamActive(active)
            touch.setStreamActive(active)
        }
        .onDisappear {
            VirtualPad.shared.setActive(false)
            keyboardMouse.setStreamActive(false)
            touch.setStreamActive(false)
        }
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .fullScreenCover(isPresented: $controller.editingPad) {
            TouchPadEditor(game: controller.padGame)
        }
    }

    /// The on-screen pad would cover the menu, which takes taps instead.
    private var padActive: Bool { controller.firstFrame && !controller.menuOpen }

    private var touchActive: Bool { padActive && controller.streamTakesTouches }

    /// Taps on the video belong to the stream or to Playwake's pad, not to the menu.
    private var tapsTaken: Bool { touchActive || virtualPad.customShown }

    /// A PC in desktop mode takes the pointer's place over the video.
    private var pointerActive: Bool {
        padActive && controller.pcStream
            && (keyboardMouse.mouseConnected && keyboardMouse.mode == .desktop || PointerArea.forced)
    }

    /// Keyboard shortcuts (Mac, iPad with a keyboard).
    private var shortcuts: some View {
        Group {
            Button("Stream menu") { controller.menuOpen ? controller.closeMenu() : controller.openMenu() }
                .keyboardShortcut("k", modifiers: .command)
            Button("Resume") { controller.closeMenu() }
                .keyboardShortcut(.escape, modifiers: [])
                .disabled(!controller.menuOpen)
            // Not while connecting: a new request would race the pending one.
            Button("Xbox Guide") { controller.perform(.guide) }
                .keyboardShortcut("g", modifiers: .command)
                .disabled(!controller.firstFrame)
            Button("Reconnect") { controller.perform(.reconnect) }
                .keyboardShortcut("r", modifiers: .command)
                .disabled(!controller.firstFrame)
            Button("End stream") { controller.perform(.end) }
                .keyboardShortcut(".", modifiers: .command)
        }
        .opacity(0)
        .accessibilityHidden(true)
    }
}

private struct ConnectingView: View {
    let title: String
    let status: String
    let cancel: () -> Void

    var body: some View {
        ZStack {
            Theme.glow
            VStack(spacing: 16) {
                ProgressView()
                    .controlSize(.large)
                    .tint(Theme.mint)
                Text(title.isEmpty ? "Connecting" : "Connecting to \(title)")
                    .font(.system(size: 22, weight: .semibold))
                    .padding(.top, 6)
                Text(status)
                    .font(.footnote)
                    .foregroundStyle(Theme.muted)
                Button("Cancel", action: cancel)
                    .buttonStyle(.playwakeSecondary)
                    .frame(width: 160)
                    .padding(.top, 6)
            }
            .padding(24)
        }
    }
}

/// Small, without blur: it sits over live video and redraws once a second.
/// The core writes the pills, so a PC and an Xbox stream show the same.
private struct StatsHUD: View {
    let overlay: StatsOverlay

    var body: some View {
        // One row where it fits, else one pill under another.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 6) { pills }
            VStack(alignment: .trailing, spacing: 6) { pills }
        }
        .font(.system(size: 12, weight: .semibold).monospacedDigit())
        .foregroundStyle(Color(hex: 0xDFE2E1))
    }

    private var pills: some View {
        ForEach(Array(overlay.pills.enumerated()), id: \.offset) { index, pill in
            HStack(spacing: 6) {
                if index == 0 {
                    StatusDot(color: overlay.live ? Theme.mint : Theme.amber)
                        .scaleEffect(0.75)
                }
                Text(pill).fixedSize()
            }
            .padding(.horizontal, 11)
            .frame(height: 28)
            .background(Color.black.opacity(0.55), in: Capsule())
        }
    }
}

/// One small, see-through line in the corner, so it does not cover the game.
/// The core writes it, so every platform shows the same.
private struct CompactStatsHUD: View {
    let overlay: StatsOverlay

    var body: some View {
        if !overlay.compact.isEmpty {
            Text(overlay.compact)
                .font(.system(size: 10, weight: .medium).monospacedDigit())
                .foregroundStyle(Color.white.opacity(0.85))
                .multilineTextAlignment(.trailing)
                // One line where it fits; a narrow screen wraps it rather than cut it off.
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(Color.black.opacity(0.35), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
    }
}

private struct StreamMenu: View {
    @ObservedObject var controller: SessionController
    @ObservedObject private var keyboardMouse = KeyboardMouse.shared
    @ObservedObject private var touch = TouchInput.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(controller.streamTitle).font(.system(size: 15, weight: .semibold))
                Spacer()
                Text("Input paused").font(.footnote).foregroundStyle(Theme.muted)
            }
            .padding(.horizontal, 6)
            .padding(.bottom, 8)
            // A phone in landscape is too short for every row: they scroll there.
            ViewThatFits(in: .vertical) {
                rows
                ScrollView { rows }
            }
        }
        .padding(16)
        .frame(width: 300)
        .frame(maxHeight: 480)
        .background(.ultraThinMaterial.opacity(0.9), in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .background(Color(hex: 0x1C1F1E).opacity(0.6), in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 26, style: .continuous).stroke(Color.white.opacity(0.1)))
    }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 4) {
            row(.resume, "Resume")
            row(.guide, "Xbox Guide")
            row(.statistics, "Statistics") {
                Text(controller.statsMode.title).foregroundStyle(Theme.muted)
            }
            row(.mouse, "Mouse") {
                Text(keyboardMouse.mode == .game ? "Game" : "Desktop").foregroundStyle(Theme.muted)
            }
            if controller.streamTakesTouches {
                row(.touch, "Touch") {
                    Text(touch.mode == .trackpad ? "Trackpad" : "Direct").foregroundStyle(Theme.muted)
                }
                row(.keyboard, "Keyboard")
            }
            if controller.menuItems.contains(.controls) {
                row(.controls, "On-screen controller")
            }
            row(.reconnect, "Reconnect")
            Spacer(minLength: 12)
            row(.end, "End stream", danger: true)
        }
    }

    private func row(_ item: SessionController.MenuItem, _ title: String, danger: Bool = false,
                     @ViewBuilder trailing: () -> some View = { EmptyView() }) -> some View {
        let selected = controller.menuItems.firstIndex(of: item) == controller.menuSelection
        return Button { controller.perform(item) } label: {
            HStack {
                Text(title)
                Spacer()
                trailing()
            }
            .font(.system(size: 16, weight: .medium))
            .foregroundStyle(selected ? Theme.onMint : (danger ? Theme.danger : Theme.text))
            .padding(.horizontal, 14)
            .frame(height: 46)
            .background(selected ? Theme.mint : .clear, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}
