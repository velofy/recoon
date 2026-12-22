package co.velofy.recoon;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.graphics.Bitmap;
import android.net.Uri;
import android.os.Bundle;
import android.util.Size;
import android.view.View;
import android.widget.ImageView;
import android.widget.MediaController;
import android.widget.TextView;
import android.widget.VideoView;
import java.io.IOException;

/** Shows one recording: play it, share it or delete it. Other apps cannot open this screen. */
public final class DoneActivity extends Activity {
    /** Ends the recording first. */
    static final String STOP = "stop";

    private final Runnable changed = this::show;
    private Uri shown;
    private VideoView video;
    private int place;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(R.layout.done);
        Screen.edges(this, findViewById(R.id.root), findViewById(R.id.stage), findViewById(R.id.foot), 520);
        video = findViewById(R.id.video);
        MediaController controls = new MediaController(this);
        controls.setAnchorView(video);
        video.setMediaController(controls);
        video.setOnCompletionListener(p -> {
            findViewById(R.id.play).setVisibility(View.VISIBLE);
            place = 0;
        });
        findViewById(R.id.play).setOnClickListener(v -> play());
        findViewById(R.id.share).setOnClickListener(v -> startActivity(Recordings.share(this, shown)));
        findViewById(R.id.delete).setOnClickListener(v -> askToDelete());
        findViewById(R.id.back).setOnClickListener(v -> back());
        take(getIntent(), saved == null);
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        setIntent(i);
        take(i, true);
    }

    private void take(Intent i, boolean fresh) {
        shown = i.getData();
        if (fresh && STOP.equals(i.getAction())) RecordService.stop();
        show();
    }

    @Override
    protected void onStart() {
        super.onStart();
        RecordService.showing = true;
        RecordService.watch(changed);
        show();
    }

    @Override
    protected void onStop() {
        RecordService.showing = false;
        RecordService.unwatch(changed);
        super.onStop();
    }

    @Override
    protected void onPause() {
        if (video.isPlaying()) {
            place = video.getCurrentPosition();
            video.pause();
            findViewById(R.id.play).setVisibility(View.VISIBLE);
        }
        super.onPause();
    }

    private void show() {
        boolean saving = shown == null && RecordService.phase != RecordService.Phase.IDLE;
        if (shown == null && !saving) {
            // The recording has just ended, or it was over before this screen opened.
            if (RecordService.saved == null || RecordService.problem != null) {
                back();
                return;
            }
            shown = RecordService.saved;
        }
        findViewById(R.id.saving).setVisibility(saving ? View.VISIBLE : View.GONE);
        for (int id : new int[] {R.id.foot, R.id.play, R.id.picture}) findViewById(id).setVisibility(saving ? View.INVISIBLE : View.VISIBLE);
        if (saving) return;

        Recordings.Item item = Recordings.find(this, shown);
        ((TextView) findViewById(R.id.title)).setText(item == null ? getString(R.string.gone) : item.name);
        ((TextView) findViewById(R.id.why)).setText(item == null ? "" : item.about(this, true));
        for (int id : new int[] {R.id.play, R.id.buttons}) findViewById(id).setVisibility(item == null ? View.GONE : View.VISIBLE);
        boolean last = shown.equals(RecordService.saved);
        TextView note = findViewById(R.id.note);
        note.setText(last && RecordService.savedNotes != null ? String.join("\n", RecordService.savedNotes) : "");
        note.setVisibility(note.length() == 0 ? View.GONE : View.VISIBLE);
        if (last) RecordService.forgetNote(this);
        if (item == null) return;
        findViewById(R.id.play).setVisibility(video.isPlaying() ? View.GONE : View.VISIBLE);
        Uri of = shown;
        ImageView picture = findViewById(R.id.picture);
        if (of.equals(picture.getTag())) return;
        picture.setTag(of);
        picture.setImageDrawable(null);
        video.setVisibility(View.INVISIBLE);
        place = 0;
        new Thread(() -> {
            try {
                Bitmap b = getContentResolver().loadThumbnail(of, new Size(1080, 1080), null);
                runOnUiThread(() -> { if (of.equals(shown)) picture.setImageBitmap(b); });
            } catch (IOException | RuntimeException e) {
                // It plays without one.
            }
        }).start();
    }

    private void play() {
        findViewById(R.id.play).setVisibility(View.GONE);
        if (video.getVisibility() != View.VISIBLE) {
            video.setVisibility(View.VISIBLE);
            video.setVideoURI(shown);
            video.setOnInfoListener((p, what, extra) -> {
                if (what == android.media.MediaPlayer.MEDIA_INFO_VIDEO_RENDERING_START) findViewById(R.id.picture).setVisibility(View.INVISIBLE);
                return false;
            });
        }
        if (place > 0) video.seekTo(place);
        video.start();
    }

    private void askToDelete() {
        new AlertDialog.Builder(this).setMessage(R.string.delete_ask).setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.delete, (d, w) -> {
                video.stopPlayback();
                if (Recordings.delete(this, shown)) back();
                else new AlertDialog.Builder(this).setMessage(R.string.delete_failed).setPositiveButton(android.R.string.ok, null).show();
            }).show();
    }

    private void back() {
        startActivity(new Intent(this, MainActivity.class));
        finish();
    }
}
