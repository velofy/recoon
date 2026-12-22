package co.velofy.recoon;

import android.content.Context;
import android.content.SharedPreferences;

/** What the person chose. It is kept between uses. */
final class Choices {
    private final SharedPreferences kept;

    Choices(Context c) { kept = c.getSharedPreferences("settings", Context.MODE_PRIVATE); }

    boolean camera() { return kept.getBoolean("camera", true); }
    void camera(boolean on) { kept.edit().putBoolean("camera", on).apply(); }

    /** 0 is small, 1 is medium and 2 is large. */
    int cameraSize() { return Math.max(0, Math.min(2, kept.getInt("cameraSize", 1))); }
    void cameraSize(int size) { kept.edit().putInt("cameraSize", size).apply(); }

    boolean mirrored() { return kept.getBoolean("mirrored", true); }
    void mirrored(boolean on) { kept.edit().putBoolean("mirrored", on).apply(); }

    boolean microphone() { return kept.getBoolean("microphone", true); }
    void microphone(boolean on) { kept.edit().putBoolean("microphone", on).apply(); }

    boolean phoneSound() { return kept.getBoolean("phoneSound", true); }
    void phoneSound(boolean on) { kept.edit().putBoolean("phoneSound", on).apply(); }

    int fps() { return kept.getInt("fps", 60) == 30 ? 30 : 60; }
    void fps(int fps) { kept.edit().putInt("fps", fps).apply(); }

    /** Whether Android did not lend Recoon a place on top while it recorded. Recoon then asks for one. */
    boolean topRefused() { return kept.getBoolean("topRefused", false); }
    void topRefused(boolean on) { kept.edit().putBoolean("topRefused", on).apply(); }

    /** Whether notifications were refused once. Recoon then stops asking when you record. */
    boolean notesRefused() { return kept.getBoolean("notesRefused", false); }
    void notesRefused(boolean on) { kept.edit().putBoolean("notesRefused", on).apply(); }
}
