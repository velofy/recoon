package co.velofy.recoon;

import android.app.Activity;
import android.graphics.Insets;
import android.os.Build;
import android.view.View;
import android.view.WindowInsets;

/** What both of Recoon's screens need. */
final class Screen {
    /** Draws behind the system's bars, and keeps {@code top} and {@code foot} clear of them. */
    static void edges(Activity a, View root, View top, View foot, int widest) {
        float dp = a.getResources().getDisplayMetrics().density;
        if (Build.VERSION.SDK_INT >= 30) {
            a.getWindow().setDecorFitsSystemWindows(false);
        } else {
            root.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
        int above = top.getPaddingTop(), below = foot.getPaddingBottom(), side = Math.round(20 * dp);
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            int l, t, r, b;
            if (Build.VERSION.SDK_INT >= 30) {
                Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                l = i.left; t = i.top; r = i.right; b = i.bottom;
            } else {
                l = insets.getSystemWindowInsetLeft(); t = insets.getSystemWindowInsetTop();
                r = insets.getSystemWindowInsetRight(); b = insets.getSystemWindowInsetBottom();
            }
            // On a wide screen the page stays as wide as it is easy to read.
            int across = a.getWindow().getDecorView().getWidth();
            if (across == 0) across = a.getResources().getDisplayMetrics().widthPixels;
            int more = Math.max(side, (across - l - r - Math.round(widest * dp)) / 2);
            root.setPadding(l, t, r, 0);
            top.setPadding(more, above, more, top.getPaddingBottom());
            foot.setPadding(more, foot.getPaddingTop(), more, below + b);
            return insets;
        });
    }

    private Screen() {}
}
