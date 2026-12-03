import SwiftUI
import UniformTypeIdentifiers

/// Consoles, Xbox Cloud and Settings: a tab bar on iPhone, a sidebar on iPad
/// and Mac.
struct HomeView: View {
    @ObservedObject var controller: SessionController
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        if sizeClass == .compact {
            TabView(selection: $controller.section) {
                NavigationStack { ConsolesView(controller: controller).controllerBadge() }
                    .tabItem { Label("Consoles", systemImage: "gamecontroller.fill") }
                    .tag(SessionController.Section.consoles)
                NavigationStack { CloudView(controller: controller).controllerBadge() }
                    .tabItem { Label("Cloud", systemImage: "cloud.fill") }
                    .tag(SessionController.Section.cloud)
                NavigationStack { PcView(controller: controller).controllerBadge() }
                    .tabItem { Label("PC", systemImage: "desktopcomputer") }
                    .tag(SessionController.Section.pcs)
                NavigationStack { SettingsView(controller: controller).controllerBadge() }
                    .tabItem { Label("Settings", systemImage: "gearshape.fill") }
                    .tag(SessionController.Section.settings)
            }
        } else {
            NavigationSplitView {
                List(selection: Binding<SessionController.Section?>(
                    get: { controller.section },
                    set: { if let section = $0 { controller.section = section } })) {
                    Label("Consoles", systemImage: "gamecontroller.fill")
                        .tag(SessionController.Section.consoles)
                    Label("Xbox Cloud", systemImage: "cloud.fill")
                        .tag(SessionController.Section.cloud)
                    Label("PC", systemImage: "desktopcomputer")
                        .tag(SessionController.Section.pcs)
                    Label("Settings", systemImage: "gearshape.fill")
                        .tag(SessionController.Section.settings)
                }
                .navigationTitle("Playwake")
                .navigationSplitViewColumnWidth(min: 220, ideal: 260)
            } detail: {
                NavigationStack {
                    Group {
                        switch controller.section {
                        case .consoles: ConsolesView(controller: controller)
                        case .cloud: CloudView(controller: controller)
                        case .pcs: PcView(controller: controller)
                        case .settings: SettingsView(controller: controller)
                        }
                    }
                    .controllerBadge()
                }
            }
        }
    }
}

private extension View {
    /// The controller mark in the bar. The bar stays the system's, which
    /// lets what scrolls under it show through.
    func controllerBadge() -> some View {
        toolbar { ToolbarItem(placement: .topBarLeading) { ControllerBadge() } }
    }
}

// MARK: - Consoles

struct ConsolesView: View {
    @ObservedObject var controller: SessionController
    @Environment(\.horizontalSizeClass) private var sizeClass

    /// One column on iPhone; side by side on iPad and Mac, as many as consoles (up to two).
    private var columns: [GridItem] {
        let count = sizeClass == .compact ? 1 : max(1, min(controller.consoles.count, 2))
        return Array(repeating: GridItem(.flexible(), spacing: 14), count: count)
    }

    var body: some View {
        if controller.account == .signedIn {
            consoles
        } else {
            XboxSignIn(controller: controller, cloud: false)
        }
    }

    private var consoles: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                if !controller.status.isEmpty {
                    Text(controller.status)
                        .font(.footnote)
                        .foregroundStyle(Theme.muted)
                }
                if controller.consoles.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("No consoles on this account yet.")
                            .font(.headline)
                        Text("Turn on remote features on the Xbox: Settings › Devices & connections › Remote features.")
                            .font(.subheadline)
                            .foregroundStyle(Theme.muted)
                    }
                    .padding(22)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.panel, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
                }
                LazyVGrid(columns: columns, spacing: 14) {
                    ForEach(controller.consoles) { console in
                        ConsoleCard(console: console) { controller.startHome(console) }
                            .accessibilityElement(children: .contain)
                            .accessibilityIdentifier("console:\(console.id)")
                            .padFocus("console:\(console.id)", cornerRadius: 22)
                    }
                }
                streamSummary.padding(.top, 12)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 8)
        }
        .padScroll()
        .background(Theme.canvas)
        .navigationTitle("Consoles")
        .padPage(.section(.consoles), page)
        .toolbar {
            Button { controller.refreshConsoles() } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
        }
    }

    /// The consoles, an offline one selectable but not started, then Edit.
    /// A press reads the console as it is then: its power may have changed.
    private var page: PadNavigator.Page {
        let controller = controller
        let consoles = controller.consoles.map { console in
            PadNavigator.Item(id: "console:\(console.id)") {
                if let now = SessionController.playable(controller.consoles, id: console.id) { controller.startHome(now) }
            }
        }
        return PadNavigator.Page(groups: [
            PadNavigator.Group(items: consoles, columns: columns.count),
            PadNavigator.Group(items: [.init(id: "editStream") { controller.section = .settings }]),
        ], refresh: { controller.refreshConsoles() })
    }

    private var streamSummary: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Stream").foregroundStyle(Theme.muted)
                Spacer()
                Button("Edit") { controller.section = .settings }
                    // A plate for the selection frame drawn on its edge.
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(Theme.card, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .padFocus("editStream", cornerRadius: 10)
            }
            .font(.system(size: 15))
            HStack(spacing: 8) {
                Chip(text: "\(controller.height)p")
                Chip(text: controller.playoutMs == 0 ? "Smoothing off" : "Smoothing \(controller.playoutMs) ms")
                Chip(text: "Stats \(controller.statsMode.title.lowercased())")
            }
        }
    }
}

