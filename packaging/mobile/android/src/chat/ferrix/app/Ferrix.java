package chat.ferrix.app;

import android.Manifest;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.provider.Settings;
import android.util.Log;
import java.io.File;
import java.lang.ref.WeakReference;
import java.nio.ByteBuffer;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * The way between Android and the rest of Ferrix, which is not Java. See the crate
 * `ferrix-android`.
 */
final class Ferrix {
    static final String TAG = "Ferrix";
    static final Handler MAIN = new Handler(Looper.getMainLooper());

    private static Context context;
    private static WeakReference<FerrixActivity> activity = new WeakReference<>(null);
    /** Whether the rest of Ferrix is there. */
    private static boolean loaded;

    private Ferrix() {}

    /** Called from the other side once it is loaded. */
    static Context context() {
        loaded = true;
        return context;
    }

    static void setContext(Context any) {
        context = any.getApplicationContext();
    }

    static boolean isLoaded() {
        return loaded;
    }

    static void setActivity(FerrixActivity now) {
        activity = new WeakReference<>(now);
    }

    static FerrixActivity activity() {
        return activity.get();
    }

    /** Says something to the other side: what it is to `do`, or `what` has happened. */
    static native void tell(String json);

    /** A picture of the camera. */
    static native void show(
            int width, int height, ByteBuffer y, int yLine, ByteBuffer u, int uLine, ByteBuffer v, int vLine, int step, int turn);

    static native void showScreen(int width, int height, ByteBuffer data, int line);

    /** Says something, if anybody is there to hear it. */
    static void tell(JSONObject it) {
        if (loaded) tell(it.toString());
    }

    static JSONObject json(Object... pairs) {
        JSONObject out = new JSONObject();
        try {
            for (int i = 0; i < pairs.length; i += 2) {
                out.put((String) pairs[i], pairs[i + 1] == null ? JSONObject.NULL : pairs[i + 1]);
            }
        } catch (JSONException e) {
            throw new IllegalArgumentException(e);
        }
        return out;
    }

    /** The other side wants something. It may wait here as long as it takes. */
    static String ask(String what, String json) throws Exception {
        JSONObject with = new JSONObject(json);
        switch (what) {
            case "dirs":
                return dirs();
            case "device":
                return device();
            case "buzz":
                buzz();
                return null;
            case "bars":
                if (activity() != null) activity().setBars(with.getBoolean("light"));
                return null;
            case "seal":
                return Vault.seal(with.getString("data"));
            case "open-sealed":
                return Vault.open(with.getString("data"));
            case "person-on":
                Vault.remember(activity(), with.getString("passphrase"));
                return null;
            case "person-off":
                Vault.forget(context);
                return null;
            case "person-unlock":
                Vault.unlock(activity());
                return null;
            case "notify":
                Notices.show(context, with);
                return null;
            case "ringing":
                Notices.ring(context, with);
                return null;
            case "seen":
                Notices.cancel(context, with.getString("id"));
                return null;
            case "may-notify":
                return yes(Build.VERSION.SDK_INT < 33 || may(Manifest.permission.POST_NOTIFICATIONS));
            case "may-listen":
                return yes(may(Manifest.permission.RECORD_AUDIO));
            case "stay":
                StayService.stay(context, with.getBoolean("on"));
                return null;
            case "call":
                StayService.call(context, with);
                return null;
            case "push-register":
                return yes(Push.register(context, with.getLong("network"), with.getString("key")));
            case "push-unregister":
                Push.unregister(context, with.getLong("network"));
                return null;
            case "push-service":
                Push.choose(context, with.getString("name"));
                return null;
            case "cameras":
                return new JSONArray(Cameras.names(context)).toString();
            case "camera-open":
                return yes(may(Manifest.permission.CAMERA) && Cameras.open(context, with.getString("name")));
            case "camera-close":
                Cameras.close();
                return null;
            case "screen-open":
                return yes(ScreenShow.open(activity()));
            case "screen-on":
                return yes(ScreenShow.isOn());
            case "screen-close":
                ScreenShow.close(context);
                return null;
            case "take":
                return Files.take(context, with.getString("address"));
            case "give":
                return Files.give(context, with.getString("path"), with.optString("name"));
            case "view":
                Files.view(activity(), with.getString("address"));
                return null;
            case "share":
                Files.share(activity(), with);
                return null;
            default:
                throw new IllegalArgumentException(what);
        }
    }

    private static String yes(boolean it) {
        return it ? "yes" : "no";
    }

    private static String dirs() {
        File downloads = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
        if (downloads == null) downloads = new File(context.getFilesDir(), "downloads");
        return json("data", context.getFilesDir().getPath(), "cache", context.getCacheDir().getPath(),
                        "downloads", downloads.getPath())
                .toString();
    }

    /** What the interface wants to know about this device. */
    private static String device() {
        JSONObject out =
                json("metered", isMetered(), "saving", isSaving(), "still", isStill(), "person", Vault.state(context),
                        "push", Push.services(context), "pushed", Push.chosen(context));
        if (Build.VERSION.SDK_INT >= 31) {
            int accent = context.getColor(android.R.color.system_accent1_300);
            int links = context.getColor(android.R.color.system_accent2_300);
            try {
                out.put("accent", String.format("#%06x", accent & 0xffffff));
                out.put("links", String.format("#%06x", links & 0xffffff));
            } catch (JSONException e) {
                throw new IllegalStateException(e);
            }
        }
        return out.toString();
    }

    private static boolean isMetered() {
        return context.getSystemService(ConnectivityManager.class).isActiveNetworkMetered();
    }

    private static boolean isSaving() {
        return context.getSystemService(PowerManager.class).isPowerSaveMode();
    }

    /** Whether the person has turned off animations. */
    private static boolean isStill() {
        return Settings.Global.getFloat(
                        context.getContentResolver(), Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
                == 0f;
    }

    /** Tells when something of `device` has changed. */
    static void watch() {
        Runnable changed = () -> tell(json("what", "device"));
        ConnectivityManager networks = context.getSystemService(ConnectivityManager.class);
        networks.registerDefaultNetworkCallback(
                new ConnectivityManager.NetworkCallback() {
                    private Boolean metered;

                    @Override
                    public void onCapabilitiesChanged(Network network, NetworkCapabilities can) {
                        boolean now = !can.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
                        if (metered == null || metered != now) changed.run();
                        metered = now;
                    }
                },
                MAIN);
        context.registerReceiver(
                new android.content.BroadcastReceiver() {
                    @Override
                    public void onReceive(Context context, Intent intent) {
                        changed.run();
                    }
                },
                new android.content.IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED));
    }

    private static void buzz() {
        Vibrator vibrator = context.getSystemService(Vibrator.class);
        if (vibrator != null && vibrator.hasVibrator()) {
            vibrator.vibrate(VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK));
        }
    }

    /** Whether Ferrix may do something; asks the person if nobody knows. */
    private static boolean may(String permission) throws InterruptedException {
        if (context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) return true;
        FerrixActivity now = activity();
        return now != null && now.askFor(permission);
    }

    static void log(String what, Exception e) {
        Log.w(TAG, what, e);
    }
}
