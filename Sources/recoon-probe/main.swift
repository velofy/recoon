// Records for a few seconds without the interface, to check the engine from a terminal.
// usage: recoon-probe <seconds> <out.mp4> [--camera] [--mic] [--pause] [--fps N]
import AppKit
import AVFoundation
import RecoonKit

let args = CommandLine.arguments
guard args.count >= 3, let seconds = Double(args[1]) else {
    print("usage: recoon-probe <seconds> <out.mp4> [--camera] [--mic] [--pause] [--fps N]")
    exit(2)
}
print("access: screen=\(CGPreflightScreenCaptureAccess()) camera=\(AVCaptureDevice.authorizationStatus(for: .video).rawValue) mic=\(AVCaptureDevice.authorizationStatus(for: .audio).rawValue) (3 = granted)")
guard CGPreflightScreenCaptureAccess() else { exit(3) }

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
app.finishLaunching()

Task { @MainActor in
    do {
        var options = RecorderOptions(displayID: CGMainDisplayID(), outputURL: URL(fileURLWithPath: args[2]))
        if let i = args.firstIndex(of: "--fps"), let fps = Int(args[i + 1]) { options.fps = fps }
        let panel = CameraPanel()
        if args.contains("--camera"), let camera = Devices.camera(nil) {
            panel.place(on: NSScreen.main!)
            panel.orderFrontRegardless()
            panel.start(device: camera, mirrored: true)
            options.ownWindowsInPicture = [panel.windowID]
            try await Task.sleep(for: .seconds(2))
        }
        if args.contains("--mic") { options.microphoneID = Devices.microphone(nil)?.uniqueID }
        let recorder = Recorder(options: options)
        try await recorder.start()
        if args.contains("--pause") {
            try await Task.sleep(for: .seconds(seconds / 2))
            recorder.pause()
            try await Task.sleep(for: .seconds(2))
            recorder.resume()
            try await Task.sleep(for: .seconds(seconds / 2))
        } else {
            try await Task.sleep(for: .seconds(seconds))
        }
        let r = try await recorder.stop()
        print(String(format: "ok %dx%d %.2fs frames=%d dropped=%d", r.width, r.height, r.duration, r.frames, r.droppedFrames))
        exit(0)
    } catch {
        print("failed: \(error)")
        exit(1)
    }
}
app.run()
