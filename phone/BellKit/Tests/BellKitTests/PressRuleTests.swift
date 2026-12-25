import Foundation
import Testing
@testable import BellKit

/// Which buttons exist, what they need, and what a press signs.
struct PressRuleTests {
    /// Every shape of card that matters for buttons.
    static func shapes() throws -> [Card] {
        let levels = TrustLevel.allCases
        var cards: [Card] = []
        for reply in ReplyNeed.allCases {
            for kind in [Card.Kind.approval, .plan] {
                for allow in levels {
                    for deny in levels {
                        cards.append(try Sample.card(kind: kind, parts: [Sample.permission(allow, deny: deny)], reply: reply))
                        cards.append(try Sample.card(kind: kind, parts: [Sample.permission(allow, deny: deny, more: true)], reply: reply))
                    }
                }
                let only = { (choice: CardChoice) in try Sample.card(kind: kind, parts: [CardPart(text: "?", choices: [choice])], reply: reply) }
                cards.append(try only(Sample.choice("c1", .allow, .unlocked)))
                cards.append(try only(Sample.choice("c2", .deny)))
                cards.append(try Sample.card(kind: kind, parts: [CardPart(text: "?", choices: [])], reply: reply))
            }
            for count in 0...6 {
                for (multi, custom) in [(false, false), (false, true), (true, false), (true, true)] {
                    for need in levels {
                        let part = Sample.picks(count, multi: multi, custom: custom, need: need)
                        cards.append(try Sample.card(kind: .choice, parts: [part], reply: reply))
                    }
                }
            }
            cards.append(try Sample.card(kind: .choice, parts: [
                Sample.picks(2), CardPart(text: "?", choices: [Sample.choice("d1", .pick), Sample.choice("d2", .pick)]),
            ], reply: reply))
            cards.append(try Sample.card(kind: .text, parts: [], reply: reply))
            cards.append(try Sample.card(kind: .text, parts: [CardPart(text: "?", custom: true, choices: [])], reply: reply))
        }
        return cards
    }

    @Test func theTableOfTheContract() throws {
        let category = { (kind: Card.Kind, part: CardPart, reply: ReplyNeed) in
            NoticeCategory.of(try Sample.card(kind: kind, parts: [part], reply: reply))
        }
        #expect(try category(.approval, Sample.permission(), .unlocked) == .approve)
        #expect(try category(.plan, Sample.permission(), .unlocked) == .approve)
        #expect(try category(.approval, Sample.permission(.presence), .unlocked) == .deny)
        #expect(try category(.plan, Sample.permission(.presence, more: true), .unlocked) == .deny)
        #expect(try category(.choice, Sample.picks(2), .unlocked) == .pick2)
        #expect(try category(.choice, Sample.picks(3), .unlocked) == .pick3)
        #expect(try category(.choice, Sample.picks(4), .unlocked) == .pick4)
        #expect(try category(.choice, Sample.picks(5), .unlocked) == .open)
        #expect(try category(.choice, Sample.picks(1), .unlocked) == .open)
        #expect(try category(.choice, Sample.picks(3, multi: true), .unlocked) == .open)
        #expect(try NoticeCategory.of(Sample.card(kind: .text, parts: [])) == .text)
        // Only a terminal can answer: no choices and no reply.
        #expect(try category(.approval, CardPart(text: "?", choices: []), .none) == .open)
        // The contract's names and orders.
        #expect(NoticeCategory.approve.actions == [.reply, .allow, .deny])
        #expect(NoticeCategory.deny.actions == [.reply, .open, .deny])
        #expect(NoticeCategory.pick3.actions == [.reply, .pick1, .pick2, .pick3])
        #expect(NoticeCategory.pick2.rawValue == "bell.pick2")
        #expect(NoticeCategory.gone.actions.isEmpty && NoticeCategory.cover.actions.isEmpty)
    }

    @Test func codexTakesADecisionButNoWords() throws {
        let card = try Sample.card(parts: [Sample.permission()], reply: .none)
        #expect(NoticeCategory.of(card) == .approveNoReply)
        #expect(NoticeCategory.of(card).actions == [.open, .allow, .deny])
        let risky = try Sample.card(parts: [Sample.permission(.presence)], reply: .none)
        #expect(NoticeCategory.of(risky) == .denyNoReply)
        let options = try Sample.card(kind: .choice, parts: [Sample.picks(2, custom: false)], reply: .none)
        #expect(NoticeCategory.of(options) == .pick2NoReply)
    }

