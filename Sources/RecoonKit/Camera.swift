import AppKit
import AVFoundation

public enum CameraSize: String, CaseIterable, Identifiable {
    case small = "S", medium = "M", large = "L"
    public var id: String { rawValue }
    var points: NSSize {
        switch self {
        case .small: NSSize(width: 240, height: 135)
        case .medium: NSSize(width: 336, height: 189)
        case .large: NSSize(width: 480, height: 270)
        }
    }
}

/// The webcam in a small rectangle that floats above everything and can be dragged anywhere.
/// It is a real window on the recorded screen, so the video shows exactly what you see.
public final class CameraPanel: NSPanel {
    private let session = AVCaptureSession()
    private let sessionQueue = DispatchQueue(label: "co.velofy.recoon.camera")
    private let preview: AVCaptureVideoPreviewLayer
    private var size = CameraSize.medium
    public var onSizeChange: ((CameraSize) -> Void)?

    public init() {
        preview = AVCaptureVideoPreviewLayer(session: session)
        super.init(contentRect: NSRect(origin: .zero, size: CameraSize.medium.points),
                   styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        level = .statusBar
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        isMovableByWindowBackground = true
        hidesOnDeactivate = false
        isReleasedWhenClosed = false
        backgroundColor = .clear
        isOpaque = false
        hasShadow = true
        title = "Recoon Camera"

        let view = CameraView(preview: preview)
        view.onDoubleClick = { [weak self] in self?.cycleSize() }
        contentView = view
    }

    public var windowID: CGWindowID { CGWindowID(windowNumber) }

    public func start(device: AVCaptureDevice, mirrored: Bool) {
        sessionQueue.async { [session, preview] in
            session.beginConfiguration()
            session.inputs.forEach(session.removeInput)
            if let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input) {
                session.addInput(input)
            }
            session.sessionPreset = session.canSetSessionPreset(.hd1920x1080) ? .hd1920x1080 : .high
            session.commitConfiguration()
            if !session.isRunning { session.startRunning() }
            DispatchQueue.main.async { Self.mirror(preview, mirrored) }
        }
    }

    public func stop() {
        sessionQueue.async { [session] in if session.isRunning { session.stopRunning() } }
    }

    public func setMirrored(_ on: Bool) { Self.mirror(preview, on) }

    private static func mirror(_ preview: AVCaptureVideoPreviewLayer, _ on: Bool) {
        guard let c = preview.connection, c.isVideoMirroringSupported else { return }
        c.automaticallyAdjustsVideoMirroring = false
        c.isVideoMirrored = on
    }

    /// Resizes around the corner nearest to the edge of the screen, so it never slides off.
    public func setSize(_ new: CameraSize) {
        size = new
        var f = frame
        let s = new.points
        if let v = screen?.visibleFrame {
            if f.midX > v.midX { f.origin.x = f.maxX - s.width }
            if f.midY > v.midY { f.origin.y = f.maxY - s.height }
        }
        f.size = s
        setFrame(f, display: true)
    }

    public func place(on screen: NSScreen) {
        let v = screen.visibleFrame
        setFrameOrigin(NSPoint(x: v.minX + 28, y: v.minY + 28))
    }

    private func cycleSize() {
        let all = CameraSize.allCases
        let next = all[(all.firstIndex(of: size)! + 1) % all.count]
        setSize(next)
        onSizeChange?(next)
    }
}

private final class CameraView: NSView {
    var onDoubleClick: (() -> Void)?
    private let preview: AVCaptureVideoPreviewLayer

    init(preview: AVCaptureVideoPreviewLayer) {
        self.preview = preview
        super.init(frame: NSRect(origin: .zero, size: CameraSize.medium.points))
        wantsLayer = true
        layer!.backgroundColor = NSColor.black.cgColor
        layer!.cornerRadius = 12
        layer!.cornerCurve = .continuous
        layer!.masksToBounds = true
        layer!.borderWidth = 2
        layer!.borderColor = NSColor.white.withAlphaComponent(0.9).cgColor
        preview.videoGravity = .resizeAspectFill
        preview.zPosition = -1
        layer!.addSublayer(preview)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        preview.frame = bounds
        CATransaction.commit()
    }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 { onDoubleClick?() } else { window?.performDrag(with: event) }
    }
}
