package com.dustinmcafee.notsyncing

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Process

/**
 * Plays the game's sound. Every sample is synthesised in the Rust library;
 * this only pulls them a fiftieth of a second at a time, on a thread of its
 * own, and writes them to the device.
 */
class AudioPlayer {
    @Volatile
    private var running = false
    private var thread: Thread? = null

    /** Starts playing. Does nothing if it already is, or if the device has no usable output. */
    fun start() {
        if (running) return
        val rate = AudioTrack.getNativeOutputSampleRate(AudioManager.STREAM_MUSIC)
        val smallest = AudioTrack.getMinBufferSize(
            rate,
            AudioFormat.CHANNEL_OUT_STEREO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (rate <= 0 || smallest <= 0) return

        val track = try {
            AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_GAME)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build(),
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setSampleRate(rate)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                        .build(),
                )
                // Room for a tenth of a second, or what the device insists on.
                .setBufferSizeInBytes(maxOf(smallest, rate / 10 * BYTES_PER_FRAME))
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build()
        } catch (e: RuntimeException) {
            return
        }
        if (track.state != AudioTrack.STATE_INITIALIZED) {
            track.release()
            return
        }

        Native.audioStart(rate)
        running = true
        thread = Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO)
            // A fiftieth of a second of stereo samples at a time.
            val chunk = ShortArray(rate / 50 * 2)
            try {
                track.play()
                while (running) {
                    Native.audioFill(chunk)
                    if (track.write(chunk, 0, chunk.size) < 0) break
                }
                track.pause()
                track.flush()
            } catch (e: IllegalStateException) {
                // The output went away under us: stop quietly.
            } finally {
                track.release()
            }
        }, "notsyncing-audio").also { it.start() }
    }

    /** Stops playing and waits a moment for the thread to let go of the device. */
    fun stop() {
        running = false
        thread?.join(500)
        thread = null
    }

    private companion object {
        /** Two channels of two bytes. */
        const val BYTES_PER_FRAME = 4
    }
}
