#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

struct StoreTests {
    private let scratch = Scratch()

    private func paired(_ device: UInt8 = 0xD1, addresses: [String] = ["https://10.0.0.1:1"]) throws -> PairedHub {
        PairedHub(
            hub: Sample.host, device: byte(device), fingerprint: try #require(Fingerprint(String(repeating: "ab", count: 32))),
            addresses: AddressBook(addresses)
        )
    }

    // MARK: The pairing

    @Test func aPairingComesBackWithItsNewestAddresses() throws {
        let store = try HubStore(folder: scratch.url)
        #expect(try store.load() == nil)
        let hub = try paired()
        try store.pair(hub)
        #expect(try store.load() == hub)
        var book = AddressBook(["https://10.0.0.1:1", "https://10.0.0.2:1"])
        book.answered("https://10.0.0.2:1")
        try store.save(book, for: hub.device)
        #expect(try store.load()?.addresses.ordered == ["https://10.0.0.2:1", "https://10.0.0.1:1"])
    }

    /// The extension may still be writing for the pairing that was replaced.
    @Test func aLateWriterCannotChangeTheNextPairing() throws {
        let store = try HubStore(folder: scratch.url)
        let (old, new) = (try paired(1), try paired(2, addresses: ["https://10.0.0.9:1"]))
        try store.pair(old)
        try store.pair(new)
        try store.save(AddressBook(["https://6.6.6.6:1"]), for: old.device)
        try store.save(ClockSample(sentMs: 1, hubMs: 2, roundTripMs: 3), for: old.device)
        #expect(try store.load() == new)
        #expect(store.clock(for: new.device) == nil)
    }

    @Test func aLateWriterCannotBringAPairingBack() throws {
        let store = try HubStore(folder: scratch.url)
        let hub = try paired()
        try store.pair(hub)
        try store.forget()
        try store.save(hub.addresses, for: hub.device)
        #expect(try store.load() == nil)
    }

    /// "Not paired" would throw the owner's pairing away after every restart.
    @Test func aPairingThatCannotBeReadIsNotTakenForNone() throws {
        let store = try HubStore(folder: scratch.url)
        try store.pair(try paired())
        let file = scratch.url.appendingPathComponent("hub.json")
        // Larger than any pairing: `Folder` cannot read it, as before the first unlock.
        try Data(repeating: 0x20, count: BoundedJSON.body + 1).write(to: file)
        #expect(throws: HubStore.Failure.unreadable) { try store.load() }
        try Data("{}".utf8).write(to: file)
        #expect(try store.load() == nil)
    }

    // MARK: The questions

    private struct Keys {
        let key = P256.KeyAgreement.PrivateKey()
        var list: [any SealKey] { [SoftwareSealKey(hub: Sample.host, key: key)] }
        func push(_ alert: PushAlert) throws -> SealedAlert {
            SealedAlert(push: alert.push, sealed: try seal(plaintext(alert), to: key.publicKey))
        }
    }

    @Test func pushesOfAClosedAppAreFoundInTheHubsOrder() throws {
        let store = try QuestionStore(folder: scratch.url)
        let keys = Keys()
        let ask = Sample.alert(.ask(try Sample.card(1)), 1, seq: 7)
        let gone = Sample.alert(.gone(.answered, about: nil), 1, seq: 9, open: 1)
        let other = Sample.alert(.ask(try Sample.card(2)), 2, seq: 8, open: 2)
        for alert in [gone, other, ask] { try store.add(keys.push(alert), opened: alert, atMs: start) }
        #expect(store.waiting(keys: keys.list) == [ask, other, gone])
        #expect(store.current(keys: keys.list).open.map(\.question) == [byte(2)])
        // Before the first unlock no key can be read. Nothing may be thrown away.
        #expect(store.waiting(keys: []) == [])
        #expect(store.waiting(keys: keys.list).count == 3)
        store.discard([ask.push, gone.push])
        #expect(store.waiting(keys: keys.list) == [other])
    }

    @Test func noQuestionLiesInTheFilesOfTheExtension() throws {
        let store = try QuestionStore(folder: scratch.url)
        let keys = Keys()
        let alert = Sample.alert(.ask(try Sample.card(1, body: "SECRETWORD")), 1)
        try store.add(keys.push(alert), opened: alert, atMs: start)
        let files = try #require(FileManager.default.enumerator(at: scratch.url, includingPropertiesForKeys: nil))
        var read = 0
        for case let file as URL in files {
            guard let data = try? Data(contentsOf: file) else { continue }
            read += 1
            #expect(data.range(of: Data("SECRETWORD".utf8)) == nil)
        }
        #expect(read == 2)
    }

