package chat.ferrix.app;

import android.app.PictureInPictureParams;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.util.Rational;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.TimeUnit;
import org.json.JSONArray;
import org.qtproject.qt.android.bindings.QtActivity;

/** The window of Ferrix. */
public class FerrixActivity extends QtActivity {
    /** What a click on a notification opens: the id of a conversation. */
    static final String OPEN = "chat.ferrix.app.OPEN";
    /** Takes the call that rings. Any app can open this window, but none knows the proof. */
    static final String TAKE = "chat.ferrix.app.TAKE";
    static final String PROOF = UUID.randomUUID().toString();

    private static final int FIRST_CODE = 4000;
    private static volatile boolean resumed;

    private final Map<Integer, BlockingQueue<Object>> answers = new HashMap<>();
    private int nextCode = FIRST_CODE;
    /** Whether others see or hear the person: then the window gets small, and does not go. */
    private volatile boolean small;
    private WindowInsets insets;
    private String covered = "";

    static boolean isInFront() {
        return resumed;
    }

    @Override
    public void onCreate(Bundle state) {
        Ferrix.setContext(this);
        Ferrix.setActivity(this);
        Notices.prepare(this);
        super.onCreate(state);
        useWholeWindow();
        Ferrix.watch();
        if (state == null) Files.clean(this);
        // After a turn of the screen it is the same intent again.
        if (state == null) follow(getIntent());
    }

    /** Ferrix draws below the bars of Android as well, and learns where they are. */
    private void useWholeWindow() {
        if (Build.VERSION.SDK_INT < 30) return;
        getWindow().setDecorFitsSystemWindows(false);
        getWindow()
                .getDecorView()
                .setOnApplyWindowInsetsListener(
                        (view, all) -> {
                            insets = all;
                            tellCovered();
                            return view.onApplyWindowInsets(all);
                        });
        findViewById(android.R.id.content)
                .addOnLayoutChangeListener((view, l, t, r, b, ol, ot, or, ob) -> tellCovered());
    }

    /**
     * Says what the bars of the system and the keyboard cover. Depending on its version, Android
     * or Qt may have made the window smaller already, and then they cover nothing.
     */
    private void tellCovered() {
        if (insets == null || Build.VERSION.SDK_INT < 30) return;
        Insets it =
                insets.getInsets(
                        WindowInsets.Type.systemBars()
                                | WindowInsets.Type.displayCutout()
                                | WindowInsets.Type.ime());
        View all = getWindow().getDecorView();
        View ours = findViewById(android.R.id.content);
        int[] at = new int[2];
        ours.getLocationInWindow(at);
        int right = all.getWidth() - at[0] - ours.getWidth();
        int bottom = all.getHeight() - at[1] - ours.getHeight();
        float scale = getResources().getDisplayMetrics().density;
        String text =
                Ferrix.json(
                                "what", "insets", "left", Math.max(0, it.left - at[0]) / scale, "top",
                                Math.max(0, it.top - at[1]) / scale, "right", Math.max(0, it.right - right) / scale,
                                "bottom", Math.max(0, it.bottom - bottom) / scale, "typing",
                                insets.isVisible(WindowInsets.Type.ime()))
                        .toString();
        if (text.equals(covered)) return;
        covered = text;
        tellSoon(text);
    }

    /** Gives the bars of Android letters that can be read. */
    void setBars(boolean light) {
        if (Build.VERSION.SDK_INT < 30) return;
        int both =
                WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        runOnUiThread(
                () -> {
                    WindowInsetsController controller = getWindow().getInsetsController();
                    if (controller != null) controller.setSystemBarsAppearance(light ? both : 0, both);
                });
    }

