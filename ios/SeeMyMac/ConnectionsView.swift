import SwiftUI

/// The saved Macs, then the Macs Bonjour finds on the local network, then the computers on the
/// tailnet (with the built-in Tailscale node signed in). Tap a saved Mac to connect; tap a found
/// one to save it (with its user name and password). A saved Mac with a session open shows
/// its state and a Disconnect button: sessions stay open, in the background too, until then.
struct ConnectionsView: View {
    @Environment(ConnectionStore.self) private var store
    @Environment(SessionManager.self) private var sessions
    @Environment(TailnetNode.self) private var tailnet
    @State private var showingTailscale = false
    @State private var editing: Connection?
    /// A saved computer to delete once confirmed (from its long-press menu).
    @State private var deleting: Connection?
    @State private var browser = MacBrowser()
    @Environment(\.scenePhase) private var scenePhase
    @State private var showing = false

    /// Found Macs not saved yet.
    private var unsaved: [FoundMac] {
        browser.found.filter { f in !store.connections.contains { f.matches($0) } }
    }

    /// Tailnet computers not saved yet.
    private var unsavedPeers: [TailnetPeer] {
        tailnet.peers.filter { p in !store.connections.contains { p.matches($0) } }
    }

    var body: some View {
        NavigationStack {
            List {
                Section(store.connections.isEmpty ? "" : "Saved") {
                    if store.connections.isEmpty {
                        Text("No saved Macs yet. Pick one found on this network, or add one with +.")
                            .foregroundStyle(.secondary)
                    }
                    ForEach(store.connections) { c in
                        let open = sessions.existing(c.id)
                        NavigationLink(value: c) {
                            HStack {
                                VStack(alignment: .leading) {
                                    Text(c.title).font(.headline)
                                    Text((c.port == c.kind.defaultPort ? c.host : "\(c.host):\(c.port)") + (c.kind == .rdp ? " · RDP" : ""))
                                        .font(.subheadline).foregroundStyle(.secondary)
                                    if let open { SessionBadge(phase: open.phase) }
                                }
                                if open != nil {
                                    Spacer()
                                    Button("Disconnect", systemImage: "xmark.circle.fill", role: .destructive) {
                                        sessions.close(c.id)
                                    }
                                    .labelStyle(.iconOnly)
                                    .font(.title2)
                                    .foregroundStyle(.secondary)
                                    // Its own tap, not the row's.
                                    .buttonStyle(.borderless)
                                }
                            }
                        }
                        .swipeActions(edge: .leading) {
                            Button("Edit") { editing = c }.tint(.blue)
                            if open != nil {
                                Button("Disconnect") { sessions.close(c.id) }.tint(.orange)
                            }
                        }
                        .contextMenu {
                            if open != nil {
                                Button("Disconnect", systemImage: "xmark.circle", role: .destructive) { sessions.close(c.id) }
                            }
                            Button("Edit", systemImage: "pencil") { editing = c }
                            Button("Delete", systemImage: "trash", role: .destructive) { deleting = c }
                        }
                    }
                    .onDelete { offsets in
                        for i in offsets { sessions.close(store.connections[i].id) }
                        store.delete(at: offsets)
                    }
                }
                Section {
                    ForEach(unsaved) { f in
                        Button {
                            editing = Connection(name: f.name, host: f.host ?? "", port: f.port)
                        } label: {
                            HStack {
                                Image(systemName: "desktopcomputer").foregroundStyle(.secondary)
                                VStack(alignment: .leading) {
                                    Text(f.name).foregroundStyle(.primary)
                                    Text([f.host, f.ip].compactMap { $0 }.joined(separator: " · "))
                                        .font(.subheadline).foregroundStyle(.secondary)
                                }
                                Spacer()
                                Image(systemName: "plus.circle").foregroundStyle(.tint)
                            }
                            .contentShape(Rectangle())
                        }
                        // Normal text colours, not the whole row tinted.
                        .buttonStyle(.plain)
                        // Not until its host name is known.
                        .disabled(f.host == nil)
                        .opacity(f.host == nil ? 0.5 : 1)
                    }
                    if unsaved.isEmpty, browser.problem == nil {
                        HStack(spacing: 8) {
                            ProgressView()
                            Text(browser.found.isEmpty ? "Looking for Macs…" : "Every Mac found here is saved.")
                                .foregroundStyle(.secondary)
                        }
                    }
                } header: {
                    Text("On This Network")
                } footer: {
                    Text(browser.problem ?? "Macs with Screen Sharing turned on in System Settings → General → Sharing.")
                }
                if tailnet.running {
                    Section {
                        ForEach(unsavedPeers) { p in
                            Button {
                                var c = Connection(name: p.name, host: p.host, port: p.kinds[0].defaultPort)
                                c.kind = p.kinds[0]
                                editing = c
                            } label: {
                                HStack {
                                    Image(systemName: p.os == "macOS" ? "desktopcomputer" : "pc").foregroundStyle(.secondary)
                                    VStack(alignment: .leading) {
                                        Text(p.name).foregroundStyle(.primary)
                                        Text(([p.host, p.ip] + (p.kinds == [.rdp] ? ["RDP"] : [])).joined(separator: " · "))
                                            .font(.subheadline).foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Image(systemName: "plus.circle").foregroundStyle(.tint)
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                        if unsavedPeers.isEmpty {
                            Text(tailnet.peers.isEmpty ? "Looking for computers…" : "Every computer found on the tailnet is saved.")
                                .foregroundStyle(.secondary)
                        }
                    } header: {
                        Text("On Your Tailnet")
                    } footer: {
                        Text("Computers with Screen Sharing or Remote Desktop turned on.")
                    }
                }
            }
            .navigationTitle("SeeMyMac")
            .navigationDestination(for: Connection.self) { SessionView(connection: $0, session: sessions.session(for: $0)) }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Tailscale", systemImage: tailnet.running ? "network.badge.shield.half.filled" : "network") { showingTailscale = true }
                }
                ToolbarItem(placement: .primaryAction) {
                    Button("Add", systemImage: "plus") { editing = Connection() }
                }
            }
            .sheet(item: $editing) { EditConnectionView(connection: $0) }
            .confirmationDialog("Delete \(deleting?.title ?? "")?", isPresented: Binding(
                get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
                Button("Delete", role: .destructive) {
                    if let c = deleting {
                        sessions.close(c.id)
                        store.delete(c.id)
                    }
                    deleting = nil
                }
            } message: {
                Text("Its saved password is deleted too.")
            }
            .sheet(isPresented: $showingTailscale) { TailscaleView() }
            // Browse only while the list is on screen and the app is in front.
            .onAppear {
                LaunchTiming.listDidAppear(active: scenePhase == .active)
                showing = true
                browser.start()
            }
            .onDisappear { showing = false; browser.stop() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active, showing {
                    LaunchTiming.listBecameActive()
                    browser.start()
                } else if phase == .background {
                    browser.stop()
                }
            }
        }
    }
}

/// An open session's state, under its computer in the list.
struct SessionBadge: View {
    let phase: RemoteSession.Phase

    var body: some View {
        let (text, color): (String, Color) = switch phase {
        case .connecting: ("Connecting…", .orange)
        case .connected: ("Connected", .green)
        case .disconnected: ("Disconnected", .gray)
        }
        Label {
            Text(text)
        } icon: {
            Circle().fill(color).frame(width: 8, height: 8)
        }
        .font(.caption)
        .foregroundStyle(.secondary)
    }
}

struct EditConnectionView: View {
    @Environment(ConnectionStore.self) private var store
    @Environment(SessionManager.self) private var sessions
    @Environment(\.dismiss) private var dismiss
    @State var connection: Connection
    @State private var password = ""
    @State private var confirmingDelete = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $connection.name)
                    TextField("Host name or address", text: $connection.host)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                    TextField("Port", value: $connection.port, format: .number.grouping(.never))
                        .keyboardType(.numberPad)
                }
                Section {
                    Picker("Connection", selection: $connection.kind) {
                        Text("High Performance").tag(Connection.Kind.highPerformance)
                        Text("Standard (VNC)").tag(Connection.Kind.screenSharing)
                        Text("Remote Desktop (RDP)").tag(Connection.Kind.rdp)
                    }
                    .onChange(of: connection.kind) { old, new in
                        // Follow the protocol's usual port unless one was typed in.
                        if connection.port == old.defaultPort { connection.port = new.defaultPort }
                    }
                } footer: {
                    switch connection.kind {
                    case .highPerformance: Text("Smooth video, decoded by this iPhone's GPU. Needs macOS 14 or later on a Mac with Apple silicon.")
                    case .screenSharing: Text("Works with any Mac, and with other VNC servers. Shows the Mac's own screen.")
                    case .rdp: Text("Windows, or a Linux RDP server. You get a desktop of its own sized for this iPhone, and its sound plays here.")
                    }
                }
                if connection.highPerformance {
                    Section {
                        Toggle("Mirror Display", isOn: $connection.mirrorDisplay)
                    } footer: {
                        Text(connection.mirrorDisplay
                             ? "Shows the Mac's own screen. The Mac's screen stays on and its sound plays on both."
                             : "The Mac gives this iPhone a display of its own, sized for the phone. While you're connected, the Mac's screens go dark and its sound plays only here. Turn on Mirror Display to log in at a Mac's login window.")
                    }
                }
                Section(connection.kind == .rdp ? "Account" : "macOS account") {
                    TextField(connection.kind == .rdp ? "User name (or DOMAIN\\user)" : "User name", text: $connection.username)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    PasswordField("Password", text: $password)
                }
                Section {
                    Toggle("Share Clipboard", isOn: $connection.shareClipboard)
                } footer: {
                    Text("Text copied on the remote computer can be pasted on this iPhone, and text copied here is sent to it when you connect or return to SeeMyMac. iOS may ask you to allow pasting.")
                }
                // Saved computers only: a new one is simply not saved.
                if store.isSaved(connection.id) {
                    Section {
                        Button("Delete Connection", role: .destructive) { confirmingDelete = true }
                            .frame(maxWidth: .infinity)
                    }
                }
            }
            .confirmationDialog("Delete \(connection.title)?", isPresented: $confirmingDelete, titleVisibility: .visible) {
                Button("Delete", role: .destructive) {
                    sessions.close(connection.id)
                    store.delete(connection.id)
                    dismiss()
                }
            } message: {
                Text("Its saved password is deleted too.")
            }
            .navigationTitle(connection.host.isEmpty ? "New Connection" : connection.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        connection.host = connection.host.trimmingCharacters(in: .whitespaces)
                        store.save(connection, password: password)
                        dismiss()
                    }
                    .disabled(connection.host.trimmingCharacters(in: .whitespaces).isEmpty
                              || !(1...65535).contains(connection.port))
                }
            }
            .onAppear { password = Keychain.get(connection.id) ?? "" }
        }
    }
}
