import UIKit

/// Something to tap that is not the text view, as another field or a button would be.
final class TapPad: UIView {
    var touched: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .tertiarySystemBackground
        accessibilityIdentifier = "probe.pad"
    }

    required init?(coder: NSCoder) { nil }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        let time = touches.first.map { ($0.timestamp * 1000).rounded() } ?? 0
        Recorder.shared.write("touchesBegan", ["timestamp": time], calls: true)
        touched?()
        super.touchesBegan(touches, with: event)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        Recorder.shared.write("touchesEnded")
        super.touchesEnded(touches, with: event)
    }
}
