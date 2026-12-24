/// Waits until the hub of a pairing code answers, before the code is claimed.
///
/// iOS may refuse the first connection to a local network at once, while it still
/// asks the person whether this app may use it. A claim is never repeated, because
/// the hub takes a second one for theft, so a harmless call goes first and is
/// repeated instead.
public enum Reach {
    /// Between two attempts; short, because the code lives for one minute.
    static let pause: Duration = .milliseconds(700)

    /// Returns whether something with the pinned certificate answers at `address`.
    public static func wait(
        for address: String, over transport: any HubTransport, within limit: Duration = .seconds(20), pace: Pace = .system
    ) async -> Bool {
        let began = pace.elapsed()
        while !Task.isCancelled, pace.elapsed() - began < limit {
            do {
                let reply = try await transport.sendAgainWhenCancelled(HubAPI.ping.request, to: address)
                if (try? HubAPI.ping.value(of: reply)) != nil { return true }
            } catch TransportFailure.wrongHub {
                // Another computer lives there. Waiting does not change that.
                return false
            } catch {}
            try? await pace.sleep(pause)
        }
        return false
    }
}
