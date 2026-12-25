import Foundation

/// One comparison of this device's clock with the hub's.
public struct ClockSample: Codable, Hashable, Sendable {
    /// This device's clock when it asked.
    public let sentMs: UInt64
    /// The hub's clock when it replied.
    public let hubMs: UInt64
    /// Measured on a clock that nobody sets.
    public let roundTripMs: UInt64

    enum CodingKeys: String, CodingKey {
        case sentMs = "sent_ms"
        case hubMs = "hub_ms"
        case roundTripMs = "round_trip_ms"
    }

    public init(sentMs: UInt64, hubMs: UInt64, roundTripMs: UInt64) {
        self.sentMs = sentMs
        self.hubMs = hubMs
        self.roundTripMs = roundTripMs
    }

    /// What to add to this device's clock to get the hub's. The hub replied at
    /// some moment of the round trip, and its middle is the best guess.
    ///
    /// A clock may be set to anything, so nothing here may overflow.
    public var offsetMs: Int64 {
        let middle = sentMs.addingReportingOverflow(roundTripMs / 2)
        let sent = Int64(clamping: middle.overflow ? .max : middle.partialValue)
        return Int64(clamping: hubMs) - sent
    }

    /// The most the offset can be wrong.
    public var errorMs: UInt64 { roundTripMs / 2 + roundTripMs % 2 }

    /// The hub's time when this device's clock shows `deviceMs`.
    public func hubMs(atDevice deviceMs: UInt64) -> UInt64 {
        let hub = Int64(clamping: deviceMs).addingReportingOverflow(offsetMs)
        return hub.overflow ? UInt64(Int64.max) : UInt64(clamping: hub.partialValue)
    }

    /// This device's time when the hub's clock shows `hubMs`: for the age of
    /// something that the hub dated.
    public func deviceMs(atHub hubMs: UInt64) -> UInt64 {
        let device = Int64(clamping: hubMs).subtractingReportingOverflow(offsetMs)
        return device.overflow ? UInt64(Int64.max) : UInt64(clamping: device.partialValue)
    }
}
