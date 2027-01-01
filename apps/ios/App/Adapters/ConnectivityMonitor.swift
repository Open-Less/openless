import Dispatch
import Network

/// One observer for the lifetime of the application, independent of the visible settings page.
@MainActor
final class ConnectivityMonitor {
  private let monitor = NWPathMonitor()
  private var connected: Bool?

  func start(onRestored: @escaping @MainActor () -> Void) {
    monitor.pathUpdateHandler = { [weak self] path in
      let online = path.status == .satisfied
      Task { @MainActor [weak self] in
        guard let self else { return }
        let previous = self.connected
        self.connected = online
        if online && previous == false { onRestored() }
      }
    }
    monitor.start(queue: .main)
  }

  func stop() {
    monitor.cancel()
  }
}
