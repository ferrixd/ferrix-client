package chat.ferrix.app;

import android.app.Activity;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Environment;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.UUID;
import org.json.JSONObject;

/** Files of other apps, and files for them. */
final class Files {
    /** More than any server takes. */
    private static final long MOST = 4L * 1024 * 1024 * 1024;

    private Files() {}

    private static void copy(InputStream from, OutputStream to) throws IOException {
        byte[] buffer = new byte[65536];
        long all = 0;
        for (int size = from.read(buffer); size >= 0; size = from.read(buffer)) {
            all += size;
            if (all > MOST) throw new IOException("the file is too large");
            to.write(buffer, 0, size);
        }
    }

    private static String nameOf(Context context, Uri address) {
        String name = null;
        try (Cursor found = context.getContentResolver().query(address, null, null, null, null)) {
            if (found != null && found.moveToFirst()) {
                int column = found.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (column >= 0) name = found.getString(column);
            }
        } catch (RuntimeException e) {
            Ferrix.log("the name of a file", e);
        }
        if (name == null || name.isEmpty()) {
            String type = MimeTypeMap.getSingleton().getExtensionFromMimeType(context.getContentResolver().getType(address));
            name = type == null ? "file" : "file." + type;
        }
        // Another app chose it: it must not lead out of the directory.
        name = name.replaceAll("[/\\\\\\p{Cntrl}]", "_");
        return name.startsWith(".") ? "_" + name : name;
    }

    /** Copies a file of another app, and returns the path of the copy. */
    static String take(Context context, String address) {
        Uri uri = Uri.parse(address);
        File dir = new File(new File(context.getCacheDir(), "taken"), UUID.randomUUID().toString());
        File file = new File(dir, nameOf(context, uri));
        if (!dir.mkdirs()) return null;
        try (InputStream from = context.getContentResolver().openInputStream(uri);
                OutputStream to = new FileOutputStream(file)) {
            if (from == null) return null;
            copy(from, to);
            return file.getPath();
        } catch (IOException | RuntimeException e) {
            Ferrix.log("a file of another app", e);
            file.delete();
            dir.delete();
            return null;
        }
    }

    /** Deletes the copies of the last time. */
    static void clean(Context context) {
        File[] dirs = new File(context.getCacheDir(), "taken").listFiles();
        if (dirs == null) return;
        for (File dir : dirs) {
            File[] files = dir.listFiles();
            if (files != null) for (File file : files) file.delete();
            dir.delete();
        }
    }

    private static String typeOf(String name) {
        int dot = name.lastIndexOf('.');
        String type =
                dot < 0 ? null : MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substring(dot + 1).toLowerCase());
        return type == null ? "application/octet-stream" : type;
    }

    /** Moves a file to the downloads of the device. Returns its address there. */
    static String give(Context context, String path, String name) throws IOException {
        File file = new File(path);
        ContentResolver resolver = context.getContentResolver();
        ContentValues about = new ContentValues();
        about.put(MediaStore.MediaColumns.DISPLAY_NAME, name.isEmpty() ? file.getName() : name);
        about.put(MediaStore.MediaColumns.MIME_TYPE, typeOf(file.getName()));
        about.put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/Ferrix");
        about.put(MediaStore.MediaColumns.IS_PENDING, 1);
        Uri place = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, about);
        if (place == null) throw new IOException("there is no place for it");
        try (InputStream from = new FileInputStream(file);
                OutputStream to = resolver.openOutputStream(place)) {
            if (to == null) throw new IOException("there is no place for it");
            copy(from, to);
        } catch (IOException e) {
            resolver.delete(place, null, null);
            throw e;
        }
        about.clear();
        about.put(MediaStore.MediaColumns.IS_PENDING, 0);
        resolver.update(place, about, null, null);
        file.delete();
        return place.toString();
    }

    /** Opens what `give` returned with another app. */
    static void view(Activity activity, String address) {
        if (activity == null) return;
        Uri uri = Uri.parse(address);
        Intent intent =
                new Intent(Intent.ACTION_VIEW)
                        .setDataAndType(uri, activity.getContentResolver().getType(uri))
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        start(activity, intent);
    }

    /** Lets the person give a text or a file to another app: `{text, address}`. */
    static void share(Activity activity, JSONObject it) {
        if (activity == null) return;
        Intent intent = new Intent(Intent.ACTION_SEND);
        String address = it.optString("address");
        if (address.isEmpty()) {
            intent.setType("text/plain").putExtra(Intent.EXTRA_TEXT, it.optString("text"));
        } else {
            Uri uri = Uri.parse(address);
            intent.setType(activity.getContentResolver().getType(uri))
                    .putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        }
        start(activity, Intent.createChooser(intent, null));
    }

    private static void start(Activity activity, Intent intent) {
        activity.runOnUiThread(
                () -> {
                    try {
                        activity.startActivity(intent);
                    } catch (RuntimeException e) {
                        Ferrix.log("no app for this", e);
                    }
                });
    }
}
