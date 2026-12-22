package co.velofy.recoon;

/** The engine in core/: the video's clock, the sound mixer and the encoding plan. Times are nanoseconds. */
final class Engine {
    static { System.loadLibrary("recoon"); }

    static final int PHONE = 0, MICROPHONE = 1;
    static final int RATE = 48000;

    private long raw = open();

    synchronized void close() {
        if (raw != 0) free(raw);
        raw = 0;
    }

    /** The first picture arrived at {@code t}. Later calls change nothing. */
    synchronized void begin(long t) { if (raw != 0) begin(raw, t); }
    synchronized void pause(long t) { if (raw != 0) pause(raw, t); }
    synchronized void resume(long t) { if (raw != 0) resume(raw, t); }

    /** The length of the video at {@code t}. During a pause it stays where the pause began. */
    synchronized long elapsed(long t) { return raw == 0 ? 0 : elapsed(raw, t); }

    /** Video time for a clock time, or -1 when that moment is not in the video. */
    synchronized long map(long t) { return raw == 0 ? -1 : map(raw, t); }

    /** The first sound frame that has not been taken yet. */
    synchronized long position() { return raw == 0 ? 0 : position(raw); }

    synchronized void add(int source, float[] stereo, int count, long frame) {
        if (raw != 0 && frame >= 0) add(raw, source, stereo, count, frame);
    }

    /** Fills {@code out} with mixed sound up to {@code frame} and returns how many samples it holds. */
    synchronized int take(long frame, float[] out) { return raw == 0 ? 0 : take(raw, frame, out); }

    static long frameAt(long t) { return Math.round(t * (RATE / 1e9)); }

    /** The engine plans for screens that are wider than high, so a phone held upright is turned. */
    static long bitsPerSecond(int width, int height, int fps) {
        return bits(Math.max(width, height), Math.min(width, height), fps);
    }

    private static native long open();
    private static native void free(long e);
    private static native void begin(long e, long t);
    private static native void pause(long e, long t);
    private static native void resume(long e, long t);
    private static native long elapsed(long e, long t);
    private static native long map(long e, long t);
    private static native long position(long e);
    private static native void add(long e, int source, float[] samples, int count, long at);
    private static native int take(long e, long frame, float[] out);
    private static native long bits(int width, int height, int fps);
}
