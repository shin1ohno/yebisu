import Foundation
import Synchronization
import Testing
@testable import BellKit

struct OriginRaceTests {
    private let time = VirtualTime()

    private struct Failed: Error {}

    @Test func addressesStartAQuarterOfASecondApart() async throws {
        let starts = Mutex<[Duration]>([])
        let (time, race) = (time, OriginRace(pace: time.pace))
        let ended = try await time.run {
            await race.run(["a", "b", "c"], within: .seconds(2)) { _ in
                starts.withLock { $0.append(time.now) }
                try await time.sleep(.seconds(60))
            }
        }
        guard case let .timedOut(failures, silent) = ended else {
            Issue.record("\(ended)")
            return
        }
        #expect(failures.isEmpty && silent == 3)
        #expect(starts.withLock { $0 } == [.zero, .milliseconds(250), .milliseconds(500)])
        #expect(time.now == .seconds(2))
    }

    @Test func oneRoundEndsWithEveryFailure() async throws {
        let race = OriginRace(pace: time.pace)
        let ended = try await time.run {
            await race.run(["a", "b"], within: .seconds(2)) { _ in throw Failed() }
        }
        guard case let .lost(failures) = ended else {
            Issue.record("\(ended)")
            return
        }
        #expect(failures.map(\.address) == ["a", "b"] && time.now == .zero)
    }

    @Test func aRaceInRoundsGoesOnUntilItsDeadline() async throws {
        let tries = Mutex(0)
        let race = OriginRace(pace: time.pace)
        let ended = try await time.run {
            await race.run(["a"], within: .seconds(10), rounds: .until(silence: .seconds(3))) { _ in
                tries.withLock { $0 += 1 }
                throw Failed()
            }
        }
        guard case let .timedOut(failures, silent) = ended else {
            Issue.record("\(ended)")
            return
        }
        // At 0, 0.5, 1.5, 3.5, 6.5 and 9.5 seconds.
        #expect(tries.withLock { $0 } == 6 && failures.count == 6 && silent == 0)
    }

    @Test func everyAddressIsTriedAgainAtItsOwnPace() async throws {
        let starts = Mutex<[String: [Duration]]>([:])
        let (time, race) = (time, OriginRace(pace: time.pace))
        let ended = try await time.run {
            await race.run(["dead", "silent", "slow", "late"], within: .seconds(15), rounds: .until(silence: .seconds(4))) { address in
                starts.withLock { $0[address, default: []].append(time.now) }
                switch address {
                case "silent": try await time.sleep(.seconds(60))
                // Fails after the next attempt has begun, which leads to no more.
                case "slow": try await time.sleep(.seconds(5))
                // Fails just in time, so its pause counts and not its silence.
                case "late": try await time.sleep(.milliseconds(3_900))
                default: break
                }
                throw Failed()
            }
        }
        guard case let .timedOut(_, silent) = ended else {
            Issue.record("\(ended)")
            return
        }
        let every4: [Duration] = [.zero, .seconds(4), .seconds(8), .seconds(12)]
        #expect(starts.withLock { $0 } == [
            "dead": [.zero, .milliseconds(500), .milliseconds(1_500), .milliseconds(3_500), .milliseconds(6_500), .milliseconds(9_500), .milliseconds(12_500)],
            "silent": every4, "slow": every4.map { $0 + .milliseconds(250) },
            "late": [.milliseconds(500), .milliseconds(4_900), .milliseconds(9_800)],
        ])
        // Four of the silent address, and two of the slow one that began after 10 s.
        #expect(silent == 5 && time.now == .seconds(15))
    }

    @Test func whatArrivedWhileTheDeviceSleptCounts() async throws {
        let (time, race) = (time, OriginRace(pace: time.pace))
        let ended = try await time.run {
            await race.run(["a"], within: .seconds(15), rounds: .until(silence: .seconds(4))) { _ in
                time.freeze(for: .seconds(3_600))
                return 7
            }
        }
        guard case .won("a", 7) = ended else {
            Issue.record("\(ended)")
            return
        }
    }

    @Test func cancellingTheCallerEndsTheRace() async throws {
        let (time, race) = (time, OriginRace(pace: time.pace))
        let cancelled = Mutex(false)
        try await time.run {
            let task = Task {
                await race.run(["a"], within: .seconds(60)) { _ in
                    do { try await time.sleep(.seconds(60)) } catch { cancelled.withLock { $0 = true } }
                }
            }
            try await time.sleep(.seconds(1))
            task.cancel()
            _ = await task.value
            // Long enough for the attempt to notice.
            try await time.sleep(.seconds(1))
        }
        #expect(time.now == .seconds(2) && cancelled.withLock { $0 })
    }

    @Test func theAddressThatAnsweredLastGoesFirst() throws {
        var book = AddressBook(["https://100.64.0.1:7444", "https://192.168.1.5:7444/", "http://10.0.0.1", "https://192.168.1.5:7444"])
        #expect(book.addresses == ["https://100.64.0.1:7444", "https://192.168.1.5:7444"])
        book.answered("https://192.168.1.5:7444")
        #expect(book.ordered == ["https://192.168.1.5:7444", "https://100.64.0.1:7444"])
        book.answered("https://10.9.9.9:1")
        #expect(book.lastGood == "https://192.168.1.5:7444")
        let saved = try JSONDecoder().decode(AddressBook.self, from: JSONEncoder().encode(book))
        #expect(saved == book)
        // The address that brought a list stays, listed or not.
        book.update(["https://10.0.0.2:7444", "https://[fd7a:115c:a1e0::1]:7444"], from: "https://192.168.1.5:7444")
        #expect(book.addresses == ["https://10.0.0.2:7444", "https://[fd7a:115c:a1e0::1]:7444", "https://192.168.1.5:7444"])
        book.update([], from: "https://10.0.0.2:7444")
        #expect(book.ordered == ["https://10.0.0.2:7444"])
        let many = AddressBook((0..<20).map { "https://10.0.0.\($0):7444" })
        #expect(many.addresses.count == AddressBook.limit)
    }

    @Test func onlyOriginsAreAddresses() {
        for bad in [
            "http://10.0.0.1:7444", "https://user@10.0.0.1", "https://10.0.0.1/pair", "https://10.0.0.1?x=1", "https://",
            "https://10.0.0.1#x", "10.0.0.1", "", "https://10.0.0.1:0", "https://" + String(repeating: "a", count: 300),
        ] {
            #expect(AddressBook.origin(bad) == nil, "\(bad)")
        }
        #expect(AddressBook.origin("HTTPS://pro-dev.local:7444/") == "https://pro-dev.local:7444")
    }
}
