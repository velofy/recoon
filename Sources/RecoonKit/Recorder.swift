import AVFoundation
import CRecoon
import ScreenCaptureKit

public struct RecorderOptions {
    public var displayID: CGDirectDisplayID
    public var outputURL: URL
    public var fps = 60
    public var systemAudio = true
    /// Unique ID of the microphone, or nil to record without one.
    public var microphoneID: String?
    /// Windows of this app that belong in the picture. Its other windows are left out.
    public var ownWindowsInPicture: [CGWindowID] = []

    public init(displayID: CGDirectDisplayID, outputURL: URL) {
        self.displayID = displayID
        self.outputURL = outputURL
    }
}

public struct RecordingResult {
    public let url: URL
    public let duration: Double
    public let width: Int
    public let height: Int
    public let frames: Int
    public let droppedFrames: Int
}

public enum RecorderError: LocalizedError {
    case displayNotFound, noFrames, writer(String)

    public var errorDescription: String? {
        switch self {
        case .displayNotFound: "The selected display is not connected."
        case .noFrames: "The screen sent no picture, so nothing was recorded."
        case .writer(let why): "The video could not be written: \(why)"
        }
    }
}

/// Records one display at its native pixel size, with system audio and a microphone.
public final class Recorder: NSObject, SCStreamOutput, SCStreamDelegate {
    private let options: RecorderOptions
    private let queue = DispatchQueue(label: "co.velofy.recoon.capture", qos: .userInteractive)

    // Everything below is touched only on `queue` once capture has started.
    private var stream: SCStream?
    private var soundStream: SCStream?
    private var writer: AVAssetWriter!
    private var video: AVAssetWriterInput!
    private var adaptor: AVAssetWriterInputPixelBufferAdaptor!
    private var audio: AVAssetWriterInput?
    private var pendingAudio: [CMSampleBuffer] = []
    private var converters: [Engine.Source: PCMConverter] = [:]
    private let engine = Engine()
    private var started = false
    private var lastBuffer: CVPixelBuffer?
    private var lastVideoTime: UInt64?
    private var frames = 0
    private var dropped = 0
    private var stopping = false
    public private(set) var width = 0
    public private(set) var height = 0

    /// Called when macOS ends the capture, for example from the menu bar or when the display goes away.
    public var onInterrupted: ((Error) -> Void)?

    public init(options: RecorderOptions) { self.options = options }

    private var frameLength: UInt64 { 1_000_000_000 / UInt64(options.fps) }

    static var now: UInt64 { nanoseconds(CMClockGetTime(CMClockGetHostTimeClock())) }

    static func nanoseconds(_ t: CMTime) -> UInt64 {
        UInt64(max(0, CMTimeConvertScale(t, timescale: 1_000_000_000, method: .roundHalfAwayFromZero).value))
    }

    // MARK: Control

    public func start() async throws {
        let filter = try await makeFilter(windows: options.ownWindowsInPicture)
        let scale = CGFloat(filter.pointPixelScale)
        let plan = recoon_plan(UInt32((filter.contentRect.width * scale).rounded()),
                               UInt32((filter.contentRect.height * scale).rounded()), UInt32(options.fps))
        width = Int(plan.width)
        height = Int(plan.height)

        let config = SCStreamConfiguration()
        config.width = width
        config.height = height
        config.captureResolution = .best
        config.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(options.fps))
        config.queueDepth = 8
        config.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        config.colorSpaceName = CGColorSpace.itur_709
        config.colorMatrix = CGDisplayStream.yCbCrMatrix_ITU_R_709_2
        config.showsCursor = true
        if let mic = options.microphoneID {
            config.captureMicrophone = true
            config.microphoneCaptureDeviceID = mic
        }

        try makeWriter(plan)

