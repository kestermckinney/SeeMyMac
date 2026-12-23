import SeeMyMacCore
import SwiftUI

/// Shows one Mac's screen, connecting first unless its session is already open. Going
/// back leaves the session connected; it is closed from the list.
struct SessionView: View {
    let connection: Connection
    /// Kept by SessionManager, so it outlives this screen.
    let session: RemoteSession
    @Environment(ConnectionStore.self) private var store
    @Environment(SessionManager.self) private var sessions
    @Environment(\.scenePhase) private var scenePhase
    @State private var keyboardShown = false
    /// Trackpad mode (a pointer moved like a laptop's) rather than touch mode; kept for
    /// every Mac and between launches.
    @AppStorage("trackpadMode") private var trackpad = false
    /// Leave the overlay preference in the same place across launches.
    @AppStorage("showStats") private var showStats = false
    @State private var askingPassword = false
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    /// Landscape on a phone: the Mac's screen gets the whole display, with only a keyboard
    /// button over it. Going back and the options are in portrait.
    private var fullScreen: Bool { verticalSizeClass == .compact }
    @State private var password = ""

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            RemoteScreen(session: session, keyboardShown: $keyboardShown, trackpad: trackpad)
                // Not the keyboard's area: the picture moves up above the on-screen keyboard.
                // Full screen it also goes under the (hidden) bars and past the safe areas.
                .ignoresSafeArea(.container, edges: fullScreen ? .all : [.horizontal, .bottom])
            status
        }
        .overlay(alignment: .topLeading) {
            if showStats, case .connected = session.phase {
                StatsOverlay(session: session)
                    .padding(8)
                    .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .topTrailing) {
            if fullScreen, case .connected = session.phase {
                Button(keyboardShown ? "Hide Keyboard" : "Keyboard",
                       systemImage: keyboardShown ? "keyboard.chevron.compact.down.fill" : "keyboard.fill") {
                    keyboardShown.toggle()
                }
                .labelStyle(.iconOnly)
                .font(.title3)
                .foregroundStyle(.white.opacity(0.9))
                .frame(width: 44, height: 44)
                .background(.black.opacity(0.45), in: Circle())
                .padding(8)
            }
        }
        .toolbar(fullScreen ? .hidden : .automatic, for: .navigationBar)
        .statusBarHidden(fullScreen)
        .persistentSystemOverlays(fullScreen ? .hidden : .automatic)
        .navigationTitle(connection.title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.visible, for: .navigationBar)
        .toolbar {
            if case .connected = session.phase {
                // Portrait only (landscape hides the bar): settings, the pointer, the keyboard.
                Menu {
                    // A remote computer with two or more displays: show one of them. Pick in
                    // portrait, then turn the phone for it to fill the screen.
                    if session.displayTitles.count > 1 {
                        Picker("Display", selection: Binding(
                            get: { session.displayChoice },
                            set: { session.chooseDisplay($0) })) {
                            Label("All Displays", systemImage: "rectangle.split.2x1").tag(-1)
                            ForEach(Array(session.displayTitles.enumerated()), id: \.offset) { i, title in
                                Label(title, systemImage: "display").tag(i)
                            }
                        }
                        .pickerStyle(.inline)
                    }
                    if session.canUseOwnDisplay {
                        Section {
                            // For a mirrored session, e.g. after logging in at the login window.
                            Button("Use Separate Display", systemImage: "rectangle.on.rectangle") { session.useOwnDisplay() }
                        }
                    }
                    Section {
                        Toggle("Show Stats", systemImage: "gauge.with.dots.needle.33percent", isOn: $showStats)
                    }
                } label: {
                    Label("Settings", systemImage: "gearshape")
                }
                Menu {
                    Picker("Pointer", selection: $trackpad) {
                        Label("Touch", systemImage: "hand.point.up.left").tag(false)
                        Label("Trackpad", systemImage: "cursorarrow").tag(true)
                    }
                    .pickerStyle(.inline)
                } label: {
                    Label("Pointer", systemImage: trackpad ? "cursorarrow" : "hand.point.up.left")
                }
                Button(keyboardShown ? "Hide Keyboard" : "Keyboard",
                       systemImage: keyboardShown ? "keyboard.chevron.compact.down" : "keyboard") {
                    keyboardShown.toggle()
                }
            }
        }
        .onAppear { keyboardShown = false; sessions.resume(connection) }
        // Still connected; only let go of any keys held down on the Mac.
        .onDisappear { session.releaseKeys() }
        // Back from another app, perhaps with something copied there for the Mac.
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { session.sendClipboardIfChanged() }
        }
        .onChange(of: session.phase) { _, phase in
            if case .disconnected(_, true) = phase {
                password = ""
                askingPassword = true
            }
        }
        // A sheet rather than an alert, so the password field can have its eye button.
        .sheet(isPresented: $askingPassword) {
            NavigationStack {
                Form {
                    Section {
                        PasswordField("Password", text: $password)
                    } footer: {
                        if case .disconnected(let reason?, _) = session.phase { Text(reason) }
                    }
                }
                .navigationTitle("Sign in to \(connection.title)")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { askingPassword = false }
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Connect") {
                            askingPassword = false
                            store.save(connection, password: password)
                            connect()
                        }
                    }
                }
            }
            .presentationDetents([.medium])
        }
    }

    @ViewBuilder private var status: some View {
        switch session.phase {
        case .connecting(let stage):
            VStack(spacing: 12) {
                ProgressView().tint(.white)
                Text(stage).foregroundStyle(.white.opacity(0.8)).multilineTextAlignment(.center)
            }
            .padding()
        case .connected:
            EmptyView()
        case .disconnected(let reason, _):
            ContentUnavailableView {
                Label("Disconnected", systemImage: "desktopcomputer.trianglebadge.exclamationmark")
            } description: {
                Text(reason ?? "The connection was closed.")
            } actions: {
                Button("Reconnect", action: connect).buttonStyle(.borderedProminent)
            }
            .foregroundStyle(.white)
            .background(.black.opacity(0.7))
        }
    }

    private func connect() {
        keyboardShown = false
        sessions.connect(connection)
    }
}

