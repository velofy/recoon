import AVFoundation

/// Turns whatever a source delivers into interleaved 48 kHz stereo floats.
/// Microphones arrive in their own format: AirPods at 24 kHz, most others at 48 kHz.
final class PCMConverter {
    private var converter: AVAudioConverter?
    private var inputFormat: AVAudioFormat?

    func stereo48k(_ sb: CMSampleBuffer) -> [Float]? {
        guard let description = sb.formatDescription else { return nil }
        let format = AVAudioFormat(cmAudioFormatDescription: description)
        let count = AVAudioFrameCount(sb.numSamples)
        guard count > 0, let input = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: count) else { return nil }
        input.frameLength = count
        guard CMSampleBufferCopyPCMDataIntoAudioBufferList(
            sb, at: 0, frameCount: Int32(count), into: input.mutableAudioBufferList) == noErr else { return nil }

        let rate = Double(Engine.sampleRate)
        if format.commonFormat == .pcmFormatFloat32, !format.isInterleaved, format.sampleRate == rate {
            return interleave(input)
        }
        if converter == nil || inputFormat != format {
            guard let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: rate,
                                             channels: format.channelCount, interleaved: false) else { return nil }
            converter = AVAudioConverter(from: format, to: target)
            inputFormat = format
        }
        guard let converter else { return nil }
        let capacity = AVAudioFrameCount(Double(count) * rate / format.sampleRate) + 512
        guard let output = AVAudioPCMBuffer(pcmFormat: converter.outputFormat, frameCapacity: capacity) else { return nil }
        var given = false
        var error: NSError?
        converter.convert(to: output, error: &error) { _, status in
            if given { status.pointee = .noDataNow; return nil }
            given = true
            status.pointee = .haveData
            return input
        }
        return error == nil && output.frameLength > 0 ? interleave(output) : nil
    }

    private func interleave(_ buffer: AVAudioPCMBuffer) -> [Float]? {
        guard let data = buffer.floatChannelData else { return nil }
        let frames = Int(buffer.frameLength)
        let left = data[0]
        let right = buffer.format.channelCount > 1 ? data[1] : data[0]
        var out = [Float](repeating: 0, count: frames * 2)
        for i in 0..<frames {
            out[2 * i] = left[i]
            out[2 * i + 1] = right[i]
        }
        return out
    }
}

func makeAudioBuffer(_ samples: [Float], at frame: Int64) -> CMSampleBuffer? {
    var asbd = AudioStreamBasicDescription(
        mSampleRate: Double(Engine.sampleRate), mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        mBytesPerPacket: 8, mFramesPerPacket: 1, mBytesPerFrame: 8,
        mChannelsPerFrame: 2, mBitsPerChannel: 32, mReserved: 0)
    var format: CMAudioFormatDescription?
    guard CMAudioFormatDescriptionCreate(
        allocator: nil, asbd: &asbd, layoutSize: 0, layout: nil, magicCookieSize: 0,
        magicCookie: nil, extensions: nil, formatDescriptionOut: &format) == noErr, let format else { return nil }

    let bytes = samples.count * MemoryLayout<Float>.size
    var block: CMBlockBuffer?
    guard CMBlockBufferCreateWithMemoryBlock(
        allocator: nil, memoryBlock: nil, blockLength: bytes, blockAllocator: nil, customBlockSource: nil,
        offsetToData: 0, dataLength: bytes, flags: kCMBlockBufferAssureMemoryNowFlag,
        blockBufferOut: &block) == noErr, let block else { return nil }
    guard samples.withUnsafeBytes({
        CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: bytes)
    }) == noErr else { return nil }

    var sb: CMSampleBuffer?
    CMAudioSampleBufferCreateReadyWithPacketDescriptions(
        allocator: nil, dataBuffer: block, formatDescription: format, sampleCount: samples.count / 2,
        presentationTimeStamp: CMTime(value: frame, timescale: CMTimeScale(Engine.sampleRate)),
        packetDescriptions: nil, sampleBufferOut: &sb)
    return sb
}