        let stream = SCStream(filter: filter, configuration: config, delegate: self)
        try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        if options.microphoneID != nil { try stream.addStreamOutput(self, type: .microphone, sampleHandlerQueue: queue) }
        let soundStream = options.systemAudio ? try await makeSoundStream() : nil
        do {
            try await soundStream?.startCapture()
            try await stream.startCapture()
        } catch {
            try? await soundStream?.stopCapture()
            writer.cancelWriting()
            throw error
        }
        queue.sync { self.stream = stream; self.soundStream = soundStream }
    }

    public func pause() { queue.sync { engine.pause(Self.now) } }
    public func resume() { queue.sync { engine.resume(Self.now) } }
    public var elapsed: Double { queue.sync { Double(engine.elapsed(Self.now)) / 1e9 } }

    /// Changes which of this app's windows are in the picture while recording.
    public func show(ownWindows: [CGWindowID]) async throws {
        let filter = try await makeFilter(windows: ownWindows)
        try await queue.sync { stream }?.updateContentFilter(filter)
    }

    public func stop() async throws -> RecordingResult {
        let end = Self.now
        let (streams, already) = queue.sync { () -> ([SCStream], Bool) in
            defer { stopping = true; stream = nil; soundStream = nil }
            return ([stream, soundStream].compactMap { $0 }, stopping)
        }
        if already { throw RecorderError.writer("the recording was already stopped") }
        for s in streams { try? await s.stopCapture() }

        let duration: UInt64 = try queue.sync {
            guard let lastBuffer, let last = lastVideoTime else {
                writer.cancelWriting()
                throw RecorderError.noFrames
            }
            let duration = max(engine.elapsed(end), last + frameLength)
            // The screen sends frames only when it changes. Hold the last one to the end.
            if duration > last + 2 * frameLength { append(lastBuffer, at: duration - frameLength, waiting: true) }
            if audio != nil {
                emitAudio(upTo: Engine.frame(at: duration))
                flushAudio(waiting: true)
            }
            video.markAsFinished()
            audio?.markAsFinished()
            writer.endSession(atSourceTime: Self.time(duration))
            return duration
        }
        await writer.finishWriting()
        guard writer.status == .completed else {
            throw RecorderError.writer(writer.error?.localizedDescription ?? "unknown error")
        }
        return RecordingResult(url: options.outputURL, duration: Double(duration) / 1e9, width: width, height: height,
                               frames: frames, droppedFrames: dropped)
    }

    // MARK: Set-up

    /// The computer's sound has a stream of its own, which excludes nothing. The picture leaves
    /// out Recoon's windows, and a stream that excludes an app, or this process's sound, hears
    /// only the programs that were already running when it started (macOS 27.2).
    /// Recoon itself plays nothing while it records.
    private func makeSoundStream() async throws -> SCStream {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let display = content.displays.first else { throw RecorderError.displayNotFound }
        let config = SCStreamConfiguration()
        config.width = 2
        config.height = 2
        config.minimumFrameInterval = CMTime(value: 1, timescale: 1)
        config.capturesAudio = true
        config.sampleRate = Engine.sampleRate
        config.channelCount = 2
        config.excludesCurrentProcessAudio = false
        let stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []),
                              configuration: config, delegate: self)
        try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: queue)
        return stream
    }

    private func makeFilter(windows ids: [CGWindowID]) async throws -> SCContentFilter {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        guard let display = content.displays.first(where: { $0.displayID == options.displayID }) else {
            throw RecorderError.displayNotFound
        }
        let me = content.applications.filter { $0.processID == getpid() }
        let keep = content.windows.filter { ids.contains($0.windowID) }
        return SCContentFilter(display: display, excludingApplications: me, exceptingWindows: keep)
    }

    private func makeWriter(_ plan: RecoonPlan) throws {
        let writer = try AVAssetWriter(outputURL: options.outputURL, fileType: .mp4)
        writer.shouldOptimizeForNetworkUse = true

        var compression: [String: Any] = [
            AVVideoAverageBitRateKey: Int(plan.bits_per_second),
            AVVideoExpectedSourceFrameRateKey: options.fps,
            AVVideoMaxKeyFrameIntervalDurationKey: 2,
        ]
        if !plan.hevc { compression[AVVideoProfileLevelKey] = AVVideoProfileLevelH264HighAutoLevel }
        let video = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: plan.hevc ? AVVideoCodecType.hevc : AVVideoCodecType.h264,
            AVVideoWidthKey: width,
            AVVideoHeightKey: height,
            AVVideoColorPropertiesKey: [
                AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
                AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
                AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
            ],
            AVVideoCompressionPropertiesKey: compression,
        ])
        video.expectsMediaDataInRealTime = true
        writer.add(video)
        adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: video, sourcePixelBufferAttributes: nil)

        if options.systemAudio || options.microphoneID != nil {
            let audio = AVAssetWriterInput(mediaType: .audio, outputSettings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC,
                AVSampleRateKey: Engine.sampleRate,
                AVNumberOfChannelsKey: 2,
                AVEncoderBitRateKey: 192_000,
            ])
            audio.expectsMediaDataInRealTime = true
            writer.add(audio)
            self.audio = audio
        }

        guard writer.startWriting() else {
            throw RecorderError.writer(writer.error?.localizedDescription ?? "unknown error")
        }
        writer.startSession(atSourceTime: .zero)
        self.writer = writer
        self.video = video
    }

    // MARK: Capture

    public func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard !stopping, sb.isValid else { return }
        switch type {
        case .screen: screenFrame(sb)
        case .audio: sound(sb, from: .system)
        case .microphone: sound(sb, from: .microphone)
        @unknown default: break
        }
    }

    public func stream(_ stream: SCStream, didStopWithError error: Error) {
        queue.async {
            guard !self.stopping else { return }
            self.onInterrupted?(error)
        }
    }

    private func screenFrame(_ sb: CMSampleBuffer) {
        let info = (CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first
        let status = (info?[.status] as? Int).flatMap(SCFrameStatus.init(rawValue:))
        if status == .complete, let buffer = sb.imageBuffer {
            let pts = Self.nanoseconds(sb.presentationTimeStamp)
            if !started { started = true; engine.begin(pts) }
            lastBuffer = buffer
            if let t = engine.map(pts) { append(buffer, at: t) }
        } else if let lastBuffer, let last = lastVideoTime, let t = engine.map(Self.now), t > last + 1_000_000_000 {
            // A still screen gets one frame a second, so that seeking stays quick.
            append(lastBuffer, at: t)
        }
        pumpAudio()
    }

    private static func time(_ t: UInt64) -> CMTime { CMTime(value: Int64(t / 1000), timescale: 1_000_000) }

    private func append(_ buffer: CVPixelBuffer, at t: UInt64, waiting: Bool = false) {
        if let last = lastVideoTime, t < last + 1000 { return }
        if waiting { wait(for: video) }
        guard video.isReadyForMoreMediaData, adaptor.append(buffer, withPresentationTime: Self.time(t)) else {
            dropped += 1
            return
        }
        lastVideoTime = t
        frames += 1
    }

    private func sound(_ sb: CMSampleBuffer, from source: Engine.Source) {
        guard let t = engine.map(Self.nanoseconds(sb.presentationTimeStamp)) else { return }
        let converter = converters[source] ?? PCMConverter()
        converters[source] = converter
        if let samples = converter.stereo48k(sb) { engine.add(source, stereo: samples, at: Engine.frame(at: t)) }
        pumpAudio()
    }

    /// Writes mixed sound, half a second behind, so that both sources have arrived.
    private func pumpAudio() {
        guard audio != nil, let t = engine.map(Self.now), t > 500_000_000 else { return }
        let target = Engine.frame(at: t - 500_000_000)
        if target >= engine.position + 4800 { emitAudio(upTo: target) }
        flushAudio()
    }

    private func emitAudio(upTo frame: UInt64) {
        let start = engine.position
        let samples = engine.take(upTo: frame)
        guard !samples.isEmpty, let sb = makeAudioBuffer(samples, at: Int64(start)) else { return }
        pendingAudio.append(sb)
    }

    private func flushAudio(waiting: Bool = false) {
        guard let audio else { return }
        while let next = pendingAudio.first {
            if waiting { wait(for: audio) }
            guard audio.isReadyForMoreMediaData, audio.append(next) else { return }
            pendingAudio.removeFirst()
        }
    }

    private func wait(for input: AVAssetWriterInput) {
        let deadline = Date().addingTimeInterval(5)
        while !input.isReadyForMoreMediaData, writer.status == .writing, Date() < deadline { usleep(2000) }
    }
}
