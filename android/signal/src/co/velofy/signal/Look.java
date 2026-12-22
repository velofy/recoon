package co.velofy.signal;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.util.List;
import org.json.JSONArray;

/**
 * Prints what is on the screen, the top window first, one thing on a line. The system's own
 * "uiautomator dump" waits for the screen to stand still, which a recording never does.
 * CLASSPATH=/system/framework/uiautomator.jar:Signal.apk app_process / co.velofy.signal.Look
 */
public final class Look {
    public static void main(String[] args) throws Exception {
        Class<?> shell = Class.forName("com.android.uiautomator.core.UiAutomationShellWrapper");
        Object connection = shell.getConstructor().newInstance();
        shell.getMethod("connect").invoke(connection);
        UiAutomation screen = (UiAutomation) shell.getMethod("getUiAutomation").invoke(connection);
        AccessibilityServiceInfo how = screen.getServiceInfo();
        how.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        screen.setServiceInfo(how);
        List<AccessibilityWindowInfo> windows = screen.getWindows();
        for (int tries = 0; windows.isEmpty() && tries < 20; tries++) {
            Thread.sleep(100);
            windows = screen.getWindows();
        }
        for (AccessibilityWindowInfo w : windows) print(w.getRoot());
        System.out.println("end");
        System.out.flush();
        System.exit(0);
    }

    private static void print(AccessibilityNodeInfo n) {
        if (n == null || !n.isVisibleToUser()) return;
        Rect r = new Rect();
        n.getBoundsInScreen(r);
        System.out.println(new JSONArray().put(n.getText() == null ? "" : n.getText().toString())
            .put(n.getContentDescription() == null ? "" : n.getContentDescription().toString())
            .put(r.centerX()).put(r.centerY()).put(String.valueOf(n.getClassName())).put(n.isChecked()));
        for (int i = 0; i < n.getChildCount(); i++) print(n.getChild(i));
    }

    private Look() {}
}
