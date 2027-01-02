package chat.ferrix.app;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ResolveInfo;
import java.util.UUID;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Messages that arrive while Ferrix does not run, through an app that the person has chosen for
 * that (UnifiedPush). Each network has a registration of its own. What arrives is encrypted; the
 * library `ferrix_push` reads it without the rest of Ferrix.
 */
final class Push {
    private static final String REGISTER = "org.unifiedpush.android.distributor.REGISTER";
    private static final String UNREGISTER = "org.unifiedpush.android.distributor.UNREGISTER";

    static {
        System.loadLibrary("ferrix_push");
    }

    private Push() {}

    /** Reads a push: `{id, title, body, direct}`, or null if there is nothing to say. */
    static native String read(String dir, long network, byte[] body);

    /** Keeps where the service takes messages for a network, or that it does not any more. */
    static native boolean keep(String dir, long network, String endpoint);

    private static SharedPreferences kept(Context context) {
        return context.getSharedPreferences("push", Context.MODE_PRIVATE);
    }

    /** The apps that can do it: `[{name, title}]`. */
    static JSONArray services(Context context) {
        JSONArray out = new JSONArray();
        for (ResolveInfo found : context.getPackageManager().queryBroadcastReceivers(new Intent(REGISTER), 0)) {
            out.put(
                    Ferrix.json(
                            "name", found.activityInfo.packageName,
                            "title", found.activityInfo.applicationInfo.loadLabel(context.getPackageManager()).toString()));
        }
        return out;
    }

    /** The app that does it: the chosen one, or the only one. Nothing if the person has to choose. */
    static String chosen(Context context) {
        JSONArray services = services(context);
        String chosen = kept(context).getString("service", "");
        for (int i = 0; i < services.length(); i++) {
            if (services.optJSONObject(i).optString("name").equals(chosen)) return chosen;
        }
        return services.length() == 1 ? services.optJSONObject(0).optString("name") : "";
    }

    static void choose(Context context, String name) {
        if (name.equals(chosen(context))) return;
        for (String key : kept(context).getAll().keySet()) {
            if (key.startsWith("token ")) send(context, UNREGISTER, kept(context).getString(key, ""), null);
        }
        kept(context).edit().putString("service", name).apply();
    }

    private static boolean send(Context context, String action, String token, String key) {
        String service = chosen(context);
        if (service.isEmpty() || token.isEmpty()) return false;
        Intent intent = new Intent(action).setPackage(service).putExtra("token", token);
        if (action.equals(REGISTER)) {
            // This tells the service who asks, without a way to lie about it.
            PendingIntent who = PendingIntent.getBroadcast(context, 0, new Intent(), PendingIntent.FLAG_IMMUTABLE);
            intent.putExtra("pi", who).putExtra("application", context.getPackageName()).putExtra("vapid", key);
            intent.putExtra("message", "Ferrix");
        }
        context.sendBroadcast(intent);
        return true;
    }

    /** Asks for an address where the server with this key may send to. It comes to the receiver. */
    static boolean register(Context context, long network, String key) {
        String name = "token " + network;
        String token = kept(context).getString(name, null);
        if (token == null) {
            token = UUID.randomUUID().toString();
            kept(context).edit().putString(name, token).apply();
        }
        return send(context, REGISTER, token, key);
    }

    static void unregister(Context context, long network) {
        String name = "token " + network;
        send(context, UNREGISTER, kept(context).getString(name, ""), null);
        kept(context).edit().remove(name).apply();
    }

    /** The network of a token, or -1. Nobody else knows the tokens. */
    static long network(Context context, String token) {
        for (String key : kept(context).getAll().keySet()) {
            if (key.startsWith("token ") && token.equals(kept(context).getString(key, null))) {
                return Long.parseLong(key.substring("token ".length()));
            }
        }
        return -1;
    }

    static void arrived(Context context, long network, byte[] body) {
        String news = read(context.getFilesDir().getPath(), network, body);
        // Whoever looks at Ferrix sees the message there.
        if (news == null || FerrixActivity.isInFront()) return;
        try {
            JSONObject it = new JSONObject(news);
            if (it.optString("body").isEmpty()) it.put("body", context.getString(R.string.new_message));
            Notices.prepare(context);
            Notices.show(context, it);
        } catch (org.json.JSONException e) {
            Ferrix.log("a push", e);
        }
    }
}
