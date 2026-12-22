package co.velofy.recoon;

import android.graphics.SurfaceTexture;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaCodecInfo.CodecProfileLevel;
import android.media.MediaCodecList;
import android.media.MediaFormat;
import android.media.projection.MediaProjection;
import android.opengl.EGL14;
import android.opengl.EGLConfig;
import android.opengl.EGLContext;
import android.opengl.EGLDisplay;
import android.opengl.EGLExt;
import android.opengl.EGLSurface;
import android.opengl.GLES11Ext;
import android.opengl.GLES20;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Process;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.Surface;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.FutureTask;

/**
 * Turns what the screen shows into H.264.
 *
 * The screen draws into a texture, and every picture that belongs in the video is copied from
 * there to the encoder, pixel for pixel, with its time in the video. During a pause the encoder
 * gets nothing. That way no encoded frame ever has to be thrown away.
 */
final class Picture {
    private static final String TAG = "Recoon";
    private static final long SECOND = 1_000_000_000L;
    /** A player can jump to a key frame, so there is one at least this often. */
    private static final long KEYS = 2 * SECOND;

    private final Engine engine;
    private final Mp4 file;
    private final Runnable broken;
    private final int fps;
    private final long frameLength;
    private final HandlerThread thread = new HandlerThread("recoon-picture", Process.THREAD_PRIORITY_DISPLAY);
    private final Handler handler;

    /** The size of the video. It is the screen's, unless no encoder of this phone takes that. */
    int width, height;

    private MediaCodec codec;
    private Surface codecInput;
    private Thread writer;
    private volatile boolean ending;
    private int track = -1, kept;
    /** The time in the video of the newest picture that the encoder gave back, in microseconds. */
    private volatile long done = -1;
    private volatile long length;

    // What follows is touched only on `thread`.
    private final float[] matrix = new float[16];
    private final Runnable tick = this::tick;
    private VirtualDisplay display;
    private SurfaceTexture texture;
    private Surface textureInput;
    private EGLDisplay egl = EGL14.EGL_NO_DISPLAY;
    private EGLContext context = EGL14.EGL_NO_CONTEXT;
    private EGLSurface target = EGL14.EGL_NO_SURFACE;
    private int matrixAt;
    private boolean seen, fresh;
    private long last = -1, due, keyDue = KEYS;
    private int frames;
    /** When the last three pictures were drawn, in the video's time. */
    private final long[] drawn = {-1, -1, -1};

    Picture(Engine engine, Mp4 file, int fps, Runnable broken) {
        this.engine = engine;
        this.file = file;
        this.fps = fps;
        this.broken = broken;
        frameLength = SECOND / fps;
        thread.start();
        handler = new Handler(thread.getLooper());
    }

    // The encoder

    private static int even(double side) { return (int) (side / 2) * 2; }

