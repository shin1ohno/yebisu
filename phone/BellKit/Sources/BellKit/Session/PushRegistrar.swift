import Foundation

/// What Apple gave this device to be reached by, and whether the hub has it.
public struct PushRegistration: Codable, Hashable, Sendable {
    public var tokens: PushTokens
    /// This device's clock when the hub took exactly these tokens; `nil` when it
    /// has not yet.
    public var registeredMs: UInt64?

    public init(tokens: PushTokens, registeredMs: UInt64? = nil) {
        self.tokens = tokens
        self.registeredMs = registeredMs
    }
}

/// What Apple just told this app about its tokens.
public enum PushNews: Hashable, Sendable {
    /// For notices.
    case alert(Data)
    /// Lets the hub start the Live Activity while the app is closed.
    case activityStart(Data)
    /// Lets the hub update the activity that runs; `nil` when none runs. Say so also
    /// when the app starts and finds none.
    case activity(Data?)
}

/// Brings this device's push tokens to the hub.
///
/// They come one by one, at any time after launch, also before the device is
/// paired, while each registration replaces all of the last one. So all tokens
/// are always sent together, and each is on disk as soon as it has come: iOS may
/// not say it again, and the hub may be out of reach until the process ends.
public actor PushRegistrar {
    /// Between the attempts of one registration. The next launch, the next token
    /// and the next time the app opens try again.
    static let pauses: [Duration] = [.seconds(2), .seconds(6)]

    public private(set) var registration: PushRegistration
    /// Why the last attempt failed, for the page that shows it.
    public private(set) var problem: (any Error)?

    private let pace: Pace
    private var client: HubClient?
    private var store: HubStore?
    private var kept: TokenStore?
    private var running: Task<Void, Never>?
    /// Whether this process knows which activity runs, if any.
    private var knowsActivity = false

    public init(environment: PushTokens.Environment, pace: Pace = .system) {
        registration = PushRegistration(tokens: PushTokens(environment: environment))
        self.pace = pace
    }

    /// Where the tokens stay between two runs of the app. Call it before anything
    /// else; only the first call counts.
    public func keep(in store: TokenStore) {
        guard kept == nil else { return }
        kept = store
        if let known = store.tokens() { fill(from: known) }
        // iOS may have been faster than whoever calls this.
        if registration.tokens != PushTokens(environment: registration.tokens.environment) { save() }
    }

    /// The hub to register with; `nil` after unpairing. Tokens belong to the app,
    /// not to a pairing, so the next hub gets the same ones.
    public func use(_ client: HubClient?, store: HubStore?) async {
        self.client = client
        self.store = store
        registration.registeredMs = nil
        problem = nil
        guard let client, let known = store?.registration(of: client.device) else { return }
        // What this app keeps is newer than what it could register.
        if kept?.tokens() == nil { fill(from: known.tokens) }
        if registration.tokens == known.tokens { registration.registeredMs = known.registeredMs }
        save()
    }

    /// Takes over what iOS has not said in this process yet.
    private func fill(from known: PushTokens) {
        var tokens = registration.tokens
        // A build for the other service of Apple cannot use any of them.
        guard tokens.environment == known.environment else { return }
        tokens.alert = tokens.alert ?? known.alert
        tokens.activityStart = tokens.activityStart ?? known.activityStart
        // Until ActivityKit has spoken, the last activity counts as running:
        // the hub dates an activity by its token and must not lose it.
        if !knowsActivity { tokens.activity = known.activity }
        if tokens != registration.tokens { registration = PushRegistration(tokens: tokens) }
    }

    /// Before the first unlock nothing can be written; the next change tries again.
    private func save() {
        guard let kept, kept.tokens() != registration.tokens else { return }
        try? kept.save(registration.tokens)
    }

    /// Remembers what Apple said. It does not wait for the network, so that whoever
    /// has several to tell can keep their order; `registerNew` sends them.
    public func note(_ news: PushNews) {
        var tokens = registration.tokens
        switch news {
        case let .alert(token): tokens.alert = Hex.encode(token)
        case let .activityStart(token): tokens.activityStart = Hex.encode(token)
        case let .activity(token):
            knowsActivity = true
            tokens.activity = token.map { Hex.encode($0) }
        }
        guard tokens != registration.tokens else { return }
        registration = PushRegistration(tokens: tokens)
        save()
    }

    /// Sends the tokens when the hub does not have exactly these.
    public func registerNew() async {
        if registration.registeredMs == nil { await register() }
    }

    /// Sends all tokens, also when the hub is thought to have them: it may have
    /// dropped one that Apple refused. Returns when they are registered or when it
    /// has given up for now.
    public func register() async {
        if let running { return await running.value }
        let task = Task { await run() }
        running = task
        await task.value
    }

    private func run() async {
        // Here and not in `register`: nobody may join a run that has compared the
        // tokens for the last time.
        defer { running = nil }
        var failures = 0
        while let client, registration.tokens.alert != nil || registration.tokens.activityStart != nil {
            let tokens = registration.tokens
            do {
                _ = try await client.call(HubAPI.register(tokens))
                problem = nil
                // A token that came meanwhile, or another hub, needs its own turn.
                guard tokens == registration.tokens, self.client === client else { continue }
                registration.registeredMs = pace.wallMs()
                try? store?.save(registration, for: client.device)
                return
            } catch {
                problem = error
                guard failures < Self.pauses.count, (try? await pace.sleep(Self.pauses[failures])) != nil else { return }
                failures += 1
            }
        }
    }
}

extension PushTokens.Environment {
    /// What the provisioning profile inside an app says. An app from the App
    /// Store or TestFlight has none and belongs to `production`. Asking the
    /// profile is safer than a build setting: signing may change the entitlement
    /// after the build, and a wrong word here silences every push.
    public init(profile: Data?) {
        self = profile.flatMap(Self.word) ?? .production
    }

    /// A profile is signed data around a property list.
    private static func word(in profile: Data) -> Self? {
        guard let start = profile.range(of: Data("<?xml".utf8)),
              let end = profile.range(of: Data("</plist>".utf8), in: start.lowerBound..<profile.endIndex),
              let list = try? PropertyListSerialization.propertyList(
                  from: profile.subdata(in: start.lowerBound..<end.upperBound), format: nil
              ) as? [String: Any],
              let entitlements = list["Entitlements"] as? [String: Any]
        else { return nil }
        return (entitlements["aps-environment"] as? String).flatMap(Self.init(rawValue:))
    }
}
