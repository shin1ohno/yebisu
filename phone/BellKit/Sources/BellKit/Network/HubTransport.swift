import Foundation

/// One HTTPS request to the hub, without its address.
public struct HubRequest: Hashable, Sendable {
    public enum Method: String, Sendable { case get = "GET", post = "POST", put = "PUT", delete = "DELETE" }

    public let method: Method
    /// Percent-encoded, with its query.
    public let path: String
    public let body: Data?
    /// The bearer token of a session.
    public var bearer: String?
    /// How long the connection may stay silent.
    public var timeout: Duration
    /// The transport stops reading a longer reply and throws `.tooLarge`.
    public let maxReply: Int

    public init(
        _ method: Method, _ path: String, body: Data? = nil, bearer: String? = nil,
        timeout: Duration = .seconds(10), maxReply: Int = BoundedJSON.body
    ) {
        self.method = method
        self.path = path
        self.body = body
        self.bearer = bearer
        self.timeout = timeout
        self.maxReply = maxReply
    }
}

public struct HubReply: Hashable, Sendable {
    public let status: Int
    public let body: Data
    /// The `Retry-After` header in seconds, when there is one.
    public let retryAfter: Int?

    public init(status: Int, body: Data, retryAfter: Int? = nil) {
        self.status = status
        self.body = body
        self.retryAfter = retryAfter
    }
}

/// Why no reply came.
public enum TransportFailure: Error, Hashable, Sendable {
    /// No connection was made, so nothing was sent.
    case notConnected
    /// Something may have been sent; no complete reply came.
    case interrupted
    /// The computer at this address is not the paired hub: its certificate is
    /// not signed by the pinned authority.
    case wrongHub
    /// iOS cancelled the request by itself (`NSURLErrorCancelled`), which happens
    /// to the first one after an app was woken in the background.
    case cancelledBySystem
    case tooLarge
}

/// Sends one request to one address (`https://HOST:PORT`) over TLS, accepting
/// only the pinned certificate authority and following no redirect. It must stop
/// soon after its task is cancelled. The apps implement it with `URLSession`.
public protocol HubTransport: Sendable {
    func send(_ request: HubRequest, to address: String) async throws -> HubReply
}

extension HubTransport {
    /// Repeats a request at once when iOS cancelled it without being asked, but
    /// not after its timeout: the device may have slept for an hour, and nobody
    /// expects then that keys are typed or an answer is given.
    func sendAgainWhenCancelled(_ request: HubRequest, to address: String, pace: Pace = .system) async throws -> HubReply {
        let end = pace.elapsed() + request.timeout
        for _ in 0..<2 {
            do {
                return try await send(request, to: address)
            } catch TransportFailure.cancelledBySystem where pace.elapsed() < end {
                try Task.checkCancellation()
            }
        }
        return try await send(request, to: address)
    }
}

/// A reply other than 200, or one that is not what the call promises.
public struct HubRefusal: Error, Hashable, Sendable {
    public let status: Int
    /// The hub's word for it, such as `needs_presence`; empty when it gave none.
    public let word: String
    public let retryAfter: Int?

    init(_ reply: HubReply) {
        struct Refused: Decodable { let error: String }
        status = reply.status
        let said = (try? BoundedJSON.decode(Refused.self, from: reply.body))?.error ?? ""
        let plain = said.utf8.count <= 32 && said.utf8.allSatisfy { $0 == UInt8(ascii: "_") || (0x61...0x7A).contains($0) }
        word = plain ? said : ""
        retryAfter = reply.retryAfter.map { max(0, min($0, 3_600)) }
    }

    /// The hub has had this very request before.
    var isRepeated: Bool { status == 409 && word == "repeated" }
    /// The session is over, or the device is not paired any more.
    public var isUnauthorized: Bool { status == 401 }
    /// The hub is busy or slow; the same request may be sent again.
    public var isTemporary: Bool { status == 408 || status == 429 || (500...599).contains(status) }
}
