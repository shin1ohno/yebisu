import BellKit
import SwiftUI

/// Whether questions reach this device while the app is closed: the last push, the
/// tokens, the receipts the hub has not got yet, and what is wrong.
struct DeliveryScreen: View {
    @Environment(AppState.self) private var state
    @Environment(\.scenePhase) private var phase

    var body: some View {
        List {
            if let delivery = state.delivery {
                lastPush(delivery)
                registration(delivery)
                Section {
                    PermissionRows(permissions: delivery.permissions)
                    Button(Strings.openSettings, systemImage: "gear", action: NoticePermissions.openSettings)
                } header: {
                    Text(verbatim: Strings.notices)
                } footer: {
                    PermissionHints(permissions: delivery.permissions)
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle(Strings.delivery)
        .navigationBarTitleDisplayMode(.inline)
        .refreshable {
            await state.refresh()
            await state.loadDelivery()
        }
        .task(id: phase) { if phase == .active { await state.loadDelivery() } }
    }

    private func lastPush(_ delivery: AppState.Delivery) -> some View {
        Section {
            if let push = delivery.lastPush {
                LabeledContent(Strings.lastPush) { Moment(date: push) }.accessibilityIdentifier(QA.lastPush)
                LabeledContent(Strings.delay, value: delivery.lastPushDelayMs.map(Age.length) ?? Strings.unknown)
                LabeledContent(Strings.opened, value: delivery.lastPushOpened ? Strings.openedYes : Strings.openedNo)
                if !delivery.lastPushOpened {
                    Text(verbatim: Strings.openedNoHint).font(.footnote).foregroundStyle(.orange)
                }
            } else {
                LabeledContent(Strings.lastPush, value: Strings.none).accessibilityIdentifier(QA.lastPush)
            }
        } footer: {
            Text(verbatim: Strings.testHint)
        }
    }

    private func registration(_ delivery: AppState.Delivery) -> some View {
        Section(Strings.registration) {
            LabeledContent(Strings.alertToken, value: delivery.hasAlertToken ? Strings.tokenYes : Strings.tokenNo)
            LabeledContent(Strings.activityToken, value: delivery.hasActivityToken ? Strings.tokenYes : Strings.tokenNo)
            LabeledContent(Strings.registeredAt) {
                if let date = delivery.registered { Moment(date: date) } else { Text(verbatim: Strings.none) }
            }
            LabeledContent(Strings.receiptsWaiting, value: Strings.count(delivery.receiptsWaiting))
            LabeledContent(Strings.lastProblem, value: delivery.problem ?? Strings.noProblem)
        }
    }
}

/// A moment by this device's clock, and how long ago it was.
private struct Moment: View {
    let date: Date

    var body: some View {
        TimelineView(.everyMinute) { _ in
            let ago = max(0, -date.timeIntervalSinceNow)
            VStack(alignment: .trailing, spacing: 2) {
                Text(date, format: .dateTime.month().day().hour().minute().second())
                Text(verbatim: Age.words(UInt64(ago) * 1_000)).font(.footnote)
            }
        }
    }
}
