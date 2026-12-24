import SwiftUI

/// Pairs this device: the camera or a pasted code, then six digits. A
/// placeholder; part SCREENS writes it.
///
/// `state.pair(_:)` takes the text of the code, `state.pairingStep` tells how it
/// goes, and `state.pairing` becomes `.paired` at the end.
struct PairingScreen: View {
    @Environment(AppState.self) private var state

    var body: some View {
        switch state.pairingStep {
        case .idle: Text(Strings.notPaired)
        case .connecting: ProgressView()
        case let .digits(digits): Text(digits).font(.largeTitle.monospacedDigit())
        case let .failed(problem): Text(problem)
        }
    }
}
