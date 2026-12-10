import OpenLessAdapters
import OpenLessAppUI
import OpenLessApplication
import SwiftUI

@main struct OpenLessApp: App {
    @State private var session = AppSession(repository: LocalAppRepository())

    var body: some Scene {
        WindowGroup { OpenLessRoot(session: session) }
    }
}
