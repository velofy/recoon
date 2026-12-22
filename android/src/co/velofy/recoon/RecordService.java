package co.velofy.recoon;

import android.Manifest;
import android.app.Activity;
import android.app.KeyguardManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.content.res.Configuration;
import android.graphics.drawable.Icon;
import android.hardware.display.DisplayManager;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.ParcelFileDescriptor;
import android.os.PowerManager;
import android.os.StatFs;
import android.provider.Settings;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.Display;
import android.view.Gravity;
import android.view.WindowManager;
import android.widget.TextView;
import java.io.IOException;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

/** Records in the background, and shows its time and its controls in a notification. */
public final class RecordService extends Service {
    enum Phase { IDLE, COUNTDOWN, RECORDING, PAUSED, SAVING }

    private static final String TAG = "Recoon", BEGIN = "begin", TOGGLE = "toggle", CANCEL = "cancel";
    private static final int LIVE = 1, SAVED = 2;
    /** Recording stops while there is still room to finish the file. */
    private static final long LEAST_FREE = 150_000_000L;
    /** Before Android 11, the system's MP4 writer counts places in the file with 32 bits. */
    private static final long LARGEST = Build.VERSION.SDK_INT >= 30 ? Long.MAX_VALUE : 3_900_000_000L;

    // What the screens show. Only for the main thread.
    static Phase phase = Phase.IDLE;
    static int count;
    /** Why the last recording did not start or was not saved, or null. */
    static String problem;
    /** The last recording, with what there is to say about it. */
    static Uri saved;
    static List<String> savedNotes;
    /** Whether the screen that shows a finished recording is in front. */
    static boolean showing;
    private static final Set<Runnable> watchers = new LinkedHashSet<>();
    private static RecordService live;

    static void watch(Runnable r) { watchers.add(r); }
    static void unwatch(Runnable r) { watchers.remove(r); }

    /** The length of the recording so far, in milliseconds. */
    static long elapsed() { return live == null || live.recorder == null ? 0 : live.recorder.elapsed() / 1_000_000; }

    /** Starts the countdown. {@code consent} is the system's answer to its own question to the person. */
    static void begin(Activity from, int result, Intent consent) {
        from.startForegroundService(new Intent(from, RecordService.class).setAction(BEGIN).putExtra("result", result).putExtra("consent", consent));
    }

    static void toggle() { if (live != null) live.togglePause(); }
    static void cancel() { if (live != null) live.cancelCountdown(); }
    static void stop() { if (live != null) live.finish(null); }

    private final Handler main = new Handler(Looper.getMainLooper());
    private NotificationManager notes;
    private Choices settings;
    private MediaProjection projection;
    private CameraWindow camera;
    private TextView countView;
    private Recorder recorder;
    private Uri file;
    private ParcelFileDescriptor out;
    private PowerManager.WakeLock awake;
    private boolean pausedByScreen, cameraRefused;

    private final MediaProjection.Callback ended = new MediaProjection.Callback() {
        @Override
        public void onStop() {
            if (phase == Phase.COUNTDOWN) cancelCountdown(); else finish(getString(R.string.why_ended));
        }
    };

