import CRecoon

/// The Rattle engine in core/: the video's clock and the sound mixer. Times are nanoseconds.
final class Engine {
    enum Source: Int { case system = 0, microphone = 1 }
    static let sampleRate = 48_000

    private let raw = recoon_new()!
    deinit { recoon_free(raw) }

    func begin(_ t: UInt64) { recoon_begin(raw, t) }
    func pause(_ t: UInt64) { recoon_pause(raw, t) }
    func resume(_ t: UInt64) { recoon_resume(raw, t) }
    func elapsed(_ t: UInt64) -> UInt64 { recoon_elapsed(raw, t) }

    /// Video time for a clock time, or nil when that moment is not in the video.
    func map(_ t: UInt64) -> UInt64? {
        var out: UInt64 = 0
        return recoon_map(raw, t, &out) ? out : nil
    }

    static func frame(at t: UInt64) -> UInt64 {
        UInt64((Double(t) * Double(sampleRate) / 1e9).rounded())
    }

    /// First sound frame that has not been taken yet.
    var position: UInt64 { recoon_position(raw) }

    func add(_ source: Source, stereo: [Float], at frame: UInt64) {
        recoon_add(raw, source.rawValue, stereo, stereo.count, frame)
    }

    func take(upTo frame: UInt64) -> [Float] {
        guard frame > position else { return [] }
        let room = Int(frame - position) * 2
        return [Float](unsafeUninitializedCapacity: room) { buffer, count in
            count = recoon_take(raw, frame, buffer.baseAddress!, room)
        }
    }
}
