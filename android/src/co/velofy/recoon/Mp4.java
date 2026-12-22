package co.velofy.recoon;

import android.media.MediaCodec;
import android.media.MediaFormat;
import android.media.MediaMuxer;
import android.os.Build;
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
    private int tracks, pictures = -1;
    /** On Android 10, the newest picture, which waits for the next one, and the time of the one before it. */
    private Early held;
    private long before = -1;
    private boolean started, closed;
    private long bytes;
    private RuntimeException failure;

    Mp4(FileDescriptor to, int expected) throws IOException {
        muxer = new MediaMuxer(to, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4);
        this.expected = expected;
    }

    synchronized int add(MediaFormat format) {
        int track = muxer.addTrack(format);
        if (format.getString(MediaFormat.KEY_MIME).startsWith("video/")) pictures = track;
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
        if (Build.VERSION.SDK_INT < 30 && track == pictures) {
            Early next = new Early(track, data, info);
            letGo();
            held = next;
        } else if (started) {
            put(track, data, info);
        } else {
            early.add(new Early(track, data, info));
        }
    }

    private void letGo() {
        if (held == null) return;
        before = held.info.presentationTimeUs;
        if (started) put(held.track, held.data, held.info); else early.add(held);
        held = null;
    }

    /**
     * Says when the pictures end, so that the last one lasts until then. Android 10 cannot be told. It lets
     * the last picture last as long as the one before it, so there the last one is placed in the middle.
     */
    synchronized void end(long microseconds) {
        if (closed || pictures < 0) return;
        if (held != null) {
            if (before >= 0 && microseconds > before + 1) held.info.presentationTimeUs = (before + microseconds) / 2;
            letGo();
        } else if (started && failure == null && Build.VERSION.SDK_INT >= 30) {
            MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
            info.set(0, 0, microseconds, MediaCodec.BUFFER_FLAG_END_OF_STREAM);
            try {
                muxer.writeSampleData(pictures, ByteBuffer.allocateDirect(1), info);
            } catch (RuntimeException e) {
                failure = e;
            }
        }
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
        letGo();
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
