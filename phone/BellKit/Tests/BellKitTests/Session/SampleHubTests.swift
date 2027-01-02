#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

/// The screenshots and UI tests are worth nothing when the sample shows what no
/// host would send.
struct SampleHubTests {
    private let time = VirtualTime()

    private func client(_ hub: SampleHub) throws -> HubClient {
        let paired = PairedHub(
            hub: SampleWorld.hub, device: SampleWorld.device, fingerprint: Fingerprint(certificate: Data()),
            addresses: AddressBook(["https://10.0.0.1:1"])
        )
        return HubClient(paired, signer: SampleHub.signer(), transport: hub, pace: time.pace)
    }

    @Test(arguments: SampleScene.allCases.filter { $0 != .offline })
    func everySceneIsWhatAHubWouldSend(_ scene: SampleScene) async throws {
        let hub = try SampleHub(scene, pace: time.pace)
        let client = try client(hub)
        let state = try await time.run { try await client.call(HubAPI.state()) }
        #expect(state.refusedCards == 0 && state.hosts.count == 3 && state.recent.count == 2)
        let listed = Set(state.hosts.flatMap(\.agents).flatMap(\.questions))
        #expect(listed == Set(state.cards.map(\.question)))
        for card in state.cards {
            let evidence = try await time.run { try await client.call(HubAPI.evidence(for: card)) }
            #expect(!evidence.text.isEmpty)
            #expect(card.isAnswerable)
        }
        if let question = scene.question { #expect(state.cards.map(\.question) == [question]) }
    }

    @Test func theScenesShowEveryKindOfNotice() async throws {
        let hub = try SampleHub(.list, pace: time.pace)
        let client = try client(hub)
        let state = try await time.run { try await client.call(HubAPI.state()) }
        let categories = Set(state.cards.map(NoticeCategory.of))
        #expect(categories == [.approve, .deny, .pick3, .open, .text])
        #expect(Set(state.cards.map(\.kind)) == Set(Card.Kind.allCases))
    }

    @Test func terminalAndChangesCanBeRead() async throws {
        let hub = try SampleHub(.terminal, pace: time.pace)
        let client = try client(hub)
        let question = try #require(SampleScene.approval.question)
        try await time.run {
            let changes = try await client.call(HubAPI.changes(question))
            #expect(changes.files.count == 3 && changes.note == nil)
            let screen = try await client.call(HubAPI.screen(of: SampleWorld.terminal, on: SampleWorld.hub))
            #expect(screen.plainText.contains("git push origin main"))
            _ = try await client.elevate()
            _ = try await client.call(HubAPI.input(.paste("はい"), to: SampleWorld.terminal, on: SampleWorld.hub, request: .random()))
            let next = try await client.call(
                HubAPI.screen(of: SampleWorld.terminal, on: SampleWorld.hub, since: screen.rev, wait: .seconds(20))
            )
            #expect(next.rev > screen.rev && next.plainText.contains("❯ はい"))
        }
    }

    @Test func aDeviceCanBePaired() async throws {
        let hub = try SampleHub(.pairing, pace: time.pace)
        let token = Base64URL.encode(Data(repeating: 9, count: 32))
        let link = try PairingLink("https://100.64.0.10:7444/pair#t=\(token)&fp=\(String(repeating: "ab", count: 32))")
        let keys = try DeviceKeys(
            name: "iPhone", kind: .phone, everyday: P256.Signing.PrivateKey().publicKey,
            presence: P256.Signing.PrivateKey().publicKey, seal: P256.KeyAgreement.PrivateKey().publicKey
        )
        let paired = try await time.run {
            try await PairingFlow(transport: hub, pace: time.pace).pair(link, as: keys) { #expect($0.count == 6) }
        }
        #expect(paired.hub == SampleWorld.hub && paired.addresses.ordered == ["https://100.64.0.10:7444"])
    }

    @Test func theAnsweredQuestionEndsAndItsAgentGoesOn() async throws {
        let hub = try SampleHub(.approval, pace: time.pace)
        let client = try client(hub)
        let card = try #require(try await time.run { try await client.call(HubAPI.state()) }.cards.first)
        let signing = AnswerSigning(signer: SampleHub.signer())
        let answer = try #require(card.answer(picking: "c1"))
        let envelope = try await signing.sign(answer, for: card, on: .app, gate: .unlockedDevice, nowMs: start)
        let sender = AnswerSender(transport: hub, pace: time.pace)
        for _ in 0..<2 {
            let (report, _) = try await time.run { await sender.send(envelope, to: ["https://10.0.0.1:1"]) }
            #expect(report.end == .decided(.applied))
        }
        let state = try await time.run { try await client.call(HubAPI.state()) }
        #expect(state.cards.isEmpty && state.recent.first?.request == envelope.request)
        #expect(FleetCounts(state.hosts.flatMap(\.agents)).waiting == 0)
    }
}

struct ReachTests {
    private let time = VirtualTime()

    /// iOS refuses connections while the person reads its question.
    @Test func aClaimWaitsUntilTheNetworkIsAllowed() async throws {
        let address = "https://192.168.1.10:7444"
        let hub = FakeHub(time, [address: Array(repeating: .refuses, count: 8) + [.status(200, "", .milliseconds(20))]])
        // The fake hub's reply is no pong, so it must not count as one.
        #expect(try await time.run { await Reach.wait(for: address, over: hub, within: .seconds(9), pace: time.pace) } == false)
        let began = time.now
        let sample = try SampleHub(.pairing, pace: time.pace)
        #expect(try await time.run { await Reach.wait(for: address, over: sample, pace: time.pace) })
        #expect(time.now - began < .seconds(1))
    }

    @Test func anotherComputerIsNotWaitedFor() async throws {
        let address = "https://192.168.1.10:7444"
        let hub = FakeHub(time, [address: [.stranger]])
        #expect(try await time.run { await Reach.wait(for: address, over: hub, pace: time.pace) } == false)
        #expect(hub.state.withLock { $0.attempts.count } == 1)
    }

    @Test func itGivesUpBeforeTheCodeEnds() async throws {
        let address = "https://192.168.1.10:7444"
        let hub = FakeHub(time, [address: [.refuses]])
        #expect(try await time.run { await Reach.wait(for: address, over: hub, pace: time.pace) } == false)
        #expect(time.now <= .seconds(22) && hub.state.withLock { $0.attempts.count } > 10)
    }
}
