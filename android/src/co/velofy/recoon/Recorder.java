package co.velofy.recoon;

import android.content.Context;
import android.media.AudioRecord;
import android.media.projection.MediaProjection;
import android.util.DisplayMetrics;
import java.io.FileDescriptor;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/** Records the whole screen at its own pixels, with the microphone and the phone's sound in one track. */
final class Recorder {
    /** Things the person should know about this video, in their language. */
    final List<String> notes = new ArrayList<>();

    private final Engine engine = new Engine();
    private final Mp4 file;
    private final Picture picture;
    private Sound sound;

    Recorder(Context c, MediaProjection projection, FileDescriptor to, DisplayMetrics screen, int fps,
             boolean microphone, boolean phoneSound, Runnable broken) throws IOException {
        AudioRecord voice = microphone ? Sound.microphone() : null;
        AudioRecord phone = phoneSound ? Sound.phone(projection) : null;
        if (microphone && voice == null) notes.add(c.getString(R.string.no_microphone));
        if (phoneSound && phone == null) notes.add(c.getString(R.string.no_phone_sound));
        boolean silent = voice == null && phone == null;
        file = new Mp4(to, silent ? 1 : 2);
        picture = new Picture(engine, file, fps, broken);
        try {
            if (!silent) {
                sound = new Sound(engine, file);
                if (voice != null) sound.add(Engine.MICROPHONE, voice);
                if (phone != null) sound.add(Engine.PHONE, phone);
                sound.start();
            }
            picture.start(projection, screen);
        } catch (IOException | RuntimeException e) {
            release();
            throw e instanceof IOException ? (IOException) e : new IOException(e.getMessage(), e);
        }
        if (picture.width < screen.widthPixels / 2 * 2) {
            notes.add(c.getString(R.string.less_pixels, screen.widthPixels, screen.heightPixels));
        }
    }

    void pause() { picture.pause(); }
    void resume() { picture.resume(); }

    /** The length of the video so far, in nanoseconds. */
    long elapsed() { return engine.elapsed(System.nanoTime()); }

    long bytes() { return file.bytes(); }
    boolean failed() { return file.failed(); }

    /** Ends the video at clock time {@code end}. It takes a moment, so not on the main thread. */
    void stop(long end) throws IOException {
        try {
            if (sound != null) sound.until(engine.elapsed(end));
            long length = picture.finish(end);
            if (sound != null) sound.finish(length);
        } catch (IOException e) {
            release();
            throw e;
        }
        release();
    }

    private void release() throws IOException {
        picture.close();
        if (sound != null) sound.close();
        try {
            file.close();
        } finally {
            engine.close();
        }
    }
}
