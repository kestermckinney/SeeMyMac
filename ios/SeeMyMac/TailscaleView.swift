import SafariServices
import SwiftUI

/// Signing the built-in Tailscale node in and out, its name, and a custom control server.
struct TailscaleView: View {
    @Environment(TailnetNode.self) private var node
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var signInPage: URL?
    /// The sign-in page opens by itself once per link.
    @State private var openedLink: String?
    @State private var confirmSignOut = false

    var body: some View {
        @Bindable var node = node
        NavigationStack {
            Form {
                Section {
                    LabeledContent("Status", value: status)
                    if let n = node.state.name, node.running { LabeledContent("Name", value: n) }
                    if let ip = node.state.ips?.first, node.running { LabeledContent("Address", value: ip) }
                    if let t = node.state.tailnet, node.running { LabeledContent("Tailnet", value: t) }
                    if !node.enabled {
                        Button("Sign In to Tailscale") { node.signIn() }
                    } else if node.needsLogin, let link = node.state.authURL, let url = URL(string: link) {
                        Button("Open Sign-In Page") { signInPage = url }
                    }
                } footer: {
                    Text(footer)
                }
                Section {
                    TextField("Name", text: $name)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .onSubmit { Task { await node.rename(name) } }
                    if name != node.hostname, !name.isEmpty {
                        Button(node.running ? "Rename" : "Use This Name") { Task { await node.rename(name) } }
                    }
                } header: {
                    Text("Name in the Tailnet")
                } footer: {
                    Text("Letters, digits and dashes.")
                }
                Section {
                    TextField("Tailscale (default)", text: $node.controlURL)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .disabled(node.enabled)
                } header: {
                    Text("Control Server")
                } footer: {
                    Text("Only for a self-hosted server such as Headscale. Change it while signed out.")
                }
                if let problem = node.problem {
                    Section { Text(problem).foregroundStyle(.red) }
                }
                if node.enabled {
                    Section {
                        Button("Sign Out", role: .destructive) { confirmSignOut = true }
                            .disabled(node.busy)
                    } footer: {
                        Text("Signing out removes this iPhone from the tailnet.")
                    }
                }
            }
            .navigationTitle("Tailscale")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .confirmationDialog("Sign out of Tailscale?", isPresented: $confirmSignOut, titleVisibility: .visible) {
                Button("Sign Out", role: .destructive) { Task { await node.signOut() } }
            }
            .sheet(item: $signInPage) { SafariView(url: $0).ignoresSafeArea() }
            .onAppear { name = node.hostname }
            // Open the sign-in page as soon as the node has a link for it, and close it once signed in.
            .onChange(of: node.state.authURL) { _, link in
                guard node.needsLogin, let link, link != openedLink, let url = URL(string: link) else { return }
                openedLink = link
                signInPage = url
            }
            .onChange(of: node.running) { _, running in
                if running { signInPage = nil }
            }
        }
    }

    private var status: String {
        if !node.enabled { return "Signed out" }
        switch node.state.state {
        case "Running": return "Connected"
        case "NeedsLogin": return "Waiting for sign-in"
        case "NeedsMachineAuth": return "Waiting for approval"
        case "Stopped" where node.problem != nil: return "Not running"
        default: return "Starting…"
        }
    }

    private var footer: String {
        if node.systemActive {
            return "The Tailscale app's VPN is connected, so connections use it. This iPhone's own node takes over when the VPN is off."
        }
        if node.state.state == "NeedsMachineAuth" {
            return "An admin of the tailnet must approve this device in the Tailscale admin console."
        }
        return "SeeMyMac joins your tailnet as its own device, without a VPN, to reach computers on it from anywhere. It is online while SeeMyMac is open."
    }
}

extension URL: @retroactive Identifiable {
    public var id: String { absoluteString }
}

/// The sign-in page, in Safari inside the app: SeeMyMac stays in front, so the node keeps running
/// while you sign in.
struct SafariView: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> SFSafariViewController { SFSafariViewController(url: url) }
    func updateUIViewController(_ vc: SFSafariViewController, context: Context) {}
}
