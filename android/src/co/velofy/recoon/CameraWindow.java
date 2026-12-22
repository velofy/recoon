package co.velofy.recoon;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Insets;
import android.graphics.PixelFormat;
import android.graphics.Point;
import android.graphics.Rect;
import android.hardware.display.DisplayManager;
import android.os.Build;
import android.os.Bundle;
import android.util.Size;
import android.view.Display;
import android.view.GestureDetector;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.view.accessibility.AccessibilityNodeInfo;

/**
 * The camera's tile above every app. It is a real window on the recorded screen, so the video
 * shows exactly what you see. Drag it anywhere, or tap it twice to change its size.
 */
final class CameraWindow {
    private final Context context;
    private final Display display;
    private final WindowManager windows;
    private final Choices settings;
    private final CameraTile tile;
    private final WindowManager.LayoutParams at;
    private final int margin;
    private boolean shown;
    /** The corner that the tile is nearest to. */
    private boolean right, low = true;

    CameraWindow(Context c) {
        display = c.getSystemService(DisplayManager.class).getDisplay(Display.DEFAULT_DISPLAY);
        Context on = c.createDisplayContext(display);
        context = Build.VERSION.SDK_INT >= 30 ? on.createWindowContext(WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY, null) : on;
        windows = context.getSystemService(WindowManager.class);
        settings = new Choices(c);
        margin = Math.round(16 * context.getResources().getDisplayMetrics().density);
        tile = new CameraTile(context, settings.mirrored());
        at = params(true);
        listen();
    }

    /** The parameters of a window above every app, whose place is counted in the screen's own pixels. */
    static WindowManager.LayoutParams params(boolean touch) {
        WindowManager.LayoutParams p = new WindowManager.LayoutParams(WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS | WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED
                | (touch ? 0 : WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE), PixelFormat.TRANSLUCENT);
        p.gravity = Gravity.TOP | Gravity.LEFT;
        p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        if (Build.VERSION.SDK_INT >= 30) {
            p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            p.setFitInsetsTypes(0);
        }
        return p;
    }

    /** The part of the screen that the system's own bars leave free. */
    static Rect area(Context c, WindowManager windows) {
        if (Build.VERSION.SDK_INT >= 30) {
            WindowMetrics m = windows.getMaximumWindowMetrics();
            Insets i = m.getWindowInsets().getInsetsIgnoringVisibility(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            Rect b = m.getBounds();
            return new Rect(b.left + i.left, b.top + i.top, b.right - i.right, b.bottom - i.bottom);
        }
        Point all = new Point(), free = new Point();
        windows.getDefaultDisplay().getRealSize(all);
        windows.getDefaultDisplay().getSize(free);
        int top = bar(c, "status_bar_height"), end = bar(c, "navigation_bar_height");
        return new Rect(0, top, free.x < all.x ? all.x - end : all.x, free.y < all.y ? all.y - end : all.y);
    }

    private static int bar(Context c, String name) {
        int id = c.getResources().getIdentifier(name, "dimen", "android");
        return id > 0 ? c.getResources().getDimensionPixelSize(id) : 0;
    }

    void show() {
        if (shown) return;
        right = false;
        low = true;
        Size s = CameraTile.size(display, settings.cameraSize());
        Rect free = area(context, windows);
        at.width = s.getWidth();
        at.height = s.getHeight();
        at.x = free.left + margin;
        at.y = free.bottom - margin - at.height;
        windows.addView(tile, at);
        shown = true;
        tile.start();
    }

    void hide() {
        if (!shown) return;
        shown = false;
        tile.stop();
        windows.removeViewImmediate(tile);
    }

    /** The camera rests while the screen is off. The rectangle keeps its place. */
    void rest(boolean on) {
        if (!shown) return;
        if (on) tile.stop(); else tile.start();
    }

    /** The phone was turned. The tile keeps its corner and turns too. */
    void screenChanged() {
        if (!shown) return;
        Size s = CameraTile.size(display, settings.cameraSize());
        Rect free = area(context, windows);
        at.width = s.getWidth();
        at.height = s.getHeight();
        at.x = right ? free.right - margin - at.width : free.left + margin;
        at.y = low ? free.bottom - margin - at.height : free.top + margin;
        windows.updateViewLayout(tile, at);
        tile.turn();
    }

    private void place(float x, float y) {
        Rect free = area(context, windows);
        at.x = Math.round(Math.max(free.left, Math.min(free.right - at.width, x)));
        at.y = Math.round(Math.max(free.top, Math.min(free.bottom - at.height, y)));
        right = at.x + at.width / 2 > free.centerX();
        low = at.y + at.height / 2 > free.centerY();
        windows.updateViewLayout(tile, at);
    }

    /** Resizes around the corner nearest to the edge of the screen, so it never slides off. */
    private void nextSize() {
        settings.cameraSize((settings.cameraSize() + 1) % 3);
        Size s = CameraTile.size(display, settings.cameraSize());
        int x = right ? at.x + at.width - s.getWidth() : at.x, y = low ? at.y + at.height - s.getHeight() : at.y;
        at.width = s.getWidth();
        at.height = s.getHeight();
        place(x, y);
    }

    private void nextCorner() {
        Rect free = area(context, windows);
        // Bottom left, top left, top right, bottom right.
        boolean toRight = !low, toLow = right;
        place(toRight ? free.right - margin - at.width : free.left + margin, toLow ? free.bottom - margin - at.height : free.top + margin);
    }

    @SuppressLint("ClickableViewAccessibility") // The same actions are in the menu of a screen reader.
    private void listen() {
        float[] from = new float[2];
        boolean[] dragged = new boolean[1];
        int slop = ViewConfiguration.get(context).getScaledTouchSlop();
        GestureDetector taps = new GestureDetector(context, new GestureDetector.SimpleOnGestureListener() {
            @Override
            public boolean onDoubleTap(MotionEvent e) {
                nextSize();
                return true;
            }
        });
        tile.setOnTouchListener((v, e) -> {
            float x = from[0] + e.getRawX(), y = from[1] + e.getRawY();
            if (e.getActionMasked() == MotionEvent.ACTION_DOWN) {
                from[0] = at.x - e.getRawX();
                from[1] = at.y - e.getRawY();
                dragged[0] = false;
            } else if (e.getActionMasked() == MotionEvent.ACTION_MOVE) {
                // A finger that taps moves a little too.
                dragged[0] |= Math.hypot(x - at.x, y - at.y) > slop;
                if (dragged[0]) place(x, y);
            } else if (e.getActionMasked() == MotionEvent.ACTION_UP && dragged[0]) {
                place(x, y); // A busy phone may leave out the last moves.
            }
            taps.onTouchEvent(e);
            return true;
        });
        tile.setContentDescription(context.getString(R.string.your_camera));
        tile.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        tile.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View v, AccessibilityNodeInfo i) {
                super.onInitializeAccessibilityNodeInfo(v, i);
                i.addAction(new AccessibilityNodeInfo.AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, context.getString(R.string.camera_size_action)));
                i.addAction(new AccessibilityNodeInfo.AccessibilityAction(R.id.camera_move, context.getString(R.string.camera_move_action)));
            }

            @Override
            public boolean performAccessibilityAction(View v, int action, Bundle args) {
                if (action == AccessibilityNodeInfo.ACTION_CLICK) nextSize();
                else if (action == R.id.camera_move) nextCorner();
                else return super.performAccessibilityAction(v, action, args);
                return true;
            }
        });
    }
}
