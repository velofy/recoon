package co.velofy.recoon;

import android.annotation.SuppressLint;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioPlaybackCaptureConfiguration;
import android.media.AudioRecord;
import android.media.AudioTimestamp;
import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaFormat;
import android.media.MediaRecorder;
import android.media.projection.MediaProjection;
import android.os.Process;
import android.util.Log;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.List;

/** The microphone and the phone's own sound, mixed by the engine into one AAC track. */
final class Sound {
    private static final String TAG = "Recoon";
    private static final int RATE = Engine.RATE;
    /** What is read at once: 10 ms. */
    private static final int BLOCK = RATE / 100;
    /** Sound is written this far behind the clock, so that both sources have arrived. */
    private static final long BEHIND = 500_000_000L;

    private final Engine engine;
    private final Mp4 file;
    private final List<AudioRecord> sources = new ArrayList<>();
    private final List<Thread> readers = new ArrayList<>();
    private MediaCodec codec;
    private Thread mixer;
    private volatile boolean reading = true, ending;
    private volatile long length = -1, until = Long.MAX_VALUE;

    Sound(Engine engine, Mp4 file) {
        this.engine = engine;
        this.file = file;
    }

    /** Opens the microphone. Returns null when the phone refuses it. */
    @SuppressLint("MissingPermission")
    static AudioRecord microphone() {
        return open(new AudioRecord.Builder().setAudioSource(MediaRecorder.AudioSource.MIC), AudioFormat.CHANNEL_IN_MONO);
    }

