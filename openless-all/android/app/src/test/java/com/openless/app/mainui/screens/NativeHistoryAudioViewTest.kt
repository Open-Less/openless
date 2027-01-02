package com.openless.app.mainui.screens

import android.app.Activity
import android.media.MediaPlayer
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.SeekBar
import android.widget.TextView
import com.openless.app.mainui.components.MainUiTheme
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowMediaPlayer
import org.robolectric.shadows.util.DataSource
import java.io.File
import java.time.Duration
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class NativeHistoryAudioViewTest {
    private val id = "12345678-1234-1234-1234-123456789abc"
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun withAudio(test: (Activity, File) -> Unit) {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        val file = File(controller.get().filesDir, "OpenLess/recordings/$id.wav")
        file.parentFile!!.mkdirs(); file.writeBytes(ByteArray(128))
        try { test(controller.get(), file) } finally {
            file.delete(); controller.pause().stop().destroy(); Locale.setDefault(locale)
        }
    }
    private fun record() = NativeHistoryRecord(id, "2026-01-01T00:00:00Z", "Raw", "Final", true)
    @Test fun resolvesOnlyCanonicalOwnedProcessedArchiveAndRejectsTraversalAndSymlinks() = withAudio { activity, file ->
        assertEquals(file.canonicalFile, historyAudioFile(activity, id))
        for (bad in listOf("../$id", id.uppercase(), "short", "$id.raw", "")) assertNull(historyAudioFile(activity, bad))
        val raw = File(file.parentFile, "$id.raw.wav"); raw.writeBytes(ByteArray(128)); file.delete()
        try { assertNull(historyAudioFile(activity, id)) } finally { raw.delete() }
        val outside = File(activity.cacheDir, "external.wav"); outside.writeBytes(ByteArray(128))
        try {
            java.nio.file.Files.createSymbolicLink(file.toPath(), outside.toPath())
            assertNull(historyAudioFile(activity, id))
        } finally { file.delete(); outside.delete() }
    }
    @Test fun playbackIsLazySeeksPausesAndReleasesOnDispose() = withAudio { activity, file ->
        var player: MediaPlayer? = null
        ShadowMediaPlayer.setCreateListener { real, _ -> player = real }
        ShadowMediaPlayer.addMediaInfo(DataSource.toDataSource(file.path), ShadowMediaPlayer.MediaInfo(65000, 20))
        val page = NativeHistoryDetailView(activity, {})
        activity.setContentView(page); page.bind(record())
        assertNull(player)
        all(page).filterIsInstance<Button>().single { it.text.toString() == "Play recording" }.performClick()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(30))
        assertTrue(player!!.isPlaying)
        val seek = all(page).filterIsInstance<SeekBar>().single()
        assertTrue(seek.isEnabled)
        val listener = org.robolectric.util.ReflectionHelpers.getField<SeekBar.OnSeekBarChangeListener>(seek, "mOnSeekBarChangeListener")
        listener.onStartTrackingTouch(seek); seek.progress = 12000; listener.onStopTrackingTouch(seek)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(10))
        assertTrue(player!!.currentPosition >= 12000)
        page.pausePlayback(); assertFalse(player!!.isPlaying)
        all(page).filterIsInstance<Button>().single { it.text.toString() == "Play recording" }.performClick()
        assertTrue(player!!.isPlaying)
        page.dispose()
        assertEquals(ShadowMediaPlayer.State.END, shadowOf(player!!).state)
    }
    @Test fun pendingPrepareCannotAutoplayAfterPauseAndBadFileFailsWithoutLosingText() = withAudio { activity, file ->
        var player: MediaPlayer? = null
        ShadowMediaPlayer.setCreateListener { real, _ -> player = real }
        ShadowMediaPlayer.addMediaInfo(DataSource.toDataSource(file.path), ShadowMediaPlayer.MediaInfo(65000, 500))
        val page = NativeHistoryDetailView(activity, {}); activity.setContentView(page); page.bind(record())
        all(page).filterIsInstance<Button>().single { it.text.toString() == "Play recording" }.performClick()
        page.pausePlayback()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(600))
        assertEquals(ShadowMediaPlayer.State.END, shadowOf(player!!).state)
        page.bind(record())
        file.delete()
        all(page).filterIsInstance<Button>().single { it.text.toString() == "Play recording" }.performClick()
        assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString().contains("Could not play") })
        assertTrue(all(page).filterIsInstance<Button>().single { it.text.toString() == "Copy result" }.isEnabled)
        page.dispose()
    }
}