    @Test func anOwnerMayLetALockedDeviceAllow() throws {
        let card = try Sample.card(parts: [Sample.permission(.locked)])
        #expect(NoticeCategory.of(card) == .approveLocked)
        #expect(!NoticeCategory.approveLocked.needsUnlock(.allow))
        #expect(NoticeCategory.approve.needsUnlock(.allow))
        // Words can ask for anything, so they need an unlock in every category.
        #expect(NoticeCategory.allCases.allSatisfy { $0.needsUnlock(.reply) })
    }

    @Test func aDoubleTapNeverAllows() throws {
        for category in NoticeCategory.allCases {
            #expect(category.actions.first != .allow)
            // The watch runs the first action that is not destructive.
            #expect(category.actions.first { !$0.isDestructive } != .allow, "\(category)")
            #expect(Set(category.actions).count == category.actions.count)
        }
        for card in try Self.shapes() {
            for surface in Surface.allCases {
                #expect(Offers.of(card, on: surface).buttons.first.map(\.allows) == false, "\(surface) \(card.kind)")
            }
        }
    }

    @Test func onlyTheAppOffersWhatNeedsPresence() throws {
        for card in try Self.shapes() {
            for surface in [Surface.notice, .activity, .watchApp] {
                for button in Offers.of(card, on: surface).buttons {
                    if case let .choice(choice) = button {
                        #expect(choice.need < .presence && choice.effect != .allowMore)
                    }
                    if case let .reply(need) = button { #expect(need < .presence) }
                }
            }
            let app = Offers.of(card, on: .app).buttons
            if card.isAnswerable { #expect(card.choices.allSatisfy { app.contains(.choice($0)) }) }
        }
    }

    /// Presses every button of every notice and checks the host would take it.
    @Test func everyButtonOfANoticeFitsItsCard() async throws {
        let signing = AnswerSigning(signer: SoftwareSigner())
        var pressed: [NoticeAction: Int] = [:]
        for card in try Self.shapes() {
            let content = NoticeContent.ask(card, push: byte(9), open: 1)
            let ticket = NoticeTicket(userInfo: content.userInfo)
            #expect(ticket.card == card)
            for action in content.category.actions {
                let press = NoticePress.read(
                    action: action.rawValue, category: content.category.rawValue, ticket: ticket, text: "はい"
                )
                guard case let .answer(answer, shown, gate) = press else {
                    #expect(action == .open && press == .open(card.question))
                    continue
                }
                #expect(shown == card)
                let envelope = try await signing.sign(answer, for: card, on: .notice, gate: gate, nowMs: start)
                #expect(envelope.misfit(for: card) == nil)
                #expect(envelope.level < .presence)
                #expect(gate == .unlockedDevice || envelope.level == .locked)
                pressed[action, default: 0] += 1
                let picked = card.choices.first { $0.id == envelope.answers.first?.choices.first }
                switch action {
                case .allow: #expect(picked?.effect == .allow)
                case .deny: #expect(picked?.effect == .deny)
                case .reply: #expect(picked == nil)
                default: #expect(picked == card.choices[try #require(action.pick)])
                }
            }
        }
        #expect(pressed.count == NoticeAction.allCases.count - 1, "\(pressed)")
    }

    @Test func aPressThatDoesNotBelongToItsNoticeOpensTheApp() throws {
        let card = try Sample.card(parts: [Sample.permission(.presence)])
        let info = NoticeContent.ask(card, push: byte(9), open: 1).userInfo
        let ticket = NoticeTicket(userInfo: info)
        let read = { (action: NoticeAction, category: NoticeCategory) in
            NoticePress.read(action: action.rawValue, category: category.rawValue, ticket: ticket, text: "x")
        }
        // Another category than this card gets, or an action its category has not.
        #expect(read(.allow, .approve) == .open(card.question))
        #expect(read(.allow, .approveLocked) == .open(card.question))
        #expect(read(.allow, .deny) == .open(card.question))
        #expect(read(.pick1, .pick2) == .open(card.question))
        #expect(NoticePress.read(action: "x", category: "y", ticket: ticket) == .open(card.question))
        #expect(NoticePress.read(action: NoticePress.tapIdentifier, category: "bell.deny", ticket: ticket) == .open(card.question))
        #expect(NoticePress.read(action: NoticePress.clearIdentifier, category: "bell.deny", ticket: ticket) == .cleared)
        #expect(NoticePress.read(action: "bell.reply", category: "bell.deny", ticket: ticket, text: " \n") == .unsendable(.empty))
        // A card somebody changed on the device is no card.
        var changed = info
        changed["bell_card"] = info["bell_card"]?.replacingOccurrences(of: "git push", with: "ls -la  ")
        #expect(NoticeTicket(userInfo: changed).card == nil)
        #expect(NoticePress.read(action: "bell.deny", category: "bell.deny", ticket: NoticeTicket(userInfo: changed)) == .open(card.question))
    }

    /// iOS cuts a Live Activity, and nobody can scroll it.
    @Test func theActivityAllowsOnlyWhatIsInSight() throws {
        let buttons = { (body: String) in try Offers.of(Sample.card(body: body), on: .activity) }
        let part = Sample.permission()
        let (allow, deny) = (Offers.Button.choice(part.choices[0]), Offers.Button.choice(part.choices[1]))
        // The question takes one line of four.
        for body in ["git push", "a\nb\nc", String(repeating: "x", count: 120), String(repeating: "あ", count: 60)] {
            #expect(try buttons(body).buttons == [deny, allow], "\(body)")
        }
        let more = Offers(buttons: [.open, deny], form: false, note: .allowInApp)
        for body in ["a\nb\nc\nd", "\n\n\nx", String(repeating: "x", count: 121), String(repeating: "あ", count: 61)] {
            #expect(try buttons(body) == more, "\(body)")
        }
        // A notice can be opened further, so it still allows.
        #expect(try Offers.of(Sample.card(body: "a\nb\nc\nd"), on: .notice).buttons.contains(allow))
    }

    @Test func aGateIsWorthNoMoreThanItProves() throws {
        let card = try Sample.card(parts: [Sample.permission(more: true)])
        let allow = try #require(card.answer(picking: "c1"))
        let deny = try #require(card.answer(picking: "c2"))
        let always = try #require(card.answer(picking: "c3"))
        #expect(throws: SigningFailure.needsUnlock) { try AnswerSigning.level(of: allow, for: card, on: .notice, gate: .none) }
        #expect(try AnswerSigning.level(of: allow, for: card, on: .watchApp, gate: .unlockedWatch) == .unlocked)
        // A press never vouches for more than it must.
        #expect(try AnswerSigning.level(of: deny, for: card, on: .app, gate: .unlockedDevice) == .locked)
        for surface in [Surface.notice, .activity, .watchApp] {
            #expect(throws: SigningFailure.needsApp) {
                try AnswerSigning.level(of: always, for: card, on: surface, gate: .unlockedDevice)
            }
        }
        #expect(throws: SigningFailure.needsApp) { try AnswerSigning.level(of: always, for: card, on: .app, gate: .none) }
    }

    @Test func allowingSomethingDangerousNeedsItsWholeText() async throws {
        let card = try Sample.card(bodyCut: true, parts: [Sample.permission(.presence)], evidence: "rm -rf build")
        let allow = try #require(card.answer(picking: "c1"))
        #expect(throws: SigningFailure.needsEvidence) {
            try AnswerSigning.level(of: allow, for: card, on: .app, gate: .unlockedDevice)
        }
        #expect(throws: BellError.digest) { try Evidence("rm -rf /", for: card) }
        let evidence = try Evidence("rm -rf build", for: card)
        let signer = SoftwareSigner()
        let envelope = try await AnswerSigning(signer: signer).sign(
            allow, for: card, on: .app, gate: .unlockedDevice, evidence: evidence, nowMs: start
        )
        #expect(envelope.level == .presence)
        #expect(try signer.verifies(envelope))
        // A watch has no presence key at all.
        let watch = AnswerSigning(signer: SoftwareSigner(presence: nil))
        await #expect(throws: SigningFailure.needsApp) {
            try await watch.sign(allow, for: card, on: .app, gate: .unlockedDevice, evidence: evidence, nowMs: start)
        }
    }

    @Test func aFormAnswersEveryPart() throws {
        let card = try Sample.card(kind: .choice, parts: [
            Sample.picks(3),
            CardPart(text: "どの試験？", multi: true, choices: [Sample.choice("d1", .pick), Sample.choice("d2", .pick)]),
        ], reply: .none)
        var form = AnswerForm(card: card)
        #expect(form.content == .failure(.unanswered(part: 0)))
        form.toggle("c2", in: 0)
        form.toggle("c3", in: 0)
        #expect(!form.isPicked("c2", in: 0))
        form.toggle("d2", in: 1)
        form.toggle("d1", in: 1)
        form.toggle("nope", in: 1)
        form.toggle("c1", in: 9)
        #expect(form.content == .success(AnswerContent(answers: [PartAnswer(choices: ["c3"]), PartAnswer(choices: ["d1", "d2"])])))
        // Own words replace the pick where one answer counts.
        form.write("SQLite で", in: 0)
        form.write("これは受け取らない", in: 1)
        #expect(form.content == .success(AnswerContent(answers: [PartAnswer(text: "SQLite で"), PartAnswer(choices: ["d1", "d2"])])))
        form.toggle("c1", in: 0)
        #expect(form.text(of: 0).isEmpty)
        form.toggle("c1", in: 0)
        form.write(String(repeating: "あ", count: 700), in: 0)
        #expect(form.content == .failure(.text(part: 0, .tooLong)))
        // This card takes no reply, so one written anyway changes nothing.
        form.write("短く", in: 0)
        form.reply = "全体への返信"
        #expect(try form.content.get().reply == nil)
    }

    /// A reply answers the question as a whole, the parts answer it one by one.
    @Test func aFormShowsEitherAReplyOrTheParts() throws {
        let card = try Sample.card(kind: .choice, parts: [Sample.picks(3), Sample.picks(2)].enumerated().map { index, part in
            CardPart(text: "\(index)", custom: true, choices: part.choices.map {
                CardChoice(id: "p\(index)\($0.id)", label: $0.label, effect: .pick, need: .locked)
            })
        })
        var form = AnswerForm(card: card)
        form.toggle("p0c1", in: 0)
        form.write("自分の言葉", in: 1)
        // Blank text is no reply yet.
        form.reply = " \n"
        #expect(try form.content.get().answers == [PartAnswer(choices: ["p0c1"]), PartAnswer(text: "自分の言葉")])
        form.reply = "やり直して"
        #expect(!form.isPicked("p0c1", in: 0) && form.text(of: 1).isEmpty)
        #expect(form.content == .success(AnswerContent(reply: "やり直して")))
        form.toggle("p0c2", in: 0)
        #expect(form.reply.isEmpty && form.content == .failure(.unanswered(part: 1)))
        form.reply = "やはり"
        form.write("自分の言葉", in: 1)
        #expect(form.reply.isEmpty && form.content == .failure(.unanswered(part: 0)))
        form.reply = String(repeating: "あ", count: 700)
        #expect(form.content == .failure(.text(part: nil, .tooLong)))
    }

    /// What a form gives always fits, whatever is tapped.
    @Test(arguments: 0..<20) func aRandomlyFilledFormFitsOrSaysWhy(seed: Int) throws {
        var random = Seeded(seed + 1)
        let shapes = try Self.shapes().filter(\.isAnswerable)
        for _ in 0..<50 {
            let card = random.one(shapes)
            var form = AnswerForm(card: card)
            for _ in 0..<6 {
                let part = Int.random(in: -1...4, using: &random)
                switch Int.random(in: 0..<4, using: &random) {
                case 0: form.write(random.text(upTo: 8), in: part)
                case 1: form.reply = random.text(upTo: 3)
                default: form.toggle(random.one(["c1", "c2", "c3", "d1", "d2"]), in: part)
                }
            }
            if case let .success(content) = form.content {
                #expect(throws: Never.self, "\(card.kind) \(content)") { try content.need(for: card) }
            }
        }
    }
}