private struct Chip: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 14))
            .foregroundStyle(Color(hex: 0xD6D8D8))
            .padding(.horizontal, 14)
            .frame(height: 34)
            .background(Theme.card, in: Capsule())
    }
}

private struct ConsoleCard: View {
    let console: XboxConsole
    let play: () -> Void

    private var power: ConsolePower { ConsolePower(console.power) }
    private var hero: Bool { power == .on }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                StatusDot(color: power.color)
                Text("\(power.label) · \(console.model)")
            }
            .font(.system(size: 15))
            .foregroundStyle(Theme.muted)
            Text(console.name.isEmpty ? console.model : console.name)
                .font(.system(size: hero ? 28 : 22, weight: .bold))
                .padding(.top, 8)
            Spacer(minLength: 22)
            switch power {
            case .on:
                Button(action: play) { Label("Play", systemImage: "play.fill") }
                    .buttonStyle(.playwake)
            case .standby:
                Button("Wake and play", action: play)
                    .buttonStyle(PrimaryButtonStyle(prominent: false))
                    .foregroundStyle(Theme.mint)
            case .offline:
                Text("Turn the console on to play")
                    .font(.subheadline)
                    .foregroundStyle(Theme.muted)
                    .frame(minHeight: 52)
            }
        }
        .padding(22)
        .frame(maxWidth: .infinity, minHeight: 190, alignment: .leading)
        .background {
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .fill(hero
                      ? AnyShapeStyle(LinearGradient(colors: [Color(hex: 0x16302A), Color(hex: 0x13201D), Color(hex: 0x181B1B)],
                                                     startPoint: .topLeading, endPoint: .bottomTrailing))
                      : AnyShapeStyle(Theme.panel))
                .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous)
                    .stroke(hero ? Theme.mint.opacity(0.22) : Color.white.opacity(0.06)))
        }
    }
}

/// An Xbox section without a Microsoft account: why, and the way to sign in.
/// The PCs need no account.
private struct XboxSignIn: View {
    @ObservedObject var controller: SessionController
    let cloud: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                Text(cloud ? "Xbox Cloud Gaming" : "Stream from your Xbox")
                    .font(.system(size: 26, weight: .bold))
                Text(cloud ? "Sign in to Microsoft to play cloud games."
                     : "Sign in to the Microsoft account your console uses.")
                    .font(.subheadline)
                    .foregroundStyle(Theme.muted)
                if controller.account == .restoring {
                    HStack(spacing: 10) {
                        ProgressView().tint(Theme.mint)
                        Text("Restoring your Microsoft sign-in…").foregroundStyle(Theme.muted)
                    }
                    .padding(.top, 8)
                } else {
                    if !controller.xboxError.isEmpty {
                        Text(controller.xboxError)
                            .font(.footnote)
                            .foregroundStyle(Theme.danger)
                            .accessibilityIdentifier("xboxError")
                            .padding(.top, 4)
                    }
                    Button("Sign in with Microsoft") { controller.signIn() }
                        .buttonStyle(.playwake)
                        .accessibilityIdentifier("xboxSignIn")
                        .padFocus("xboxSignIn", color: Theme.onMint)
                        .padding(.top, 8)
                }
                Text("Streams from a PC need no account.")
                    .font(.footnote)
                    .foregroundStyle(Theme.muted)
                    .padding(.top, 4)
            }
            .padding(22)
            .frame(maxWidth: 520, alignment: .leading)
            .background(Theme.panel, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .padding(.horizontal, 20)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Theme.canvas)
        .navigationTitle(cloud ? "Xbox Cloud" : "Consoles")
        .padPage(.section(cloud ? .cloud : .consoles), PadNavigator.Page(groups: [
            PadNavigator.Group(items: controller.account == .restoring ? []
                               : [.init(id: "xboxSignIn") { controller.signIn() }]),
        ]))
    }
}

// MARK: - Cloud

struct CloudView: View {
    @ObservedObject var controller: SessionController
    @State private var query = ""
    @State private var searching = false
    @State private var columns = 1

    var body: some View {
        if controller.account == .signedIn {
            catalog
        } else {
            XboxSignIn(controller: controller, cloud: true)
        }
    }

