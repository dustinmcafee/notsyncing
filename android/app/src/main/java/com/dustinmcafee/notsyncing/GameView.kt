package com.dustinmcafee.notsyncing

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.os.SystemClock
import android.view.Choreographer
import android.view.MotionEvent
import android.view.View
import java.nio.ByteBuffer
import kotlin.math.ceil

/**
 * Shows the frames the Rust renderer draws and sends touches back to it.
 *
 * The game is rendered on the CPU, so on dense screens it is drawn at a
 * fraction of the view's resolution and scaled up with filtering.
 */
class GameView(context: Context) : View(context), Choreographer.FrameCallback {
    private var bitmap: Bitmap? = null
    private var buffer: ByteBuffer? = null
    private var factor = 1
    private val destination = Rect()
    private val paint = Paint(Paint.FILTER_BITMAP_FLAG)
    private var lastFrame = 0L
    private var running = false

    /** Called when the player has chosen to leave from the title screen. */
    var onQuit: (() -> Unit)? = null

    override fun onSizeChanged(w: Int, h: Int, oldW: Int, oldH: Int) {
        super.onSizeChanged(w, h, oldW, oldH)
        if (w <= 0 || h <= 0) return
        // Keep the shorter side of the rendered frame at or under this.
        factor = ceil(minOf(w, h) / MAX_SHORT_SIDE.toFloat()).toInt().coerceAtLeast(1)
        val rw = (w / factor).coerceAtLeast(1)
        val rh = (h / factor).coerceAtLeast(1)
        bitmap = Bitmap.createBitmap(rw, rh, Bitmap.Config.ARGB_8888)
        buffer = ByteBuffer.allocateDirect(rw * rh * 4)
        destination.set(0, 0, w, h)
    }

    fun resume() {
        if (running) return
        running = true
        lastFrame = 0L
        Choreographer.getInstance().postFrameCallback(this)
    }

    fun pause() {
        running = false
        Choreographer.getInstance().removeFrameCallback(this)
    }

    override fun doFrame(frameTimeNanos: Long) {
        if (!running) return
        Choreographer.getInstance().postFrameCallback(this)
        val now = SystemClock.uptimeMillis()
        // Thirty frames a second is plenty, and halves the work.
        if (lastFrame != 0L && now - lastFrame < FRAME_MS) return
        val dt = if (lastFrame == 0L) 0 else (now - lastFrame).toInt()
        lastFrame = now

        val bmp = bitmap ?: return
        val buf = buffer ?: return
        if (Native.frame(buf, bmp.width, bmp.height, dt)) {
            buf.rewind()
            bmp.copyPixelsFromBuffer(buf)
            invalidate()
        }
        if (Native.shouldQuit()) {
            onQuit?.invoke()
        }
    }

    override fun onDraw(canvas: Canvas) {
        val bmp = bitmap ?: return
        canvas.drawBitmap(bmp, null, destination, paint)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            Native.tap(event.x / factor, event.y / factor)
            performClick()
        }
        return true
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    private companion object {
        const val MAX_SHORT_SIDE = 720
        const val FRAME_MS = 30L
    }
}
