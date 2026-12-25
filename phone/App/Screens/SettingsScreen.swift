import BellKit
import SwiftUI
import UIKit

/// The paired hub and its hosts, this device, the watch, what iOS allows, and the
/// way out.
struct SettingsScreen: View {
    @Environment(AppState.self) private var state
    @Environment(Drafts.self) private var drafts
    @State private var isAsking = false
    @State private var isUnpairing = false
    @State private var problem: String?

    var body: some View {
        List {
            if case let .paired(hub) = state.pairing {
                hosts(hub)
                Section {
                    LabeledContent(Strings.deviceNumber) {
                        Text(verbatim: number(hub)).font(.body.monospaced())
                    }
                    if let digits = hub.keyCheck { KeyCheckRow(digits: digits) }
                    NavigationLink(value: AppState.Route.devices) {
                        LabeledContent(Strings.waitingDevices, value: Strings.devices(state.waitingDevices.count))
                    }
                } header: {
                    Text(verbatim: Strings.thisDevice)
                } footer: {
                    Text(verbatim: Strings.deviceNumberHint)
                }
            }
            if UIDevice.current.userInterfaceIdiom == .phone { WatchSection() }
            NoticeSection()
            Section {
                NavigationLink(value: AppState.Route.delivery) {
                    Label(Strings.deliveryPage, systemImage: "checkmark.message")
                }
                .accessibilityIdentifier(QA.delivery)
            }
            Section {
                NavigationLink(value: AppState.Route.pairing) { Text(verbatim: Strings.otherHub) }
                Button(Strings.unpair, role: .destructive) { isAsking = true }
                    .disabled(isUnpairing)
                    .accessibilityIdentifier(QA.unpair)
                    .confirmationDialog(Strings.unpairQuestion, isPresented: $isAsking, titleVisibility: .visible) {
                        Button(Strings.unpair, role: .destructive, action: unpair)
                    } message: {
                        Text(verbatim: Strings.unpairDetail)
                    }
                if let problem { Text(verbatim: problem).font(.footnote).foregroundStyle(.red) }
            }
        }
        .navigationTitle(Strings.settings)
        .navigationBarTitleDisplayMode(.inline)
    }

    private func hosts(_ hub: PairedHub) -> some View {
        Section(Strings.hosts) {
            LabeledContent(Strings.hub, value: state.inbox.hosts.first { $0.host == hub.hub }?.name ?? String(hub.hub.hex.prefix(8)))
            LabeledContent(Strings.connectionTitle, value: Strings.connection(state.status))
            ForEach(hub.addresses.addresses, id: \.self) { address in
                LabeledContent(Strings.address) {
                    Text(verbatim: address.replacingOccurrences(of: "https://", with: "")).textSelection(.enabled)
                }
            }
            ForEach(state.inbox.hosts.filter { $0.host != hub.hub }) { host in
                LabeledContent(host.name, value: host.reachable ? Strings.connected : Strings.notConnected)
            }
        }
    }

    /// Enough of the identifier to find the device at the host.
    private func number(_ hub: PairedHub) -> String { String(hub.device.hex.prefix(8)) }

    private func unpair() {
        guard case let .paired(hub) = state.pairing else { return }
        isUnpairing = true
        problem = nil
        Task {
            defer { isUnpairing = false }
            do {
                let isKnownThere = try await state.unpair()
                drafts.forgetAll()
                // This page is gone by now.
                if !isKnownThere { drafts.message = Strings.unpairedHereOnly(number(hub)) }
            } catch {
                problem = Strings.problem(error)
            }
        }
    }
}

/// What iOS lets this app show, and how to change it. Only the person can.
private struct NoticeSection: View {
    @Environment(AppState.self) private var state
    @Environment(\.scenePhase) private var phase
    @State private var permissions: NoticePermissions?

    var body: some View {
        Section {
            if let permissions {
                PermissionRows(permissions: permissions)
                if permissions.alerts == .notAsked {
                    Button(Strings.allowNotices) {
                        Task {
                            await NoticePermissions.ask()
                            await look()
                        }
                    }
                }
            }
            Button(Strings.openSettings, systemImage: "gear", action: NoticePermissions.openSettings)
        } header: {
            Text(verbatim: Strings.notices)
        } footer: {
            PermissionHints(permissions: permissions)
        }
        // Also when the person comes back from the system's settings.
        .task(id: phase) { if phase == .active { await look() } }
    }

    private func look() async {
        permissions = state.scene == nil ? await NoticePermissions.current() : .sample
    }
}

/// What to change so that the exact words of a question can be read on the Lock
/// Screen. iOS tells an app about previews and the scheduled summary, but not
/// whether it rewrites the app's notices, so that hint is always there.
struct PermissionHints: View {
    /// `nil` while they are not known.
    let permissions: NoticePermissions?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: Strings.previewHint)
            if permissions?.summary == true { Text(verbatim: Strings.scheduledHint) }
            Text(verbatim: Strings.summaryHint)
            if UIDevice.current.userInterfaceIdiom == .phone { Text(verbatim: Strings.watchHint) }
        }
    }
}

/// The settings of iOS that decide whether a question is seen in time.
struct PermissionRows: View {
    let permissions: NoticePermissions

    var body: some View {
        row(Strings.noticesAllowed, Strings.alerts(permissions.alerts), isGood: permissions.alerts == .allowed)
        row(Strings.timeSensitive, Strings.onOff(permissions.timeSensitive), isGood: permissions.timeSensitive)
        row(Strings.lockScreen, Strings.onOff(permissions.lockScreen), isGood: permissions.lockScreen)
        row(Strings.previewsTitle, Strings.previews(permissions.previews), isGood: permissions.previews == .always)
        row(Strings.scheduledSummary, Strings.onOff(permissions.summary), isGood: !permissions.summary)
    }

    private func row(_ name: String, _ value: String, isGood: Bool) -> some View {
        LabeledContent {
            HStack(spacing: 6) {
                Text(verbatim: value)
                Image(systemName: isGood ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                    .foregroundStyle(isGood ? .green : .orange)
                    .accessibilityLabel(Text(verbatim: isGood ? "" : Strings.pleaseCheck))
            }
        } label: {
            Text(verbatim: name)
        }
        .accessibilityElement(children: .combine)
    }
}