    private final BroadcastReceiver screen = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            if (Intent.ACTION_SCREEN_OFF.equals(i.getAction())) screenOff();
            else if (Intent.ACTION_USER_PRESENT.equals(i.getAction()) || !getSystemService(KeyguardManager.class).isKeyguardLocked()) screenOn();
        }
    };

    @Override
    public IBinder onBind(Intent i) { return null; }

    @Override
    public void onCreate() {
        super.onCreate();
        live = this;
        settings = new Choices(this);
        notes = getSystemService(NotificationManager.class);
        NotificationChannel recording = new NotificationChannel("recording", getString(R.string.note_channel), NotificationManager.IMPORTANCE_LOW);
        recording.setShowBadge(false);
        notes.createNotificationChannel(recording);
        NotificationChannel done = new NotificationChannel("saved", getString(R.string.note_channel_done), NotificationManager.IMPORTANCE_DEFAULT);
        done.setSound(null, null);
        notes.createNotificationChannel(done);
        IntentFilter f = new IntentFilter(Intent.ACTION_SCREEN_OFF);
        f.addAction(Intent.ACTION_SCREEN_ON);
        f.addAction(Intent.ACTION_USER_PRESENT);
        registerReceiver(screen, f);
    }

    @Override
    public int onStartCommand(Intent i, int flags, int id) {
        String action = i == null ? null : i.getAction();
        if (BEGIN.equals(action) && phase == Phase.IDLE) begin(i);
        else if (TOGGLE.equals(action)) togglePause();
        else if (CANCEL.equals(action)) cancelCountdown();
        if (phase == Phase.IDLE) stopSelf();
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        unregisterReceiver(screen);
        live = null;
        super.onDestroy();
    }

    private void go(Phase to) {
        phase = to;
        if (to != Phase.IDLE) notes.notify(LIVE, note());
        for (Runnable r : watchers.toArray(new Runnable[0])) r.run();
    }

    private boolean may(String permission) { return checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED; }

    // Starting

    private void begin(Intent i) {
        problem = null;
        notes.cancel(SAVED);
        boolean sound = may(Manifest.permission.RECORD_AUDIO) && (settings.microphone() || settings.phoneSound());
        boolean picture = settings.camera() && may(Manifest.permission.CAMERA);
        cameraRefused = false;
        phase = Phase.COUNTDOWN;
        count = 3;
        try {
            int types = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION;
            if (Build.VERSION.SDK_INT >= 30) {
                if (sound) types |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE;
                if (picture) types |= ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA;
            }
            startForeground(LIVE, note(), types);
            Intent consent = i.getParcelableExtra("consent");
            projection = getSystemService(MediaProjectionManager.class).getMediaProjection(i.getIntExtra("result", 0), consent);
            if (projection == null) throw new IllegalStateException("Android did not share the screen.");
            projection.registerCallback(ended, main);
        } catch (RuntimeException e) {
            Log.e(TAG, "the projection did not start", e);
            failed(getString(R.string.did_not_start, why(e)));
            return;
        }
        if (picture) {
            try {
                CameraWindow c = new CameraWindow(this);
                c.show();
                camera = c;
            } catch (RuntimeException e) { // Recoon may not appear on top.
                Log.w(TAG, "the camera's window did not open", e);
                cameraRefused = true;
            }
            settings.topRefused(cameraRefused);
        }
        awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.SCREEN_BRIGHT_WAKE_LOCK, "recoon:recording");
        awake.acquire();
        count(3);
    }

    private void count(int n) {
        if (phase != Phase.COUNTDOWN) return;
        count = n;
        if (n > 0) {
            showCount(n);
            go(Phase.COUNTDOWN);
            main.postDelayed(() -> count(n - 1), 1000);
        } else {
            hideCount();
            go(Phase.COUNTDOWN);
            // A moment for the number, or for Recoon's own screen, to leave. They are not in the video.
            main.postDelayed(this::record, Settings.canDrawOverlays(this) ? 200 : 700);
        }
    }

    /** Above the other apps when that is allowed. Otherwise Recoon's own screen shows the number. */
    private void showCount(int n) {
        if (countView == null && Settings.canDrawOverlays(this)) {
            float dp = getResources().getDisplayMetrics().density;
            TextView v = new TextView(this);
            v.setBackgroundResource(R.drawable.count);
            v.setTextColor(0xFFFFFFFF);
            v.setTextSize(android.util.TypedValue.COMPLEX_UNIT_DIP, 96);
            v.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
            v.setIncludeFontPadding(false);
            v.setGravity(Gravity.CENTER);
            v.setOnClickListener(x -> cancelCountdown());
            WindowManager.LayoutParams p = CameraWindow.params(true);
            p.gravity = Gravity.CENTER;
            p.width = p.height = Math.round(180 * dp);
            try {
                getSystemService(WindowManager.class).addView(v, p);
                countView = v;
            } catch (RuntimeException e) {
                Log.w(TAG, "the countdown's window did not open", e);
            }
        }
        if (countView != null) {
            countView.setText(String.valueOf(n));
            countView.setContentDescription(getString(R.string.starting_in, n));
        }
    }

    private void hideCount() {
        if (countView != null) getSystemService(WindowManager.class).removeViewImmediate(countView);
        countView = null;
    }

    private void cancelCountdown() {
        if (phase != Phase.COUNTDOWN) return;
        hideCount();
        end();
        go(Phase.IDLE);
        stopSelf();
    }

    private void record() {
        if (phase != Phase.COUNTDOWN) return;
        try {
            DisplayMetrics screen = new DisplayMetrics();
            getSystemService(DisplayManager.class).getDisplay(Display.DEFAULT_DISPLAY).getRealMetrics(screen);
            boolean sound = may(Manifest.permission.RECORD_AUDIO);
            file = Recordings.create(this);
            out = getContentResolver().openFileDescriptor(file, "rw");
            if (out == null) throw new IOException("Android gave Recoon no place for the file.");
            recorder = new Recorder(this, projection, out.getFileDescriptor(), screen, settings.fps(),
                sound && settings.microphone(), sound && settings.phoneSound(),
                () -> main.post(() -> finish(getString(R.string.why_encoder))));
        } catch (IOException | RuntimeException e) {
            Log.e(TAG, "recording did not start", e);
            discard();
            failed(getString(R.string.did_not_start, why(e)));
            return;
        }
        if (cameraRefused) recorder.notes.add(getString(R.string.no_camera));
        pausedByScreen = false;
        go(Phase.RECORDING);
        main.postDelayed(this::look, 2000);
    }

    private void failed(String why) {
        problem = why;
        hideCount();
        end();
        if (may33()) notes.notify(SAVED, new Notification.Builder(this, "saved").setSmallIcon(R.drawable.mark_small)
            .setContentTitle(getString(R.string.note_failed)).setContentText(why).setStyle(new Notification.BigTextStyle().bigText(why))
            .setAutoCancel(true).setContentIntent(PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE)).build());
        go(Phase.IDLE);
        stopSelf();
    }

    private boolean may33() { return Build.VERSION.SDK_INT < 33 || may(Manifest.permission.POST_NOTIFICATIONS); }

    private static String why(Throwable e) { return e.getMessage() == null ? e.getClass().getSimpleName() : e.getMessage(); }

    // While recording

    /** Looks after the phone's storage. */
    private void look() {
        if (phase != Phase.RECORDING && phase != Phase.PAUSED) return;
        if (free() < LEAST_FREE || recorder.failed()) finish(getString(R.string.why_full));
        else if (recorder.bytes() > LARGEST) finish(getString(R.string.why_long));
        else main.postDelayed(this::look, 2000);
    }

    static long free() { return new StatFs(Environment.getExternalStorageDirectory().getPath()).getAvailableBytes(); }

    private void togglePause() {
        pausedByScreen = false;
        if (phase == Phase.RECORDING) {
            recorder.pause();
            go(Phase.PAUSED);
        } else if (phase == Phase.PAUSED) {
            recorder.resume();
            go(Phase.RECORDING);
        }
    }

    /** With the screen off there is nothing to see, so the recording waits. That also keeps the lock screen out of it. */
    private void screenOff() {
        if (phase == Phase.COUNTDOWN) cancelCountdown();
        if (camera != null) camera.rest(true);
        if (phase != Phase.RECORDING) return;
        togglePause();
        pausedByScreen = true;
    }

    private void screenOn() {
        if (camera != null) camera.rest(false);
        if (pausedByScreen) togglePause();
    }

    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now);
        // The new size of the screen is known a moment later on some phones.
        if (camera != null) main.postDelayed(() -> { if (camera != null) camera.screenChanged(); }, 150);
    }

    // Ending

    /** Saves the video. {@code why} says why it ended, when it was not the person who ended it. */
    private void finish(String why) {
        if (phase == Phase.COUNTDOWN) cancelCountdown();
        if (phase != Phase.RECORDING && phase != Phase.PAUSED) return;
        long now = System.nanoTime();
        go(Phase.SAVING);
        Recorder r = recorder;
        new Thread(() -> {
            String failure = null;
            try {
                r.stop(now);
                out.close();
                Recordings.publish(this, file);
            } catch (IOException | RuntimeException e) {
                Log.e(TAG, "the recording was not saved", e);
                failure = getString(R.string.not_saved, e.getMessage() == null ? getString(R.string.no_picture) : e.getMessage());
            }
            String failed = failure;
            main.post(() -> {
                recorder = null;
                if (failed != null) {
                    discard();
                    failed(failed);
                    return;
                }
                if (why != null) r.notes.add(0, why);
                saved = file;
                savedNotes = r.notes;
                tell(why);
                end();
                go(Phase.IDLE);
                stopSelf();
            });
        }, "recoon-save").start();
    }

    private void discard() {
        try {
            if (out != null) out.close();
        } catch (IOException e) {
            Log.w(TAG, "the file did not close", e);
        }
        if (file != null) Recordings.delete(this, file);
        out = null;
        file = null;
    }

    /** Gives back the screen, the camera and the light. */
    private void end() {
        if (camera != null) camera.hide();
        camera = null;
        if (projection != null) {
            projection.unregisterCallback(ended);
            projection.stop();
        }
        projection = null;
        if (awake != null && awake.isHeld()) awake.release();
        awake = null;
        stopForeground(STOP_FOREGROUND_REMOVE);
    }

    // Notifications

    private PendingIntent service(String action) {
        return PendingIntent.getService(this, 0, new Intent(this, RecordService.class).setAction(action), PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification.Action action(int icon, int title, PendingIntent go) {
        return new Notification.Action.Builder(Icon.createWithResource(this, icon), getString(title), go).build();
    }

    private Notification note() {
        Notification.Builder b = new Notification.Builder(this, "recording").setSmallIcon(R.drawable.mark_small).setColor(getColor(R.color.record))
            .setOngoing(true).setOnlyAlertOnce(true).setShowWhen(false).setCategory(Notification.CATEGORY_SERVICE)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setContentIntent(PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE));
        if (Build.VERSION.SDK_INT >= 31) b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        // Stop opens a screen, which also closes the panel that the notifications are in.
        PendingIntent stop = PendingIntent.getActivity(this, 1, new Intent(this, DoneActivity.class).setAction(DoneActivity.STOP), PendingIntent.FLAG_IMMUTABLE);
        long elapsed = recorder == null ? 0 : recorder.elapsed() / 1_000_000;
        switch (phase) {
            case COUNTDOWN:
                b.setContentTitle(getString(R.string.note_starting)).addAction(action(R.drawable.ic_stop, R.string.cancel, service(CANCEL)));
                break;
            case RECORDING:
                b.setContentTitle(getString(R.string.note_recording)).setWhen(System.currentTimeMillis() - elapsed).setShowWhen(true).setUsesChronometer(true)
                    .addAction(action(R.drawable.ic_pause, R.string.pause, service(TOGGLE))).addAction(action(R.drawable.ic_stop, R.string.stop, stop));
                break;
            case PAUSED:
                b.setContentTitle(getString(R.string.note_paused, Recordings.clock(elapsed)))
                    .addAction(action(R.drawable.ic_resume, R.string.resume, service(TOGGLE))).addAction(action(R.drawable.ic_stop, R.string.stop, stop));
                break;
            default:
                b.setContentTitle(getString(R.string.note_saving));
        }
        return b.build();
    }

    /** Says that the video is ready, for when Android does not let Recoon open its own screen. */
    private void tell(String why) {
        if (showing) return;
        Intent open = new Intent(this, DoneActivity.class).setData(saved).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        String name = why;
        if (name == null) {
            Recordings.Item i = Recordings.find(this, saved);
            name = i == null ? "" : i.name;
        }
        if (may33()) notes.notify(SAVED, new Notification.Builder(this, "saved").setSmallIcon(R.drawable.mark_small).setColor(getColor(R.color.record))
            .setContentTitle(getString(R.string.note_saved)).setContentText(name).setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(this, 2, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT))
            .addAction(action(R.drawable.ic_share, R.string.share,
                PendingIntent.getActivity(this, 3, Recordings.share(this, saved), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT)))
            .build());
        // Allowed for an app that may appear on top.
        if (why != null && Settings.canDrawOverlays(this)) {
            try {
                startActivity(open);
            } catch (RuntimeException e) {
                Log.w(TAG, "the notification has to do", e);
            }
        }
    }

    static void forgetNote(Context c) { c.getSystemService(NotificationManager.class).cancel(SAVED); }
}
