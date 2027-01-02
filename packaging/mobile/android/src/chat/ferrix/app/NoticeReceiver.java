package chat.ferrix.app;

import android.app.RemoteInput;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;

/** What the person does with a notification without opening Ferrix. Other apps cannot reach this. */
public class NoticeReceiver extends BroadcastReceiver {
    static final String ANSWER = "chat.ferrix.app.ANSWER";
    static final String REFUSE = "chat.ferrix.app.REFUSE";
    static final String TEXT = "text";

    @Override
    public void onReceive(Context context, Intent intent) {
        if (REFUSE.equals(intent.getAction())) {
            Ferrix.tell(Ferrix.json("what", "refuse-calls"));
            return;
        }
        String id = intent.getStringExtra("id");
        Bundle typed = RemoteInput.getResultsFromIntent(intent);
        CharSequence text = typed == null ? null : typed.getCharSequence(TEXT);
        if (!ANSWER.equals(intent.getAction()) || id == null) return;
        if (text != null && text.length() > 0) {
            // Nothing that is typed here is a command.
            String line = text.charAt(0) == '/' ? "/" + text : text.toString();
            Ferrix.tell(Ferrix.json("do", "send", "id", id, "text", line, "reply", null));
        }
        Notices.cancel(context, id);
    }
}
