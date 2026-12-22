package com.major.android;

import java.io.IOException;

/** The engine in Rust. */
final class Native {
    static final int CONNECTING = 1, LIVE = 2, RECONNECTING = 3, ENDED = 4, FAILED = 5;

    static { System.loadLibrary("major"); }

    /** Returns "pin\ntoken\nPC name". */
    static native String pair(String host, int port, String code, String device) throws IOException;

    /** Blocks until the session is over; tells {@link Share} what happens through state, size and surface. */
    static native void run(Share session, int id, String host, int port, String pin, String token, String device, int bitrate, int fps);

    /** Ends every session up to this one, without waiting. */
    static native void stop(int id);

    static native void resized();

    private Native() {}
}
