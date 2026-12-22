package com.major.android;

import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.graphics.drawable.Icon;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.util.DisplayMetrics;
import android.view.Display;
import android.view.Surface;

/** Holds the consent and the virtual screen while the engine sends it. One service, one consent, one session. */
public final class Share extends Service {
    private static final String STOP = "com.major.android.STOP";
    private static final String CHANNEL = "share";
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static int lastId;

    /** What the screen shows; only touched on the main thread. */
    static int state = Native.ENDED;
    static String message = "";
    static Runnable changed;

    private int id;
    private MediaProjection projection;
    private WifiManager.WifiLock wifi;
    private DisplayManager displays;
    private int maxSide;
    private volatile VirtualDisplay screen;
    private volatile int[] captured;
    private boolean dead;

    static boolean active() { return state < Native.ENDED; }

    static void start(Context context, Intent consent) {
        context.startForegroundService(new Intent(context, Share.class).putExtra("consent", consent));
    }

    static void stop(Context context) {
        if (active()) context.startService(new Intent(context, Share.class).setAction(STOP));
    }

    private final MediaProjection.Callback ended = new MediaProjection.Callback() {
        @Override public void onStop() { end(); }
        /** Android 14: the real size of what the person chose, screen or single app. */
        @Override public void onCapturedContentResize(int width, int height) {
            captured = new int[] {width, height};
            Native.resized();
        }
    };

    private final DisplayManager.DisplayListener turned = new DisplayManager.DisplayListener() {
        @Override public void onDisplayAdded(int display) {}
        @Override public void onDisplayRemoved(int display) {}
        @Override public void onDisplayChanged(int display) { if (display == Display.DEFAULT_DISPLAY) Native.resized(); }
    };

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && STOP.equals(intent.getAction())) {
            end();
            return START_NOT_STICKY;
        }
        // Android wants the notification at once, before anything can fail.
        try {
            NotificationManager manager = getSystemService(NotificationManager.class);
            manager.createNotificationChannel(new NotificationChannel(CHANNEL, "Condivisione schermo", NotificationManager.IMPORTANCE_LOW));
            if (Build.VERSION.SDK_INT >= 29) startForeground(1, notification("Collegamento al PC…"), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
            else startForeground(1, notification("Collegamento al PC…"));
            if (projection != null || intent == null) return START_NOT_STICKY;
            Intent consent = intent.getParcelableExtra("consent");
            Store store = new Store(this);
            String token = store.token();
            maxSide = store.maxSide();
            projection = getSystemService(MediaProjectionManager.class).getMediaProjection(Activity.RESULT_OK, consent);
            projection.registerCallback(ended, MAIN);
            displays = getSystemService(DisplayManager.class);
            displays.registerDisplayListener(turned, MAIN);
            // Without this the Wi-Fi radio sleeps between frames and the delay jumps.
            wifi = getApplicationContext().getSystemService(WifiManager.class).createWifiLock(
                Build.VERSION.SDK_INT >= 34 ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY : WifiManager.WIFI_MODE_FULL_HIGH_PERF, "major:share");
            wifi.acquire();
            id = ++lastId;
            show(Native.CONNECTING, "");
            String host = store.host(), pin = store.pin();
            int port = store.port(), bitrate = store.bitrate(), fps = store.fps();
            Thread thread = new Thread(() -> Native.run(this, id, host, port, pin, token, deviceName(), bitrate, fps), "major-share");
            thread.setPriority(Thread.MAX_PRIORITY);
            thread.start();
        } catch (Exception error) {
            show(Native.FAILED, error instanceof java.security.GeneralSecurityException
                ? "L'associazione salvata non è più leggibile. Dimentica questo PC e associalo di nuovo."
                : "Android non ha avviato la cattura dello schermo. Riprova.");
            stopSelf();
        }
        return START_NOT_STICKY;
    }

    static String deviceName() {
        String model = Build.MODEL;
        return model.toLowerCase().startsWith(Build.MANUFACTURER.toLowerCase()) ? model : Build.MANUFACTURER + " " + model;
    }

    /** At once for the person: the engine lets go on its own thread, and a new share can already start. */
    private void end() { stopSelf(); }

    @Override public void onDestroy() {
        dead = true;
        if (id != 0) Native.stop(id);
        if (displays != null) displays.unregisterDisplayListener(turned);
        VirtualDisplay last = screen;
        if (last != null) last.release();
        if (projection != null) {
            projection.unregisterCallback(ended);
            projection.stop();
        }
        if (wifi != null && wifi.isHeld()) wifi.release();
        if (active()) show(Native.ENDED, "");
    }

    // ----- called by the engine, on its thread -----

    void state(int next, String detail) {
        MAIN.post(() -> {
            // A session already stopped has nothing more to say, least of all about the next one.
            if (dead) return;
            show(next, detail);
            if (next >= Native.ENDED) stopSelf();
        });
    }

    /** The screen as it is now, shrunk to the chosen side, in steps every encoder accepts. */
    int[] size() {
        int[] real = captured;
        if (real == null) {
            DisplayMetrics metrics = metrics();
            real = new int[] {metrics.widthPixels, metrics.heightPixels};
        }
        return fit(real[0], real[1], maxSide);
    }

    static int[] fit(int width, int height, int maxSide) {
        double scale = Math.min(1, maxSide / (double) Math.max(width, height));
        return new int[] {step(width * scale), step(height * scale)};
    }

    private static int step(double side) { return Math.max(144, (int) Math.round(side / 16) * 16); }

    /** Android 14 allows one virtual screen for each consent: it is made once, then only resized. */
    void surface(Surface surface, int width, int height) {
        VirtualDisplay current = screen;
        if (current == null) {
            if (surface == null) return;
            screen = projection.createVirtualDisplay("Major", width, height, metrics().densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, surface, null, null);
        } else {
            if (surface != null) current.resize(width, height, metrics().densityDpi);
            current.setSurface(surface);
        }
    }

    @SuppressWarnings("deprecation")
    private DisplayMetrics metrics() {
        DisplayMetrics metrics = new DisplayMetrics();
        displays.getDisplay(Display.DEFAULT_DISPLAY).getRealMetrics(metrics);
        return metrics;
    }

    // ----- what the person sees -----

    private void show(int next, String detail) {
        state = next;
        message = detail;
        if (active()) getSystemService(NotificationManager.class).notify(1, notification(
            next == Native.LIVE ? "Il tuo schermo è visibile sul PC" : next == Native.RECONNECTING ? "Rete persa · riconnessione" : "Collegamento al PC…"));
        if (changed != null) changed.run();
    }

    private Notification notification(String text) {
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, Main.class), PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 1, new Intent(this, Share.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder builder = new Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_status).setColor(getColor(R.color.accent))
            .setContentTitle("Major").setContentText(text).setContentIntent(open).setOngoing(true).setOnlyAlertOnce(true)
            .addAction(new Notification.Action.Builder(Icon.createWithResource(this, R.drawable.ic_status), "Interrompi", stop).build());
        if (Build.VERSION.SDK_INT >= 31) builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        return builder.build();
    }
}
