import Foundation
import Observation
import SeeMyMacCore
import TailnetCore
import UIKit

/// A computer on the tailnet that answered on a remote-desktop port.
struct TailnetPeer: Identifiable, Hashable, Decodable {
    /// The name its owner gave it: "Paul's iMac".
    let name: String
    /// Its MagicDNS name: "pauls-imac.tail1234.ts.net".
    let host: String
    /// Its tailnet IPv4 address.
    let ip: String
    let os: String
    /// The remote-desktop services it answered on, once probed.
    var kinds: [Connection.Kind] = []

    var id: String { host }

    private enum CodingKeys: String, CodingKey { case name, host, ip, os }

    /// Whether `c` is this computer, saved already (by name, MagicDNS name or address).
    func matches(_ c: Connection) -> Bool {
        let saved = c.host.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "."))
        let short = host.split(separator: ".").first.map(String.init)?.lowercased()
        return c.name == name || saved == host.lowercased() || saved == short || saved == ip
    }
}

/// The iPhone's built-in Tailscale node (ios/tailnet, Go's tsnet), which joins the tailnet as its
/// own machine, without a VPN.
///
/// Once signed in it starts whenever the app comes to the front and stops when it goes to the
/// background; its keys stay in the app's own storage, so it stays signed in and listed in the
/// tailnet. While it runs, connections to its peers go through it (`smm_tailnet_set`), unless the
/// Tailscale app's VPN is connected: the system then reaches the tailnet itself.
@MainActor @Observable
final class TailnetNode {
    /// The node's state, as ios/tailnet reports it.
    struct State: Decodable, Equatable {
        var state = "Stopped" // "Stopped", "NoState", "Starting", "NeedsLogin", "NeedsMachineAuth", "Running"
        var authURL: String?
        var name: String?
        var ips: [String]?
        var tailnet: String?
    }

    /// Signed in (or signing in): the node starts with the app.
    private(set) var enabled = UserDefaults.standard.bool(forKey: "tailnet.enabled")
    /// Its name in the tailnet.
    private(set) var hostname = UserDefaults.standard.string(forKey: "tailnet.hostname") ?? TailnetNode.defaultHostname
    /// A custom control server (Headscale); empty for Tailscale's own.
    var controlURL = UserDefaults.standard.string(forKey: "tailnet.controlURL") ?? "" {
        didSet { UserDefaults.standard.set(controlURL, forKey: "tailnet.controlURL") }
    }
    private(set) var state = State()
    /// The Tailscale app's VPN is connected.
    private(set) var systemActive = false
    /// Online peers with a remote-desktop service, once probed.
    private(set) var peers: [TailnetPeer] = []
    private(set) var problem: String?
    private(set) var busy = false

    var running: Bool { state.state == "Running" }
    var needsLogin: Bool { state.state == "NeedsLogin" || state.state == "NeedsMachineAuth" }

    @ObservationIgnored private var poller: Task<Void, Never>?
    @ObservationIgnored private var lastPeers = Date.distantPast

    /// The phone's name with "-seemymac": "pauls-iphone-seemymac". Since iOS 16 apps see only
    /// "iPhone" here, so it is usually "iphone-seemymac"; it can be renamed.
    static var defaultHostname: String {
        let name = UIDevice.current.name.lowercased().map { $0.isLetter || $0.isNumber ? $0 : "-" }
        let label = String(name).split(separator: "-").joined(separator: "-")
        return (label.isEmpty ? "iphone" : label) + "-seemymac"
    }

