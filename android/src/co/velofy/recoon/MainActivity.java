package co.velofy.recoon;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.AppOpsManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.media.projection.MediaProjectionConfig;
import android.media.projection.MediaProjectionManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.os.SystemClock;
import android.provider.Settings;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.ForegroundColorSpan;
import android.text.style.RelativeSizeSpan;
import android.util.Size;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.RadioGroup;
import android.widget.Switch;
import android.widget.TextView;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/** The one screen: what to record, and the button that starts it. */
public final class MainActivity extends Activity {
    private static final int CONSENT = 1, ALLOW = 2, BEFORE_RECORDING = 3;
    private static final int[] SIZES = {R.id.size_s, R.id.size_m, R.id.size_l};

    private Choices settings;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Runnable changed = this::show, clock = this::showTime;
    private Switch camera, mirror, microphone, phoneSound;
    private CameraTile tile;
    private FrameLayout tileBox;
    private boolean started, filling, leave;
    private long asked;
    /** Why the last try to record did not begin, or null. */
    private String problem;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        settings = new Choices(this);
        setContentView(R.layout.main);
        Screen.edges(this, findViewById(R.id.root), findViewById(R.id.page), findViewById(R.id.foot), 520);
        camera = findViewById(R.id.camera);
        mirror = findViewById(R.id.mirror);
        microphone = findViewById(R.id.microphone);
        phoneSound = findViewById(R.id.phone_sound);
        tileBox = findViewById(R.id.tile);

