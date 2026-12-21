import OSLog
import SeeMyMacCore

/// SeeMyMac's log, in the unified system log. Read it with Console, or with
/// `log show --predicate 'subsystem == "io.github.kestermckinney.SeeMyMac"'`.
enum Log {
    static let subsystem = "io.github.kestermckinney.SeeMyMac"
    /// The Rust protocol code.
    static let core = Logger(subsystem: subsystem, category: "core")
    /// Drawing the Mac's screen.
    static let screen = Logger(subsystem: subsystem, category: "screen")
    /// The built-in Tailscale node.
    static let tailnet = Logger(subsystem: subsystem, category: "tailnet")

    /// Route the Rust core's log lines here; debug lines too in debug builds.
    static func start() {
        #if DEBUG
        let debug = true
        #else
        let debug = false
        #endif
        smm_init_logging({ level, target, message in
            let target = target.map { String(cString: $0) } ?? ""
            let message = message.map { String(cString: $0) } ?? ""
            // The core never logs passwords or typed characters, so lines can be public.
            switch level {
            case 1: Log.core.error("\(target, privacy: .public): \(message, privacy: .public)")
            case 2: Log.core.warning("\(target, privacy: .public): \(message, privacy: .public)")
            // Notice, not info: an iPhone only keeps notice and above, and these are what a
            // collected log needs to show (formats agreed, codec chosen, why a session ended).
            case 3: Log.core.notice("\(target, privacy: .public): \(message, privacy: .public)")
            default: Log.core.debug("\(target, privacy: .public): \(message, privacy: .public)")
            }
        }, debug)
    }
}