    /// Where the node keeps its keys and login: private to the app and left out of backups, so
    /// a backup restored to another phone does not take this one's place in the tailnet.
    private static var directory: URL {
        var dir = URL.applicationSupportDirectory.appending(path: "tailnet", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true, attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? dir.setResourceValues(values)
        return dir
    }

    // MARK: lifecycle

    /// The app came to the front.
    func resume() {
        guard enabled else { return }
        start()
    }

    /// The app went to the background: iOS would suspend the node anyway.
    func suspend() {
        guard poller != nil else { return }
        poller?.cancel()
        poller = nil
        smm_tailnet_set(nil)
        Task.detached { smm_ts_stop() }
        state = State()
        peers = []
    }

    /// Start the node and sign in: a node that has never signed in reports a login link.
    func signIn() {
        enabled = true
        UserDefaults.standard.set(true, forKey: "tailnet.enabled")
        start()
    }

    /// Sign out, which also removes the node from the tailnet.
    func signOut() async {
        busy = true
        let failed = await Task.detached { smm_ts_logout() != 0 ? Self.lastError() : nil }.value
        busy = false
        if let failed {
            problem = failed
            Log.tailnet.error("Tailscale: sign-out failed: \(failed, privacy: .public)")
        }
        enabled = false
        UserDefaults.standard.set(false, forKey: "tailnet.enabled")
        suspend()
    }

    /// Change the node's name in the tailnet (also used for the next sign-in).
    func rename(_ name: String) async {
        let name = name.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        hostname = name
        UserDefaults.standard.set(name, forKey: "tailnet.hostname")
        guard running else { return }
        let failed = await Task.detached { Self.call(name) { smm_ts_rename($0) } != 0 ? Self.lastError() : nil }.value
        problem = failed
    }

    private func start() {
        guard poller == nil else { return }
        problem = nil
        let (dir, host, control) = (Self.directory.path, hostname, controlURL)
        poller = Task { [weak self] in
            let failed = await Task.detached {
                Self.call(dir) { d in Self.call(host) { h in Self.call(control) { c in smm_ts_start(d, h, c) } } } != 0 ? Self.lastError() : nil
            }.value
            guard let self, !Task.isCancelled else { return }
            if let failed {
                self.problem = failed
                Log.tailnet.error("Tailscale: could not start: \(failed, privacy: .public)")
                self.poller = nil
                return
            }
            Log.tailnet.notice("Tailscale: node started as \(host, privacy: .public)")
            var table = SmmTailnet(resolve: smm_ts_resolve, dial_tcp: smm_ts_dial_tcp, udp_relay: smm_ts_udp_relay, udp_close: smm_ts_udp_close, last_error: smm_ts_last_error, free: smm_ts_free)
            smm_tailnet_set(&table)
            await self.poll()
        }
    }

    /// Follow the node's state: every second until it runs, then every five; peers every 20.
    private func poll() async {
        while !Task.isCancelled {
            let (next, active) = await Task.detached { (Self.take(smm_ts_state()), smm_ts_system_active() == 1) }.value
            guard !Task.isCancelled else { return }
            if let data = next?.data(using: .utf8), let s = try? JSONDecoder().decode(State.self, from: data), s != state {
                if s.state != state.state { Log.tailnet.notice("Tailscale: \(s.state, privacy: .public)") }
                state = s
            }
            systemActive = active
            if running, Date().timeIntervalSince(lastPeers) > 20 {
                lastPeers = Date()
                await refreshPeers()
            }
            try? await Task.sleep(for: .seconds(running ? 5 : 1))
        }
    }

    /// List the online peers and probe each one's remote-desktop ports through the node.
    func refreshPeers() async {
        let found: [TailnetPeer] = await Task.detached {
            guard let json = Self.take(smm_ts_peers()), let data = json.data(using: .utf8) else { return [] }
            return (try? JSONDecoder().decode([TailnetPeer].self, from: data)) ?? []
        }.value
        let probed = await withTaskGroup(of: TailnetPeer.self) { group in
            for p in found {
                group.addTask {
                    var p = p
                    for kind in [Connection.Kind.highPerformance, .rdp] {
                        let port = Int32(kind.defaultPort)
                        if Self.call(p.ip, { smm_ts_probe($0, port, 4000) }) == 0 { p.kinds.append(kind) }
                    }
                    return p
                }
            }
            var all: [TailnetPeer] = []
            for await p in group where !p.kinds.isEmpty { all.append(p) }
            return all.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        }
        guard !Task.isCancelled else { return }
        peers = probed
    }

    // MARK: C helpers

    /// Call `body` with `s` as the mutable C string tailnet.h's functions take.
    nonisolated private static func call<T>(_ s: String, _ body: (UnsafeMutablePointer<CChar>) -> T) -> T {
        let p = strdup(s)!
        defer { free(p) }
        return body(p)
    }

    nonisolated private static func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { smm_ts_free(p) }
        return String(cString: p)
    }

    nonisolated private static func lastError() -> String {
        take(smm_ts_last_error()) ?? "Tailscale failed"
    }
}
