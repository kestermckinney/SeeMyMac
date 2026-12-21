import SwiftUI

@main
struct SeeMyMacApp: App {
    @State private var store = ConnectionStore()

    init() {
        Log.start()
    }

    var body: some Scene {
        WindowGroup {
            ConnectionsView()
                .environment(store)
        }
    }
}
