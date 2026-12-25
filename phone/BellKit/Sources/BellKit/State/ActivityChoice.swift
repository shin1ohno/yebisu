/// Which of this app's Live Activities counts. One shows the whole fleet, so all
/// others end: they would show old numbers.
///
/// There can be two when a push starts a new one while iOS still runs an old one
/// that the hub could not end. The new one must stay: the hub starts no other for
/// hours.
public struct ActivityChoice: Sendable {
    /// One activity as ActivityKit lists it, in an order that Apple does not name.
    public struct Running: Hashable, Sendable {
        public let id: String
        /// Of its content. The hub counts it up over all activities; one that the app
        /// has just started has 0.
        public let seq: UInt64
        /// It has ended or was removed, although it is still listed.
        public let isOver: Bool

        public init(id: String, seq: UInt64, isOver: Bool) {
            (self.id, self.seq, self.isOver) = (id, seq, isOver)
        }
    }

    public private(set) var current: String?
    /// Every activity that was weighed once. What lost then never counts again,
    /// although the hub may still raise its `seq` until it is gone.
    private var seen: Set<String> = []

    public init() {}

    /// Weighs what runs now and returns the one that counts, or `nil` when none
    /// does. `last` is the one that counted when the app ran last.
    public mutating func choose(among running: [Running], last: String?) -> String? {
        let candidates = running.filter { !$0.isOver && ($0.id == current || !seen.contains($0.id)) }
        seen.formUnion(running.map(\.id))
        let newest = candidates.max { one, other in
            one.seq != other.seq ? one.seq < other.seq : one.id != last && other.id == last
        }
        if let newest { current = newest.id }
        return newest?.id
    }

    /// The app started this one itself, so it is the newest whatever it says.
    public mutating func started(_ id: String) {
        seen.insert(id)
        current = id
    }

    /// Returns whether it was the one that counted.
    public mutating func ended(_ id: String) -> Bool {
        guard id == current else { return false }
        current = nil
        return true
    }
}
