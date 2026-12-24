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

/// Brings this device's push tokens to the hub.
///
/// They come one by one, at any time after launch, also before the device is
/// paired, while each registration replaces all of the last one. So all tokens
/// are remembered, also over a restart, and always sent together.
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
    private var running: Task<Void, Never>?
    /// Whether this process knows which activity runs, if any.
    private var knowsActivity = false

    public init(environment: PushTokens.Environment, pace: Pace = .system) {
        registration = PushRegistration(tokens: PushTokens(environment: environment))
        self.pace = pace
    }

    /// The hub to register with; `nil` after unpairing. Tokens belong to the app,
    /// not to a pairing, so the next hub gets the same ones.
    public func use(_ client: HubClient?, store: HubStore?) async {
        self.client = client
        self.store = store
        registration.registeredMs = nil
        problem = nil
        guard let client, let known = store?.registration(of: client.device) else { return }
        // What iOS has already said in this process is newer than the file.
        var tokens = registration.tokens
        if tokens.environment == known.tokens.environment {
            tokens.alert = tokens.alert ?? known.tokens.alert
            tokens.activityStart = tokens.activityStart ?? known.tokens.activityStart
            // Until ActivityKit has spoken, the last activity counts as running:
            // the hub dates an activity by its token and must not lose it.
            if !knowsActivity { tokens.activity = known.tokens.activity }
        }
        registration = PushRegistration(tokens: tokens, registeredMs: tokens == known.tokens ? known.registeredMs : nil)
    }

    public func take(alert token: Data) async {
        await change { $0.alert = Hex.encode(token) }
    }

    /// Lets the hub start the Live Activity while the app is closed.
    public func take(activityStart token: Data) async {
        await change { $0.activityStart = Hex.encode(token) }
    }

    /// Lets the hub update the activity that runs; `nil` when none runs. Call it
    /// also when the app starts and finds none.
    public func take(activity token: Data?) async {
        knowsActivity = true
        await change { $0.activity = token.map { Hex.encode($0) } }
    }

    private func change(_ edit: (inout PushTokens) -> Void) async {
        var tokens = registration.tokens
        edit(&tokens)
        guard tokens != registration.tokens else { return }
        registration = PushRegistration(tokens: tokens)
        await register()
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
