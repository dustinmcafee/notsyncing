package com.dustinmcafee.notsyncing

import java.nio.ByteBuffer

/** The game itself, in Rust. See `crates/android` in the repository. */
object Native {
    init {
        System.loadLibrary("notsyncing")
    }

    /** Starts a game, loading any saved profile from [dataDir]. */
    external fun start(seed: Long, today: Int, dataDir: String)

    /**
     * Advances the game by [dtMs] and draws a frame into [buffer], which must
     * be a direct buffer of exactly width * height * 4 bytes. The pixels are
     * premultiplied RGBA, the layout of an ARGB_8888 bitmap.
     */
    external fun frame(buffer: ByteBuffer, width: Int, height: Int, dtMs: Int): Boolean

    /** A touch, in the coordinates of the last frame drawn. */
    external fun tap(x: Float, y: Float)

    /** The system back gesture. */
    external fun back()

    /** A key: a Unicode code point, or one of the negative codes below. */
    external fun key(code: Int)

    /** Saves everything now. */
    external fun pause()

    /** True once the player has chosen to leave. */
    external fun shouldQuit(): Boolean

    /** Sound will be asked for at [sampleRate] hertz from now on. */
    external fun audioStart(sampleRate: Int)

    /**
     * Fills [samples] with the next stretch of sound: 16-bit, stereo, left
     * and right interleaved. Safe to call from any thread, and never waits
     * for a frame to be drawn.
     */
    external fun audioFill(samples: ShortArray)

    const val KEY_ENTER = -1
    const val KEY_ESCAPE = -2
    const val KEY_TAB = -3
    const val KEY_UP = -4
    const val KEY_DOWN = -5
    const val KEY_LEFT = -6
    const val KEY_RIGHT = -7
}
