package chat.ferrix.app;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * What the app for UnifiedPush says. Any app can send something here, so only what has a token that
 * Ferrix made is taken, and a message only if it can be decrypted.
 */
public class PushReceiver extends BroadcastReceiver {
    private static final String BASE = "org.unifiedpush.android.connector.";

    @Override
    public void onReceive(Context context, Intent intent) {
        String token = intent.getStringExtra("token");
        long network = token == null ? -1 : Push.network(context, token);
        if (network < 0 || intent.getAction() == null) return;
        String dir = context.getFilesDir().getPath();
        switch (intent.getAction()) {
            case BASE + "NEW_ENDPOINT":
                Push.keep(dir, network, intent.getStringExtra("endpoint"));
                break;
            case BASE + "UNREGISTERED":
                Push.keep(dir, network, null);
                break;
            case BASE + "MESSAGE":
                byte[] body = intent.getByteArrayExtra("bytesMessage");
                if (body != null) Push.arrived(context, network, body);
                thank(context, intent, token);
                return;
            default:
                return;
        }
        thank(context, intent, token);
        Ferrix.tell(Ferrix.json("do", "pushed", "network", network));
    }

    /** Says that it arrived, if the service wants to know. */
    private static void thank(Context context, Intent intent, String token) {
        String id = intent.getStringExtra("id");
        String service = Push.chosen(context);
        if (id == null || service.isEmpty()) return;
        context.sendBroadcast(
                new Intent("org.unifiedpush.android.distributor.MESSAGE_ACK")
                        .setPackage(service)
                        .putExtra("token", token)
                        .putExtra("id", id));
    }
}
