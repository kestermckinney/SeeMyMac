import OSLog
import SwiftUI

@main
struct SeeMyMacApp: App {
    @State private var store: ConnectionStore
    @State private var tailnet: TailnetNode
    @State private var sessions: SessionManager
    @Environment(\.scenePhase) private var scenePhase

    init() {
        let entry = ContinuousClock.now
        LaunchTiming.begin(at: entry)
        let initialStore = ConnectionStore()
        LaunchTiming.mark("store_ready")
        _store = State(initialValue: initialStore)
        _tailnet = State(initialValue: TailnetNode())
        _sessions = State(initialValue: SessionManager())
        Log.start()
    }

    var body: some Scene {
        WindowGroup {
            ConnectionsView()
                .environment(store)
                .environment(tailnet)
                .environment(sessions)
        }
        // Open sessions keep running in the background. The built-in Tailscale node runs
        // while the app is in front, and in the background while a session is live (it may
        // be carrying it).
        .onChange(of: scenePhase) { _, phase in
            if phase == .active {
                sessions.enterForeground()
                LaunchTiming.measure("tailnet_resume_duration") { tailnet.resume() }
            } else if phase == .background {
                let node = tailnet
                sessions.enterBackground { node.suspend() }
            }
        }
    }
}

@MainActor
enum LaunchTiming {
    private static let logger = Logger(subsystem: Log.subsystem, category: "launch")
    private static let enabled = ProcessInfo.processInfo.environment["SEEMYMAC_LAUNCH_TIMING"] == "1"
    private static var start: ContinuousClock.Instant?
    private static var listAppeared = false

    static func begin(at entry: ContinuousClock.Instant) {
        guard enabled else { return }
        start = entry
        emit("entry", elapsed: .zero)
    }

    static func mark(_ event: String) {
        guard let start else { return }
        emit(event, elapsed: start.duration(to: .now))
    }

    static func listDidAppear(active: Bool) {
        guard start != nil else { return }
        if !listAppeared {
            listAppeared = true
            // SwiftUI calls onAppear before the first displayed frame.
            mark("first_list_appearance_proxy")
        }
        if active { listBecameActive() }
    }

    static func listBecameActive() {
        guard start != nil, listAppeared else { return }
        mark("interactive_list_active_proxy")
        start = nil
    }

    static func measure<T>(_ event: String, _ work: () -> T) -> T {
        guard enabled else { return work() }
        let begin = ContinuousClock.now
        let result = work()
        emit(event, elapsed: begin.duration(to: .now))
        return result
    }

    private static func emit(_ event: String, elapsed: Duration) {
        let parts = elapsed.components
        let milliseconds = Double(parts.seconds) * 1_000 + Double(parts.attoseconds) / 1e15
        logger.notice("launch_timing \(event, privacy: .public) \(milliseconds, format: .fixed(precision: 3), privacy: .public) ms")
    }
}