    /** Opens an encoder for the screen's own size. If none takes it, for the largest size that one does. */
    private void openEncoder(int screenWidth, int screenHeight) throws IOException {
        List<MediaCodecInfo> encoders = new ArrayList<>();
        for (MediaCodecInfo i : new MediaCodecList(MediaCodecList.REGULAR_CODECS).getCodecInfos()) {
            if (!i.isEncoder() || i.isAlias()) continue;
            for (String type : i.getSupportedTypes()) {
                if (type.equalsIgnoreCase(MediaFormat.MIMETYPE_VIDEO_AVC)) encoders.add(i);
            }
        }
        encoders.sort((a, b) -> Boolean.compare(b.isHardwareAccelerated(), a.isHardwareAccelerated()));
        for (int step = 32; step >= 8; step--) {
            int w = even(screenWidth * step / 32.0), h = even(screenHeight * step / 32.0);
            for (MediaCodecInfo i : encoders) {
                MediaCodecInfo.CodecCapabilities can = i.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC);
                if (!can.getVideoCapabilities().isSizeSupported(w, h)) continue;
                int level = level(w, h);
                boolean high = false;
                for (CodecProfileLevel p : can.profileLevels) {
                    high |= p.profile == CodecProfileLevel.AVCProfileHigh && p.level >= level;
                }
                int bits = can.getVideoCapabilities().getBitrateRange()
                    .clamp((int) Math.min(Integer.MAX_VALUE, Engine.bitsPerSecond(w, h, fps)));
                if (high && open(i.getName(), w, h, bits, level)) return;
                if (open(i.getName(), w, h, bits, 0)) return;
            }
        }
        throw new IOException("This phone has no video encoder that Recoon can use.");
    }

    /** The lowest level of H.264 that allows this many pixels a second. */
    private int level(int w, int h) {
        long blocks = ((w + 15) / 16) * (long) ((h + 15) / 16), rate = blocks * fps;
        if (blocks <= 8192 && rate <= 245760) return CodecProfileLevel.AVCLevel4;
        if (blocks <= 8704 && rate <= 522240) return CodecProfileLevel.AVCLevel42;
        if (blocks <= 22080 && rate <= 589824) return CodecProfileLevel.AVCLevel5;
        if (blocks <= 36864 && rate <= 983040) return CodecProfileLevel.AVCLevel51;
        return CodecProfileLevel.AVCLevel52;
    }

    private boolean open(String name, int w, int h, int bits, int highLevel) {
        MediaFormat f = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h);
        f.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface);
        f.setInteger(MediaFormat.KEY_BIT_RATE, bits);
        f.setInteger(MediaFormat.KEY_FRAME_RATE, fps);
        // Encoders count this in frames and expect a steady rate, which a screen does not have. draw() asks by the clock.
        f.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 10);
        f.setInteger(MediaFormat.KEY_PRIORITY, 0);
        f.setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0);
        f.setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709);
        f.setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED);
        f.setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO);
        if (highLevel != 0) {
            f.setInteger(MediaFormat.KEY_PROFILE, CodecProfileLevel.AVCProfileHigh);
            f.setInteger(MediaFormat.KEY_LEVEL, highLevel);
        }
        MediaCodec c = null;
        Surface s = null;
        try {
            c = MediaCodec.createByCodecName(name);
            c.configure(f, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
            s = c.createInputSurface();
            c.start();
        } catch (IOException | RuntimeException e) {
            Log.w(TAG, name + " refused " + w + "x" + h, e);
            if (s != null) s.release();
            if (c != null) c.release();
            return false;
        }
        Log.i(TAG, name + " encodes " + w + "x" + h + " at " + fps + " fps, " + bits + " bits a second");
        codec = c;
        codecInput = s;
        width = w;
        height = h;
        return true;
    }

    /** Moves what the encoder makes into the file. */
    private void write() {
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        long giveUp = 0;
        try {
            while (true) {
                int i = codec.dequeueOutputBuffer(info, 50_000);
                if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    if (track < 0) track = file.add(codec.getOutputFormat());
                } else if (i >= 0) {
                    ByteBuffer data = codec.getOutputBuffer(i);
                    boolean config = (info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0;
                    if (!config && data != null && track >= 0) {
                        file.write(track, data, info);
                        if (info.size > 0) {
                            kept++;
                            done = info.presentationTimeUs;
                        }
                    }
                    codec.releaseOutputBuffer(i, false);
                    if ((info.flags & MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) return;
                    giveUp = 0;
                } else if (ending) {
                    if (giveUp == 0) giveUp = System.nanoTime() + 5 * SECOND;
                    else if (System.nanoTime() > giveUp) return;
                }
            }
        } catch (RuntimeException e) {
            Log.e(TAG, "the video encoder stopped", e);
            if (!ending) broken.run();
        }
    }

    // The screen

    private <T> T on(Callable<T> work) throws IOException {
        FutureTask<T> task = new FutureTask<>(work);
        handler.post(task);
        try {
            return task.get();
        } catch (ExecutionException e) {
            Throwable why = e.getCause();
            throw why instanceof IOException ? (IOException) why : new IOException(why.getMessage(), why);
        } catch (InterruptedException e) {
            throw new IOException(e);
        }
    }

    void start(MediaProjection projection, DisplayMetrics screen) throws IOException {
        on(() -> {
            openEncoder(screen.widthPixels, screen.heightPixels);
            openCopier();
            writer = new Thread(this::write, "recoon-video");
            writer.start();
            display = projection.createVirtualDisplay("Recoon", width, height, screen.densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, textureInput, null, null);
            if (display == null) throw new IOException("Android did not share the screen.");
            return null;
        });
    }

    private void openCopier() throws IOException {
        egl = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY);
        int[] version = new int[2], found = new int[1];
        check(EGL14.eglInitialize(egl, version, 0, version, 1));
        EGLConfig[] configs = new EGLConfig[1];
        int[] want = {EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_ALPHA_SIZE, 8,
            EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT, EGLExt.EGL_RECORDABLE_ANDROID, 1, EGL14.EGL_NONE};
        check(EGL14.eglChooseConfig(egl, want, 0, configs, 0, 1, found, 0) && found[0] > 0);
        context = EGL14.eglCreateContext(egl, configs[0], EGL14.EGL_NO_CONTEXT,
            new int[] {EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE}, 0);
        check(context != EGL14.EGL_NO_CONTEXT);
        target = EGL14.eglCreateWindowSurface(egl, configs[0], codecInput, new int[] {EGL14.EGL_NONE}, 0);
        check(target != EGL14.EGL_NO_SURFACE);
        check(EGL14.eglMakeCurrent(egl, target, target, context));

        int program = GLES20.glCreateProgram();
        GLES20.glAttachShader(program, shader(GLES20.GL_VERTEX_SHADER,
            "attribute vec2 p; uniform mat4 m; varying vec2 at;"
            + "void main() { gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); at = (m * vec4(p, 0.0, 1.0)).xy; }"));
        GLES20.glAttachShader(program, shader(GLES20.GL_FRAGMENT_SHADER,
            "#extension GL_OES_EGL_image_external : require\n"
            + "precision highp float; varying vec2 at; uniform samplerExternalOES screen;"
            + "void main() { gl_FragColor = vec4(texture2D(screen, at).rgb, 1.0); }"));
        GLES20.glLinkProgram(program);
        int[] ok = new int[1];
        GLES20.glGetProgramiv(program, GLES20.GL_LINK_STATUS, ok, 0);
        check(ok[0] != 0);
        GLES20.glUseProgram(program);
        FloatBuffer corners = ByteBuffer.allocateDirect(32).order(ByteOrder.nativeOrder()).asFloatBuffer();
        corners.put(new float[] {0, 0, 1, 0, 0, 1, 1, 1}).position(0);
        int p = GLES20.glGetAttribLocation(program, "p");
        GLES20.glEnableVertexAttribArray(p);
        GLES20.glVertexAttribPointer(p, 2, GLES20.GL_FLOAT, false, 0, corners);
        matrixAt = GLES20.glGetUniformLocation(program, "m");
        GLES20.glViewport(0, 0, width, height);

        int[] name = new int[1];
        GLES20.glGenTextures(1, name, 0);
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, name[0]);
        // One pixel of the screen is one pixel of the video, so nothing is blended.
        for (int filter : new int[] {GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_TEXTURE_MAG_FILTER}) {
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, filter, GLES20.GL_NEAREST);
        }
        for (int wrap : new int[] {GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_TEXTURE_WRAP_T}) {
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, wrap, GLES20.GL_CLAMP_TO_EDGE);
        }
        texture = new SurfaceTexture(name[0]);
        texture.setDefaultBufferSize(width, height);
        texture.setOnFrameAvailableListener(t -> arrived(), handler);
        textureInput = new Surface(texture);
    }

    private static void check(boolean ok) throws IOException {
        if (!ok) throw new IOException("The phone's graphics did not start (" + EGL14.eglGetError() + ").");
    }

    private static int shader(int type, String source) throws IOException {
        int s = GLES20.glCreateShader(type);
        GLES20.glShaderSource(s, source);
        GLES20.glCompileShader(s);
        int[] ok = new int[1];
        GLES20.glGetShaderiv(s, GLES20.GL_COMPILE_STATUS, ok, 0);
        if (ok[0] == 0) throw new IOException(GLES20.glGetShaderInfoLog(s));
        return s;
    }

    private void arrived() {
        if (ending) return;
        texture.updateTexImage();
        texture.getTransformMatrix(matrix);
        long now = System.nanoTime(), t = texture.getTimestamp();
        // Some phones date their pictures with another clock.
        if (t > now || t < now - SECOND / 4) t = now;
        if (!seen) {
            engine.begin(t);
            Log.i(TAG, "began");
        }
        seen = fresh = true;
        long at = engine.map(t);
        if (at < 0) return;
        if (at >= due - frameLength / 4) draw(at);
        // A picture between two frames is shown a little later, unless a newer one comes first.
        else again(due - at + frameLength / 2);
    }

    private void tick() {
        if (ending || !seen) return;
        long at = engine.map(System.nanoTime());
        if (at < 0) return;
        // A still screen gets one frame a second, so that seeking stays quick.
        if (fresh || at >= last + SECOND) draw(at); else again(last + SECOND - at);
    }

    private void again(long wait) {
        handler.removeCallbacks(tick);
        handler.postDelayed(tick, Math.max(1, wait / 1_000_000));
    }

    private void draw(long at) {
        if (last >= 0 && at < last + 1_000_000) {
            again(frameLength);
            return;
        }
        if (behind(at)) {
            fresh = true;
            again(frameLength);
            return;
        }
        if (at >= keyDue) {
            askForKey();
            keyDue = at + KEYS;
        }
        GLES20.glUniformMatrix4fv(matrixAt, 1, false, matrix, 0);
        GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4);
        EGLExt.eglPresentationTimeANDROID(egl, target, at);
        EGL14.eglSwapBuffers(egl, target);
        last = drawn[frames % 3] = at;
        due = Math.max(due + frameLength, at);
        fresh = false;
        frames++;
        again(SECOND);
    }

    /**
     * A slow encoder gets fewer pictures, not a long queue of old ones. Otherwise it would still be
     * working seconds after the end, and a key frame would not come where it was asked for.
     */
    private boolean behind(long at) {
        long third = drawn[frames % 3];
        return !ending && third >= 0 && done < third / 1000 && at - third > SECOND / 4 && at - last < SECOND;
    }

    private void askForKey() {
        Bundle key = new Bundle();
        key.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0);
        try {
            codec.setParameters(key);
        } catch (IllegalStateException e) {
            Log.w(TAG, "the encoder has stopped", e); // write() reports it.
        }
    }

    void pause() {
        engine.pause(System.nanoTime());
        Log.i(TAG, "paused at " + engine.elapsed(System.nanoTime()) / 1_000_000 + " ms");
    }

    /** The first picture after a pause is a key frame, and it shows the screen as it is now. */
    void resume() {
        handler.post(() -> {
            engine.resume(System.nanoTime());
            keyDue = 0;
            Log.i(TAG, "resumed at " + engine.elapsed(System.nanoTime()) / 1_000_000 + " ms");
            fresh = seen;
            tick();
        });
    }

    /** Ends the video at clock time {@code end} and returns its length. */
    long finish(long end) throws IOException {
        return on(() -> {
            handler.removeCallbacks(tick);
            ending = true;
            if (display != null) display.release();
            display = null;
            if (last < 0) throw new IOException((String) null);
            length = Math.max(engine.elapsed(end), last + frameLength);
            // Hold the last picture to the end. The last frame lasts as long as the one before it.
            try {
                if (length > last + 3 * frameLength) draw(length - 2 * frameLength);
                if (length > last + 2 * frameLength) draw(length - frameLength);
                codec.signalEndOfInputStream();
            } catch (IllegalStateException e) {
                Log.w(TAG, "the video encoder had already stopped", e);
            }
            handler.removeCallbacks(tick);
            Log.i(TAG, "stopped at " + length / 1_000_000 + " ms, asked " + (System.nanoTime() - end) / 1_000_000 + " ms before");
            return length;
        });
    }

    /** Waits until everything is in the file, then gives back what the phone lent. */
    void close() {
        ending = true;
        try {
            if (writer != null) writer.join(12_000);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        if (length > 0) file.end(length / 1000);
        handler.post(() -> {
            if (display != null) display.release();
            if (textureInput != null) textureInput.release();
            if (texture != null) texture.release();
            if (egl != EGL14.EGL_NO_DISPLAY) {
                EGL14.eglMakeCurrent(egl, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT);
                if (target != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(egl, target);
                if (context != EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(egl, context);
                EGL14.eglReleaseThread();
            }
            if (codec != null) codec.release();
            if (codecInput != null) codecInput.release();
            Log.i(TAG, "drew " + frames + " pictures, and the encoder kept " + kept);
        });
        thread.quitSafely();
    }
}
