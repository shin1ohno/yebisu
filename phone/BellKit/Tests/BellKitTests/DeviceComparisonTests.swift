#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

/// A hub that was taken over changes the list while the person compares digits.
struct DeviceComparisonTests {
    private static func device(_ number: UInt8, key: UInt8, name: String = "iPad") throws -> WaitingDevice {
        let point = { (byte: UInt8) in
            let key = try P256.Signing.PrivateKey(rawRepresentation: Data(repeating: byte, count: 32))
            return Base64URL.encode(key.publicKey.x963Representation)
        }
        let id: DeviceId = byte(number)
        let entry: [String: Any] = [
            "device": id.hex, "name": name, "kind": "tablet", "seal": try point(3), "paired_ms": start,
            "keys": ["everyday": try point(key), "presence": try point(2)],
        ]
        return try JSONDecoder().decode(WaitingDevice.self, from: JSONSerialization.data(withJSONObject: entry))
    }

    private static func comparison(_ devices: [WaitingDevice]) -> DeviceComparison {
        var comparison = DeviceComparison()
        comparison.take(devices, hub: Sample.host)
        return comparison
    }

    @Test func otherKeysForAComparedDeviceCannotBeVouchedFor() throws {
        let (own, forged) = try (Self.device(1, key: 1), Self.device(1, key: 9))
        var list = Self.comparison([own])
        let pressed = list.rows[0]
        #expect(pressed.digits == own.keys.check(hub: Sample.host))
        #expect(try list.compared(pressed) == own)
        list.take([forged], hub: Sample.host)
        // The screen still shows what the person compared, without the button.
        #expect(list.rows.map(\.digits) == [pressed.digits] && list.rows[0].state == .changed)
        #expect(throws: DeviceComparison.Changed()) { try list.compared(pressed) }
        #expect(throws: DeviceComparison.Changed()) { try list.compared(list.rows[0]) }
        // It does not become true again because the hub goes back to them.
        list.take([own], hub: Sample.host)
        #expect(list.rows.count == 1 && list.rows[0].state == .changed)
    }

    @Test func aDeviceThatWasAwayKeepsItsKeys() throws {
        var list = Self.comparison([try Self.device(1, key: 1)])
        list.take([], hub: Sample.host)
        #expect(list.rows.map(\.state) == [.gone])
        #expect(throws: DeviceComparison.Changed()) { try list.compared(list.rows[0]) }
        list.renew()
        #expect(list.rows.isEmpty)
        list.take([try Self.device(1, key: 9)], hub: Sample.host)
        #expect(list.rows.map(\.state) == [.changed])
    }

    @Test func rowsKeepTheirPlacesUntilThePersonLooksAnew() throws {
        let (one, two, three) = try (Self.device(1, key: 1), Self.device(2, key: 4), Self.device(3, key: 5))
        var list = Self.comparison([one, two])
        list.take([three, two], hub: Sample.host)
        #expect(list.rows.map(\.device.device) == [one.device, two.device, three.device])
        #expect(list.rows.map(\.state) == [.gone, .waits, .waits])
        // Another name for the same keys changes nothing on the screen.
        list.take([try Self.device(2, key: 4, name: "x"), one], hub: Sample.host)
        #expect(list.rows.map(\.state) == [.waits, .waits, .gone] && list.rows[1].device.name == "iPad")
        list.renew()
        list.finish(list.rows[0])
        #expect(list.rows.map(\.device.device) == [two.device])
    }

    @Test func twoEntriesForOneDeviceAreNoChoice() throws {
        let list = Self.comparison([try Self.device(1, key: 1), try Self.device(1, key: 9)])
        #expect(list.rows.map(\.state) == [.changed])
    }
}