        SpannableStringBuilder about = new SpannableStringBuilder(getString(R.string.phone_sound)).append('\n');
        int from = about.length();
        about.append(getString(R.string.phone_sound_about));
        about.setSpan(new RelativeSizeSpan(.85f), from, about.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        about.setSpan(new ForegroundColorSpan(getColor(R.color.soft)), from, about.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        phoneSound.setText(about);

        // With large text, or on a narrow screen, the choices go below the picture.
        if (getResources().getConfiguration().fontScale > 1.3f || getResources().getConfiguration().screenWidthDp < 340) {
            LinearLayout options = findViewById(R.id.camera_options);
            options.setOrientation(LinearLayout.VERTICAL);
            options.setPaddingRelative(options.getPaddingEnd(), 0, options.getPaddingEnd(), options.getPaddingBottom());
            LinearLayout choices = (LinearLayout) options.getChildAt(1);
            choices.setGravity(android.view.Gravity.START);
            choices.setLayoutParams(new LinearLayout.LayoutParams(-1, -2));
            ((LinearLayout.LayoutParams) choices.getChildAt(0).getLayoutParams()).topMargin = Math.round(12 * getResources().getDisplayMetrics().density);
        }

        camera.setOnCheckedChangeListener((v, on) -> { if (!filling) { settings.camera(on); if (on) ask(Manifest.permission.CAMERA); show(); } });
        microphone.setOnCheckedChangeListener((v, on) -> { if (!filling) { settings.microphone(on); if (on) ask(Manifest.permission.RECORD_AUDIO); show(); } });
        phoneSound.setOnCheckedChangeListener((v, on) -> { if (!filling) { settings.phoneSound(on); if (on) ask(Manifest.permission.RECORD_AUDIO); show(); } });
        mirror.setOnCheckedChangeListener((v, on) -> { if (!filling) { settings.mirrored(on); if (tile != null) tile.setMirrored(on); } });
        ((RadioGroup) findViewById(R.id.size)).setOnCheckedChangeListener((g, id) -> {
            for (int i = 0; i < 3; i++) if (!filling && id == SIZES[i]) settings.cameraSize(i);
            if (!filling) showTile();
        });
        ((RadioGroup) findViewById(R.id.fps)).setOnCheckedChangeListener((g, id) -> { if (!filling) settings.fps(id == R.id.fps_30 ? 30 : 60); });

        View record = findViewById(R.id.record);
        record.setContentDescription(getString(R.string.record));
        record.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View v, android.view.accessibility.AccessibilityNodeInfo i) {
                super.onInitializeAccessibilityNodeInfo(v, i);
                i.setClassName(android.widget.Button.class.getName());
            }
        });
        record.setOnClickListener(v -> record());
        findViewById(R.id.pause).setOnClickListener(v -> RecordService.toggle());
        findViewById(R.id.stop).setOnClickListener(v -> startActivity(new Intent(this, DoneActivity.class).setAction(DoneActivity.STOP)));
        findViewById(R.id.counting).setOnClickListener(v -> RecordService.cancel());
    }

    @Override
    protected void onStart() {
        super.onStart();
        started = true;
        RecordService.watch(changed);
        show();
    }

    @Override
    protected void onResume() {
        super.onResume();
        show(); // The person may come back from the system's settings.
    }

    @Override
    protected void onStop() {
        started = false;
        RecordService.unwatch(changed);
        main.removeCallbacks(clock);
        showTile();
        super.onStop();
    }

    private boolean may(String permission) { return checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED; }

    /**
     * Whether the camera can be above other apps. From Android 11 on, an app that records the screen may
     * do that for as long as it records, unless the person has forbidden it.
     */
    private boolean mayAppearOnTop() {
        if (Settings.canDrawOverlays(this)) return true;
        return Build.VERSION.SDK_INT >= 30 && !settings.topRefused() && AppOpsManager.MODE_DEFAULT
            == getSystemService(AppOpsManager.class).unsafeCheckOpRawNoThrow(AppOpsManager.OPSTR_SYSTEM_ALERT_WINDOW, Process.myUid(), getPackageName());
    }

    private boolean mayNotify() { return Build.VERSION.SDK_INT < 33 || may(Manifest.permission.POST_NOTIFICATIONS); }

    // What the screen shows

    private void show() {
        RecordService.Phase phase = RecordService.phase;
        boolean idle = phase == RecordService.Phase.IDLE, live = phase == RecordService.Phase.RECORDING || phase == RecordService.Phase.PAUSED;
        filling = true;
        camera.setChecked(settings.camera());
        mirror.setChecked(settings.mirrored());
        microphone.setChecked(settings.microphone());
        phoneSound.setChecked(settings.phoneSound());
        ((RadioGroup) findViewById(R.id.size)).check(SIZES[settings.cameraSize()]);
        ((RadioGroup) findViewById(R.id.fps)).check(settings.fps() == 30 ? R.id.fps_30 : R.id.fps_60);
        filling = false;
        enable(findViewById(R.id.settings), idle);
        findViewById(R.id.settings).setAlpha(idle ? 1 : .5f);

        showAccess(idle);
        showTile();
        if (!idle) problem = null;
        String wrong = problem != null ? problem : idle ? RecordService.problem : null;
        TextView p = findViewById(R.id.problem);
        p.setText(wrong);
        p.setVisibility(wrong == null ? View.GONE : View.VISIBLE);

        View record = findViewById(R.id.record);
        record.setVisibility(live ? View.GONE : View.VISIBLE);
        record.setEnabled(idle);
        record.setAlpha(idle ? 1 : .5f);
        ((TextView) findViewById(R.id.record_text)).setText(phase == RecordService.Phase.SAVING ? R.string.saving : R.string.record);
        findViewById(R.id.live).setVisibility(live ? View.VISIBLE : View.GONE);
        ((TextView) findViewById(R.id.pause)).setText(phase == RecordService.Phase.PAUSED ? R.string.resume : R.string.pause);
        ((TextView) findViewById(R.id.time)).setCompoundDrawablesRelativeWithIntrinsicBounds(
            phase == RecordService.Phase.PAUSED ? R.drawable.dot_grey : R.drawable.dot_red, 0, 0, 0);
        showTime();

        boolean onTop = Settings.canDrawOverlays(this), counting = phase == RecordService.Phase.COUNTDOWN && RecordService.count > 0 && !onTop;
        View count = findViewById(R.id.counting);
        count.setVisibility(counting ? View.VISIBLE : View.GONE);
        if (counting) {
            ((TextView) findViewById(R.id.count)).setText(String.valueOf(RecordService.count));
            count.setContentDescription(getString(R.string.starting_in, RecordService.count));
        }
        // Recoon makes way for what you want to record.
        if (leave && (phase == RecordService.Phase.RECORDING || phase == RecordService.Phase.COUNTDOWN && (onTop || RecordService.count == 0))) {
            leave = false;
            moveTaskToBack(true);
        }
        if (idle) showRecent(); else findViewById(R.id.recent_box).setVisibility(View.GONE);
    }

    private static void enable(View v, boolean on) {
        v.setEnabled(on);
        if (v instanceof ViewGroup) for (int i = 0; i < ((ViewGroup) v).getChildCount(); i++) enable(((ViewGroup) v).getChildAt(i), on);
    }

    private void showTime() {
        main.removeCallbacks(clock);
        RecordService.Phase phase = RecordService.phase;
        if (phase != RecordService.Phase.RECORDING && phase != RecordService.Phase.PAUSED) return;
        ((TextView) findViewById(R.id.time)).setText(Recordings.clock(RecordService.elapsed()));
        if (phase == RecordService.Phase.RECORDING) main.postDelayed(clock, 250);
    }

    /** The camera's own picture, as large as it will be on the screen. */
    private void showTile() {
        boolean idle = RecordService.phase == RecordService.Phase.IDLE;
        boolean on = started && idle && settings.camera() && may(Manifest.permission.CAMERA);
        findViewById(R.id.camera_options).setVisibility(settings.camera() && may(Manifest.permission.CAMERA) ? View.VISIBLE : View.GONE);
        if (on) {
            Size s = CameraTile.size(getWindowManager().getDefaultDisplay(), settings.cameraSize());
            if (tile == null) {
                tile = new CameraTile(this, settings.mirrored());
                tile.setContentDescription(getString(R.string.your_camera));
                tileBox.addView(tile, new FrameLayout.LayoutParams(s.getWidth(), s.getHeight()));
                tile.start();
            } else if (tile.getLayoutParams().width != s.getWidth() || tile.getLayoutParams().height != s.getHeight()) {
                tile.setLayoutParams(new FrameLayout.LayoutParams(s.getWidth(), s.getHeight()));
            }
        } else if (tile != null) {
            tile.stop();
            tileBox.removeView(tile);
            tile = null;
        }
        tileBox.setVisibility(on ? View.VISIBLE : View.GONE);
    }

    private void showRecent() {
        LinearLayout list = findViewById(R.id.recent);
        List<Recordings.Item> items = Recordings.recent(this, 5);
        findViewById(R.id.recent_box).setVisibility(items.isEmpty() ? View.GONE : View.VISIBLE);
        list.removeAllViews();
        for (Recordings.Item i : items) {
            View row = LayoutInflater.from(this).inflate(R.layout.recording, list, false);
            ((TextView) row.findViewById(R.id.title)).setText(i.name);
            ((TextView) row.findViewById(R.id.why)).setText(i.about(this, false));
            ImageView picture = row.findViewById(R.id.picture);
            picture.setClipToOutline(true);
            new Thread(() -> {
                try {
                    android.graphics.Bitmap b = getContentResolver().loadThumbnail(i.uri, new Size(256, 256), null);
                    main.post(() -> picture.setImageBitmap(b));
                } catch (IOException | RuntimeException e) {
                    // The row says enough without a picture.
                }
            }).start();
            row.setOnClickListener(v -> startActivity(new Intent(this, DoneActivity.class).setData(i.uri)));
            list.addView(row);
        }
    }

    // Access

    private void showAccess(boolean idle) {
        LinearLayout box = findViewById(R.id.access);
        box.removeAllViews();
        if (settings.camera() && !may(Manifest.permission.CAMERA)) {
            need(box, R.string.camera, R.string.need_camera, () -> allow(Manifest.permission.CAMERA));
        }
        if (settings.camera() && !mayAppearOnTop()) need(box, R.string.need_overlay_title, R.string.need_overlay, this::openOnTop);
        if ((settings.microphone() || settings.phoneSound()) && !may(Manifest.permission.RECORD_AUDIO)) {
            need(box, R.string.microphone, R.string.need_sound, () -> allow(Manifest.permission.RECORD_AUDIO));
        }
        if (!mayNotify()) need(box, R.string.need_notes_title, R.string.need_notes, () -> allow(Manifest.permission.POST_NOTIFICATIONS));
        box.setVisibility(idle && box.getChildCount() > 0 ? View.VISIBLE : View.GONE);
    }

    private void need(LinearLayout box, int title, int why, Runnable allow) {
        View row = LayoutInflater.from(this).inflate(R.layout.access, box, false);
        ((TextView) row.findViewById(R.id.title)).setText(title);
        ((TextView) row.findViewById(R.id.why)).setText(why);
        View button = row.findViewById(R.id.allow);
        button.setContentDescription(getString(R.string.allow) + ", " + getString(title));
        button.setOnClickListener(v -> allow.run());
        box.addView(row);
    }

    private void ask(String permission) { if (!may(permission)) allow(permission); }

    private void allow(String permission) {
        asked = SystemClock.elapsedRealtime();
        requestPermissions(new String[] {permission}, ALLOW);
    }

    private void openOnTop() {
        Uri me = Uri.parse("package:" + getPackageName());
        try {
            startActivity(new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, me));
        } catch (RuntimeException e) { // Some phones have no such screen for one app.
            startActivity(new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION));
        }
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] names, int[] answers) {
        // An answer without a question means that the person said no for good. Only the settings can change that.
        boolean silent = SystemClock.elapsedRealtime() - asked < 350;
        for (int i = 0; i < names.length; i++) {
            if (answers[i] == PackageManager.PERMISSION_GRANTED) continue;
            if (code == ALLOW && silent) {
                startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + getPackageName())));
                break;
            }
            if (Manifest.permission.POST_NOTIFICATIONS.equals(names[i])) settings.notesRefused(true);
            if (code != BEFORE_RECORDING) continue;
            // What was refused is switched off, so the screen shows what will be recorded.
            if (Manifest.permission.CAMERA.equals(names[i])) settings.camera(false);
            if (Manifest.permission.RECORD_AUDIO.equals(names[i])) {
                settings.microphone(false);
                settings.phoneSound(false);
            }
        }
        show();
        // An empty answer means that the question was interrupted.
        if (code == BEFORE_RECORDING && names.length > 0) recordAsAllowed();
    }

    // Recording

    private void record() {
        if (RecordService.phase != RecordService.Phase.IDLE) return;
        problem = null;
        RecordService.problem = null;
        if (RecordService.free() < 500_000_000L) {
            problem = getString(R.string.full);
            show();
            return;
        }
        List<String> need = new ArrayList<>();
        if (settings.camera() && !may(Manifest.permission.CAMERA)) need.add(Manifest.permission.CAMERA);
        if ((settings.microphone() || settings.phoneSound()) && !may(Manifest.permission.RECORD_AUDIO)) need.add(Manifest.permission.RECORD_AUDIO);
        if (!mayNotify() && !settings.notesRefused()) need.add(Manifest.permission.POST_NOTIFICATIONS);
        if (need.isEmpty()) {
            recordAsAllowed();
        } else {
            asked = SystemClock.elapsedRealtime();
            requestPermissions(need.toArray(new String[0]), BEFORE_RECORDING);
        }
    }

    private void recordAsAllowed() {
        if (settings.camera() && may(Manifest.permission.CAMERA) && !mayAppearOnTop()) {
            new AlertDialog.Builder(this).setTitle(R.string.ask_overlay_title).setMessage(R.string.ask_overlay)
                .setPositiveButton(R.string.ask_overlay_yes, (d, w) -> openOnTop())
                .setNegativeButton(R.string.ask_overlay_no, (d, w) -> {
                    settings.camera(false);
                    show();
                    askToShareTheScreen();
                }).show();
            return;
        }
        askToShareTheScreen();
    }

    /** Android asks this for every single recording, and nothing is recorded without a yes. */
    private void askToShareTheScreen() {
        MediaProjectionManager m = getSystemService(MediaProjectionManager.class);
        startActivityForResult(Build.VERSION.SDK_INT >= 34 ? m.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
            : m.createScreenCaptureIntent(), CONSENT);
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        if (code != CONSENT || result != RESULT_OK || data == null) return;
        leave = true;
        RecordService.begin(this, result, data);
    }
}
