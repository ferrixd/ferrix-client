package chat.ferrix.app;

import android.Manifest;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.os.Build;
import android.os.IBinder;
import org.json.JSONObject;

/** Lets Ferrix go on without a window: during a call, or to stay connected. */
public class StayService extends Service {
    private static boolean stays;
    private static boolean calls;
    private static boolean films;
    private static String peer = "";
    /** The answer of the person to sharing the screen. */
    private static Intent screen;

    static synchronized void stay(Context context, boolean on) {
        if (stays == on) return;
        stays = on;
        update(context);
    }

    /** A call: `{on, video, peer}`. */
    static synchronized void call(Context context, JSONObject it) {
        boolean on = it.optBoolean("on");
        boolean video = on && it.optBoolean("video");
        boolean began = on && !calls;
        boolean same = on == calls && video == films;
        calls = on;
        films = video;
        peer = it.optString("peer");
        if (same) return;
        FerrixActivity activity = Ferrix.activity();
        if (activity != null) activity.setSmall(video, on);
        if (began || !on) sound(context, on, video);
        update(context);
    }

    static synchronized void screen(Context context, Intent answer) {
        screen = answer;
        update(context);
    }

    private static void update(Context context) {
        Intent intent = new Intent(context, StayService.class);
        try {
            if (stays || calls || screen != null) {
                context.startForegroundService(intent);
            } else {
                context.stopService(intent);
            }
        } catch (IllegalStateException e) {
            // Only what has a window may begin this.
            Ferrix.log("Android does not let Ferrix go on", e);
        }
    }

    /** Lets a call use the headset, or the loudspeaker if one looks at it. */
    private static void sound(Context context, boolean on, boolean video) {
        AudioManager audio = context.getSystemService(AudioManager.class);
        audio.setMode(on ? AudioManager.MODE_IN_COMMUNICATION : AudioManager.MODE_NORMAL);
        if (Build.VERSION.SDK_INT >= 31) {
            if (!on) {
                audio.clearCommunicationDevice();
                return;
            }
            AudioDeviceInfo best = null;
            int rank = 0;
            for (AudioDeviceInfo device : audio.getAvailableCommunicationDevices()) {
                int now = rank(device.getType(), video);
                if (now > rank) {
                    best = device;
                    rank = now;
                }
            }
            if (best != null) audio.setCommunicationDevice(best);
        } else if (on && audio.isBluetoothScoAvailableOffCall()) {
            audio.startBluetoothSco();
            audio.setBluetoothScoOn(true);
        } else {
            if (!on) {
                audio.setBluetoothScoOn(false);
                audio.stopBluetoothSco();
            }
            audio.setSpeakerphoneOn(on && video);
        }
    }

    private static int rank(int type, boolean video) {
        switch (type) {
            case AudioDeviceInfo.TYPE_BLE_HEADSET:
            case AudioDeviceInfo.TYPE_BLUETOOTH_SCO:
            case AudioDeviceInfo.TYPE_HEARING_AID:
                return 5;
            case AudioDeviceInfo.TYPE_WIRED_HEADSET:
            case AudioDeviceInfo.TYPE_WIRED_HEADPHONES:
            case AudioDeviceInfo.TYPE_USB_HEADSET:
                return 4;
            case AudioDeviceInfo.TYPE_BUILTIN_SPEAKER:
                return video ? 3 : 1;
            case AudioDeviceInfo.TYPE_BUILTIN_EARPIECE:
                return 2;
            default:
                return 0;
        }
    }

    private boolean may(String permission) {
        return checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        synchronized (StayService.class) {
            int types = 0;
            if (calls && Build.VERSION.SDK_INT >= 30) {
                // Android only allows what the person has allowed.
                if (may(Manifest.permission.RECORD_AUDIO)) types |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE;
                if (films && may(Manifest.permission.CAMERA)) types |= ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA;
            }
            if (calls) types |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK;
            if (screen != null) types |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION;
            if (stays) {
                types |= Build.VERSION.SDK_INT >= 34
                                ? ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
                                : ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC;
            }
            String text = calls ? getString(R.string.in_call, peer) : getString(R.string.connected);
            Notices.prepare(this);
            try {
                startForeground(Notices.RUNNING_ID, Notices.running(this, text), types);
            } catch (RuntimeException e) {
                Ferrix.log("Android does not let Ferrix go on", e);
                stopSelf();
                return START_NOT_STICKY;
            }
            if (screen != null && !ScreenShow.isOn()) ScreenShow.begin(this, screen);
        }
        return START_NOT_STICKY;
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
