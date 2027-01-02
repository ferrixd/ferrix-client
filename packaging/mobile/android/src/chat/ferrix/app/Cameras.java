package chat.ferrix.app;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.ImageFormat;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.hardware.display.DisplayManager;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Size;
import android.view.Display;
import android.view.Surface;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** The cameras of the device. */
final class Cameras {
    private static CameraDevice device;
    private static ImageReader reader;
    private static HandlerThread thread;

    private Cameras() {}

    private static boolean isFront(CameraManager manager, String id) throws CameraAccessException {
        Integer side = manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
        return side != null && side == CameraCharacteristics.LENS_FACING_FRONT;
    }

    /** One of each side is enough; the one that looks at the person is first. */
    static List<String> names(Context context) throws CameraAccessException {
        CameraManager manager = context.getSystemService(CameraManager.class);
        List<String> out = new ArrayList<>();
        for (boolean front : new boolean[] {true, false}) {
            if (find(manager, front) != null) out.add(context.getString(front ? R.string.front : R.string.back));
        }
        return out;
    }

    private static String find(CameraManager manager, boolean front) throws CameraAccessException {
        for (String id : manager.getCameraIdList()) {
            if (isFront(manager, id) == front) return id;
        }
        return null;
    }

    /** The size that is nearest to 1280×720. */
    private static Size size(CameraCharacteristics camera) {
        StreamConfigurationMap map = camera.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
        Size best = new Size(640, 480);
        if (map == null) return best;
        for (Size size : map.getOutputSizes(ImageFormat.YUV_420_888)) {
            if (distance(size) < distance(best)) best = size;
        }
        return best;
    }

    private static int distance(Size size) {
        return Math.abs(size.getWidth() - 1280) + Math.abs(size.getHeight() - 720);
    }

    /** Waits until there is a picture to come. The person has allowed it before. */
    @SuppressLint("MissingPermission")
    static boolean open(Context context, String name) throws Exception {
        close();
        CameraManager manager = context.getSystemService(CameraManager.class);
        boolean wantsBack = name.equals(context.getString(R.string.back));
        String id = find(manager, !wantsBack);
        if (id == null) id = find(manager, wantsBack);
        if (id == null) return false;
        boolean front = isFront(manager, id);
        CameraCharacteristics camera = manager.getCameraCharacteristics(id);
        Integer sensor = camera.get(CameraCharacteristics.SENSOR_ORIENTATION);
        int built = sensor == null ? 0 : sensor;
        Size size = size(camera);
        Display screen = context.getSystemService(DisplayManager.class).getDisplay(Display.DEFAULT_DISPLAY);

        HandlerThread worker = new HandlerThread("ferrix-camera");
        worker.start();
        Handler handler = new Handler(worker.getLooper());
        ImageReader images = ImageReader.newInstance(size.getWidth(), size.getHeight(), ImageFormat.YUV_420_888, 3);
        images.setOnImageAvailableListener(
                from -> {
                    int held = screen.getRotation() * 90;
                    send(from, (front ? built + held : built - held + 360) % 360);
                },
                handler);
        synchronized (Cameras.class) {
            thread = worker;
            reader = images;
        }
        CountDownLatch opened = new CountDownLatch(1);
        boolean[] works = {false};
        manager.openCamera(
                id,
                new CameraDevice.StateCallback() {
                    @Override
                    public void onOpened(CameraDevice it) {
                        synchronized (Cameras.class) {
                            // It was closed again in the meantime.
                            if (reader != images) {
                                it.close();
                                opened.countDown();
                                return;
                            }
                            device = it;
                        }
                        start(it, images.getSurface(), handler, () -> {
                            works[0] = true;
                            opened.countDown();
                        });
                    }

                    @Override
                    public void onDisconnected(CameraDevice it) {
                        it.close();
                        opened.countDown();
                    }

                    @Override
                    public void onError(CameraDevice it, int error) {
                        it.close();
                        opened.countDown();
                    }
                },
                handler);
        boolean ready = opened.await(10, TimeUnit.SECONDS) && works[0];
        if (!ready) close();
        return ready;
    }

    @SuppressWarnings("deprecation")
    private static void start(CameraDevice camera, Surface to, Handler handler, Runnable works) {
        try {
            CaptureRequest.Builder request = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD);
            request.addTarget(to);
            camera.createCaptureSession(
                    Collections.singletonList(to),
                    new CameraCaptureSession.StateCallback() {
                        @Override
                        public void onConfigured(CameraCaptureSession session) {
                            try {
                                session.setRepeatingRequest(request.build(), null, handler);
                                works.run();
                            } catch (CameraAccessException | IllegalStateException e) {
                                Ferrix.log("the camera", e);
                            }
                        }

                        @Override
                        public void onConfigureFailed(CameraCaptureSession session) {
                            Ferrix.log("the camera does not take this size", null);
                        }
                    },
                    handler);
        } catch (CameraAccessException | IllegalStateException e) {
            Ferrix.log("the camera", e);
        }
    }

    private static void send(ImageReader from, int turn) {
        try (Image image = from.acquireLatestImage()) {
            if (image == null) return;
            Image.Plane[] planes = image.getPlanes();
            Ferrix.show(
                    image.getWidth(), image.getHeight(),
                    planes[0].getBuffer(), planes[0].getRowStride(),
                    planes[1].getBuffer(), planes[1].getRowStride(),
                    planes[2].getBuffer(), planes[2].getRowStride(),
                    planes[1].getPixelStride(), turn);
        } catch (IllegalStateException e) {
            // It was closed in between.
            Ferrix.log("a picture of the camera", e);
        }
    }

    static synchronized void close() {
        if (device != null) device.close();
        if (reader != null) reader.close();
        if (thread != null) thread.quitSafely();
        device = null;
        reader = null;
        thread = null;
    }
}
