import UIKit

/// A line protocol on 127.0.0.1: one JSON command in, one JSON answer out. The host and the UI test share the
/// Simulator's loopback, so a scenario can act on the app without touching it.
final class ControlServer {
    static let shared = ControlServer()
    private weak var controller: ProbeController?
    private var started = false

    func start(_ controller: ProbeController) {
        self.controller = controller
        guard !started else { return }
        started = true
        let port = UInt16(ProcessInfo.processInfo.environment["PROBE_PORT"] ?? "") ?? 47001
        Thread.detachNewThread { [weak self] in
            LineServer(port: port) { line in self?.answer(line) ?? "{}" }.run()
        }
    }

    private func answer(_ line: String) -> String {
        guard let command = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] else {
            return "{\"error\": \"not JSON\"}"
        }
        return DispatchQueue.main.sync {
            MainActor.assumeIsolated {
                let reply = self.controller?.perform(command) ?? ["error": "no controller"]
                guard let data = try? JSONSerialization.data(withJSONObject: reply) else {
                    return "{\"error\": \"answer\"}"
                }
                return String(decoding: data, as: UTF8.self)
            }
        }
    }
}
