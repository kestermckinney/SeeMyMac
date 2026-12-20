import SeeMyMacCore
import SwiftUI

@main
struct SeeMyMacApp: App {
    @State private var store = ConnectionStore()

    init() {
        smm_init_logging()
    }

    var body: some Scene {
        WindowGroup {
            ConnectionsView()
                .environment(store)
        }
    }
}
