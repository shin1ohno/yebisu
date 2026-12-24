import Foundation

/// What the watch app and the iPhone app send each other through
/// WatchConnectivity. The phone carries envelopes and changes nothing in them:
/// the watch signs with its own key, and the host checks that.
public enum WatchRequest: Codable, Hashable, Sendable {
    /// Send me the open questions.
    case refresh
    /// Pair me: my name and my public keys, base64url.
    case enrol(name: String, everyday: String, seal: String)
    /// Bring this signed envelope to the hub now.
    case answer(AnswerEnvelope)
}

public enum WatchReply: Codable, Hashable, Sendable {
    case questions(WatchQuestions)
    /// The hub knows the watch as this device.
    case enrolled(device: DeviceId, hub: HostId)
    /// How the answer ended, in words for the watch.
    case answered(WatchResult)
    case refused(WatchRefusal)
}

public enum WatchRefusal: String, Codable, Hashable, Sendable {
    /// The phone is not paired with a hub.
    case notPaired
    /// The person must open the iPhone app first.
    case needsPhone
    case unreadable

    public var message: String {
        switch self {
        case .notPaired: "iPhoneのアプリでホストとペアリングしてください。"
        case .needsPhone: "iPhoneのアプリを開いてください。"
        case .unreadable: "iPhoneと通信できませんでした。両方のアプリを更新してください。"
        }
    }
}

/// An `AnswerReport` as the watch needs it.
public struct WatchResult: Codable, Hashable, Sendable {
    public let question: QuestionId
    public let title: String
    public let body: String
    public let succeeded: Bool
    public let mayAnswerAgain: Bool

    public init(_ report: AnswerReport, for question: QuestionId) {
        self.question = question
        title = report.title
        body = report.body
        succeeded = report.tone == .success
        mayAnswerAgain = report.mayAnswerAgain
    }
}

/// The open questions for the watch, newest state of the phone.
public struct WatchQuestions: Codable, Hashable, Sendable {
    public struct Entry: Codable, Hashable, Sendable, Identifiable {
        public let card: Card
        public let hostUnreachable: Bool

        public var id: QuestionId { card.question }
    }

    /// Open questions the watch can show, oldest first.
    public var entries: [Entry]
    /// Open questions there was no room for.
    public var more: Int
    public let counts: FleetCounts
    /// How old the phone's knowledge was when it sent this.
    public let ageMs: UInt64?

    /// Takes as many questions as fit into one message.
    public init(_ inbox: QuestionInbox, hubNowMs: UInt64) {
        let open = inbox.open
        entries = []
        more = open.count
        counts = inbox.counts
        ageMs = inbox.ageMs(hubNowMs: hubNowMs)
        var room = WatchWire.limit - 1_024
        for item in open {
            guard let card = item.card, let size = try? BoundedJSON.encode(card).count, size + 64 <= room else { continue }
            guard item.standing == .open || item.standing == .hostUnreachable else { continue }
            room -= size + 64
            entries.append(Entry(card: card, hostUnreachable: item.standing == .hostUnreachable))
            more -= 1
        }
    }
}

/// The bytes of a message: JSON within the size WatchConnectivity carries.
public enum WatchWire {
    static let limit = 60 * 1024

    public static func encode(_ message: some Encodable) throws -> Data {
        let data = try BoundedJSON.encode(message)
        guard data.count <= limit else { throw BellError.size("watch message") }
        return data
    }

    public static func request(from data: Data) throws -> WatchRequest {
        let request = try BoundedJSON.decode(WatchRequest.self, from: data, limit: limit)
        if case let .answer(envelope) = request { try envelope.check() }
        return request
    }

    public static func reply(from data: Data) throws -> WatchReply {
        try BoundedJSON.decode(WatchReply.self, from: data, limit: limit)
    }
}
