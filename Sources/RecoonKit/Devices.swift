import AVFoundation

public enum Devices {
    public static var cameras: [AVCaptureDevice] {
        AVCaptureDevice.DiscoverySession(deviceTypes: [.builtInWideAngleCamera, .external, .continuityCamera],
                                         mediaType: .video, position: .unspecified).devices
    }

    public static var microphones: [AVCaptureDevice] {
        AVCaptureDevice.DiscoverySession(deviceTypes: [.microphone, .external],
                                         mediaType: .audio, position: .unspecified).devices
    }

    public static func camera(_ id: String?) -> AVCaptureDevice? {
        cameras.first { $0.uniqueID == id } ?? AVCaptureDevice.default(for: .video) ?? cameras.first
    }

    public static func microphone(_ id: String?) -> AVCaptureDevice? {
        microphones.first { $0.uniqueID == id } ?? AVCaptureDevice.default(for: .audio) ?? microphones.first
    }
}
