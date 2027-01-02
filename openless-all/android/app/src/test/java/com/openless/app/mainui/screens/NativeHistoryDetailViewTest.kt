package com.openless.app.mainui.screens

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import org.robolectric.Shadows.shadowOf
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
            true to "Recording file unavailable. It may have expired.",
            false to "Final text",
            null to "Recording availability is unknown for this record."
        )) {
            page.bind(record(audio))
            assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString() == message })
            assertEquals(listOf("‹", "", "Copy result", "Copy original", "Share text"), all(page).filterIsInstance<Button>().map { it.text.toString() })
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

    @Test fun trueAsrOriginalIsDisplayedCopiedAndSharedWithoutCorrectedRawOrPreviewTruncation() {
        val activity=controller.get();val page=NativeHistoryDetailView(activity,{})
        activity.setContentView(page)
        val original="10粒😀\n".repeat(250)
        page.bind(record(false).copy(raw="10例",finalText="润色结果",asrTranscript=original))
        assertTrue(all(page).filterIsInstance<TextView>().any{it.text.toString()==original})
        assertTrue(all(page).filterIsInstance<TextView>().any{it.text.toString()=="10例"})
        button(page,"Copy corrected text").performClick()
        val correctedClipboard = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        assertEquals("10例", correctedClipboard.primaryClip!!.getItemAt(0).text.toString())
        button(page,"Copy original").performClick()
        val clipboard=activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        assertEquals(original,clipboard.primaryClip!!.getItemAt(0).text.toString())
        button(page,"Share text").performClick()
        val chooser=shadowOf(activity).nextStartedActivity
        val share=chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        assertEquals("Result\n润色结果\n\nOriginal\n$original",share.getStringExtra(Intent.EXTRA_TEXT))
        page.bind(record(false).copy(raw="10例",asrTranscript=""))
        assertFalse(button(page,"Copy original").isEnabled)
        page.bind(record(false).copy(raw="10例",asrTranscript=null))
        button(page,"Copy original").performClick()
        assertEquals("10例",clipboard.primaryClip!!.getItemAt(0).text.toString())
    }
    @Test fun failureAndCancellationReasonsRemainVisibleAndUnknownCodesAreSanitized() {
        val page=NativeHistoryDetailView(controller.get(),{})
        for((code,label) in listOf("transcribeFailed" to "Transcription incomplete", "polishFailed" to "Polishing incomplete; original retained",
            "cancelled" to "Cancelled", "secret-provider-error" to "Incomplete")) {
            page.bind(record(false).copy(errorCode=code,raw="",finalText=""))
            val texts=all(page).filterIsInstance<TextView>().map{it.text.toString()}
            assertTrue(texts.contains(label));assertFalse(texts.contains(code))
        }
        page.bind(record(false))
        assertFalse(all(page).filterIsInstance<TextView>().any{it.text.toString()=="Incomplete"})
    }
    @Test fun detailUsesTheSameLocalizedTimeZoneFormattingAsTheListAndNeverEchoesInvalidTime() {
        val before=java.util.TimeZone.getDefault()
        try {
            java.util.TimeZone.setDefault(java.util.TimeZone.getTimeZone("Asia/Shanghai"))
            val activity=controller.get();val page=NativeHistoryDetailView(activity,{})
            val timestamp="2026-01-01T23:45:00Z"
            val value=record(false).copy(createdAt=timestamp)
            val formatted=NativeHistoryFormatting().date(timestamp)!!
            page.bind(value)
            val card=NativeHistoryCard(activity,value,NativeHistoryFormatting(),com.openless.app.mainui.components.MainUiTheme.light(),MainUiCopy(),{})
            assertTrue(all(page).filterIsInstance<TextView>().any{it.text.toString()==formatted})
            assertTrue(all(card).filterIsInstance<TextView>().any{it.text.toString()==formatted})
            assertFalse(all(page).filterIsInstance<TextView>().any{it.text.toString()==timestamp})
            button(page,"Share text").performClick()
            val share=shadowOf(activity).nextStartedActivity.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
            assertEquals("OpenLess $formatted",share.getStringExtra(Intent.EXTRA_SUBJECT))
            page.bind(value.copy(createdAt="invalid-private-timestamp"))
            assertTrue(all(page).filterIsInstance<TextView>().any{it.text.toString()=="Time unknown"})
            assertFalse(all(page).filterIsInstance<TextView>().any{it.text.toString()=="invalid-private-timestamp"})
        } finally { java.util.TimeZone.setDefault(before) }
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
