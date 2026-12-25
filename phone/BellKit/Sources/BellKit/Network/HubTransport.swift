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