    /** Opens the sound that apps play, as far as they allow it. Returns null when the phone refuses it. */
    static AudioRecord phone(MediaProjection projection) {
        return open(new AudioRecord.Builder().setAudioPlaybackCaptureConfig(new AudioPlaybackCaptureConfiguration.Builder(projection)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
            .addMatchingUsage(AudioAttributes.USAGE_GAME)
            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN).build()), AudioFormat.CHANNEL_IN_STEREO);
    }

    private static AudioRecord open(AudioRecord.Builder b, int channels) {
        try {
            int least = AudioRecord.getMinBufferSize(RATE, channels, AudioFormat.ENCODING_PCM_16BIT);
            AudioRecord r = b.setAudioFormat(new AudioFormat.Builder().setSampleRate(RATE)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(channels).build())
                .setBufferSizeInBytes(Math.max(least * 2, RATE)).build();
            if (r.getState() == AudioRecord.STATE_INITIALIZED) return r;
            r.release();
        } catch (RuntimeException e) {
            Log.w(TAG, "a sound source did not open", e);
        }
        return null;
    }

    void add(int source, AudioRecord r) {
        sources.add(r);
        readers.add(new Thread(() -> listen(r, source), source == Engine.PHONE ? "recoon-phone-sound" : "recoon-microphone"));
    }

    void start() throws IOException {
        MediaFormat f = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, RATE, 2);
        f.setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC);
        f.setInteger(MediaFormat.KEY_BIT_RATE, 192_000);
        f.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 16384);
        codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC);
        codec.configure(f, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
        codec.start();
        for (AudioRecord r : sources) r.startRecording();
        for (Thread t : readers) t.start();
        mixer = new Thread(this::mix, "recoon-sound");
        mixer.start();
    }

    // Reading

    /**
     * Reads one source to the end. The phone's sound clock and the clock of the pictures never run at
     * exactly the same speed. Each block is made up to 1% longer or shorter to follow, so an hour of
     * recording stays in step and there is never a gap or a jump to hear.
     */
    private void listen(AudioRecord r, int source) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
        int channels = r.getChannelCount();
        short[] in = new short[BLOCK * channels];
        float[] out = new float[(BLOCK + 8) * 2];
        AudioTimestamp stamp = new AudioTimestamp();
        long read = 0, position = -1;
        double error = 0;
        while (reading) {
            int got = r.read(in, 0, in.length);
            if (got < 0) {
                Log.w(TAG, "a sound source ended: " + got);
                return;
            }
            int frames = got / channels;
            if (frames == 0) continue;
            long now = System.nanoTime(), start = now - frames * 1_000_000_000L / RATE;
            if (r.getTimestamp(stamp, AudioTimestamp.TIMEBASE_MONOTONIC) == AudioRecord.SUCCESS) {
                long said = stamp.nanoTime + (long) ((read - stamp.framePosition) * (1e9 / RATE));
                if (Math.abs(said - now) < 1_000_000_000L) start = said;
            }
            read += frames;
            long at = Engine.frameAt(start);
            if (position < 0) position = at;
            error += (at - position - error) * 0.05;
            if (Math.abs(error) > RATE / 20.0) { // The source stood still for a while.
                position = at;
                error = 0;
            }
            int limit = Math.min(4, frames / 100);
            int length = frames + Math.max(-limit, Math.min(limit, (int) (error / 16)));
            stretch(in, frames, channels, out, length);
            // The 1e9 / RATE is not whole, so half a frame keeps the way back from landing one short.
            long video = engine.map((long) ((position + 0.5) * (1e9 / RATE)));
            if (video >= 0) engine.add(source, out, length * 2, Engine.frameAt(video));
            position += length;
        }
    }

    /** Makes {@code to} stereo frames out of {@code from} frames. */
    static void stretch(short[] in, int from, int channels, float[] out, int to) {
        double step = to > 1 ? (from - 1) / (double) (to - 1) : 0;
        for (int i = 0; i < to; i++) {
            double x = i * step;
            int a = Math.min((int) x, from - 1), b = Math.min(a + 1, from - 1);
            float part = (float) (x - a);
            for (int side = 0; side < 2; side++) {
                int c = channels == 1 ? 0 : side;
                float p = in[a * channels + c], q = in[b * channels + c];
                out[2 * i + side] = (p + (q - p) * part) / 32768f;
            }
        }
    }

    // Mixing and encoding

    private void mix() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO);
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        float[] room = new float[2048];
        int[] track = {-1};
        try {
            while (!ending) {
                Thread.sleep(40);
                long to = Math.min(engine.elapsed(System.nanoTime()) - BEHIND, until);
                if (to > 0) encode(Engine.frameAt(to), room, info, track);
                drain(info, track, 0);
            }
            if (length < 0) return;
            encode(Engine.frameAt(length), room, info, track);
            int i = input(info, track);
            if (i < 0) return;
            codec.queueInputBuffer(i, 0, 0, engine.position() * 1_000_000L / RATE, MediaCodec.BUFFER_FLAG_END_OF_STREAM);
            long giveUp = System.nanoTime() + 5_000_000_000L;
            while (!drain(info, track, 20_000) && System.nanoTime() < giveUp) { /* More is coming. */ }
        } catch (InterruptedException | RuntimeException e) {
            Log.e(TAG, "the sound encoder stopped", e);
        }
    }

    private void encode(long upTo, float[] room, MediaCodec.BufferInfo info, int[] track) {
        while (true) {
            long from = engine.position();
            if (from >= upTo) return;
            int i = input(info, track);
            if (i < 0) return;
            int count = engine.take(upTo, room);
            ByteBuffer b = codec.getInputBuffer(i);
            b.clear();
            b.order(ByteOrder.nativeOrder());
            for (int s = 0; s < count; s++) b.putShort((short) Math.round(room[s] * 32767f));
            codec.queueInputBuffer(i, 0, count * 2, from * 1_000_000L / RATE, 0);
            drain(info, track, 0);
        }
    }

    /** Waits for room in the encoder, or returns -1 when it has stopped taking anything. */
    private int input(MediaCodec.BufferInfo info, int[] track) {
        for (int tries = 0; tries < 200; tries++) {
            int i = codec.dequeueInputBuffer(10_000);
            if (i >= 0) return i;
            drain(info, track, 0);
        }
        return -1;
    }

    /** Moves what the encoder has made into the file. True at the end of the sound. */
    private boolean drain(MediaCodec.BufferInfo info, int[] track, long wait) {
        while (true) {
            int i = codec.dequeueOutputBuffer(info, wait);
            if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                if (track[0] < 0) track[0] = file.add(codec.getOutputFormat());
            } else if (i >= 0) {
                ByteBuffer data = codec.getOutputBuffer(i);
                boolean config = (info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0;
                if (!config && data != null && track[0] >= 0) file.write(track[0], data, info);
                codec.releaseOutputBuffer(i, false);
                if ((info.flags & MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) return true;
            } else {
                return false;
            }
        }
    }

    /** Nothing after this time of the video is written. It may take the picture a moment to find its end. */
    void until(long end) { until = end; }

    /** Ends the sound where the video ends. */
    void finish(long length) {
        // The readers go on until what belongs in the video has been read.
        try {
            Thread.sleep(120);
            stopReading();
            this.length = length;
            ending = true;
            if (mixer != null) mixer.join(12_000);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    private void stopReading() {
        reading = false;
        for (AudioRecord r : sources) {
            try {
                r.stop();
            } catch (IllegalStateException e) {
                // It never started.
            }
        }
        for (Thread t : readers) {
            try {
                if (t.isAlive()) t.join(2000);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        }
    }

    void close() {
        ending = true;
        stopReading();
        for (AudioRecord r : sources) r.release();
        if (codec != null) codec.release();
    }
}