    @Test func theLastPushTellsHowLongItTook() throws {
        let store = try QuestionStore(folder: scratch.url)
        #expect(store.lastPush() == nil)
        let keys = Keys()
        let alert = Sample.alert(.ask(try Sample.card(1)), 1, nowMs: start)
        // This device's clock is ten seconds behind the hub's.
        try store.add(keys.push(alert), opened: alert, atMs: start - 8_500)
        let last = try #require(store.lastPush())
        #expect(last.delayMs(ClockSample(sentMs: 0, hubMs: 10_000, roundTripMs: 0)) == 1_500)
        #expect(last.delayMs(nil) == nil)
        try store.add(SealedAlert(push: byte(9), sealed: "x"), opened: nil, atMs: start)
        #expect(store.lastPush() == QuestionStore.LastPush(atMs: start, sentMs: nil))
        #expect(store.waiting(keys: keys.list) == [alert])
    }

    @Test func thePushesStayBounded() throws {
        let store = try QuestionStore(folder: scratch.url)
        let folder = scratch.url.appendingPathComponent("pushes")
        for number in 0..<(QuestionStore.maxPushes + 5) {
            let name = Hex.encode((0..<16).map { $0 == 15 ? UInt8(number & 255) : $0 == 14 ? UInt8(number >> 8) : 0 })
            try Data("x".utf8).write(to: folder.appendingPathComponent(name))
        }
        store.prune(now: Date())
        #expect(try FileManager.default.contentsOfDirectory(atPath: folder.path).count == QuestionStore.maxPushes)
        store.prune(now: Date(timeIntervalSinceNow: QuestionStore.keep + 60))
        #expect(try FileManager.default.contentsOfDirectory(atPath: folder.path).isEmpty)
    }

    @Test func unpairingLeavesNothingBehind() throws {
        let stores = try BellStores(folder: scratch.url)
        try stores.hub.pair(try paired())
        try stores.receipts.begin(byte(1), at: start)
        try stores.ledger.noteEnded(byte(1), .answered)
        let keys = Keys()
        let alert = Sample.alert(.ask(try Sample.card(1)), 1)
        try stores.questions.add(keys.push(alert), opened: alert, atMs: start)
        try stores.questions.save(QuestionInbox())
        try stores.forget()
        let files = try #require(FileManager.default.enumerator(at: scratch.url, includingPropertiesForKeys: [.isRegularFileKey]))
        for case let file as URL in files {
            #expect(try file.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile != true, "\(file.lastPathComponent)")
        }
        // The same stores work for the next hub.
        try stores.receipts.begin(byte(2), at: start)
        try stores.questions.add(keys.push(alert), opened: alert, atMs: start)
        #expect(stores.receipts.waiting == 1 && stores.questions.waiting(keys: keys.list).count == 1)
    }

    // MARK: Links, results, profiles

    @Test func linksComeBackAndNothingElseIsOne() throws {
        for link in [AppLink.questions, .question(byte(0x5A))] {
            #expect(AppLink(try #require(link.url)) == link)
        }
        for text in [
            "yebisu-phone://question/12", "yebisu-phone://question", "yebisu-phone://pair#t=1&fp=2", "https://question/",
            "yebisu-phone://answer/\(String(repeating: "5a", count: 16))", "yebisu-phone:",
            "yebisu-phone://question/\(String(repeating: "5A", count: 16))",
        ] {
            #expect(AppLink(try #require(URL(string: text))) == nil, "\(text)")
        }
    }

    @Test func onlyAnEndThePersonMustKnowBecomesANotice() throws {
        #expect(NoticeContent.result(AnswerReport(.decided(.applied)), for: byte(1)) == nil)
        for end in [AnswerReport.End.notSent, .undecided, .decided(.closed(.answered)), .unsigned(.needsUnlock)] {
            let result = try #require(NoticeContent.result(AnswerReport(end), for: byte(1)))
            #expect(result.id == "bell.result.\(String(repeating: "01", count: 16))")
            #expect(!result.content.title.isEmpty && !result.content.body.isEmpty)
            // A tap opens the question; nothing in it can answer.
            let ticket = NoticeTicket(userInfo: result.content.userInfo)
            #expect(ticket.question == byte(1) && ticket.card == nil)
            #expect(result.content.category.actions == [.open])
        }
    }

    @Test func theProfileNamesTheServiceThatSends() {
        func profile(_ word: String) -> Data {
            let list = """
                <?xml version="1.0" encoding="UTF-8"?>
                <plist version="1.0"><dict><key>Entitlements</key><dict><key>aps-environment</key><string>\(word)</string></dict></dict></plist>
                """
            return Data([0x30, 0x82, 0x00, 0xFF]) + Data(list.utf8) + Data([0xA0, 0x82, 0x01])
        }
        #expect(PushTokens.Environment(profile: profile("development")) == .development)
        #expect(PushTokens.Environment(profile: profile("production")) == .production)
        #expect(PushTokens.Environment(profile: nil) == .production)
        #expect(PushTokens.Environment(profile: Data("<?xml broken".utf8)) == .production)
    }
}
