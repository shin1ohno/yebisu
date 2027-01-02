import Foundation

/// What this device did with one push.
public struct Receipt: Codable, Hashable, Sendable {
    public enum Event: String, Codable, Sendable, CaseIterable {
        /// The notification extension ran.
        case received
        /// The app displayed the card.
        case shown
        /// The person answered.
        case pressed
        /// The notice was removed.
        case cleared
    }

    /// Which part of this app noticed it. Unlike an answer, a receipt does not say
    /// where the person pressed: the app handles a press on a notice as well.
    public enum Surface: String, Sendable, CaseIterable {
        case `extension`, app
        case watchApp = "watch_app"

        init(handling press: BellKit.Surface) { self = press == .watchApp ? .watchApp : .app }
    }

    public let push: PushId
    /// `nil` when the push could not be opened.
    public let question: QuestionId?
    public let event: Event
    /// This device's clock.
    public let atMs: UInt64
    public let opened: Bool
    public let surface: String

    enum CodingKeys: String, CodingKey {
        case push, question, event, opened, surface
        case atMs = "at_ms"
    }

    public init(push: PushId, question: QuestionId?, event: Event, atMs: UInt64, opened: Bool, surface: Surface) {
        self.push = push
        self.question = question
        self.event = event
        self.atMs = atMs
        self.opened = opened
        self.surface = surface.rawValue
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(push, forKey: .push)
        try c.encode(question, forKey: .question)
        try c.encode(event, forKey: .event)
        try c.encode(atMs, forKey: .atMs)
        try c.encode(opened, forKey: .opened)
        try c.encode(surface, forKey: .surface)
    }
}

/// Receipts on their way to the hub.
public struct ReceiptBatch: Sendable {
    /// Receipts in one batch at most.
    public static let limit = 256

    /// The complete request body.
    public let body: Data
    public var count: Int { files.count }
    /// The files behind it, as they were read.
    let files: [(name: String, content: Data)]

    /// Writes a batch. The signature covers the bytes of the list exactly as
    /// they are sent, so the list is encoded once and copied into the body.
    init(
        _ receipts: [Receipt], files: [(name: String, content: Data)], hub: HostId, device: DeviceId,
        clock: ClockSample, sign: (Data) async throws -> Data
    ) async throws {
        let list = try BoundedJSON.encode(receipts)
        let signature = try await sign(Self.signedBytes(hub: hub, device: device, list: list))
        guard signature.count == 64 else { throw BellError.signature }
        var body = Data(#"{"v":1,"device":"\#(device.hex)","receipts":"#.utf8)
        body.append(list)
        body.append(Data(#","clock":"#.utf8))
        body.append(try BoundedJSON.encode(clock))
        body.append(Data(#","signature":"\#(Base64URL.encode(signature))"}"#.utf8))
        guard body.count <= BoundedJSON.body else { throw BellError.size("receipts") }
        self.body = body
        self.files = files
    }

    static func signedBytes(hub: HostId, device: DeviceId, list: Data) -> Data {
        var framed = Framed(.receipt)
        framed.bytes(hub.bytes)
        framed.bytes(device.bytes)
        framed.bytes(Framed.sha256(list))
        return framed.data
    }
}