    @Override
    public void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        follow(intent);
    }

    @Override
    public void onResume() {
        super.onResume();
        resumed = true;
        Ferrix.tell(Ferrix.json("what", "device"));
    }

    @Override
    public void onPause() {
        resumed = false;
        super.onPause();
    }

    /** Goes where an intent leads. */
    private void follow(Intent intent) {
        if (intent == null || intent.getAction() == null) return;
        switch (intent.getAction()) {
            case OPEN:
                String id = intent.getStringExtra("id");
                if (id != null) tellSoon(Ferrix.json("do", "open", "id", id).toString());
                break;
            case TAKE:
                if (PROOF.equals(intent.getStringExtra("proof"))) tellSoon(Ferrix.json("what", "take-call").toString());
                break;
            case Intent.ACTION_VIEW:
                if (intent.getData() != null) {
                    tellSoon(Ferrix.json("what", "link", "link", intent.getData().toString()).toString());
                }
                break;
            case Intent.ACTION_SEND:
            case Intent.ACTION_SEND_MULTIPLE:
                share(intent);
                break;
            default:
        }
    }

    private void share(Intent intent) {
        List<Uri> files = new ArrayList<>();
        if (Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction())) {
            List<Uri> all = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (all != null) files.addAll(all);
        } else {
            Uri one = intent.getParcelableExtra(Intent.EXTRA_STREAM);
            if (one != null) files.add(one);
        }
        String text = intent.getStringExtra(Intent.EXTRA_TEXT);
        new Thread(() -> {
            JSONArray paths = new JSONArray();
            for (Uri file : files) {
                // Other apps could point at the files of Ferrix itself.
                String owner = file.getAuthority();
                if (!"content".equals(file.getScheme()) || owner == null || owner.startsWith(getPackageName())) continue;
                String path = Files.take(this, file.toString());
                if (path != null) paths.put(Uri.fromFile(new java.io.File(path)).toString());
            }
            tellSoon(Ferrix.json("what", "shared", "text", text == null ? "" : text, "files", paths).toString());
        }).start();
    }

    /** Waits until the rest of Ferrix is loaded. */
    private static void tellSoon(String json) {
        if (Ferrix.isLoaded()) {
            Ferrix.tell(json);
        } else {
            Ferrix.MAIN.postDelayed(() -> tellSoon(json), 100);
        }
    }

    // --- questions to the person ---

    private interface Question {
        void ask(int code);
    }

    /** Asks something that Android answers later. Not on the thread of the window. */
    private Object question(Question question) throws InterruptedException {
        BlockingQueue<Object> answer = new ArrayBlockingQueue<>(1);
        int code;
        synchronized (answers) {
            code = nextCode++;
            answers.put(code, answer);
        }
        runOnUiThread(() -> question.ask(code));
        try {
            return answer.poll(5, TimeUnit.MINUTES);
        } finally {
            synchronized (answers) {
                answers.remove(code);
            }
        }
    }

    private boolean answer(int code, Object value) {
        BlockingQueue<Object> answer;
        synchronized (answers) {
            answer = answers.get(code);
        }
        return answer != null && answer.offer(value);
    }

    boolean askFor(String permission) throws InterruptedException {
        return Boolean.TRUE.equals(question(code -> requestPermissions(new String[] {permission}, code)));
    }

    /** The answer to an intent, or null if the person does not want it. */
    Intent askWith(Intent intent) throws InterruptedException {
        Object answer = question(code -> startActivityForResult(intent, code));
        return answer instanceof Intent ? (Intent) answer : null;
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
        boolean yes = results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED;
        if (!answer(code, yes)) super.onRequestPermissionsResult(code, permissions, results);
    }

    @Override
    public void onActivityResult(int code, int result, Intent data) {
        if (!answer(code, result == RESULT_OK && data != null ? data : Boolean.FALSE)) {
            super.onActivityResult(code, result, data);
        }
    }

    // --- calls ---

    /** A video call goes on in a small window when the person goes elsewhere. */
    void setSmall(boolean on, boolean awake) {
        small = on;
        runOnUiThread(() -> {
            if (Build.VERSION.SDK_INT >= 31) setPictureInPictureParams(smallParams());
            if (awake) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            } else {
                getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            }
        });
    }

    private PictureInPictureParams smallParams() {
        PictureInPictureParams.Builder builder =
                new PictureInPictureParams.Builder().setAspectRatio(new Rational(9, 16));
        if (Build.VERSION.SDK_INT >= 31) builder.setAutoEnterEnabled(small);
        return builder.build();
    }

    @Override
    public void onUserLeaveHint() {
        super.onUserLeaveHint();
        if (small && Build.VERSION.SDK_INT < 31) enterPictureInPictureMode(smallParams());
    }

    @Override
    public void onPictureInPictureModeChanged(boolean on, Configuration configuration) {
        super.onPictureInPictureModeChanged(on, configuration);
        Ferrix.tell(Ferrix.json("what", "small", "on", on));
    }
}
