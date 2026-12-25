package com.dustinmcafee.notsyncing

import android.app.Activity
import android.os.Bundle
import android.view.KeyEvent
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager

class MainActivity : Activity() {
    private lateinit var view: GameView
    private val audio = AudioPlayer()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        // Start the game once per process; a recreated activity rejoins it.
        if (!started) {
            val today = (System.currentTimeMillis() / 86_400_000L).toInt()
            Native.start(System.nanoTime(), today, filesDir.absolutePath)
            started = true
        }

        view = GameView(this)
        view.onQuit = { finishAndRemoveTask() }
        setContentView(view)
        hideSystemBars()
    }

    private fun hideSystemBars() {
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.let {
                it.hide(WindowInsets.Type.systemBars())
                it.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemBars()
    }

    override fun onResume() {
        super.onResume()
        view.resume()
        audio.start()
    }

    override fun onPause() {
        // Nothing should be heard from an app that is not on screen.
        audio.stop()
        view.pause()
        // This may be the last the app hears before it is killed.
        Native.pause()
        super.onPause()
    }

    override fun onDestroy() {
        if (isFinishing) {
            // The player left: the next launch starts fresh at the title.
            started = false
        }
        super.onDestroy()
    }

    @Deprecated("Deprecated in the platform, but the simplest way to see every back press")
    override fun onBackPressed() {
        Native.back()
        if (Native.shouldQuit()) finishAndRemoveTask()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        val code = when (keyCode) {
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> Native.KEY_ENTER
            KeyEvent.KEYCODE_ESCAPE -> Native.KEY_ESCAPE
            KeyEvent.KEYCODE_TAB -> Native.KEY_TAB
            KeyEvent.KEYCODE_DPAD_UP -> Native.KEY_UP
            KeyEvent.KEYCODE_DPAD_DOWN -> Native.KEY_DOWN
            KeyEvent.KEYCODE_DPAD_LEFT -> Native.KEY_LEFT
            KeyEvent.KEYCODE_DPAD_RIGHT -> Native.KEY_RIGHT
            KeyEvent.KEYCODE_BACK -> return super.onKeyDown(keyCode, event)
            else -> event.unicodeChar
        }
        if (code == 0) return super.onKeyDown(keyCode, event)
        Native.key(code)
        return true
    }

    private companion object {
        var started = false
    }
}
