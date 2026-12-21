import SwiftUI

@main
struct SeeMyMacApp: App {
    @State private var store = ConnectionStore()
    @State private var tailnet = TailnetNode()
    @Environment(\.scenePhase) private var scenePhase

    init() {
        Log.start()
    }

    var body: some Scene {
        WindowGroup {
            ConnectionsView()
                .environment(store)
                .environment(tailnet)
        }
        // The built-in Tailscale node runs while the app is in front.
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { tailnet.resume() } else if phase == .background { tailnet.suspend() }
        }
    }
}
