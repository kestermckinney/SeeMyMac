import SwiftUI

/// The list of saved Macs. Tap one to connect.
struct ConnectionsView: View {
    @Environment(ConnectionStore.self) private var store
    @State private var editing: Connection?

    var body: some View {
        NavigationStack {
            List {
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
            .overlay {
                if store.connections.isEmpty {
                    ContentUnavailableView("No Macs", systemImage: "desktopcomputer",
                                           description: Text("Add a Mac with Screen Sharing turned on."))
                }
            }
            .navigationTitle("SeeMyMac")
            .navigationDestination(for: Connection.self) { SessionView(connection: $0) }
            .toolbar {
                Button("Add", systemImage: "plus") { editing = Connection() }
            }
            .sheet(item: $editing) { EditConnectionView(connection: $0) }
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