/// Observe diagnostics in the overlay so interval updates do not invalidate RemoteScreen.
struct StatsOverlay: View {
    let session: RemoteSession

    private var stats: SmmStats { session.stats }

    private var decoder: String {
        switch stats.decoder {
        case Int32(SMM_DECODER_ZRLE): "VNC · ZRLE · CPU"
        case Int32(SMM_DECODER_H264_SOFTWARE): "H.264 · software"
        case Int32(SMM_DECODER_HEVC_SOFTWARE): "HEVC · software"
        case Int32(SMM_DECODER_H264_GPU): "H.264 · GPU"
        case Int32(SMM_DECODER_HEVC_GPU): "HEVC · GPU"
        default: "Unknown"
        }
    }

    /// High Performance streams video over UDP; lag and dropped backlogs only apply there.
    private var streamed: Bool { stats.decoder >= Int32(SMM_DECODER_H264_SOFTWARE) }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("Session stats").bold()
            Text("\(decoder) · \(Int(session.size.width))×\(Int(session.size.height))")
            if !ScreenRenderer.traceFrames {
                Text("Set SEEMYMAC_SESSION_TIMING=1 and relaunch to collect timings.")
            }
            Text(session.diagnosticsText)
            if streamed {
                let behind = stats.pictures_per_sec > 0 ? String(format: "%.0f ms", stats.behind_ms) : "Unknown"
                Text("Behind \(behind) · Backlogs dropped \(stats.dropped)")
                    .foregroundStyle(stats.dropped > 0 || stats.behind_ms > 200 ? .orange : .white)
            }
        }
        .font(.caption.monospacedDigit())
        .foregroundStyle(.white)
        .padding(8)
        .background(.black.opacity(0.75), in: RoundedRectangle(cornerRadius: 8))
        .onAppear { session.setStatsVisible(true) }
        .onDisappear { session.setStatsVisible(false) }
    }
}
