package co.velofy.recoon;

import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.ClipData;
import android.database.Cursor;
import android.net.Uri;
import android.os.Environment;
import android.provider.MediaStore;
import android.text.format.Formatter;
import java.io.IOException;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import java.util.Locale;

/** The videos in Movies/Recoon. */
final class Recordings {
    static final String FOLDER = Environment.DIRECTORY_MOVIES + "/Recoon";
    private static final Uri ALL = MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
    private static final String[] COLUMNS = {MediaStore.Video.Media._ID, MediaStore.Video.Media.DISPLAY_NAME, MediaStore.Video.Media.DURATION,
        MediaStore.Video.Media.WIDTH, MediaStore.Video.Media.HEIGHT, MediaStore.Video.Media.SIZE};

    static final class Item {
        Uri uri;
        String name;
        long milliseconds, bytes;
        int width, height;

        String about(Context c, boolean pixels) {
            String size = Formatter.formatShortFileSize(c, bytes);
            return clock(milliseconds) + ", " + (pixels && width > 0 ? width + " \u00d7 " + height + ", " : "") + size;
        }
    }

    /** A new file that other apps cannot see yet. */
    static Uri create(Context c) throws IOException {
        ContentValues v = new ContentValues();
        v.put(MediaStore.Video.Media.DISPLAY_NAME,
            "Recoon " + new SimpleDateFormat("yyyy-MM-dd 'at' HH.mm.ss", Locale.US).format(new Date()) + ".mp4");
        v.put(MediaStore.Video.Media.MIME_TYPE, "video/mp4");
        v.put(MediaStore.Video.Media.RELATIVE_PATH, FOLDER);
        v.put(MediaStore.Video.Media.IS_PENDING, 1);
        Uri uri = c.getContentResolver().insert(ALL, v);
        if (uri == null) throw new IOException("Android gave Recoon no place for the file.");
        return uri;
    }

    static void publish(Context c, Uri uri) {
        ContentValues v = new ContentValues();
        v.put(MediaStore.Video.Media.IS_PENDING, 0);
        c.getContentResolver().update(uri, v, null, null);
    }

    static boolean delete(Context c, Uri uri) {
        try {
            return c.getContentResolver().delete(uri, null, null) > 0;
        } catch (RuntimeException e) {
            return false;
        }
    }

    static List<Item> recent(Context c, int most) {
        List<Item> found = new ArrayList<>();
        try (Cursor all = c.getContentResolver().query(ALL, COLUMNS, MediaStore.Video.Media.RELATIVE_PATH + " = ?",
                new String[] {FOLDER + "/"}, MediaStore.Video.Media.DISPLAY_NAME + " DESC")) {
            while (all != null && found.size() < most && all.moveToNext()) found.add(read(all));
        }
        return found;
    }

    /** One recording, or null when it is gone. */
    static Item find(Context c, Uri uri) {
        try (Cursor one = c.getContentResolver().query(uri, COLUMNS, null, null, null)) {
            return one != null && one.moveToFirst() ? read(one) : null;
        } catch (RuntimeException e) {
            return null;
        }
    }

    private static Item read(Cursor at) {
        Item i = new Item();
        i.uri = ContentUris.withAppendedId(ALL, at.getLong(0));
        i.name = at.getString(1).replaceFirst("\\.mp4$", "");
        i.milliseconds = at.getLong(2);
        i.width = at.getInt(3);
        i.height = at.getInt(4);
        i.bytes = at.getLong(5);
        return i;
    }

    static Intent share(Context c, Uri uri) {
        Intent send = new Intent(Intent.ACTION_SEND).setType("video/mp4").putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        send.setClipData(ClipData.newUri(c.getContentResolver(), c.getString(R.string.app), uri));
        return Intent.createChooser(send, null).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
    }

    static String clock(long milliseconds) {
        long s = milliseconds / 1000;
        return s >= 3600 ? String.format(Locale.US, "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
            : String.format(Locale.US, "%02d:%02d", s / 60, s % 60);
    }

    private Recordings() {}
}