    private var catalog: some View {
        let games = searched(controller.cloud, query)
        return Group {
            if controller.cloud.isEmpty {
                VStack(spacing: 14) {
                    ProgressView().tint(Theme.mint)
                    Text("Loading the cloud catalog…").foregroundStyle(Theme.muted)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                LibraryGrid(games: games, query: query, columns: $columns) { controller.startCloud($0) }
            }
        }
        .background(Theme.canvas)
        .navigationTitle("Xbox Cloud")
        .searchable(text: $query, isPresented: $searching,
                    // Always shown: a field that hid while scrolling would change the room
                    // for the rows, and with it the grid, under the selection.
                    placement: .navigationBarDrawer(displayMode: .always), prompt: "Search \(controller.cloud.count) games")
        .padPage(.section(.cloud), libraryPage(
            groups: [PadNavigator.Group(items: games.map { game in .init(id: game.id) { controller.startCloud(game) } },
                                        columns: columns)],
            games: games, query: $query, searching: $searching, refresh: { controller.refreshConsoles() }))
    }
}

// MARK: - PC


private struct SavedPcEditor: View {
    @Environment(\.dismiss) private var dismiss
    let computer: PcComputer
    let save: (String, String) -> String?
    let forget: () -> String?
    @State private var name: String
    @State private var address: String
    @State private var error: String?
    @State private var confirmsRemoval = false

    init(computer: PcComputer, save: @escaping (String, String) -> String?, forget: @escaping () -> String?) {
        self.computer = computer
        self.save = save
        self.forget = forget
        _name = State(initialValue: computer.name)
        _address = State(initialValue: computer.address ?? "")
    }

    var body: some View {
        NavigationStack {
            Form {
                TextField("Name", text: $name)
                TextField("IP address or hostname", text: $address)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                if let error { Text(error).foregroundStyle(Theme.danger) }
                Button("Remove PC…", role: .destructive) { confirmsRemoval = true }
            }
            .navigationTitle("Edit PC")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { complete(save(name, address)) }
                        .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                  || address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .alert("Remove \(computer.name)?", isPresented: $confirmsRemoval) {
                Button("Remove PC", role: .destructive) { complete(forget()) }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("Pair with this PC again to stream from it.")
            }
        }
        #if targetEnvironment(macCatalyst)
        .frame(minWidth: 380, minHeight: 230)
        #endif
    }

    private func complete(_ message: String?) {
        if let message { error = message } else { dismiss() }
    }
}


/// The PCs with Sunshine and the apps of the paired ones, from the same core
/// as on SteamOS.
struct PcView: View {
    @ObservedObject var controller: SessionController
    @State private var query = ""
    @State private var searching = false
    @State private var columns = 1
    @State private var adding = false
    @State private var address = ""
    /// The pairing whose PIN alert was closed; the PC still waits for the PIN.
    @State private var pinClosed: SessionController.Pairing?
    /// The running game Quit asks about.
    @State private var quitting: PcGame?
    @State private var editing: PcComputer?

    private var pinShown: Binding<Bool> {
        Binding(get: { controller.pairing != nil && controller.pairing != pinClosed },
                set: { if !$0 { pinClosed = controller.pairing } })
    }

