import Foundation

/// The iPhone's side of reading on the watch. The phone shows its questions only to a
/// watch that the hub has named as enrolled, in the same reply that brought the
/// questions or shortly before.
extension HubSession {
    /// What the watch gets that asks with `proof`. It waits for news of the hub for
    /// `limit`, and then takes what this phone knows already.
    public func questions(for proof: WatchProof, within limit: Duration) async -> WatchReply {
        let seen = await look(within: limit)
        guard seen.status != .notPaired else { return .refused(.notPaired) }
        let nowMs = wallMs
        // Pushes bring questions without a word about watches, so an old word is none.
        guard let watches = await feed.watches else { return .refused(.failed) }
        guard let watch = watches.first(where: { $0.device == proof.device }),
              proof.isSigned(with: watch.everyday, for: paired.hub)
        else { return .refused(.notEnrolled) }
        // Whose clock is wrong is not known, and the watch need not forget anything.
        guard proof.isFresh(nowMs: nowMs) else { return .refused(.failed) }
        return .questions(WatchQuestions(
            seen.inbox, of: paired.hub, hubNowMs: seen.clock?.hubMs(atDevice: nowMs) ?? nowMs
        ))
    }

    /// The hub has just accepted this watch. Its next state says so, too.
    public func enrolled(_ watch: WatchKeys, as device: DeviceId) async {
        await feed.enrolled(EnrolledWatch(device: device, everyday: watch.everyday))
    }
}
