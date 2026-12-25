#if os(macOS)
import Foundation
import Testing
@testable import BellKit

/// The pinned connection against real servers on this Mac. A stand-in cannot
/// show whether the system asks our delegate at all; once it did not, and the
/// app reached no hub.
@Suite(.serialized) struct PinnedTransportTests {
    private struct Hubs: Decodable, Sendable {
        let fingerprint: Fingerprint
        let ports: [String: Int]

        /// Starts Support/tls_hubs.py, which ends when its input closes with this
        /// process.
        static func start() throws -> Self {
            let script = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
                .appendingPathComponent("Support/tls_hubs.py")
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("bellkit-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let (process, input, output) = (Process(), Pipe(), Pipe())
            process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
            process.arguments = ["python3", "-I", "-B", script.path, folder.path]
            process.standardInput = input
            process.standardOutput = output
            try process.run()
            running = (process, input)
            var line = Data()
            while line.last != UInt8(ascii: "\n") {
                let more = output.fileHandleForReading.availableData
                guard !more.isEmpty else { break }
                line.append(more)
            }
            return try JSONDecoder().decode(Self.self, from: line)
        }

        func address(_ name: String, host: String = "127.0.0.1") throws -> String {
            "https://\(host):\(try #require(ports[name]))"
        }

        func transport(_ connections: PinnedTransport.Connections) -> PinnedTransport {
            PinnedTransport(fingerprint, connections: connections)
        }
    }

    /// Only kept, so that the servers live as long as the tests. Written once.
    private nonisolated(unsafe) static var running: (Process, Pipe)?
    private static let started = Result { try Hubs.start() }

    @Test(arguments: [PinnedTransport.Connections.kept, .fresh])
    func theHubAnswers(_ connections: PinnedTransport.Connections) async throws {
        let hubs = try Self.started.get()
        let transport = hubs.transport(connections)
        for host in ["127.0.0.1", "localhost"] {
            let reply = try await transport.send(HubAPI.ping.request, to: hubs.address("hub", host: host))
            #expect(reply.status == 200)
        }
        transport.dropConnections()
        #expect(try await transport.send(HubAPI.ping.request, to: hubs.address("hub")).status == 200)
    }

    /// The names are right or the authority is, but never both. The last one does
    /// not show its authority, so nothing says that it is the pinned one.
    @Test(arguments: ["stranger", "elsewhere", "alone"], [PinnedTransport.Connections.kept, .fresh])
    func whoeverElseAnswersIsRefused(_ name: String, _ connections: PinnedTransport.Connections) async throws {
        let hubs = try Self.started.get()
        await #expect(throws: TransportFailure.wrongHub) {
            try await hubs.transport(connections).send(HubAPI.ping.request, to: hubs.address(name))
        }
    }

    @Test(arguments: [PinnedTransport.Connections.kept, .fresh])
    func noRedirectIsFollowed(_ connections: PinnedTransport.Connections) async throws {
        let hubs = try Self.started.get()
        let transport = hubs.transport(connections)
        #expect(try await transport.send(HubRequest(.get, "/moved"), to: hubs.address("hub")).status == 302)
        // The server's reply names every path that was asked for.
        let asked = try await transport.send(HubAPI.ping.request, to: hubs.address("hub"))
        #expect(try JSONDecoder().decode([String].self, from: asked.body).contains("/moved"))
        #expect(try !JSONDecoder().decode([String].self, from: asked.body).contains("/elsewhere"))
    }

    @Test func nobodyThereIsNoWrongHub() async throws {
        let hubs = try Self.started.get()
        await #expect(throws: TransportFailure.notConnected) {
            try await hubs.transport(.fresh).send(HubAPI.ping.request, to: "https://127.0.0.1:1")
        }
    }
}
#endif
