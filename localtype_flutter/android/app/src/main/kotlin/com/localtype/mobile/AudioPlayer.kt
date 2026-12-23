package com.localtype.mobile

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.util.Log

/**
 * 播放电脑下行的系统音频（PCM16LE 流）。
 * 由 MainActivity 的 `localtype/audio` 通道驱动，写入在单线程执行器上进行，
 * 避免 AudioTrack.write 阻塞 Flutter 主线程。
 */
object AudioPlayer {
    private const val TAG = "LocalTypeAudio"

    private var track: AudioTrack? = null

    @Synchronized
    fun start(sampleRate: Int, channels: Int): Boolean {
        stopLocked()
        val channelMask = if (channels >= 2) {
            AudioFormat.CHANNEL_OUT_STEREO
        } else {
            AudioFormat.CHANNEL_OUT_MONO
        }
        val minBuffer = AudioTrack.getMinBufferSize(
            sampleRate, channelMask, AudioFormat.ENCODING_PCM_16BIT
        )
        if (minBuffer <= 0) {
            Log.e(TAG, "无效音频参数: ${sampleRate}Hz / ${channels}ch")
            return false
        }
        return try {
            val t = AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build()
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setSampleRate(sampleRate)
                        .setChannelMask(channelMask)
                        .build()
                )
                .setBufferSizeInBytes(minBuffer * 4)
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build()
            t.play()
            track = t
            Log.i(TAG, "开始播放电脑音频: ${sampleRate}Hz / ${channels}ch")
            true
        } catch (e: Exception) {
            Log.e(TAG, "创建 AudioTrack 失败", e)
            false
        }
    }

    @Synchronized
    fun write(data: ByteArray) {
        val t = track ?: return
        try {
            t.write(data, 0, data.size)
        } catch (e: Exception) {
            Log.e(TAG, "写入音频失败", e)
        }
    }

    @Synchronized
    fun stop() {
        stopLocked()
    }

    @Synchronized
    fun isPlaying(): Boolean = track != null

    private fun stopLocked() {
        track?.let {
            try {
                it.pause()
                it.flush()
                it.stop()
            } catch (_: Exception) {
            }
            try {
                it.release()
            } catch (_: Exception) {
            }
        }
        track = null
    }
}
