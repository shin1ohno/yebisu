// In BellKit, unlike the rest of what needs Apple's frameworks, so that `swift
// test` on a Mac can try it against real servers.
#if canImport(Security)
import Foundation
import Security
import Synchronization

/// Carries BellKit's requests over TLS and trusts one certificate authority: the
/// hub's own, whose fingerprint was in the pairing code.
///
/// Every request runs off the main thread and ends soon after its task is
/// cancelled.
public final class PinnedTransport: HubTransport {
    public enum Connections: Sendable {
        /// Connections are used again, for polls and the calls beside them.
        case kept
        /// A new connection for every request. An answer must not be written into
        /// one that died while the device slept, where nobody would notice for
        /// many seconds.
        case fresh
    }

    private let trust: PinnedTrust
    /// The session of kept connections.
    private let kept: Mutex<URLSession?>

    public init(_ fingerprint: Fingerprint, connections: Connections) {
        trust = PinnedTrust(fingerprint)
        kept = Mutex(connections == .kept ? Self.session(trust) : nil)
    }

    deinit { kept.withLock { $0?.finishTasksAndInvalidate() } }

    /// Forgets all connections, because the app was away or the network changed.
    /// Requests that run now are not harmed.
    public func dropConnections() {
        let next = Self.session(trust)
        let old = kept.withLock { session in
            // Nothing is kept: the new one is not needed either.
            guard let old = session else { return next }
            session = next
            return old
        }
        old.finishTasksAndInvalidate()
    }

    public func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        guard let http = Self.http(request, address), let url = http.url else { throw TransportFailure.notConnected }
        if let session = kept.withLock({ $0 }) { return try await send(http, url, request.maxReply, over: session) }
        let session = Self.session(trust)
        defer { session.finishTasksAndInvalidate() }
        return try await send(http, url, request.maxReply, over: session)
    }

    private func send(_ http: URLRequest, _ url: URL, _ limit: Int, over session: URLSession) async throws -> HubReply {
        let bytes: URLSession.AsyncBytes
        let response: URLResponse
        do {
            // The delegate goes with every request as well. Such a call has a
            // delegate of its own, which is asked before that of the session and
            // without this one answers with the system's rules: then every hub's
            // own authority is refused, and a redirect is followed.
            (bytes, response) = try await session.bytes(for: http, delegate: trust)
        } catch {
            // The race for an address was won elsewhere, or the caller gave up.
            try Task.checkCancellation()
            throw failure(error, at: url)
        }
        guard let response = response as? HTTPURLResponse else { throw TransportFailure.interrupted }
        guard response.expectedContentLength <= Int64(limit) else {
            bytes.task.cancel()
            throw TransportFailure.tooLarge
        }
        var body = Data()
        body.reserveCapacity(max(0, Int(clamping: response.expectedContentLength)))
        do {
            for try await byte in bytes {
                guard body.count < limit else {
                    bytes.task.cancel()
                    throw TransportFailure.tooLarge
                }
                body.append(byte)
            }
        } catch let failure as TransportFailure {
            throw failure
        } catch {
            try Task.checkCancellation()
            throw TransportFailure.interrupted
        }
        let retry = response.value(forHTTPHeaderField: "Retry-After").flatMap { Int($0) }
        return HubReply(status: response.statusCode, body: body, retryAfter: retry)
    }

    private static func http(_ request: HubRequest, _ address: String) -> URLRequest? {
        guard let url = URL(string: address + request.path), url.scheme == "https", url.host() != nil else { return nil }
        let seconds = Double(request.timeout.components.seconds)
        var http = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: max(1, seconds))
        http.httpMethod = request.method.rawValue
        if let body = request.body {
            http.httpBody = body
            http.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        if let bearer = request.bearer { http.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization") }
        return http
    }

    /// What an error before the first byte of a reply says about the request.
    /// Whatever may have been sent counts as sent.
    private func failure(_ error: any Error, at url: URL) -> TransportFailure {
        guard let error = error as? URLError else { return .interrupted }
        switch error.code {
        // Our own refusal of a certificate looks like a cancelled request, and so
        // does what iOS does to the first request after a background launch.
        case .cancelled: return trust.refuses(url) ? .wrongHub : .cancelledBySystem
        case .serverCertificateUntrusted, .serverCertificateHasBadDate, .serverCertificateHasUnknownRoot,
             .serverCertificateNotYetValid: return .wrongHub
        case .cannotFindHost, .cannotConnectToHost, .dnsLookupFailed, .notConnectedToInternet, .dataNotAllowed,
             .internationalRoamingOff, .callIsActive, .secureConnectionFailed, .badURL, .unsupportedURL,
             .appTransportSecurityRequiresSecureConnection: return .notConnected
        default: return .interrupted
        }
    }

    private static func session(_ trust: PinnedTrust) -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.waitsForConnectivity = false
        configuration.timeoutIntervalForResource = 120
        configuration.tlsMinimumSupportedProtocolVersion = .TLSv12
        // Nothing of a question may be written anywhere by the system.
        configuration.urlCache = nil
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        return URLSession(configuration: configuration, delegate: trust, delegateQueue: nil)
    }
}

