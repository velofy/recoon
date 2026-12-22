package co.velofy.recoon;

import android.media.MediaCodec;
import android.media.MediaFormat;
import android.media.MediaMuxer;
import java.io.FileDescriptor;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;

/** The video file. It starts when every track has said what it holds, and keeps what comes earlier. */
final class Mp4 {
    private static final class Early {
        final int track;
        final ByteBuffer data;
        final MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();

        Early(int track, ByteBuffer from, MediaCodec.BufferInfo at) {
            this.track = track;
            data = ByteBuffer.allocateDirect(at.size);
            data.put(from);
            data.flip();
            info.set(0, at.size, at.presentationTimeUs, at.flags);
        }
    }

    private final MediaMuxer muxer;
    private final int expected;
    private final List<Early> early = new ArrayList<>();
    private int tracks;
    private boolean started, closed;
    private long bytes;
    private RuntimeException failure;

    Mp4(FileDescriptor to, int expected) throws IOException {
        muxer = new MediaMuxer(to, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4);
        this.expected = expected;
    }

    synchronized int add(MediaFormat format) {
        int track = muxer.addTrack(format);
        if (++tracks == expected) start();
        return track;
    }

    private void start() {
        muxer.start();
        started = true;
        for (Early e : early) put(e.track, e.data, e.info);
        early.clear();
    }

    synchronized void write(int track, ByteBuffer data, MediaCodec.BufferInfo info) {
        if (closed || info.size == 0) return;
        data.position(info.offset).limit(info.offset + info.size);
        // An encoder may date its first sound before zero.
        info.presentationTimeUs = Math.max(0, info.presentationTimeUs);
        if (started) put(track, data, info); else early.add(new Early(track, data, info));
    }

    private void put(int track, ByteBuffer data, MediaCodec.BufferInfo info) {
        if (failure != null) return;
        try {
            muxer.writeSampleData(track, data, info);
            bytes += info.size;
        } catch (RuntimeException e) {
            failure = e;
        }
    }

    synchronized long bytes() { return bytes; }
    synchronized boolean failed() { return failure != null; }

    /** Finishes the file. A track that never began is left out. */
    synchronized void close() throws IOException {
        if (closed) return;
        closed = true;
        try {
            if (!started && tracks > 0) start();
            if (started) muxer.stop();
        } catch (RuntimeException e) {
            throw new IOException(e.getMessage() == null ? "The file could not be finished." : e.getMessage(), e);
        } finally {
            muxer.release();
        }
    }
}
