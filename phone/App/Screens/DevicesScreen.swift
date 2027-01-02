import BellKit
import SwiftUI

/// New devices that the hosts behind the hub do not accept before a known device
/// vouches for them.
///
/// The person compares what the new device shows in its own settings. The name comes
/// from the new device and the number from the hub; only the digits of the keys show
/// that nobody in between has put in keys of its own. `DeviceComparison` keeps the
/// rows still meanwhile.
struct DevicesScreen: View {
    @Environment(AppState.self) private var state
    @State private var signing: DeviceComparison.Row.ID?
    @State private var problem: String?
    @State private var accepted: String?

    var body: some View {
        List {
            if let accepted {
                Section { Label(Strings.deviceAccepted(accepted), systemImage: "checkmark.circle").foregroundStyle(.green) }
            }
            if let problem {
                Section { Text(verbatim: problem).font(.footnote).foregroundStyle(.red) }
            }
            ForEach(state.comparison.rows) { row in
                if row.device.device == state.ownDevice { own } else { waiting(row) }
            }
            if state.comparison.rows.isEmpty {
                Section { Text(verbatim: Strings.noWaitingDevices).foregroundStyle(.secondary) }
            }
        }
        .navigationTitle(Strings.waitingDevices)
        .navigationBarTitleDisplayMode(.inline)
        .refreshable { await load() }
        .task { await load() }
    }

    /// At the person's own wish, so rows may move now, but not once the answer is
    /// there: by then the person may compare.
    private func load() async {
        state.comparison.renew()
        await state.loadWaitingDevices()
    }

    private var own: some View {
        Section { Label(Strings.ownDeviceWaits, systemImage: "hourglass") }
    }

    private func waiting(_ row: DeviceComparison.Row) -> some View {
        let device = row.device
        return Section {
            LabeledContent(Strings.deviceName) { Text(verbatim: device.name) }
            LabeledContent(Strings.deviceKind, value: Strings.kind(device.kind))
            LabeledContent(Strings.deviceNumber) { Text(verbatim: device.number).font(.body.monospaced()) }
            LabeledContent(Strings.pairedAt) { AgeText(sinceMs: device.pairedMs) }
            if !device.hosts.isEmpty {
                LabeledContent(Strings.waitingHosts) { Text(verbatim: device.hosts.joined(separator: "、")) }
            }
            KeyCheckRow(digits: row.digits)
            switch row.state {
            case .waits: acceptButton(row)
            case .changed: Label(Strings.deviceChanged, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
            case .gone: Text(verbatim: Strings.deviceGone).foregroundStyle(.secondary)
            }
        } footer: {
            Text(verbatim: Strings.compareDevice(device.number))
        }
    }

    private func acceptButton(_ row: DeviceComparison.Row) -> some View {
        Button { accept(row) } label: {
            HStack {
                Text(verbatim: Strings.acceptDevice)
                if signing == row.id { ProgressView() }
            }
        }
        .disabled(signing != nil)
        .accessibilityHint(Text(verbatim: Strings.presenceHint))
        .accessibilityIdentifier(QA.acceptDevice)
    }

    /// Face ID passes as soon as the owner looks at the screen, so the decision is
    /// the press on the button that stands below everything it is about.
    private func accept(_ row: DeviceComparison.Row) {
        signing = row.id
        (problem, accepted) = (nil, nil)
        Task {
            defer { signing = nil }
            do {
                try await state.endorse(row)
                accepted = row.device.name
            } catch {
                problem = Strings.problem(error)
            }
            await state.loadWaitingDevices()
        }
    }
}

/// The digits of a device's keys, large enough to compare.
struct KeyCheckRow: View {
    let digits: String

    var body: some View {
        LabeledContent(Strings.keyCheck) {
            Text(verbatim: digits).font(.subheadline.monospaced()).foregroundStyle(.primary).textSelection(.enabled)
        }
    }
}

/// Stands at the top of the questions while a device waits: until somebody vouches
/// for it, some hosts refuse its answers.
struct WaitingDevicesLabel: View {
    @Environment(AppState.self) private var state

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: isOwn ? Strings.thisDeviceWaits : Strings.devicesWait(state.waitingDevices.count))
                    .font(.subheadline.weight(.semibold))
                Text(verbatim: isOwn ? Strings.thisDeviceWaitsDetail : Strings.devicesWaitDetail)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: "person.badge.key").foregroundStyle(.orange)
        }
        .accessibilityElement(children: .combine)
    }

    /// Nothing can be done here then but to read where it can.
    private var isOwn: Bool { state.waitingDevices.allSatisfy { $0.device == state.ownDevice } }
}
