/// The new devices as the person compares them with the ones in hand.
///
/// Vouching protects from a hub that was taken over, and the list comes from that
/// hub, again and again while the person compares. So a row keeps its place and the
/// keys it was first shown with. When the hub names other keys for the same device,
/// nobody can vouch for that device any more: real keys never change, and the digits
/// could otherwise change under the finger after they were compared.
public struct DeviceComparison: Sendable {
    public struct Row: Hashable, Sendable, Identifiable {
        public struct ID: Hashable, Sendable {
            let device: DeviceId
            let digits: String
        }

        public enum State: Hashable, Sendable {
            case waits
            /// The hub has named other keys for it since.
            case changed
            /// The hub does not list it any more.
            case gone
        }

        public let device: WaitingDevice
        /// The sixteen digits on the screen.
        public let digits: String
        public fileprivate(set) var state: State

        public var id: ID { ID(device: device.device, digits: digits) }
    }

    /// The keys are not the ones that were compared.
    public struct Changed: Error, Hashable, Sendable {}

    /// Far more than a person ever pairs. Beyond it, new ones are not shown.
    static let most = 256

    public private(set) var rows: [Row] = []
    /// The digits that each device was first shown with. They count for as long as
    /// the app runs, also when the device was away from the list in between.
    private var first: [DeviceId: String] = [:]

    public init() {}

    /// Takes what the hub says now. New devices come after the ones on the screen.
    public mutating func take(_ devices: [WaitingDevice], hub: HostId) {
        for index in rows.indices where rows[index].state != .changed {
            rows[index].state = .gone
        }
        for device in devices {
            let digits = device.keys.check(hub: hub)
            let isNew = first[device.device] == nil
            if isNew, first.count >= Self.most { continue }
            if isNew { first[device.device] = digits }
            let isSame = first[device.device] == digits
            if let index = rows.firstIndex(where: { $0.device.device == device.device }) {
                if !isSame {
                    rows[index].state = .changed
                } else if rows[index].state == .gone {
                    rows[index].state = .waits
                }
            } else {
                rows.append(Row(device: device, digits: digits, state: isSame ? .waits : .changed))
            }
        }
    }

    /// The person looks at the list anew, so nothing has to keep its place.
    public mutating func renew() { rows.removeAll { $0.state == .gone } }

    /// The person has vouched for this one.
    public mutating func finish(_ row: Row) { rows.removeAll { $0.id == row.id } }

    /// The device of a row whose button was pressed, if its keys are still the ones
    /// that the person has compared.
    public func compared(_ row: Row) throws(Changed) -> WaitingDevice {
        guard let now = rows.first(where: { $0.id == row.id }), now.state == .waits, now.device.keys == row.device.keys
        else { throw Changed() }
        return now.device
    }
}
