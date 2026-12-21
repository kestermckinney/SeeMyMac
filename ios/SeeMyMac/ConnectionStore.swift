import Foundation
import Observation
import Security

/// A saved computer. The password is kept in the Keychain, never here.
struct Connection: Codable, Identifiable, Hashable {
    enum Kind: String, Codable, CaseIterable {
        /// Apple High Performance (macOS 14+ on Apple silicon).
        case highPerformance
        /// Standard VNC: macOS Screen Sharing, or any VNC server.
        case screenSharing
        /// Windows Remote Desktop, or a Linux RDP server.
        case rdp

        var defaultPort: Int { self == .rdp ? 3389 : 5900 }
    }

    var id = UUID()
    var name = ""
    var host = ""
    var port = 5900
    var username = ""
    /// Keep this iPhone's clipboard text and the Mac's in step.
    var shareClipboard = true
    var kind = Kind.highPerformance
    /// High Performance only: show the Mac's own screen. Off, the session gets a display of
    /// its own sized for this iPhone, and the Mac blanks its screens and mutes its speakers.
    var mirrorDisplay = false

    var title: String { name.isEmpty ? host : name }
    var highPerformance: Bool { kind == .highPerformance }
}

extension Connection {
    private enum LegacyKeys: String, CodingKey { case highPerformance }

    // Connections saved before a field existed load with its default.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let savedID = try c.decodeIfPresent(UUID.self, forKey: .id) ?? UUID()
        let d = Connection(id: savedID)
        id = savedID
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? d.name
        host = try c.decodeIfPresent(String.self, forKey: .host) ?? d.host
        port = try c.decodeIfPresent(Int.self, forKey: .port) ?? d.port
        username = try c.decodeIfPresent(String.self, forKey: .username) ?? d.username
        shareClipboard = try c.decodeIfPresent(Bool.self, forKey: .shareClipboard) ?? d.shareClipboard
        if let k = try c.decodeIfPresent(Kind.self, forKey: .kind) {
            kind = k
        } else {
            // Saved before RDP: a High Performance switch, or (older still) plain VNC.
            let legacy = try decoder.container(keyedBy: LegacyKeys.self)
            kind = try legacy.decodeIfPresent(Bool.self, forKey: .highPerformance) == true ? .highPerformance : .screenSharing
        }
        mirrorDisplay = try c.decodeIfPresent(Bool.self, forKey: .mirrorDisplay) ?? d.mirrorDisplay
    }
}

/// The saved connections, kept in UserDefaults.
@MainActor @Observable
final class ConnectionStore {
    private static let key = "connections"
    private(set) var connections: [Connection] = []

    init() {
        let data = LaunchTiming.measure("store_read_duration") {
            UserDefaults.standard.data(forKey: Self.key)
        }
        if let data, let saved = LaunchTiming.measure("store_decode_duration", {
            try? JSONDecoder().decode([Connection].self, from: data)
        }) {
            connections = saved
        }
    }

    func save(_ c: Connection, password: String?) {
        if let i = connections.firstIndex(where: { $0.id == c.id }) {
            connections[i] = c
        } else {
            connections.append(c)
        }
        if let password { Keychain.set(password, for: c.id) }
        persist()
    }

    func delete(at offsets: IndexSet) {
        for i in offsets { Keychain.delete(connections[i].id) }
        connections.remove(atOffsets: offsets)
        persist()
    }

    /// Forget a saved connection and its password.
    func delete(_ id: UUID) {
        guard let i = connections.firstIndex(where: { $0.id == id }) else { return }
        delete(at: IndexSet(integer: i))
    }

    func isSaved(_ id: UUID) -> Bool {
        connections.contains { $0.id == id }
    }

    private func persist() {
        if let data = try? JSONEncoder().encode(connections) {
            UserDefaults.standard.set(data, forKey: Self.key)
        }
    }
}

/// Passwords as generic Keychain items, one per connection.
enum Keychain {
    private static let service = "SeeMyMac"

    private static func query(_ id: UUID) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: id.uuidString]
    }

    static func get(_ id: UUID) -> String? {
        var q = query(id)
        q[kSecReturnData as String] = true
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func set(_ password: String, for id: UUID) {
        delete(id)
        var q = query(id)
        q[kSecValueData as String] = Data(password.utf8)
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(q as CFDictionary, nil)
    }

    static func delete(_ id: UUID) {
        SecItemDelete(query(id) as CFDictionary)
    }
}
