import BellKit
import SwiftUI

/// Pairs this device with a hub: the camera or a pasted code, then six digits that
/// the person compares and confirms at the host.
///
/// Leaving the page does not stop a pairing that runs; only its button does.
struct PairingScreen: View {
    @Environment(AppState.self) private var state

    var body: some View {
        Group {
            switch state.pairingStep {
            case .idle: CodeForm()
            case .connecting: connecting
            case let .digits(digits): DigitsView(digits: digits, cancel: state.cancelPairing)
            case let .failed(problem): failed(problem)
            }
        }
        .navigationTitle(Strings.pairing)
        .navigationBarTitleDisplayMode(.inline)
        .sensoryFeedback(trigger: state.pairingStep) { _, step in
            switch step {
            case .digits: .success
            case .failed: .error
            case .idle, .connecting: nil
            }
        }
    }

    private var connecting: some View {
        ScrollView {
            VStack(spacing: 20) {
                ProgressView(Strings.connecting)
                Text(verbatim: Strings.localNetwork).font(.footnote).foregroundStyle(.secondary)
                Button(Strings.cancel, role: .cancel, action: state.cancelPairing).buttonStyle(.bordered)
                    .accessibilityIdentifier(QA.cancelPairing)
            }
            .padding()
            .frame(maxWidth: 480)
            .frame(maxWidth: .infinity)
        }
    }

    private func failed(_ problem: String) -> some View {
        ContentUnavailableView {
            Label(Strings.pairingFailed, systemImage: "xmark.octagon")
        } description: {
            Text(verbatim: problem)
        } actions: {
            Button(Strings.retry, action: state.cancelPairing).buttonStyle(.borderedProminent)
        }
    }
}

/// Takes the code, from the camera or from a pasted link.
private struct CodeForm: View {
    @Environment(AppState.self) private var state
    @State private var code = ""
    @State private var isScanning = false
    @State private var cameraProblem: String?

    var body: some View {
        Form {
            Section {
                if state.pairing == .lost {
                    Label(Strings.lost, systemImage: "iphone.slash").foregroundStyle(.orange)
                } else if case .paired = state.pairing {
                    Label(Strings.replacesPairing, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                }
                Text(verbatim: Strings.pairIntro)
            }
            Section {
                if isScanning {
                    QRScanner(onCode: pair) { problem in
                        cameraProblem = problem
                        isScanning = false
                    }
                    .frame(height: 300)
                    .listRowInsets(EdgeInsets())
                    .accessibilityLabel(Text(verbatim: Strings.viewfinder))
                } else {
                    Button(Strings.scan, systemImage: "qrcode.viewfinder") {
                        cameraProblem = nil
                        isScanning = true
                    }
                    .accessibilityIdentifier(QA.scan)
                }
                if let cameraProblem {
                    Text(verbatim: cameraProblem).font(.footnote).foregroundStyle(.red)
                }
            }
            Section {
                TextField(Strings.codePlaceholder, text: $code)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit { pair(code) }
                    .accessibilityLabel(Text(verbatim: Strings.pasteCode))
                    .accessibilityIdentifier(QA.code)
                // The system's own button asks nobody for the pasteboard.
                PasteButton(payloadType: String.self) { texts in
                    guard let text = texts.first else { return }
                    code = text
                    pair(text)
                }
                Button(Strings.pairWithCode) { pair(code) }
                    .disabled(code.isEmpty)
                    .accessibilityIdentifier(QA.pair)
            } header: {
                Text(verbatim: Strings.pasteCode)
            } footer: {
                Text(verbatim: Strings.pasteHint)
            }
            Section {} footer: { Text(verbatim: Strings.localNetwork) }
        }
        // The code lives for a minute, so the camera starts by itself once allowed.
        .onAppear { isScanning = QRScanner.isAllowed }
    }

    private func pair(_ text: String) {
        isScanning = false
        state.pair(text)
    }
}

private struct DigitsView: View {
    let digits: String
    let cancel: @MainActor () -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 24) {
                Text(verbatim: Strings.compareDigits).multilineTextAlignment(.center)
                Text(verbatim: "\(digits.prefix(3)) \(digits.suffix(3))")
                    .font(.system(.largeTitle, design: .monospaced).weight(.semibold))
                    .minimumScaleFactor(0.5)
                    .lineLimit(1)
                    // One by one: a number in the hundred thousands cannot be compared.
                    .accessibilityLabel(Text(verbatim: "\(Strings.digits) \(digits.map(String.init).joined(separator: " "))"))
                    .accessibilityIdentifier(QA.digits)
                Text(verbatim: Strings.otherDigits).font(.footnote).foregroundStyle(.secondary)
                ProgressView(Strings.waitingForHost)
                Button(Strings.cancel, role: .cancel, action: cancel).buttonStyle(.bordered)
                    .accessibilityIdentifier(QA.cancelPairing)
            }
            .padding()
            .frame(maxWidth: 480)
            .frame(maxWidth: .infinity)
        }
    }
}
