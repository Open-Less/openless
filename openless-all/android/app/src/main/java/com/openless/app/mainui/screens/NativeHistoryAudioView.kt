package com.openless.app.mainui.screens

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.os.Handler
import android.os.Looper
import android.widget.LinearLayout
import android.widget.SeekBar
import com.openless.app.mainui.components.*
import java.io.File
import java.util.UUID

/** Only canonical session-owned processed WAVs inside the app's private archive may be played. */
internal fun historyAudioFile(context: Context, id: String): File? {
    if (runCatching { UUID.fromString(id).toString() }.getOrNull() != id) return null
    val root = runCatching { File(context.filesDir, "OpenLess").canonicalFile }.getOrNull() ?: return null
    return listOf("recordings", "quick-notes/recordings").map { File(root, "$it/$id.wav") }
        .firstOrNull { file -> runCatching {
            file.canonicalFile == file.absoluteFile && file.isFile && file.length() > 44
        }.getOrDefault(false) }
}

/** Lazy, local playback; never opens the microphone or starts playback on bind/restore. */
internal class NativeHistoryAudioView(context: Context, private val record: NativeHistoryRecord,
    private val theme: MainUiTheme
) : LinearLayout(context), AutoCloseable {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val handler = Handler(Looper.getMainLooper())
    private var player: MediaPlayer? = null
    private val audioManager = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private val attributes = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        .setAudioAttributes(attributes).setOnAudioFocusChangeListener { change ->
            if (change != AudioManager.AUDIOFOCUS_GAIN) pause()
        }.build()
    private var closed = false
    private var ready = false
    private var dragging = false
    private val status = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val play = MainUiViews.action(context, t("播放录音", "Play recording"), theme, false) { toggle() }
    private val seek = SeekBar(context).apply {
        minimumHeight = context.dp(48)
        progressTintList = android.content.res.ColorStateList.valueOf(theme.accent)
        thumbTintList = android.content.res.ColorStateList.valueOf(theme.accent)
        contentDescription = t("录音进度", "Recording position")
        isEnabled = false
    }
    private val tick = object : Runnable {
        override fun run() {
            val active = player ?: return
            if (closed || !ready) return
            runCatching {
                if (!dragging) seek.progress = active.currentPosition
                status.text = "${clock(active.currentPosition)} / ${clock(active.duration)}"
                if (active.isPlaying) handler.postDelayed(this, 250L)
            }.onFailure { fail() }
        }
    }
    init {
        orientation = VERTICAL
        addView(MainUiViews.text(context, t("录音", "Recording"), 17f, theme.text, true))
        addView(status, LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
        val file = if (record.hasAudio == true) historyAudioFile(context, record.id) else null
        if (file == null) {
            status.text = when (record.hasAudio) {
                true -> t("录音文件不可用，可能已按保留策略清理。", "Recording file unavailable. It may have expired.")
                false -> t("此记录没有录音。", "This record has no recording.")
                null -> t("录音状态尚未确认。", "Recording availability is unknown for this record.")
            }
        } else {
            status.text = record.durationMs?.let { NativeHistoryFormatting().duration(it, copy) } ?: t("轻点播放收听", "Tap play to listen")
            addView(seek, LayoutParams(-1, -2))
            addView(play, LayoutParams(-1, -2))
        }
        seek.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(bar: SeekBar, value: Int, user: Boolean) {
                if (user && ready) status.text = "${clock(value)} / ${clock(bar.max)}"
            }
            override fun onStartTrackingTouch(bar: SeekBar) { dragging = true }
            override fun onStopTrackingTouch(bar: SeekBar) {
                dragging = false
                if (ready && !closed) runCatching { player?.seekTo(bar.progress) }.onFailure { fail() }
            }
        })
    }
    private fun toggle() {
        if (closed) return
        val active = player
        if (active != null && ready) {
            runCatching {
                if (active.isPlaying) pause() else {
                    start(active)
                }
            }.onFailure { fail() }
            return
        }
        val file = historyAudioFile(context, record.id) ?: return fail()
        play.isEnabled = false; status.text = t("正在准备录音…", "Preparing recording…")
        val created = MediaPlayer().also { player = it }
        runCatching {
            created.setAudioAttributes(attributes)
            created.setOnPreparedListener {
                if (closed || player !== it) return@setOnPreparedListener
                ready = true; seek.isEnabled = true; seek.max = it.duration.coerceAtLeast(1)
                play.isEnabled = true
                runCatching { start(it) }.onFailure { fail() }
            }
            created.setOnCompletionListener { if (!closed && player === it) {
                play.text = t("播放录音", "Play recording"); handler.removeCallbacks(tick)
                audioManager.abandonAudioFocusRequest(focus)
                seek.progress = seek.max; status.text = "${clock(seek.max)} / ${clock(seek.max)}"
            } }
            created.setOnErrorListener { _, _, _ -> fail(); true }
            created.setDataSource(file.path); created.prepareAsync()
        }.onFailure { fail() }
    }
    private fun start(active: MediaPlayer) {
        if (audioManager.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            status.text = t("其他音频正在使用扬声器，请稍后重试。", "Audio is busy. Try again shortly.")
            return
        }
        active.start(); play.text = t("暂停", "Pause"); handler.post(tick)
    }
    fun pause() {
        handler.removeCallbacks(tick)
        if (ready) runCatching { if (player?.isPlaying == true) player?.pause() }
        else if (player != null) {
            // A late prepare callback must not start audio after the Activity has paused.
            player?.release(); player = null; play.isEnabled = !closed
            status.text = t("轻点播放收听", "Tap play to listen")
        }
        audioManager.abandonAudioFocusRequest(focus)
        play.text = t("播放录音", "Play recording")
    }
    private fun fail() {
        handler.removeCallbacks(tick); ready = false
        audioManager.abandonAudioFocusRequest(focus)
        player?.release(); player = null; seek.isEnabled = false
        play.isEnabled = false
        status.text = t("无法播放此录音，文字仍可使用。", "Could not play this recording. Your text is still available.")
    }
    override fun close() {
        closed = true; handler.removeCallbacks(tick); ready = false
        audioManager.abandonAudioFocusRequest(focus)
        player?.release(); player = null; play.isEnabled = false; seek.isEnabled = false
    }
    private fun clock(ms: Int): String = java.lang.String.format(java.util.Locale.ROOT, "%d:%02d", ms / 60000, ms / 1000 % 60)
}
