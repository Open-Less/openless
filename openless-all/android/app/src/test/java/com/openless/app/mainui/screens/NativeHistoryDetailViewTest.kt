package com.openless.app.mainui.screens

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.res.Configuration
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import com.openless.app.mainui.components.dp
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w320dp-h800dp-mdpi")
class NativeHistoryDetailViewTest {
    private lateinit var controller: ActivityController<Activity>
    private lateinit var previousLocale: Locale
    @Before fun setup() {
        previousLocale = Locale.getDefault(); Locale.setDefault(Locale.US)
        controller = Robolectric.buildActivity(Activity::class.java).setup()
    }
    @After fun cleanup() {
        controller.pause().stop().destroy()
        Locale.setDefault(previousLocale)
    }
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun button(view: View, label: String) = all(view).filterIsInstance<Button>().single { it.text == label }
    private fun record(audio: Boolean?) = NativeHistoryRecord("id", "timestamp", "Original", "Result", audio)

    @Test fun audioTrueFalseAndUnknownRemainDistinctWithoutUnconnectedActionButtons() {
        val activity = controller.get()
        var closes = 0
        val page = NativeHistoryDetailView(activity, { closes++ })
        activity.setContentView(page)
        for ((audio, message) in listOf(
            true to "This record has audio; playback, export and reprocessing are still being ported.",
            false to "This record has no recording.",
            null to "Recording availability is unknown for this record."
        )) {
            page.bind(record(audio))
            assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString() == message })
            assertEquals(listOf("×", "Copy result", "Copy original", "Share text"), all(page).filterIsInstance<Button>().map { it.text.toString() })
            assertTrue(all(page).filterIsInstance<Button>().all { it.minimumHeight >= activity.dp(48) })
        }
        assertEquals(0, closes)
        page.closeButton.performClick()
        assertEquals(1, closes)
    }

    @Test fun emptyActionsAreDisabledOriginalFallbackIsExactAndDisposedButtonsAreInert() {
        val activity = controller.get()
        val page = NativeHistoryDetailView(activity, {})
        activity.setContentView(page)
        page.bind(record(null).copy(raw = "", finalText = ""))
        for (label in listOf("Copy result", "Copy original", "Share text")) assertFalse(button(page, label).isEnabled)
        val raw = "原文😀\n".repeat(100)
        page.bind(record(null).copy(raw = raw, finalText = ""))
        val clipboard = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val copyResult = button(page, "Copy result")
        copyResult.performClick()
        assertEquals(raw, clipboard.primaryClip!!.getItemAt(0).text.toString())
        clipboard.setPrimaryClip(ClipData.newPlainText("test", "unchanged"))
        page.dispose()
        copyResult.performClick()
        assertEquals("unchanged", clipboard.primaryClip!!.getItemAt(0).text.toString())
        assertFalse(page.closeButton.isEnabled)
    }

    @Test fun largeFontFullPageKeepsCloseOutsideTheScrollableLongBody() {
        val activity = controller.get()
        val large = activity.createConfigurationContext(Configuration(activity.resources.configuration).apply { fontScale = 2f })
        val page = NativeHistoryDetailView(large, {})
        page.bind(record(true).copy(raw = "Long original line\n".repeat(100)))
        page.measure(View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY))
        page.layout(0, 0, 320, 800)
        assertEquals(800, page.height)
        assertTrue(page.closeButton.width >= large.dp(48))
        assertTrue(page.closeButton.height >= large.dp(48))
        assertFalse(all(page.scroll).contains(page.closeButton))
        assertTrue(page.scroll.getChildAt(0).height > page.scroll.height)
        page.scroll.scrollTo(0, 500)
        assertEquals(500, page.scroll.scrollY)
        assertTrue((page.closeButton.parent as View).bottom <= page.scroll.top)
    }
}
