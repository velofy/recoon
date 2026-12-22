package co.velofy.signal;

import android.app.Activity;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTimestamp;
import android.media.AudioTrack;
import android.os.Bundle;
import android.view.View;

/**
 * A picture and a sound that can be measured in a recording. Every second a tone of 1000 Hz sounds
 * for a tenth of a second, and the band at the top is white for as long. A bar moves all the time, and
 * a field of lines one pixel wide shows whether the video has the screen's own pixels.
 */
public final class SignalActivity extends Activity {
    private static final int RATE = 48000;
    private AudioTrack track;
    private volatile boolean on;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(new Signal(this));
    }

    @Override
    protected void onStart() {
        super.onStart();
        on = true;
        track = new AudioTrack.Builder()
            .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
            .setAudioFormat(new AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build()).build();
        track.play();
        AudioTrack to = track;
        new Thread(() -> {
            short[] block = new short[960];
            long frame = 0;
            while (on) {
                for (int i = 0; i < 480; i++, frame++) {
                    boolean beep = frame % RATE < RATE / 10;
                    block[2 * i] = block[2 * i + 1] = (short) (beep ? 12000 * Math.sin(frame * 2 * Math.PI * 1000 / RATE) : 0);
                }
                if (to.write(block, 0, block.length) < 0) break;
            }
            to.release();
        }).start();
    }

    @Override
    protected void onStop() {
        on = false;
        super.onStop();
    }

    private final class Signal extends View {
        private final Paint p = new Paint();
        private final AudioTimestamp at = new AudioTimestamp();

        Signal(Context c) { super(c); }

        private boolean flash() {
            if (track == null || !track.getTimestamp(at)) return false;
            long heard = at.framePosition + (System.nanoTime() - at.nanoTime) * RATE / 1_000_000_000L;
            return heard % RATE < RATE / 10;
        }

        @Override
        protected void onDraw(Canvas c) {
            int w = getWidth(), h = getHeight();
            c.drawColor(Color.rgb(20, 60, 140));
            p.setColor(flash() ? Color.WHITE : Color.BLACK);
            c.drawRect(0, h * .15f, w, h * .25f, p);
            p.setColor(Color.rgb(230, 180, 40));
            float x = System.nanoTime() / 1_000_000 % 2000 / 2000f * w;
            c.drawRect(x - w * .04f, h * .30f, x + w * .04f, h * .40f, p);
            p.setAntiAlias(false);
            p.setStrokeWidth(1);
            for (int i = 0; i < 100; i++) {
                p.setColor(i % 2 == 0 ? Color.WHITE : Color.BLACK);
                c.drawRect(w / 2 + i, h * .45f, w / 2 + i + 1, h * .50f, p);
            }
            p.setColor(Color.WHITE);
            p.setTextSize(h * .04f);
            c.drawText(String.valueOf(System.nanoTime() / 1_000_000 % 1_000_000), w * .1f, h * .56f, p);
            postInvalidateOnAnimation();
        }
    }
}
