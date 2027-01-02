package chat.ferrix.app;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Person;
import android.app.RemoteInput;
import android.content.Context;
import android.content.Intent;
import android.graphics.drawable.Icon;
import android.media.AudioAttributes;
import android.media.RingtoneManager;
import android.os.Build;
import org.json.JSONObject;

/** Notifications. */
final class Notices {
    static final String MESSAGES = "messages";
    static final String MENTIONS = "mentions";
    static final String CALLS = "calls";
    static final String RUNNING = "running";

    /** The one that shows that Ferrix runs; the others have the id of a conversation as their tag. */
    static final int RUNNING_ID = 1;

    private static final int MESSAGE_ID = 2;
    private static final int CALL_ID = 3;

    private Notices() {}

    static NotificationManager manager(Context context) {
        return context.getSystemService(NotificationManager.class);
    }

    /** The person can change each of these kinds in the settings of Android. */
    static void prepare(Context context) {
        NotificationManager manager = manager(context);
        manager.createNotificationChannel(
                new NotificationChannel(
                        MESSAGES, context.getString(R.string.messages), NotificationManager.IMPORTANCE_HIGH));
        manager.createNotificationChannel(
                new NotificationChannel(
                        MENTIONS, context.getString(R.string.mentions), NotificationManager.IMPORTANCE_DEFAULT));
        NotificationChannel calls =
                new NotificationChannel(CALLS, context.getString(R.string.calls), NotificationManager.IMPORTANCE_HIGH);
        calls.setSound(
                RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
                new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE).build());
        manager.createNotificationChannel(calls);
        manager.createNotificationChannel(
                new NotificationChannel(
                        RUNNING, context.getString(R.string.running), NotificationManager.IMPORTANCE_LOW));
    }

    static PendingIntent open(Context context, String id) {
        Intent intent =
                new Intent(context, FerrixActivity.class)
                        .setAction(id == null ? Intent.ACTION_MAIN : FerrixActivity.OPEN)
                        .putExtra("id", id)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(
                context, String.valueOf(id).hashCode(), intent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    /** Opens the window and takes the call that rings. */
    private static PendingIntent take(Context context) {
        Intent intent =
                new Intent(context, FerrixActivity.class)
                        .setAction(FerrixActivity.TAKE)
                        .putExtra("proof", FerrixActivity.PROOF)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(
                context, 1, intent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private static int mutable() {
        return Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0;
    }

    private static PendingIntent act(Context context, String action, String id, int flag) {
        Intent intent = new Intent(context, NoticeReceiver.class).setAction(action).putExtra("id", id);
        return PendingIntent.getBroadcast(
                context, (action + id).hashCode(), intent, PendingIntent.FLAG_UPDATE_CURRENT | flag);
    }

    /** A message: `{id, title, body, direct, answer}`. */
    static void show(Context context, JSONObject it) {
        String id = it.optString("id");
        String channel = it.optBoolean("direct", true) ? MESSAGES : MENTIONS;
        Notification.Builder builder =
                new Notification.Builder(context, channel)
                        .setSmallIcon(R.drawable.notice)
                        .setContentTitle(it.optString("title"))
                        .setContentText(it.optString("body"))
                        .setStyle(new Notification.BigTextStyle().bigText(it.optString("body")))
                        .setCategory(Notification.CATEGORY_MESSAGE)
                        // On the lock screen only that there is something.
                        .setVisibility(Notification.VISIBILITY_PRIVATE)
                        .setAutoCancel(true)
                        .setContentIntent(open(context, id));
        if (it.optBoolean("answer")) {
            RemoteInput input =
                    new RemoteInput.Builder(NoticeReceiver.TEXT).setLabel(context.getString(R.string.answer)).build();
            Notification.Action.Builder answer =
                    new Notification.Action.Builder(
                                    Icon.createWithResource(context, R.drawable.notice),
                                    context.getString(R.string.answer),
                                    // Android puts the text into it.
                                    act(context, NoticeReceiver.ANSWER, id, mutable()))
                            .addRemoteInput(input)
                            .setSemanticAction(Notification.Action.SEMANTIC_ACTION_REPLY);
            // Nobody else writes in this name on a locked device.
            if (Build.VERSION.SDK_INT >= 31) answer.setAuthenticationRequired(true);
            builder.addAction(answer.build());
        }
        manager(context).notify(id, MESSAGE_ID, builder.build());
    }

    /** Somebody calls: `{on, title, body}`. */
    static void ring(Context context, JSONObject it) {
        if (!it.optBoolean("on")) {
            manager(context).cancel(CALL_ID);
            return;
        }
        String channel = it.optString("body");
        String text =
                channel.isEmpty() ? context.getString(R.string.calls_you) : context.getString(R.string.calls_in, channel);
        PendingIntent refuse = act(context, NoticeReceiver.REFUSE, "", PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder builder =
                new Notification.Builder(context, CALLS)
                        .setSmallIcon(R.drawable.notice)
                        .setContentTitle(it.optString("title"))
                        .setContentText(text)
                        .setCategory(Notification.CATEGORY_CALL)
                        .setOngoing(true)
                        .setTimeoutAfter(60_000)
                        .setContentIntent(open(context, null))
                        .setFullScreenIntent(open(context, null), true);
        if (Build.VERSION.SDK_INT >= 31) {
            builder.setStyle(
                    Notification.CallStyle.forIncomingCall(
                            new Person.Builder().setName(it.optString("title")).setImportant(true).build(),
                            refuse, take(context)));
        } else {
            Icon icon = Icon.createWithResource(context, R.drawable.notice);
            builder.addAction(
                    new Notification.Action.Builder(icon, context.getString(R.string.refuse), refuse).build());
            builder.addAction(
                    new Notification.Action.Builder(icon, context.getString(R.string.take), take(context)).build());
        }
        manager(context).notify(CALL_ID, builder.build());
    }

    static void cancel(Context context, String id) {
        manager(context).cancel(id, MESSAGE_ID);
    }

    /** What has to be there as long as Ferrix works without a window. */
    static Notification running(Context context, String text) {
        return new Notification.Builder(context, RUNNING)
                .setSmallIcon(R.drawable.notice)
                .setContentTitle(text)
                .setOngoing(true)
                .setContentIntent(open(context, null))
                .build();
    }
}