/// Accepts a server only when its chain contains the pinned certificate and is
/// valid with that certificate as its only anchor, host name and dates included.
/// No other authority counts, public or installed.
///
/// App Transport Security would refuse a private authority at an address such as
/// Tailscale's 100.x even after this delegate accepts it, so `project.yml` turns
/// it off. This delegate therefore also refuses what it would have refused: no
/// redirect is followed, and `PinnedTransport` opens nothing but `https`.
final class PinnedTrust: NSObject, URLSessionTaskDelegate, Sendable {
    private let fingerprint: Fingerprint
    /// Servers whose certificate was refused last.
    private let refused = Mutex<Set<String>>([])

    init(_ fingerprint: Fingerprint) {
        self.fingerprint = fingerprint
    }

    /// Whether the server of `url` showed a wrong certificate last.
    func refuses(_ url: URL) -> Bool {
        let server = Self.server(url.host() ?? "", url.port ?? 443)
        return refused.withLock { $0.contains(server) }
    }

    func urlSession(
        _ session: URLSession, didReceive challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        judge(challenge)
    }

    /// The same question, when it comes to the delegate of one request.
    func urlSession(
        _ session: URLSession, task: URLSessionTask, didReceive challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        judge(challenge)
    }

    private func judge(_ challenge: URLAuthenticationChallenge) -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        let space = challenge.protectionSpace
        guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust, let trust = space.serverTrust else {
            return (.performDefaultHandling, nil)
        }
        let server = Self.server(space.host, space.port)
        guard Self.evaluate(trust, pinned: fingerprint) else {
            refused.withLock { _ = $0.insert(server) }
            return (.cancelAuthenticationChallenge, nil)
        }
        refused.withLock { _ = $0.remove(server) }
        return (.useCredential, URLCredential(trust: trust))
    }

    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest
    ) async -> URLRequest? {
        nil
    }

    private static func evaluate(_ trust: SecTrust, pinned: Fingerprint) -> Bool {
        let chain = (SecTrustCopyCertificateChain(trust) as? [SecCertificate]) ?? []
        guard let index = pinned.match(in: chain.map { SecCertificateCopyData($0) as Data }) else { return false }
        guard SecTrustSetAnchorCertificates(trust, [chain[index]] as CFArray) == errSecSuccess,
              SecTrustSetAnchorCertificatesOnly(trust, true) == errSecSuccess
        else { return false }
        return SecTrustEvaluateWithError(trust, nil)
    }

    /// The two places that name a server may write an IPv6 address differently.
    private static func server(_ host: String, _ port: Int) -> String {
        "\(host.trimmingCharacters(in: CharacterSet(charactersIn: "[]")).lowercased()) \(port)"
    }
}
#endif
