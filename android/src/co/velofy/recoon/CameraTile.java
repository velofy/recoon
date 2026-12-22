package co.velofy.recoon;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.Outline;
import android.graphics.SurfaceTexture;
import android.graphics.drawable.GradientDrawable;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.DisplayMetrics;
import android.util.Log;
import android.util.Size;
import android.view.Display;
import android.view.Gravity;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.view.ViewOutlineProvider;
import android.widget.FrameLayout;
import android.widget.TextView;
import java.util.Collections;

/** The front camera in a small rounded rectangle, as you see it in a mirror. */
@SuppressLint("ViewConstructor")
final class CameraTile extends FrameLayout implements TextureView.SurfaceTextureListener {
    private static final String TAG = "Recoon";
    /** Opening and closing a camera is slow and has to happen in order, so one thread does it for every tile. */
    private static final Handler WORK;
    static {
        HandlerThread t = new HandlerThread("recoon-camera");
        t.start();
        WORK = new Handler(t.getLooper());
    }

    private final CameraManager cameras;
    private final TextureView view;
    private final TextView busy;
    private boolean mirrored;

    // What follows is touched only on WORK.
    private boolean wanted, opening;
    private SurfaceTexture texture;
    private CameraDevice device;
    private Surface surface;
    // Written on WORK and read where the view is laid out.
    private volatile Size picture;
    private volatile boolean sideways;

    private final CameraManager.AvailabilityCallback available = new CameraManager.AvailabilityCallback() {
        @Override
        public void onCameraAvailable(String id) { WORK.postDelayed(CameraTile.this::open, 300); }
    };

    CameraTile(Context c, boolean mirrored) {
        super(c);
        this.mirrored = mirrored;
        cameras = c.getSystemService(CameraManager.class);
        float dp = getResources().getDisplayMetrics().density;
        setBackgroundColor(Color.BLACK);
        busy = new TextView(c);
        busy.setText(R.string.camera_busy);
        busy.setTextColor(0xFFBBBBBB);
        busy.setTextSize(11);
        busy.setGravity(Gravity.CENTER);
        busy.setPadding((int) (6 * dp), 0, (int) (6 * dp), 0);
        busy.setVisibility(INVISIBLE);
        addView(busy, new LayoutParams(-1, -1));
        view = new TextureView(c);
        view.setOpaque(false);
        view.setSurfaceTextureListener(this);
        addView(view, new LayoutParams(-1, -1));

        GradientDrawable border = new GradientDrawable();
        border.setCornerRadius(14 * dp);
        border.setStroke(Math.round(2 * dp), 0xE6FFFFFF);
        setForeground(border);
        setOutlineProvider(new ViewOutlineProvider() {
            @Override
            public void getOutline(View v, Outline o) { o.setRoundRect(0, 0, v.getWidth(), v.getHeight(), 14 * dp); }
        });
        setClipToOutline(true);
    }

    /**
     * The tile's size on this screen. It has the shape of a front camera's own picture, 3 to 4, and
     * stands or lies as the phone does. A tablet gets a larger one.
     */
    static Size size(Display display, int size) {
        DisplayMetrics m = new DisplayMetrics();
        display.getRealMetrics(m);
        boolean tablet = Math.min(m.widthPixels, m.heightPixels) >= 600 * m.density;
        float dp = m.density * (tablet ? 1.4f : 1);
        int shorter = Math.round(new int[] {93, 126, 171}[size] * dp), longer = Math.round(new int[] {124, 168, 228}[size] * dp);
        return m.widthPixels > m.heightPixels ? new Size(longer, shorter) : new Size(shorter, longer);
    }

    void setMirrored(boolean on) {
        mirrored = on;
        turn();
    }

    void start() {
        WORK.post(() -> {
            if (wanted) return;
            wanted = true;
            cameras.registerAvailabilityCallback(available, WORK);
            open();
        });
    }

    void stop() {
        WORK.post(() -> {
            if (wanted) cameras.unregisterAvailabilityCallback(available);
            wanted = false;
            close();
        });
    }

    // The camera

    private String front() throws CameraAccessException {
        String any = null;
        for (String id : cameras.getCameraIdList()) {
            Integer facing = cameras.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
            if (facing != null && facing == CameraCharacteristics.LENS_FACING_FRONT) return id;
            if (any == null) any = id;
        }
        return any;
    }

