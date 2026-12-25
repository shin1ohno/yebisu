import Testing
@testable import BellKit

/// When a notice may have buttons that say only "1" and "2".
struct ButtonNumberTests {
    private func category(_ text: String, _ labels: [String] = ["残す", "消す"], body: String = "") throws -> NoticeCategory {
        let choices = labels.enumerated().map { Sample.choice("c\($0.offset + 1)", .pick, label: $0.element) }
        return try NoticeCategory.of(Sample.card(kind: .choice, body: body, parts: [CardPart(text: text, choices: choices)]))
    }

    @Test(arguments: [
        "どうしますか？\n1. 消す\n2. 残す", "(1) 消す (2) 残す のどちらですか？", "消す(1) か残す(2) か", "① 消す ② 残す", "１：消す　２：残す",
        "案1は消す、案2は残す", "一、消す\n二、残す", "1つ目は消す、2つ目は残す", "一つ目は消す、二つ目は残す", "> 2. 消す", "- 1 消す",
        "Option 1 deletes it, option 2 keeps it.", "1️⃣ 消す 2️⃣ 残す", "Ⅱ 消す", "２番を消しますか？", "1/2 を消しますか？", "3 件と 2 件",
    ])
    func wordsThatCountForThemselvesTakeTheNumbersAway(text: String) throws {
        #expect(try category(text) == .open, "\(text)")
    }

    @Test(arguments: [
        "どれか1つを選んでください。", "2 つの案があります。どちらにしますか？", "Python 3.12 を使いますか？", "S3 と EC2 のどちらですか？",
        "10:30 に始めますか？", "3 件を消しますか？", "一部だけ消しますか？", "2026年の分を消しますか？", "v2 を消しますか？", "½ だけ残しますか？",
        "", "10000000000000000000000000 件",
    ])
    func otherNumbersDoNoHarm(text: String) throws {
        #expect(try category(text) == .pick2, "\(text)")
    }

    /// "2" beside the first option, and a button called "2" that is the second.
    @Test func anOptionMayNotBeCalledLikeAnotherOnesButton() throws {
        let unclear = [["2", "4"], ["2 回", "3 回"], ["v2", "v1"], ["HTTP/2", "HTTP/1.1"], ["2つとも消す", "残す"], ["②", "①"], ["残す", "1つだけ"]]
        for labels in unclear { #expect(try category("どれ？", labels) == .open, "\(labels)") }
        let clear = [["案1", "案2"], ["1", "2"], ["3 回", "5 回"], ["Python 3.12", "Python 3.13"], ["一部", "全部"], ["8", "16"]]
        for labels in clear { #expect(try category("どれ？", labels) == .pick2, "\(labels)") }
        // With a third button the 3 means something.
        #expect(try category("どれ？", ["3 回", "5 回", "7 回"]) == .open)
    }

    /// A long question stands in full at the start of the card's body.
    @Test func aLongQuestionCannotCountEither() throws {
        let part = CardPart(text: "どちらにしますか？", choices: [
            Sample.choice("c1", .pick, label: "残す"), Sample.choice("c2", .pick, label: "消す"),
        ])
        let listed = "1. 残す: 2 回まで\n2. 消す: 戻せません"
        let body = { (text: String) in
            try NoticeText.body(Sample.card(kind: .choice, body: text, parts: [part]), category: .pick2)
        }
        #expect(try body("ブランチの話です。\n\(listed)") == "どちらにしますか？\nブランチの話です。\n\(listed)")
        for text in ["(1) 消す (2) 残す\n\(listed)", "1. 消す\n2. 残す\n\(listed)", "\(listed)\n案1を勧めます", "2. 消す\n1. 残す"] {
            #expect(try body(text) == "どちらにしますか？\n1. 残す\n2. 消す", "\(text)")
        }
    }

    /// Only a notice has such buttons; everywhere else they say what they pick.
    @Test func otherPlacesKeepTheirButtons() throws {
        let part = CardPart(text: "1. 消す\n2. 残す", choices: [Sample.choice("c1", .pick), Sample.choice("c2", .pick)])
        let card = try Sample.card(kind: .choice, parts: [part])
        for surface in [Surface.activity, .app, .watchApp] {
            #expect(Offers.of(card, on: surface).buttons.prefix(2) == [.choice(part.choices[0]), .choice(part.choices[1])])
        }
        let notice = Offers.of(card, on: .notice)
        #expect(notice.buttons == [.open] && notice.note == .answerInApp)
    }
}
