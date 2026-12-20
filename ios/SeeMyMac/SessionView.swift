import SwiftUI

/// Connects to one Mac and shows its screen.
struct SessionView: View {
    let connection: Connection
    @Environment(ConnectionStore.self) private var store
    @Environment(\.scenePhase) private var scenePhase
    @State private var session = RemoteSession()
    @State private var keyboardShown = false
    /// Trackpad mode (a pointer moved like a laptop's) rather than touch mode; kept for
    /// every Mac and between launches.
    @AppStorage("trackpadMode") private var trackpad = false
    @State private var askingPassword = false
    @State private var password = ""

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            RemoteScreen(session: session, keyboardShown: $keyboardShown, trackpad: trackpad)
                // Not the keyboard's area: the picture moves up above the on-screen keyboard.
                .ignoresSafeArea(.container, edges: [.horizontal, .bottom])
            status
        }
        .navigationTitle(connection.title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.visible, for: .navigationBar)
        .toolbar {
            if case .connected = session.phase {
                Menu {
                    Picker("Pointer", selection: $trackpad) {
                        Label("Touch", systemImage: "hand.point.up.left").tag(false)
                        Label("Trackpad", systemImage: "cursorarrow").tag(true)
                    }
                } label: {
                    Label("Pointer Mode", systemImage: trackpad ? "cursorarrow" : "hand.point.up.left")
                }
                Button(keyboardShown ? "Hide Keyboard" : "Keyboard",
                       systemImage: keyboardShown ? "keyboard.chevron.compact.down" : "keyboard") {
                    keyboardShown.toggle()
                }
            }
        }
        .onAppear(perform: connect)
        .onDisappear { session.disconnect() }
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
        .alert("Sign in to \(connection.title)", isPresented: $askingPassword) {
            SecureField("Password", text: $password)
            Button("Cancel", role: .cancel) {}
            Button("Connect") {
                store.save(connection, password: password)
                connect()
            }
        } message: {
            if case .disconnected(let reason?, _) = session.phase { Text(reason) }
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
        session.shareClipboard = connection.shareClipboard
        session.connect(host: connection.host, port: connection.port, username: connection.username,
                        password: Keychain.get(connection.id) ?? "", highPerformance: connection.highPerformance)
    }
}
