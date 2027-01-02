import Foundation

/// Everything the notification extension does with a push, in the order that
/// matters: the receipt first, because the extension may be ended at any moment,
/// then the text.
public struct NoticeDelivery: Sendable {
    private let journal: ReceiptJournal
    private let ledger: QuestionLedger

    public init(journal: ReceiptJournal, ledger: QuestionLedger) {
        self.journal = journal
        self.ledger = ledger
    }

    /// Returns what to show, whatever goes wrong on the way: a full disk or a
    /// broken key must not cost the owner the notice. Also returns the alert, so
    /// the app can take the card into its list. `clock` is the last comparison
    /// with the hub's clock; without one no question counts as expired.
    public func receive(
        _ push: SealedAlert, keys: [any SealKey], nowMs: UInt64, clock: ClockSample? = nil
    ) -> (content: NoticeContent, alert: PushAlert?) {
        if let number = push.push {
            try? journal.begin(number, at: nowMs)
        }
        guard let (_, alert) = try? push.open(with: keys) else {
            if let number = push.push { try? journal.finish(number, question: nil, opened: false, at: nowMs) }
            return (.cover(push: push.push, quiet: push.isQuiet), nil)
        }
        try? journal.finish(alert.push, question: alert.question, opened: true, at: nowMs)
        var content = content(for: alert, hubNowMs: clock?.hubMs(atDevice: nowMs))
        // A question that was withdrawn and has come back: the person was alerted.
        if push.isQuiet { content = content.quietly() }
        return (content, alert)
    }

    /// The notice for an alert, unless a newer push has already said that the
    /// question ended. iOS shows something for every push, so a late one repeats
    /// the end instead of offering dead buttons.
    /// Apple may also deliver a push long after its question expired.
    private func content(for alert: PushAlert, hubNowMs: UInt64?) -> NoticeContent {
        let standing = try? ledger.note(alert)
        // A late push counts the questions as they were when it was sent.
        let open = ledger.isNewest(alert.seq) ? alert.open : nil
        switch (alert.content, standing) {
        case let (.gone(reason, brief), _):
            return .gone(reason, about: brief, question: alert.question, push: alert.push, open: open)
        case let (.ask, .ended(reason)), let (.askBriefly, .ended(reason)):
            return .gone(reason, about: nil, question: alert.question, push: alert.push, open: open)
        case let (.ask(card), _):
            if let hubNowMs, card.hasExpired(hubNowMs: hubNowMs) {
                return .gone(.expired, about: nil, question: alert.question, push: alert.push, open: open)
            }
            return .ask(card, push: alert.push, open: open)
        case let (.askBriefly(brief), _):
            return .ask(brief, question: alert.question, push: alert.push, open: open)
        }
    }
}
