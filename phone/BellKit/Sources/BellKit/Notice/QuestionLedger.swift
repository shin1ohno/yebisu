import Foundation

/// The newest push this device has handled for each question, shared by the
/// extension, the app and the widgets.
///
/// Apple may deliver pushes in another order than they were sent, and iOS may
/// run the extension for two of them at once. Every push therefore only adds a
/// file of its own, and the state of a question is read from all of its files:
/// whoever reads last sees everything, whatever the order was.
public struct QuestionLedger: Sendable {
    public enum Standing: Hashable, Sendable {
        case asked
        case ended(ClosedReason)
    }

    /// Longer than any question is open.
    static let keep: TimeInterval = 8 * 24 * 60 * 60
    static let maxFiles = 2_000

    private let folder: Folder

    public init(folder: URL) throws {
        self.folder = try Folder(folder)
    }

    /// Adds what a push says and returns how the question stands now, which is
    /// what the push with the highest `seq` says. An older push changes nothing.
    @discardableResult
    public func note(_ alert: PushAlert) throws -> Standing {
        let mark = switch alert.content {
        case .ask, .askBriefly: Self.asked
        case let .gone(reason, _): reason.rawValue
        }
        try folder.write(Data(), to: Self.name(alert.question, order: Self.digits(alert.seq), mark: mark))
        return standing(of: alert.question) ?? .asked
    }

    /// Notes what the host itself said. A question never opens again, so this
    /// outweighs every push.
    public func noteEnded(_ question: QuestionId, _ reason: ClosedReason) throws {
        guard folder.names().first(where: { $0.hasPrefix("\(question.hex)-\(Self.final)-") }) == nil else { return }
        try folder.write(Data(), to: Self.name(question, order: Self.final, mark: reason.rawValue))
    }

    /// `nil` for a question this device has not heard of.
    public func standing(of question: QuestionId) -> Standing? {
        // The order is a fixed-length number, and "final" sorts after digits.
        folder.names().last { $0.hasPrefix("\(question.hex)-") }.flatMap(Self.standing)
    }

    /// Whether no push with a higher number has been handled, about any question.
    /// Only then is what it says about all questions together still true.
    public func isNewest(_ seq: UInt64) -> Bool {
        let digits = Self.digits(seq)
        return !folder.names().contains { name in
            let fields = name.split(separator: "-")
            return fields.count == 3 && fields[1] != Self.final && fields[1] > digits
        }
    }

    /// Every question known to have ended.
    public func ended() -> [QuestionId: ClosedReason] {
        var newest: [QuestionId: Standing] = [:]
        for name in folder.names() {
            guard let question = try? QuestionId(hex: String(name.prefix(QuestionId.digits))) else { continue }
            newest[question] = Self.standing(name)
        }
        return newest.compactMapValues { if case let .ended(reason) = $0 { reason } else { nil } }
    }

    /// Forgets questions nobody can ask about any more. The app calls it when it
    /// starts, never the extension, whose time is short.
    public func prune(now: Date) {
        let names = folder.names()
        let old = names.filter { name in
            folder.written(name).map { now.timeIntervalSince($0) > Self.keep } ?? false
        }
        for name in old { folder.remove(name) }
        let left = names.count - old.count
        guard left > Self.maxFiles else { return }
        let dropped = Set(old)
        let byAge = names.filter { !dropped.contains($0) }
            .sorted { (folder.written($0) ?? .distantPast) < (folder.written($1) ?? .distantPast) }
        for name in byAge.prefix(left - Self.maxFiles) { folder.remove(name) }
    }

    private static let asked = "asked"
    private static let final = "final"

    private static func name(_ question: QuestionId, order: String, mark: String) -> String {
        "\(question.hex)-\(order)-\(mark)"
    }

    /// Twenty digits hold every `UInt64`, so names sort as the numbers do.
    private static func digits(_ seq: UInt64) -> String {
        let text = String(seq)
        return String(repeating: "0", count: 20 - text.count) + text
    }

    private static func standing(_ name: String) -> Standing? {
        let fields = name.split(separator: "-")
        guard fields.count == 3 else { return nil }
        return fields[2] == asked ? .asked : .ended(ClosedReason(rawValue: String(fields[2])) ?? .withdrawn)
    }
}

extension Identifier {
    /// Characters of its hex form.
    static var digits: Int { Kind.length * 2 }
}
