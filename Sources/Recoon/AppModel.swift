import AppKit
import AVFoundation
import RecoonKit

struct DisplayChoice: Identifiable, Hashable {
    let id: CGDirectDisplayID
    let name: String
}

@MainActor
final class AppModel: ObservableObject {
    enum Phase: Equatable {
        case idle, countdown(Int), recording, paused, saving
        var isLive: Bool { self == .recording || self == .paused }
    }

    @Published private(set) var phase = Phase.idle { didSet { onPhase?(phase) } }
    @Published private(set) var elapsed = 0.0
    @Published var problem: String?
    @Published private(set) var recent: [URL] = []
    @Published private(set) var displays: [DisplayChoice] = []
    @Published private(set) var cameras: [AVCaptureDevice] = []
    @Published private(set) var microphones: [AVCaptureDevice] = []
    @Published private(set) var screenAllowed = false
    @Published private(set) var cameraAllowed = false
    @Published private(set) var microphoneAllowed = false

    @Published var displayID: CGDirectDisplayID = CGMainDisplayID() { didSet { placeCamera() } }
    @Published var cameraOn: Bool { didSet { save(cameraOn, "cameraOn"); updateCamera() } }
    @Published var cameraID: String { didSet { save(cameraID, "cameraID"); updateCamera() } }
    @Published var cameraSize: CameraSize { didSet { save(cameraSize.rawValue, "cameraSize"); camera.setSize(cameraSize) } }
    @Published var mirrored: Bool { didSet { save(mirrored, "mirrored"); camera.setMirrored(mirrored) } }
    @Published var microphoneOn: Bool { didSet { save(microphoneOn, "microphoneOn") } }
    @Published var microphoneID: String { didSet { save(microphoneID, "microphoneID") } }
    @Published var systemAudio: Bool { didSet { save(systemAudio, "systemAudio") } }
    @Published var fps: Int { didSet { save(fps, "fps") } }

    var onPhase: ((Phase) -> Void)?
    var onFinished: ((RecordingResult) -> Void)?

    private let camera = CameraPanel()
    private var recorder: Recorder?
    private var ticker: Timer?
    private var awake: NSObjectProtocol?
    private var countdown: Task<Void, Never>?

    static let folder = FileManager.default.urls(for: .moviesDirectory, in: .userDomainMask)[0]
        .appending(path: "Recoon", directoryHint: .isDirectory)

