import Testing
@testable import BellKit

/// The pages of the sample scenes, from the hub to what can be pressed. The UI tests
/// press exactly these, so a scene that stops fitting its test is found here too.
struct SamplePagesTests {
    /// The app as a sample scene starts it, without its screens.
    private struct App {
        let scratch = Scratch()
        let session: HubSession

        init(_ scene: SampleScene, pace: Pace = .system) async throws {
            let hub = try SampleHub(scene, pace: pace)
            let stores = try BellStores(folder: scratch.url)
            try hub.prepare(stores)
            let paired = try #require(try stores.hub.load())
            session = await HubSession.open(
                paired, signer: SampleHub.signer(), transport: hub, answering: hub, stores: stores, keys: { [] }, pace: pace
            )
        }

        func page(_ question: QuestionId, _ report: AnswerReport? = nil) async -> QuestionPage {
            let inbox = await session.snapshot.inbox
            return QuestionPage(inbox.item(question), report: report, hubNowMs: inbox.stateMs ?? 0)
        }
    }

    @Test(arguments: [SampleScene.approval, .diff, .highrisk, .choice, .parts, .plan, .text, .closed, .changes])
    func aSceneOpensItsQuestion(_ scene: SampleScene) async throws {
        let app = try await App(scene)
        let question = try #require(scene.question)
        #expect(await app.page(question).stage == .loading)
        _ = await app.session.look()
        let page = await app.page(question)
        guard case let .open(offers) = page.stage, let card = page.card else {
            Issue.record("\(scene) cannot be answered")
            return
        }
        #expect(offers.form == (scene == .parts))
        #expect(card.isGrave == (scene == .highrisk))
        // The complete text is what the page shows before a dangerous answer.
        let evidence = try await app.session.client.call(HubAPI.evidence(for: card))
        #expect(card.wholeText == nil || card.wholeText == evidence)
        if scene == .highrisk { #expect(card.wholeText == evidence) }

        let content = offers.choices.last.flatMap { card.answer(picking: $0.id) } ?? card.answer(inWords: "はい")
            ?? AnswerContent(answers: [PartAnswer(choices: ["a1"]), PartAnswer(choices: ["b2"], text: "ほかも")])
        let report = await app.session.answers.answer(.init(content, for: card, on: .app, gate: .unlockedDevice, evidence: evidence))
        let after = await app.page(question, report)
        #expect(after.stage == .ended(scene == .closed ? .answeredAtTerminal : .answered))
        #expect(after.report == report)
        #expect(report.title == (scene == .closed ? "回答は使われませんでした" : "回答しました"))
        await app.session.close()
    }

    @Test func theListHasEveryWayAQuestionCanStand() async throws {
        let app = try await App(.list)
        let inbox = await app.session.look().inbox
        #expect(inbox.open.count == 7)
        #expect(await app.page(SampleWorld.id("delete")).stage == .hostUnreachable)
        #expect(inbox.next(after: SampleWorld.id("push")) == SampleWorld.id("text"))
        #expect(FeedNotice(inbox, status: .online, hubNowMs: inbox.stateMs ?? 0) == nil)
        // A question the list does not have, as after a push with only its start.
        let card = try await app.session.client.call(HubAPI.card(SampleWorld.id("plan")))
        #expect(QuestionPage(nil, lookup: .found(card), hubNowMs: card.askedMs).stage == .open(Offers.of(card, on: .app)))
        await #expect(throws: HubRefusal.self) { try await app.session.client.call(HubAPI.card(byte(1))) }
        await app.session.close()
    }

    @Test func withoutANetworkAnAnswerCanBeGivenAgain() async throws {
        let time = VirtualTime()
        let app = try await App(.offline, pace: time.pace)
        let question = try #require(SampleScene.offline.question)
        let page = await app.page(question)
        let card = try #require(page.card)
        #expect(page.stage == .open(Offers.of(card, on: .app)))
        #expect(card.wholeText != nil)
        let answer = try #require(card.answer(picking: "c1"))
        let answers = app.session.answers
        let report = try await time.run { await answers.answer(.init(answer, for: card, on: .app, gate: .unlockedDevice)) }
        #expect(report.end == .notSent)
        // The list hears of it right after the answer returns, as a page would.
        let states = await app.session.snapshots()
        for await state in states where state.inbox.item(question)?.standing != .sending { break }
        let after = await app.page(question, report)
        #expect(after.stage == .open(Offers.of(card, on: .app)))
        #expect(after.report == report)
        await app.session.close()
    }
}