    var body: some View {
        let shelves = PcShelves(controller.pcGames, query: query)
        let hosts = controller.pcs
        Group {
            if controller.pcGames.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    computers(hosts)
                    VStack(spacing: 14) {
                        if controller.pcLoading {
                            ProgressView().tint(Theme.mint)
                            Text("Looking for PCs with Sunshine…").foregroundStyle(Theme.muted)
                        } else {
                            Text(controller.pcs.isEmpty ? "No PC with Sunshine found on the network."
                                 : "Pair a PC to see its games.")
                                .foregroundStyle(Theme.muted)
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else {
                // The PCs scroll with the games: the library fills the page between the bars,
                // as on the other tabs, so the selection scrolls into the room the bars leave.
                LibraryGrid(games: shelves.all, query: query, columns: $columns) { controller.startPc($0) } header: {
                    VStack(alignment: .leading, spacing: 0) {
                        computers(hosts)
                        if !shelves.running.isEmpty {
                            RunningShelf(games: shelves.running, resume: { controller.startPc($0) }, quit: { quitting = $0 })
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .background(Theme.canvas)
        .navigationTitle("PC")
        .searchable(text: $query, isPresented: $searching,
                    // Always shown: a field that hid while scrolling would change the room
                    // for the rows, and with it the grid, under the selection.
                    placement: .navigationBarDrawer(displayMode: .always), prompt: "Search \(controller.pcGames.count) apps")
        .padPage(.section(.pcs), libraryPage(
            groups: [
                PadNavigator.Group(items: hosts.map { computer in
                    .init(id: pcActionID(computer)) {
                        if computer.state == .unpaired { controller.pair(computer) } else { editing = computer }
                    }
                }, columns: max(hosts.count, 1)),
                PadNavigator.Group(items: shelves.running.flatMap { game -> [PadNavigator.Item] in [
                    .init(id: "resume:\(game.id)") { controller.startPc(game) },
                    .init(id: "quit:\(game.id)") { quitting = game },
                ] }, columns: 2, rowStart: true),
                PadNavigator.Group(items: shelves.all.map { game in .init(id: game.id) { controller.startPc(game) } },
                                   columns: columns),
            ],
            games: shelves.all, query: $query, searching: $searching, refresh: { controller.refreshPcs() }))
        .toolbar {
            Button { adding = true } label: { Image(systemName: "plus") }
                .help("Add a PC by its address")
            Button { controller.refreshPcs() } label: { Image(systemName: "arrow.clockwise") }
        }
        .sheet(item: $editing) { computer in
            SavedPcEditor(computer: computer,
                          save: { controller.editPc(computer, name: $0, address: $1) },
                          forget: { controller.forgetPc(computer) })
        }
        .alert("Add a PC", isPresented: $adding) {
            TextField("192.168.1.10", text: $address)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Add") { controller.addPc(address: address) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The address of a PC with Sunshine that the search does not find.")
        }
        .padDialog("addPc", isPresented: $adding, accept: { controller.addPc(address: address) })
        .alert("Enter the PIN in Sunshine", isPresented: pinShown) {
        } message: {
            if let pairing = controller.pairing {
                Text("Open Sunshine on \(pairing.name), go to PIN and enter \(pairing.pin).")
            }
        }
        // B closes it as OK does, as on SteamOS; a late PIN still pairs.
        .padDialog("pin", isPresented: pinShown, accept: nil)
        .alert(controller.pcReplace.map(Self.replaceTitle) ?? "",
               isPresented: replaceShown,
               presenting: controller.pcReplace) { replace in
            Button("Close it and start \(replace.game.name)", role: .destructive) { controller.confirmReplace(replace) }
            Button("Cancel", role: .cancel) { controller.cancelReplace() }
        } message: { replace in
            Text("Starting \(replace.game.name) closes it. Unsaved progress in it can be lost.")
        }
        .padDialog("pcReplace", isPresented: replaceShown, accept: { [controller] in
            if let replace = controller.pcReplace { controller.confirmReplace(replace) }
        }, guarded: true)
        .alert(quitting.map { "Quit \($0.name)?" } ?? "", isPresented: quitShown, presenting: quitting) { game in
            Button("Quit", role: .destructive) { controller.quitPc(game) }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("Unsaved progress in the game will be lost.")
        }
        .padDialog("pcQuit", isPresented: quitShown, accept: { [controller, quitting] in
            if let quitting { controller.quitPc(quitting) }
        }, guarded: true)
    }

    private func pcActionID(_ computer: PcComputer) -> String {
        computer.state == .unpaired ? "pair:\(computer.id)" : "edit:\(computer.id)"
    }

    /// The PCs and their available actions.
    @ViewBuilder
    private func computers(_ others: [PcComputer]) -> some View {
        if !others.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 10) {
                    ForEach(others) { computer in
                        if computer.state == .unpaired {
                            Button("Pair \(computer.name)") { controller.pair(computer) }
                                .buttonStyle(.borderedProminent)
                                .tint(Theme.mint)
                                .foregroundStyle(Theme.onMint)
                                .padFocus(pcActionID(computer), cornerRadius: 10, color: Theme.onMint)
                        } else {
                            Button { editing = computer } label: {
                                Label(computer.state == .offline ? "\(computer.name) · offline" : computer.name,
                                      systemImage: "ellipsis.circle")
                            }
                            .buttonStyle(.bordered)
                            .accessibilityHint("Edit or remove this PC")
                            .padFocus(pcActionID(computer), cornerRadius: 10, color: Theme.onMint)
                        }
                    }
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 10)
            }
            .padScroll(.horizontal)
            // The library's scroll cannot reach inside this one: it shows the row.
            .padArea("pcs", for: others.map(pcActionID))
        }
        if !controller.pcStatus.isEmpty {
            Text(controller.pcStatus)
                .font(.footnote)
                .foregroundStyle(Theme.muted)
                .padding(.horizontal, 20)
                .padding(.vertical, 6)
        }
    }

    private var quitShown: Binding<Bool> {
        Binding(get: { quitting != nil }, set: { if !$0 { quitting = nil } })
    }

    private var replaceShown: Binding<Bool> {
        Binding(get: { controller.pcReplace != nil }, set: { if !$0 { controller.cancelReplace() } })
    }

    private static func replaceTitle(_ replace: SessionController.PcReplace) -> String {
        replace.other.name.isEmpty ? "The PC is running another app" : "The PC is running \(replace.other.name)"
    }
}

/// A PC's library as it shows: the game the PC runs on a shelf of its own
/// above all the others, as the core files them; a search lists every match
/// together.
struct PcShelves {
    let running: [PcGame]
    let all: [PcGame]

    init(_ games: [PcGame], query: String) {
        running = query.isEmpty ? games.filter { $0.shelf == .running } : []
        all = query.isEmpty ? games.filter { $0.shelf == .all } : searched(games, query)
    }
}

/// The games the PC runs, each with its cover, its name and what to do with
/// it, above the heading of all the games.
private struct RunningShelf: View {
    let games: [PcGame]
    let resume: (PcGame) -> Void
    let quit: (PcGame) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Running on PC").font(.headline).foregroundStyle(Theme.muted)
            ForEach(games) { game in
                HStack(spacing: 16) {
                    CoverArt(game: game).frame(width: 80).accessibilityIdentifier("shelfCover:\(game.id)")
                    VStack(alignment: .leading, spacing: 8) {
                        Text(game.name).font(.title3.weight(.semibold)).lineLimit(2)
                        Text("● Running").font(.subheadline.weight(.medium)).foregroundStyle(Theme.mint)
                        HStack(spacing: 10) {
                            Button("Resume") { resume(game) }
                                .buttonStyle(.borderedProminent)
                                .tint(Theme.mint)
                                .foregroundStyle(Theme.onMint)
                                .padFocus("resume:\(game.id)", cornerRadius: 10, color: Theme.onMint)
                            Button("Quit") { quit(game) }
                                .buttonStyle(.bordered)
                                .tint(Theme.mint)
                                .padFocus("quit:\(game.id)", cornerRadius: 10)
                        }
                    }
                }
                .padArea("shelf:\(game.id)", for: ["resume:\(game.id)", "quit:\(game.id)"])
            }
            Text("All games").font(.headline).foregroundStyle(Theme.muted).padding(.top, 6)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 20)
        .padding(.top, 12)
    }
}

/// A library's page: View searches, B leaves the search, the triggers jump
/// letters while the whole library is on show, Y refreshes.
private func libraryPage<Item: LibraryItem>(groups: [PadNavigator.Group], games: [Item], query: Binding<String>,
                                             searching: Binding<Bool>, refresh: @escaping () -> Void) -> PadNavigator.Page {
    PadNavigator.Page(
        groups: groups,
        back: {
            query.wrappedValue = ""
            searching.wrappedValue = false
        },
        search: { searching.wrappedValue = true },
        refresh: refresh,
        letter: { id, direction in query.wrappedValue.isEmpty ? letterJump(games, from: id, direction) : nil })
}

// MARK: - Settings

struct SettingsView: View {
    @ObservedObject var controller: SessionController
    @ObservedObject private var gamepad = Gamepad.shared
    @State private var confirmSignOut = false
    @State private var selectLSFGPackage = false
    @State private var importingLSFG = false
    @State private var lsfgImportError: String?
    @AppStorage(VirtualPad.Mode.key) private var virtualPad = VirtualPad.Mode.auto
    @AppStorage(VirtualPad.Style.key) private var virtualPadStyle = VirtualPad.Style.custom
    @State private var editingPad = false

