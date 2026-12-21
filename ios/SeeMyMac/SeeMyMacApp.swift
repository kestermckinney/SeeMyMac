import SwiftUI

@main
struct SeeMyMacApp: App {
    @State private var store = ConnectionStore()
    @State private var tailnet = TailnetNode()
    @State private var sessions = SessionManager()
    @Environment(\.scenePhase) private var scenePhase

    init() {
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
                tailnet.resume()
            } else if phase == .background {
                let node = tailnet
                sessions.enterBackground { node.suspend() }
            }
        }
    }
}
