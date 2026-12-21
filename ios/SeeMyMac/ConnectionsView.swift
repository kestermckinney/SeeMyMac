import SwiftUI

/// The saved Macs, then the Macs Bonjour finds on the local network. Tap a saved Mac to
/// connect; tap a found one to save it (with its user name and password).
struct ConnectionsView: View {
    @Environment(ConnectionStore.self) private var store
    @State private var editing: Connection?
    @State private var browser = MacBrowser()
    @Environment(\.scenePhase) private var scenePhase
    @State private var showing = false

    /// Found Macs not saved yet.
    private var unsaved: [FoundMac] {
        browser.found.filter { f in !store.connections.contains { f.matches($0) } }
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
                        NavigationLink(value: c) {
                            VStack(alignment: .leading) {
                                Text(c.title).font(.headline)
                                Text(c.port == 5900 ? c.host : "\(c.host):\(c.port)")
                                    .font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                        .swipeActions(edge: .leading) {
                            Button("Edit") { editing = c }.tint(.blue)
                        }
                    }
                    .onDelete { store.delete(at: $0) }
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
            }
            .navigationTitle("SeeMyMac")
            .navigationDestination(for: Connection.self) { SessionView(connection: $0) }
            .toolbar {
                Button("Add", systemImage: "plus") { editing = Connection() }
            }
            .sheet(item: $editing) { EditConnectionView(connection: $0) }
            // Browse only while the list is on screen and the app is in front.
            .onAppear { showing = true; browser.start() }
            .onDisappear { showing = false; browser.stop() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active, showing { browser.start() } else if phase == .background { browser.stop() }
            }
        }
    }
}

struct EditConnectionView: View {
    @Environment(ConnectionStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State var connection: Connection
    @State private var password = ""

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
                    Picker("Connection", selection: $connection.highPerformance) {
                        Text("High Performance").tag(true)
                        Text("Standard (VNC)").tag(false)
                    }
                } footer: {
                    Text(connection.highPerformance
                         ? "Smooth video, decoded by this iPhone's GPU. Needs macOS 14 or later on a Mac with Apple silicon."
                         : "Works with any Mac, and with other VNC servers. Shows the Mac's own screen.")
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
                Section("macOS account") {
                    TextField("User name", text: $connection.username)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Password", text: $password)
                }
                Section {
                    Toggle("Share Clipboard", isOn: $connection.shareClipboard)
                } footer: {
                    Text("Text copied on the Mac can be pasted on this iPhone, and text copied here is sent to the Mac when you connect or return to SeeMyMac. iOS may ask you to allow pasting.")
                }
            }
            .navigationTitle(connection.host.isEmpty ? "New Mac" : connection.title)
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