    init() {
        let d = UserDefaults.standard
        d.register(defaults: ["cameraOn": true, "cameraID": "", "cameraSize": "M", "mirrored": true,
                              "microphoneOn": true, "microphoneID": "", "systemAudio": true, "fps": 60])
        cameraOn = d.bool(forKey: "cameraOn")
        cameraID = d.string(forKey: "cameraID") ?? ""
        cameraSize = CameraSize(rawValue: d.string(forKey: "cameraSize") ?? "M") ?? .medium
        mirrored = d.bool(forKey: "mirrored")
        microphoneOn = d.bool(forKey: "microphoneOn")
        microphoneID = d.string(forKey: "microphoneID") ?? ""
        systemAudio = d.bool(forKey: "systemAudio")
        fps = d.integer(forKey: "fps") == 30 ? 30 : 60

        camera.setSize(cameraSize)
        camera.onSizeChange = { [weak self] size in self?.cameraSize = size }
        refresh()
        placeCamera()
        updateCamera()
        for name in [AVCaptureDevice.wasConnectedNotification, AVCaptureDevice.wasDisconnectedNotification,
                     NSApplication.didChangeScreenParametersNotification, NSApplication.didBecomeActiveNotification] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.refresh() }
            }
        }
    }

    private func save(_ value: Any, _ key: String) { UserDefaults.standard.set(value, forKey: key) }

    func refresh() {
        displays = NSScreen.screens.map { DisplayChoice(id: $0.displayID, name: $0.localizedName) }
        if !displays.contains(where: { $0.id == displayID }) { displayID = CGMainDisplayID() }
        cameras = Devices.cameras
        microphones = Devices.microphones
        if !cameras.contains(where: { $0.uniqueID == cameraID }), let c = Devices.camera(nil) { cameraID = c.uniqueID }
        if !microphones.contains(where: { $0.uniqueID == microphoneID }), let m = Devices.microphone(nil) { microphoneID = m.uniqueID }
        screenAllowed = CGPreflightScreenCaptureAccess()
        microphoneAllowed = AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
        let camera = AVCaptureDevice.authorizationStatus(for: .video) == .authorized
        if camera != cameraAllowed { cameraAllowed = camera; updateCamera() }
        let files = (try? FileManager.default.contentsOfDirectory(
            at: Self.folder, includingPropertiesForKeys: [.creationDateKey], options: .skipsHiddenFiles)) ?? []
        recent = files.filter { $0.pathExtension == "mp4" }
            .sorted { $0.lastPathComponent > $1.lastPathComponent }.prefix(3).map { $0 }
    }

    // MARK: Access

    func allowScreen() {
        if !CGRequestScreenCaptureAccess() { openSettings("Privacy_ScreenCapture") }
        refresh()
    }

    func allow(_ type: AVMediaType) {
        if AVCaptureDevice.authorizationStatus(for: type) == .notDetermined {
            AVCaptureDevice.requestAccess(for: type) { _ in Task { @MainActor in self.refresh() } }
        } else {
            openSettings(type == .video ? "Privacy_Camera" : "Privacy_Microphone")
        }
    }

    private func openSettings(_ pane: String) {
        NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?\(pane)")!)
    }

    // MARK: Camera

    var screen: NSScreen { NSScreen.screens.first { $0.displayID == displayID } ?? NSScreen.main ?? NSScreen.screens[0] }

    private func placeCamera() { camera.place(on: screen) }

    private func updateCamera() {
        if cameraOn, cameraAllowed, let device = Devices.camera(cameraID) {
            camera.start(device: device, mirrored: mirrored)
            camera.orderFrontRegardless()
        } else {
            camera.orderOut(nil)
            camera.stop()
        }
        if phase.isLive, let recorder {
            let windows = ownWindows
            Task { try? await recorder.show(ownWindows: windows) }
        }
    }

    private var ownWindows: [CGWindowID] { camera.isVisible ? [camera.windowID] : [] }

    // MARK: Recording

    func toggle() {
        switch phase {
        case .idle: begin()
        case .countdown: cancelCountdown()
        case .recording, .paused: Task { await stop() }
        case .saving: break
        }
    }

    func togglePause() {
        if phase == .recording { recorder?.pause(); phase = .paused }
        else if phase == .paused { recorder?.resume(); phase = .recording }
    }

    private func begin() {
        refresh()
        problem = nil
        guard screenAllowed else { return allowScreen() }
        if let free = try? Self.folder.deletingLastPathComponent().resourceValues(
            forKeys: [.volumeAvailableCapacityForImportantUsageKey]).volumeAvailableCapacityForImportantUsage, free < 2_000_000_000 {
            problem = "Less than 2 GB is free on this Mac. Free some space, then record."
            return
        }
        countdown = Task {
            for n in [3, 2, 1] {
                phase = .countdown(n)
                try? await Task.sleep(for: .seconds(1))
                if Task.isCancelled { return }
            }
            await start()
        }
    }

    private func cancelCountdown() {
        countdown?.cancel()
        phase = .idle
    }

    private func start() async {
        do {
            try FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
            let stamp = DateFormatter()
            stamp.locale = Locale(identifier: "en_US_POSIX")
            stamp.dateFormat = "yyyy-MM-dd 'at' HH.mm.ss"
            var options = RecorderOptions(
                displayID: displayID, outputURL: Self.folder.appending(path: "Recoon \(stamp.string(from: .now)).mp4"))
            options.fps = fps
            options.systemAudio = systemAudio
            if microphoneOn, microphoneAllowed { options.microphoneID = Devices.microphone(microphoneID)?.uniqueID }
            options.ownWindowsInPicture = ownWindows

            let recorder = Recorder(options: options)
            recorder.onInterrupted = { [weak self] _ in Task { @MainActor in await self?.stop() } }
            try await recorder.start()
            self.recorder = recorder
            awake = ProcessInfo.processInfo.beginActivity(
                options: [.userInitiated, .idleDisplaySleepDisabled], reason: "Recording the screen")
            elapsed = 0
            phase = .recording
            ticker = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
                Task { @MainActor in self?.elapsed = self?.recorder?.elapsed ?? 0 }
            }
        } catch {
            problem = "Recording did not start. \(error.localizedDescription)"
            phase = .idle
        }
    }

    func stop(discard: Bool = false) async {
        guard phase.isLive, let recorder else { return }
        phase = .saving
        ticker?.invalidate()
        do {
            let result = try await recorder.stop()
            if discard {
                try FileManager.default.trashItem(at: result.url, resultingItemURL: nil)
            } else {
                onFinished?(result)
            }
        } catch {
            problem = error.localizedDescription
        }
        self.recorder = nil
        if let awake { ProcessInfo.processInfo.endActivity(awake) }
        awake = nil
        phase = .idle
        refresh()
    }
}

extension NSScreen {
    var displayID: CGDirectDisplayID {
        (deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID) ?? CGMainDisplayID()
    }
}

func clock(_ seconds: Double) -> String {
    let s = Int(seconds)
    return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
                     : String(format: "%02d:%02d", s / 60, s % 60)
}
