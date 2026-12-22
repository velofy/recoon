package co.velofy.signal;

import android.os.IBinder;

/**
 * Ends the sharing of the screen, as the system's own Stop button does. Only the root shell may:
 * CLASSPATH=Signal.apk app_process / co.velofy.signal.EndSharing
 */
public final class EndSharing {
    public static void main(String[] args) throws Exception {
        IBinder b = (IBinder) Class.forName("android.os.ServiceManager").getMethod("getService", String.class).invoke(null, "media_projection");
        Object service = Class.forName("android.media.projection.IMediaProjectionManager$Stub").getMethod("asInterface", IBinder.class).invoke(null, b);
        for (java.lang.reflect.Method m : Class.forName("android.media.projection.IMediaProjectionManager").getMethods()) {
            if (!m.getName().equals("stopActiveProjection")) continue;
            Object[] none = new Object[m.getParameterCount()];
            for (int i = 0; i < none.length; i++) if (m.getParameterTypes()[i] == int.class) none[i] = 0;
            m.invoke(service, none);
            System.out.println("ended");
            return;
        }
        throw new NoSuchMethodException("stopActiveProjection");
    }

    private EndSharing() {}
}
