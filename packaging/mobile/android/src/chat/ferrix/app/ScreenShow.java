package chat.ferrix.app;

import android.content.Context;
import android.content.Intent;
import android.app.Activity;
import android.graphics.PixelFormat;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.Image;
import android.media.ImageReader;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.DisplayMetrics;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Shows the screen to others, after Android has asked the person. */
final class ScreenShow {
    /** More than this does not reach the others. */
    private static final int LONGEST = 1920;

    private static MediaProjection projection;
    private static VirtualDisplay display;
    private static ImageReader reader;
    private static HandlerThread thread;
    private static CountDownLatch begun;

    private ScreenShow() {}

    /** Waits for the person. */
    static boolean open(FerrixActivity activity) throws InterruptedException {
        if (activity == null) return false;
        MediaProjectionManager manager = activity.getSystemService(MediaProjectionManager.class);
        Intent answer = activity.askWith(manager.createScreenCaptureIntent());
        if (answer == null) return false;
        CountDownLatch latch = new CountDownLatch(1);
        synchronized (ScreenShow.class) {
            begun = latch;
        }
        // Only a service may do it. It calls `begin`.
        StayService.screen(activity.getApplicationContext(), answer);
        return latch.await(10, TimeUnit.SECONDS) && isOn();
    }

    static synchronized boolean isOn() {
        return projection != null;
    }

    static synchronized void begin(Context context, Intent answer) {
        try {
            MediaProjectionManager manager = context.getSystemService(MediaProjectionManager.class);
            projection = manager.getMediaProjection(Activity.RESULT_OK, answer);
            thread = new HandlerThread("ferrix-screen");
            thread.start();
            Handler handler = new Handler(thread.getLooper());
            projection.registerCallback(
                    new MediaProjection.Callback() {
                        @Override
                        public void onStop() {
                            close(context.getApplicationContext());
                        }
                    },
                    Ferrix.MAIN);
            DisplayMetrics size = context.getResources().getDisplayMetrics();
            float scale = Math.min(1f, (float) LONGEST / Math.max(size.widthPixels, size.heightPixels));
            int width = Math.round(size.widthPixels * scale) & ~1;
            int height = Math.round(size.heightPixels * scale) & ~1;
            reader = ImageReader.newInstance(width, height, PixelFormat.RGBA_8888, 3);
            reader.setOnImageAvailableListener(ScreenShow::send, handler);
            display =
                    projection.createVirtualDisplay(
                            "Ferrix", width, height, size.densityDpi, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                            reader.getSurface(), null, handler);
        } catch (RuntimeException e) {
            Ferrix.log("the screen cannot be shown", e);
            projection = null;
        }
        if (begun != null) begun.countDown();
    }

    private static void send(ImageReader reader) {
        try (Image image = reader.acquireLatestImage()) {
            if (image == null) return;
            Image.Plane plane = image.getPlanes()[0];
            Ferrix.showScreen(image.getWidth(), image.getHeight(), plane.getBuffer(), plane.getRowStride());
        } catch (IllegalStateException e) {
            // It was closed in between.
            Ferrix.log("a picture of the screen", e);
        }
    }

    static void close(Context context) {
        synchronized (ScreenShow.class) {
            MediaProjection old = projection;
            projection = null;
            if (display != null) display.release();
            if (old != null) old.stop();
            if (thread != null) thread.quitSafely();
            if (reader != null) reader.close();
            display = null;
            thread = null;
            reader = null;
        }
        StayService.screen(context, null);
    }
}