    private var version: String {
        let app = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "–"
        return "\(app) · core \(PlaywakeCore.version)"
    }

    private var interpolationModes: [FrameInterpolationMode] {
        var modes: [FrameInterpolationMode] = [.off]
        if VideoFrameInterpolation.videoToolboxSupported { modes.append(.videoToolbox) }
        if LSFGPack.isSupported && LSFGPack.isInstalled { modes += [.lsfgPerformance, .lsfgQuality] }
        return modes
    }

    private var canImportLSFG: Bool { LSFGPack.isSupported && !importingLSFG }

    private static let lsfgFlowScales: [UInt32] = [75, 100]

    private var lsfgFlowScale: Binding<UInt32> {
        controller.preference(\.lsfgFlowPercent, "lsfg_flow_percent")
    }

    private var lsfgImportErrorShown: Binding<Bool> {
        Binding(get: { lsfgImportError != nil }, set: { if !$0 { lsfgImportError = nil } })
    }

    var body: some View {
        Form {
            Section {
                Picker("Statistics", selection: $controller.statsMode) {
                    ForEach(StatsMode.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .accessibilityIdentifier("statsMode")
                .padRow("stats")
                Picker("Frame pacing", selection: Binding(get: { controller.smoothestPacing },
                                                          set: { controller.setSmoothestPacing($0) })) {
                    Text("Lowest latency").tag(false)
                    Text("Smoothest video").tag(true)
                }
                .accessibilityIdentifier("framePacing")
                .padRow("framePacing")
                Picker("Upscaling", selection: controller.preference(\.lanczosUpscale, "lanczos_upscale")) {
                    Text("Fit").tag(false)
                    Text("Lanczos").tag(true)
                }
                .accessibilityIdentifier("upscaling")
                .padRow("upscaling")
                if interpolationModes.count > 1 {
                    Picker("Frame interpolation", selection: Binding(get: { controller.prefs.interpolationMode },
                                                                       set: controller.setInterpolationMode)) {
                        ForEach(interpolationModes, id: \.self) { Text($0.title).tag($0) }
                    }
                    .accessibilityIdentifier("frameInterpolation")
                    .padRow("frameInterpolation")
                }
                if controller.prefs.interpolationMode.usesLSFG {
                    Picker("Flow Scale", selection: lsfgFlowScale) {
                        ForEach(Self.lsfgFlowScales, id: \.self) { Text("\($0)%").tag($0) }
                    }
                    .accessibilityIdentifier("lsfgFlowScale")
                    .padRow("lsfgFlowScale")
                }
                if LSFGPack.isSupported {
                    Button(LSFGPack.isInstalled ? "Replace LSFG package…" : "Import LSFG package…") {
                        selectLSFGPackage = true
                    }
                    .disabled(!canImportLSFG)
                    .padRow("lsfgPackage")
                    if importingLSFG { ProgressView("Checking LSFG package…") }
                }
            } header: {
                Text("All streams")
            } footer: {
                Text("For Xbox and PC streams. Smoothest video holds one frame back against network jitter. Lanczos enlarges video smaller than the display. Changes apply to the next stream.")
                if interpolationModes.count > 1 {
                    Text("Frame interpolation uses SDR. LSFG keeps the stream resolution. VideoToolbox uses 720p. PC streams use 30 FPS. Xbox streams use 60 FPS and require a 120 Hz display. Interpolation can increase input delay.")
                }
                if LSFGPack.isSupported && !LSFGPack.isInstalled {
                    Text("LSFG needs a package prepared from your copy of Lossless Scaling.")
                }
            }
            Section {
                LabeledContent("Controller") {
                    HStack(spacing: 6) {
                        StatusDot(color: gamepad.connected == nil ? Color(hex: 0x6B6E6E) : Theme.mint)
                        Text(gamepad.connected?.name ?? "Not connected")
                    }
                }
                LabeledContent("Stream menu", value: PlaywakeCore.chordLabel(0))
                LabeledContent("End stream", value: PlaywakeCore.chordLabel(1))
                LabeledContent("Statistics", value: PlaywakeCore.chordLabel(2))
                if VirtualPad.supported {
                    Picker("On-screen controller", selection: $virtualPad) {
                        Text("Auto").tag(VirtualPad.Mode.auto)
                        Text("Always").tag(VirtualPad.Mode.always)
                        Text("Never").tag(VirtualPad.Mode.never)
                    }
                    .padRow("virtualPad")
                    if virtualPad != .never {
                        Picker("Style", selection: $virtualPadStyle) {
                            Text("Playwake").tag(VirtualPad.Style.custom)
                            Text("System").tag(VirtualPad.Style.system)
                        }
                        .padRow("virtualPadStyle")
                        if virtualPadStyle == .custom {
                            Button("Edit on-screen controller") { editingPad = true }
                                .padRow("editPad")
                        }
                    }
                }
            } header: {
                Text("Controls")
            } footer: {
                if VirtualPad.supported {
                    Text("For Xbox and PC streams. Auto shows the on-screen controller when no controller is connected. Playwake's has every Xbox control and can be rearranged; the system one has fewer.")
                } else {
                    Text("For Xbox and PC streams.")
                }
            }
            keyboardShortcuts
            Section {
                LabeledContent("Resolution") {
                    Picker("Resolution", selection: $controller.height) {
                        ForEach(Self.choices.xboxHeights, id: \.self) { Text("\($0)p").tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                }
                .padRow("resolution")
                Stepper(onIncrement: { controller.stepXboxBitrate(1) }, onDecrement: { controller.stepXboxBitrate(-1) }) {
                    LabeledContent("Bitrate", value: "\(controller.prefs.bitrateMbps) Mbps")
                }
                .accessibilityIdentifier("xboxBitrate")
                .padRow("xboxBitrate")
                Picker("Smoothing", selection: Binding(get: { controller.playoutMs },
                                                       set: { controller.setPlayoutMs($0) })) {
                    ForEach(Self.choices.jitterMs, id: \.value) { Text($0.label).tag($0.value) }
                }
                .padRow("smoothing")
                Toggle("Sync audio to video", isOn: Binding(get: { controller.audioVideoSync },
                                                          set: { controller.setAudioVideoSync($0) }))
                    .accessibilityIdentifier("audioVideoSync")
                    .padRow("audioVideoSync")
                #if targetEnvironment(macCatalyst)
                Toggle("Sync to display refresh (V-Sync)", isOn: Binding(get: { controller.vsyncOn },
                                                                       set: { controller.setVsync($0) }))
                    .padRow("vsync")
                #endif
                LabeledContent("Microsoft account",
                               value: SessionController.accountSummary(controller.account,
                                                                       consoles: controller.consoles.count))
                switch controller.account {
                case .signedIn:
                    Button("Sign out of Microsoft", role: .destructive) { confirmSignOut = true }
                        .padRow("signOut")
                case .signedOut:
                    Button("Sign in") { controller.signIn() }
                        .accessibilityIdentifier("settingsSignIn")
                        .padRow("settingsSignIn")
                case .restoring, .signingIn:
                    EmptyView()
                }
            } header: {
                Text("Xbox")
            } footer: {
                Text("Remote Play and Cloud at 60 fps; the Xbox takes only these sizes and picks the final one itself. The bitrate caps Remote Play; Cloud picks its own. Smoothing absorbs Wi-Fi jitter: 10 ms costs almost nothing, higher values add delay. A new value applies the next time Playwake starts. Sync audio to video makes the sound wait for the picture; off, it plays as soon as it arrives.")
            }
            Section {
                Picker("Resolution", selection: controller.preference(\.pcStreamHeight, "pc_stream_height")) {
                    ForEach([0] + Self.choices.pcHeights, id: \.self) { Text($0 == 0 ? "Auto" : "\($0)p").tag($0) }
                }
                .accessibilityIdentifier("pcResolution")
                .padRow("pcResolution")
                LabeledContent("Frame rate") {
                    Picker("Frame rate", selection: controller.preference(\.pcFps, "pc_fps")) {
                        ForEach(Self.choices.pcFps, id: \.self) { Text($0 == 0 ? "Auto" : "\($0)").tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                    .accessibilityIdentifier("pcFrameRate")
                }
                .padRow("pcFrameRate")
                Stepper(onIncrement: { controller.stepPcBitrate(1) }, onDecrement: { controller.stepPcBitrate(-1) }) {
                    LabeledContent("Bitrate", value: controller.prefs.pcBitrateMbps == 0
                                   ? "Auto" : "\(controller.prefs.pcBitrateMbps) Mbps")
                }
                .accessibilityIdentifier("pcBitrate")
                .padRow("pcBitrate")
                LabeledContent("HDR") {
                    Picker("HDR", selection: controller.preference(\.pcHdr, "pc_hdr")) {
                        Text("Auto").tag(true)
                        Text("Off").tag(false)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                    .accessibilityIdentifier("pcHdr")
                }
                .padRow("pcHdr")
                LabeledContent("Paired PCs", value: "\(controller.pcs.filter { $0.state == .paired }.count)")
            } header: {
                Text("PC")
            } footer: {
                let options = PcStream.options(controller.prefs, screen: PcStream.screen,
                                               interpolation: controller.prefs.interpolationBackend)
                let panel = PcStream.panel(options)
                Text("Sunshine and Vibeshine; the PC sets its display to the stream. Auto fits the available screen area; Auto bitrate follows the size and rate, as Moonlight does. HDR where this screen shows it and the PC encodes it. Now \(String(panel.width))×\(String(panel.height)) at \(String(panel.fps)) fps, \(String(panel.bitrate_kbps / 1000)) Mbps, \(panel.hevc ? "HEVC" : "H.264")\(panel.hdr ? " HDR" : "") from a PC that encodes HEVC and HDR, as Vibeshine does; a PC with H.264 only gets H.264 in SDR, at most 4096 wide. Add or pair a PC on the PC tab.")
                    .accessibilityIdentifier("pcStreamMode")
            }
            Section {
                LabeledContent("Version", value: version)
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.canvas)
        .padScroll()
        .navigationTitle("Settings")
        .fileImporter(isPresented: $selectLSFGPackage, allowedContentTypes: [.init(exportedAs: "app.bshk.playwake.lsfg-package")],
                      onCompletion: importLSFGPackage)
        .padDialog("lsfgPackagePicker", isPresented: $selectLSFGPackage, accept: nil)
        .alert("LSFG package could not be imported", isPresented: lsfgImportErrorShown) {
            Button("OK", role: .cancel) {}
        } message: { Text(lsfgImportError ?? "") }
        .padDialog("lsfgPackageError", isPresented: lsfgImportErrorShown, accept: {})
        .padPage(.section(.settings), page)
        .fullScreenCover(isPresented: $editingPad) { TouchPadEditor(game: nil) }
        // The editor is for touches; the controller leaves it alone.
        .padDialog("padEditor", isPresented: $editingPad, accept: nil, cancel: nil)
        .confirmationDialog("Sign out of Microsoft?", isPresented: $confirmSignOut, titleVisibility: .visible) {
            Button("Sign out", role: .destructive) { controller.signOut() }
        }
        .padDialog("signOut", isPresented: $confirmSignOut, accept: { controller.signOut() }, guarded: true)
    }

    private func importLSFGPackage(_ result: Result<URL, Error>) {
        importingLSFG = true
        Task {
            defer { importingLSFG = false }
            do {
                let url = try result.get()
                try await Task.detached(priority: .userInitiated) { try LSFGPack.install(from: url) }.value
                if !controller.prefs.interpolationMode.usesLSFG { controller.setInterpolationMode(.lsfgPerformance) }
            } catch {
                lsfgImportError = error.localizedDescription
            }
        }
    }

    private var keyboardShortcuts: some View {
        Section {
            ForEach(Self.choices.streamShortcutActions, id: \.value) { action in
                let selected = controller.prefs.shortcut(action.value)
                let choices = Self.choices.streamShortcutChoices
                let label = choices.joined().first { $0.chord == selected }?.label ?? "Off"
                Menu {
                    Button("Off") { controller.setStreamShortcut(action.value, nil) }
                    ForEach(choices.indices, id: \.self) { group in
                        Menu(group == 0 ? "Command" : "Shift + Command") {
                            ForEach(choices[group], id: \.chord) { choice in
                                Button(choice.label) { controller.setStreamShortcut(action.value, choice.chord) }
                            }
                        }
                    }
                } label: {
                    LabeledContent(action.label, value: label)
                }
                .accessibilityValue(label)
            }
        } header: {
            Text("Keyboard shortcuts")
        } footer: {
            #if targetEnvironment(macCatalyst)
            Text("Command-Q also ends the active stream. Assigning a shortcut already in use switches the two actions.")
            #else
            Text("Assigning a shortcut already in use switches the two actions.")
            #endif
        }
    }

    private static let choices = PlaywakeCore.choices

    /// The rows in order: a picker moves its value with Left and Right and
    /// on to the next one with A, a switch flips with A.
    private var page: PadNavigator.Page {
        let controller = controller
        var rows: [PadNavigator.Item] = [.init(id: "stats", activate: { controller.statsMode = controller.statsMode.next },
                                               adjust: { controller.statsMode = padCycle(StatsMode.allCases, controller.statsMode, $0) }),
                                         .init(id: "framePacing") { controller.setSmoothestPacing(!controller.smoothestPacing) },
                                         .init(id: "upscaling",
                                               activate: { controller.setPreference("lanczos_upscale", !controller.prefs.lanczosUpscale) },
                                               adjust: { controller.setPreference("lanczos_upscale", $0 > 0) })]
        let modes = interpolationModes
        if modes.count > 1 {
            rows.append(.init(id: "frameInterpolation",
                              activate: { controller.setInterpolationMode(padCycle(modes, controller.prefs.interpolationMode, 1, wraps: true)) },
                              adjust: { controller.setInterpolationMode(padCycle(modes, controller.prefs.interpolationMode, $0)) }))
        }
        if controller.prefs.interpolationMode.usesLSFG {
            let scale = lsfgFlowScale
            let choices = Self.lsfgFlowScales
            rows.append(.init(id: "lsfgFlowScale",
                              activate: { scale.wrappedValue = padCycle(choices, scale.wrappedValue, 1, wraps: true) },
                              adjust: { scale.wrappedValue = padCycle(choices, scale.wrappedValue, $0) }))
        }
        if canImportLSFG {
            rows.append(.init(id: "lsfgPackage") { selectLSFGPackage = true })
        }
        if VirtualPad.supported {
            let modes: [VirtualPad.Mode] = [.auto, .always, .never]
            let styles: [VirtualPad.Style] = [.custom, .system]
            rows.append(.init(id: "virtualPad", activate: { virtualPad = padCycle(modes, virtualPad, 1, wraps: true) },
                              adjust: { virtualPad = padCycle(modes, virtualPad, $0) }))
            if virtualPad != .never {
                rows.append(.init(id: "virtualPadStyle", activate: { virtualPadStyle = padCycle(styles, virtualPadStyle, 1, wraps: true) },
                                  adjust: { virtualPadStyle = padCycle(styles, virtualPadStyle, $0) }))
                if virtualPadStyle == .custom {
                    rows.append(.init(id: "editPad") { editingPad = true })
                }
            }
        }
        let heights = Self.choices.xboxHeights, smoothing = Self.choices.jitterMs.map(\.value)
        rows.append(.init(id: "resolution", activate: { controller.height = padCycle(heights, controller.height, 1, wraps: true) },
                          adjust: { controller.height = padCycle(heights, controller.height, $0) }))
        rows.append(.init(id: "xboxBitrate", activate: { controller.stepXboxBitrate(1, wraps: true) },
                          adjust: { controller.stepXboxBitrate($0) }))
        rows.append(.init(id: "smoothing",
                          activate: { controller.setPlayoutMs(padCycle(smoothing, controller.playoutMs, 1, wraps: true)) },
                          adjust: { controller.setPlayoutMs(padCycle(smoothing, controller.playoutMs, $0)) }))
        rows.append(.init(id: "audioVideoSync") { controller.setAudioVideoSync(!controller.audioVideoSync) })
        #if targetEnvironment(macCatalyst)
        rows.append(.init(id: "vsync") { controller.setVsync(!controller.vsyncOn) })
        #endif
        switch controller.account {
        case .signedIn: rows.append(.init(id: "signOut") { confirmSignOut = true })
        case .signedOut: rows.append(.init(id: "settingsSignIn") { controller.signIn() })
        case .restoring, .signingIn: break
        }
        let pcHeights = [0] + Self.choices.pcHeights, pcRates = Self.choices.pcFps
        let pcHeight = controller.preference(\.pcStreamHeight, "pc_stream_height")
        let pcFps = controller.preference(\.pcFps, "pc_fps"), pcHdr = controller.preference(\.pcHdr, "pc_hdr")
        rows.append(.init(id: "pcResolution", activate: { pcHeight.wrappedValue = padCycle(pcHeights, pcHeight.wrappedValue, 1, wraps: true) },
                          adjust: { pcHeight.wrappedValue = padCycle(pcHeights, pcHeight.wrappedValue, $0) }))
        rows.append(.init(id: "pcFrameRate", activate: { pcFps.wrappedValue = padCycle(pcRates, pcFps.wrappedValue, 1, wraps: true) },
                          adjust: { pcFps.wrappedValue = padCycle(pcRates, pcFps.wrappedValue, $0) }))
        rows.append(.init(id: "pcBitrate", activate: { controller.stepPcBitrate(1, wraps: true) },
                          adjust: { controller.stepPcBitrate($0) }))
        rows.append(.init(id: "pcHdr") { pcHdr.wrappedValue.toggle() })
        return PadNavigator.Page(groups: [PadNavigator.Group(items: rows)])
    }
}
