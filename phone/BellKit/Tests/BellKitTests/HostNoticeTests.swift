import Foundation
import Testing
@testable import BellKit

/// The card with which a host says that its disk is full. Nobody asks anything.
struct HostNoticeTests {
    private static let text = "このホストのディスクに空きがありません。空きを作ってください。"

    private func card(agent: String = "yebisu-bell", kind: Card.Kind = .text, reply: ReplyNeed = .none) throws -> Card {
        try Card(
            question: byte(1), host: Sample.host, hostName: "mini", agent: agent, place: "", kind: kind,
            title: agent, body: Self.text, parts: [], reply: reply,
            evidence: EvidenceHash(bytes: Framed.sha256(Data(Self.text.utf8))), askedMs: start, expiresMs: start + 86_400_000
        )
    }

    private func item(_ card: Card) -> QuestionInbox.Item? {
        var inbox = QuestionInbox()
        inbox.take(Sample.state([card]), askedAt: inbox.ask())
        return inbox.item(card.question)
    }

    @Test func nothingSendsThePersonToATerminal() throws {
        let card = try card()
        #expect(card.isHostNotice)
        #expect(NoticeText.title(card) == "ホストからのお知らせ")
        #expect(NoticeText.body(card, category: .of(card)) == Self.text)
        #expect(NoticeCategory.of(card) == .open)
        #expect(CardText(card).title == "ホストからのお知らせ")
        #expect(card.pageName == "お知らせ")
        for surface in [Surface.notice, .activity, .app, .watchApp] {
            #expect(Offers.of(card, on: surface).note == nil)
            #expect(Offers.of(card, on: surface).buttons == [.open])
        }
        #expect(QuestionPage(item(card), hubNowMs: start).stage == .hostNotice)
    }

    @Test func itsEndIsNotTheEndOfAQuestion() throws {
        let card = try card()
        #expect(ClosedReason.withdrawn.words(about: card) == "ホストからのお知らせは終了しました")
        #expect(ClosedReason.withdrawn.words(about: try Sample.card()) == "質問は終了しました")
        #expect(ClosedReason.withdrawn.words(about: nil) == "質問は終了しました")
        let brief = { (agent: String) in try Brief(title: agent, body: Self.text, hostName: "mini", agent: agent, place: "") }
        let gone = { (agent: String) in
            try NoticeContent.gone(.withdrawn, about: brief(agent), question: byte(1), push: byte(2), open: 0).title
        }
        #expect(try gone("yebisu-bell") == "ホストからのお知らせは終了しました")
        #expect(try gone("claude") == "質問は終了しました")
    }

    /// What an agent asks stays a question, whatever it is called.
    @Test func aQuestionOfAnAgentIsNone() throws {
        let ended = try card(agent: "claude")
        #expect(!ended.isHostNotice)
        #expect(QuestionPage(item(ended), hubNowMs: start).stage == .terminalOnly)
        #expect(NoticeText.body(ended, category: .of(ended)).hasSuffix("端末で回答してください。"))
        #expect(!(try card(reply: .unlocked)).isHostNotice)
        #expect(!(try card(kind: .choice)).isHostNotice)
    }
}
