import Foundation
import Network
import Observation
import dnssd

/// A Mac on the local network with Screen Sharing turned on.
struct FoundMac: Identifiable, Hashable {
    /// The Bonjour service name, which is the Mac's name: "Paul's MacBook Pro".
    let name: String
    /// Its Bonjour host name without the trailing dot ("Pauls-MacBook-Pro.local"), once looked up.
    var host: String?
    var port = 5900
    /// Its IPv4 address, once looked up.
    var ip: String?

    var id: String { name }

    /// Whether `c` is this Mac, saved already (by name, host name or address).
    func matches(_ c: Connection) -> Bool {
        let saved = c.host.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "."))
        return c.name == name || saved == host?.lowercased() || (ip != nil && saved == ip)
    }
}

/// Finds Macs that advertise Screen Sharing (`_rfb._tcp`) over Bonjour, while browsing.
///
/// The desktop app sends its own multicast queries (mdns-sd); iOS allows that only with a
/// multicast entitlement Apple grants on request. The system's Bonjour (NWBrowser, then
/// dns_sd to look up the host) needs just the Local Network permission and the service
/// type listed under NSBonjourServices in Info.plist.
@MainActor @Observable
final class MacBrowser {
    /// Found Macs, by name.
    private(set) var found: [FoundMac] = []
    /// Why browsing isn't working, for the list's footer.
    private(set) var problem: String?
    private(set) var browsing = false

    @ObservationIgnored private var browser: NWBrowser?
    @ObservationIgnored private var lookups: [String: [ServiceLookup]] = [:]

    func start() {
        guard browser == nil else { return }
        let b = NWBrowser(for: .bonjour(type: "_rfb._tcp", domain: nil), using: .tcp)
        b.browseResultsChangedHandler = { [weak self] results, _ in
            MainActor.assumeIsolated { self?.update(results) }
        }
        b.stateUpdateHandler = { [weak self] state in
            MainActor.assumeIsolated { self?.changed(state) }
        }
        browser = b
        browsing = true
        b.start(queue: .main)
    }

    func stop() {
        browser?.cancel()
        browser = nil
        browsing = false
        lookups.removeAll()
    }

    private func changed(_ state: NWBrowser.State) {
        switch state {
        case .ready:
            problem = nil
        case .waiting(let error), .failed(let error):
            Log.screen.error("Bonjour browsing: \(error.localizedDescription, privacy: .public)")
            if case .dns(let code) = error, code == DNSServiceErrorType(kDNSServiceErr_PolicyDenied) {
                problem = "Allow SeeMyMac to find devices on your local network in Settings → Privacy & Security → Local Network."
            } else {
                problem = "Can't search the local network: \(error.localizedDescription)"
            }
        default:
            break
        }
    }

    private func update(_ results: Set<NWBrowser.Result>) {
        // One Mac can be listed once per network interface; keep one entry per name.
        var services: [String: (type: String, domain: String)] = [:]
        for r in results {
            if case let .service(name, type, domain, _) = r.endpoint { services[name] = (type, domain) }
        }
        found.removeAll { services[$0.name] == nil }
        lookups = lookups.filter { services[$0.key] != nil }
        for (name, s) in services where !found.contains(where: { $0.name == name }) {
            found.append(FoundMac(name: name))
            lookUp(name: name, type: s.type, domain: s.domain)
        }
        found.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    /// Find the Mac's host name and port, then its IPv4 address.
    private func lookUp(name: String, type: String, domain: String) {
        let resolve = ServiceLookup.resolve(name: name, type: type, domain: domain) { [weak self] host, port in
            guard let self else { return }
            let host = host.hasSuffix(".") ? String(host.dropLast()) : host
            self.edit(name) { $0.host = host; $0.port = port }
            let address = ServiceLookup.address(of: host) { [weak self] ip in self?.edit(name) { $0.ip = ip } }
            if let address { self.lookups[name, default: []].append(address) }
        }
        if let resolve { lookups[name, default: []].append(resolve) }
    }

    private func edit(_ name: String, _ change: (inout FoundMac) -> Void) {
        if let i = found.firstIndex(where: { $0.name == name }) { change(&found[i]) }
    }
}

/// One dns_sd query, answered on the main queue; it stops when this is released.
final class ServiceLookup {
    private var ref: DNSServiceRef?
    private let answer: (UnsafePointer<CChar>, UInt16, UnsafePointer<sockaddr>?) -> Void

    private init(answer: @escaping (UnsafePointer<CChar>, UInt16, UnsafePointer<sockaddr>?) -> Void) {
        self.answer = answer
    }

    deinit {
        if let ref { DNSServiceRefDeallocate(ref) }
    }

    /// A service's host name and port.
    @MainActor
    static func resolve(name: String, type: String, domain: String,
                        _ done: @escaping @MainActor (String, Int) -> Void) -> ServiceLookup? {
        let lookup = ServiceLookup { host, port, _ in
            MainActor.assumeIsolated { done(String(cString: host), Int(UInt16(bigEndian: port))) }
        }
        let ctx = Unmanaged.passUnretained(lookup).toOpaque()
        let err = DNSServiceResolve(&lookup.ref, 0, 0, name, type, domain, { _, _, _, error, _, host, port, _, _, ctx in
            guard error == kDNSServiceErr_NoError, let host, let ctx else { return }
            Unmanaged<ServiceLookup>.fromOpaque(ctx).takeUnretainedValue().answer(host, port, nil)
        }, ctx)
        return lookup.started(err)
    }

    /// A host's first IPv4 address.
    @MainActor
    static func address(of host: String, _ done: @escaping @MainActor (String) -> Void) -> ServiceLookup? {
        var answered = false
        let lookup = ServiceLookup { _, _, addr in
            guard !answered, let addr, addr.pointee.sa_family == sa_family_t(AF_INET) else { return }
            answered = true
            var text = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            var sin = addr.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { $0.pointee }
            guard inet_ntop(AF_INET, &sin.sin_addr, &text, socklen_t(text.count)) != nil else { return }
            let ip = String(decoding: text.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
            MainActor.assumeIsolated { done(ip) }
        }
        let ctx = Unmanaged.passUnretained(lookup).toOpaque()
        let err = DNSServiceGetAddrInfo(&lookup.ref, 0, 0, DNSServiceProtocol(kDNSServiceProtocol_IPv4), host,
                                        { _, _, _, error, host, addr, _, ctx in
            guard error == kDNSServiceErr_NoError, let host, let ctx else { return }
            Unmanaged<ServiceLookup>.fromOpaque(ctx).takeUnretainedValue().answer(host, 0, addr)
        }, ctx)
        return lookup.started(err)
    }

    private func started(_ err: DNSServiceErrorType) -> ServiceLookup? {
        guard err == kDNSServiceErr_NoError, let ref else {
            Log.screen.error("dns_sd lookup failed to start: \(err)")
            ref = nil
            return nil
        }
        DNSServiceSetDispatchQueue(ref, .main)
        return self
    }
}
