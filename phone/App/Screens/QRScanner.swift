@preconcurrency import AVFoundation
import SwiftUI
import UIKit

/// The camera, reading the first QR code it sees. It tells why when there is no
/// camera, as in the Simulator, or when the person has declined it.
struct QRScanner: UIViewControllerRepresentable {
    let onCode: @MainActor (String) -> Void
    let onProblem: @MainActor (String) -> Void

    /// Whether the camera can start without asking the person.
    static var isAllowed: Bool { AVCaptureDevice.authorizationStatus(for: .video) == .authorized }

    func makeUIViewController(context: Context) -> ScannerController {
        ScannerController(onCode: onCode, onProblem: onProblem)
    }

    func updateUIViewController(_ controller: ScannerController, context: Context) {}
}

// The delegate is called on the main queue (`queue: .main`); the preconcurrency
// conformance checks that at run time.
final class ScannerController: UIViewController, @preconcurrency AVCaptureMetadataOutputObjectsDelegate {
    private let onCode: @MainActor (String) -> Void
    private let onProblem: @MainActor (String) -> Void
    private let session = AVCaptureSession()
    private let output = AVCaptureMetadataOutput()
    /// The camera is opened, started and stopped here, one after another: each of
    /// these blocks until it is done.
    private let queue = DispatchQueue(label: "com.shin1ohno.yebisu.phone.scanner", qos: .userInitiated)
    private var preview: AVCaptureVideoPreviewLayer?
    private var rotation: AVCaptureDevice.RotationCoordinator?
    private var hasReported = false
    private var hasLeft = false

    init(onCode: @escaping @MainActor (String) -> Void, onProblem: @escaping @MainActor (String) -> Void) {
        self.onCode = onCode
        self.onProblem = onProblem
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        Task { await setUp() }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview?.frame = view.bounds
        turn()
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        hasLeft = true
        stop()
    }

    private func setUp() async {
        guard await AVCaptureDevice.requestAccess(for: .video) else { return onProblem(Strings.cameraDenied) }
        guard !hasLeft else { return }
        let (session, output) = (session, output)
        let isConnected = await withCheckedContinuation { done in
            queue.async { done.resume(returning: Self.connect(session, to: output)) }
        }
        guard isConnected else { return onProblem(Strings.noCamera) }
        guard !hasLeft else { return }
        output.setMetadataObjectsDelegate(self, queue: .main)
        // Only an output that belongs to a session knows what it can read.
        output.metadataObjectTypes = [.qr]

        let preview = AVCaptureVideoPreviewLayer(session: session)
        preview.videoGravity = .resizeAspectFill
        preview.frame = view.bounds
        view.layer.addSublayer(preview)
        self.preview = preview
        if let camera = (session.inputs.first as? AVCaptureDeviceInput)?.device {
            rotation = AVCaptureDevice.RotationCoordinator(device: camera, previewLayer: preview)
            turn()
        }
        queue.async { session.startRunning() }
    }

    private nonisolated static func connect(_ session: AVCaptureSession, to output: AVCaptureMetadataOutput) -> Bool {
        guard let camera = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: camera),
              session.canAddInput(input)
        else { return false }
        session.addInput(input)
        guard session.canAddOutput(output) else { return false }
        session.addOutput(output)
        return true
    }

    /// An iPad is often held in landscape.
    private func turn() {
        guard let angle = rotation?.videoRotationAngleForHorizonLevelPreview, let connection = preview?.connection,
              connection.isVideoRotationAngleSupported(angle)
        else { return }
        connection.videoRotationAngle = angle
    }

    private func stop() {
        let session = session
        queue.async { session.stopRunning() }
    }

    func metadataOutput(
        _ output: AVCaptureMetadataOutput, didOutput metadataObjects: [AVMetadataObject], from connection: AVCaptureConnection
    ) {
        guard !hasReported,
              let code = metadataObjects.compactMap({ $0 as? AVMetadataMachineReadableCodeObject }).first?.stringValue
        else { return }
        hasReported = true
        stop()
        onCode(code)
    }
}