    /** The smallest 4 to 3 picture that is sharp in the largest tile, or the largest one there is. */
    private static Size choose(Size[] all) {
        Size best = null;
        for (int pass = 0; pass < 2 && best == null; pass++) {
            for (Size s : all) {
                if (pass == 0 && s.getWidth() * 3 != s.getHeight() * 4) continue;
                if (s.getHeight() > 1200) continue;
                boolean sharp = s.getHeight() >= 720;
                if (best == null || (sharp ? best.getHeight() < 720 || s.getHeight() < best.getHeight() : s.getHeight() > best.getHeight())) best = s;
            }
        }
        return best == null ? all[all.length - 1] : best;
    }

    @SuppressLint("MissingPermission")
    private void open() {
        if (!wanted || opening || device != null || texture == null) return;
        try {
            String id = front();
            if (id == null) return;
            CameraCharacteristics about = cameras.getCameraCharacteristics(id);
            StreamConfigurationMap sizes = about.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            Integer turned = about.get(CameraCharacteristics.SENSOR_ORIENTATION);
            picture = choose(sizes.getOutputSizes(SurfaceTexture.class));
            sideways = turned == null || turned % 180 != 0;
            texture.setDefaultBufferSize(picture.getWidth(), picture.getHeight());
            post(this::turn);
            opening = true;
            cameras.openCamera(id, new CameraDevice.StateCallback() {
                @Override
                public void onOpened(CameraDevice d) {
                    opening = false;
                    device = d;
                    if (wanted && texture != null) preview(); else close();
                }

                @Override
                public void onDisconnected(CameraDevice d) { lost(d); }

                @Override
                public void onError(CameraDevice d, int error) {
                    Log.w(TAG, "camera error " + error);
                    lost(d);
                }

                private void lost(CameraDevice d) {
                    opening = false;
                    device = d;
                    close();
                    say(true);
                }
            }, WORK);
        } catch (CameraAccessException | RuntimeException e) {
            Log.w(TAG, "the camera did not open", e);
            opening = false;
            say(true);
        }
    }

    @SuppressWarnings("deprecation") // The other call needs a class for each of its four parts.
    private void preview() {
        try {
            surface = new Surface(texture);
            CaptureRequest.Builder b = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            b.addTarget(surface);
            b.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO);
            device.createCaptureSession(Collections.singletonList(surface), new CameraCaptureSession.StateCallback() {
                @Override
                public void onConfigured(CameraCaptureSession s) {
                    try {
                        s.setRepeatingRequest(b.build(), null, WORK);
                        say(false);
                    } catch (CameraAccessException | IllegalStateException e) {
                        Log.w(TAG, "the camera closed again", e);
                    }
                }

                @Override
                public void onConfigureFailed(CameraCaptureSession s) {
                    close();
                    say(true);
                }
            }, WORK);
        } catch (CameraAccessException | RuntimeException e) {
            Log.w(TAG, "the camera gave no picture", e);
            close();
            say(true);
        }
    }

    private void close() {
        if (device != null) device.close();
        device = null;
        if (surface != null) surface.release();
        surface = null;
    }

    private void say(boolean isBusy) {
        post(() -> {
            busy.setVisibility(isBusy ? VISIBLE : INVISIBLE);
            view.setVisibility(isBusy ? INVISIBLE : VISIBLE);
        });
    }

    // The view

    /** Turns the picture upright, fills the tile with it, and mirrors it or not. */
    void turn() {
        Size size = picture;
        int w = view.getWidth(), h = view.getHeight();
        if (size == null || w == 0 || h == 0 || getDisplay() == null) return;
        // As the phone's natural side up shows it.
        float cw = sideways ? size.getHeight() : size.getWidth(), ch = sideways ? size.getWidth() : size.getHeight();
        int turns = getDisplay().getRotation();
        Matrix m = new Matrix();
        m.setScale(cw / w, ch / h, w / 2f, h / 2f);
        m.postRotate(-90 * turns, w / 2f, h / 2f);
        float fill = turns % 2 == 0 ? Math.max(w / cw, h / ch) : Math.max(w / ch, h / cw);
        // Android mirrors a front camera by itself.
        m.postScale(mirrored ? fill : -fill, fill, w / 2f, h / 2f);
        view.setTransform(m);
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        super.onLayout(changed, l, t, r, b);
        turn();
    }

    @Override
    public void onSurfaceTextureAvailable(SurfaceTexture s, int w, int h) {
        turn();
        WORK.post(() -> {
            texture = s;
            open();
        });
    }

    @Override
    public void onSurfaceTextureSizeChanged(SurfaceTexture s, int w, int h) { turn(); }

    @Override
    public boolean onSurfaceTextureDestroyed(SurfaceTexture s) {
        WORK.post(() -> {
            texture = null;
            close();
            s.release();
        });
        return false;
    }

    @Override
    public void onSurfaceTextureUpdated(SurfaceTexture s) {}
}
