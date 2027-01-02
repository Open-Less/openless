package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * G1 regression: 输入到电脑 must behave like 翻译/润色 — a compact raised
 * strip above the keys (extension height reported, keys remain visible),
 * NOT a full-surface replacement page.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeComputerPanelTest {
    private fun views(v: View): List<View> =
        listOf(v) + (if (v is ViewGroup) (0 until v.childCount).flatMap { views(v.getChildAt(it)) } else emptyList())

    private fun layout(panel: ImeTypingPanel) {
        panel.measure(
            View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(640, View.MeasureSpec.AT_MOST),
        )
        panel.layout(0, 0, panel.measuredWidth, panel.measuredHeight)
    }

    @Test fun failedDirectBatchKeepsOnlyUnconfirmedTextForReview() {
        val peer = ImeComputerConnection.Target("desktop")
        for (failure in listOf(ImeComputerConnection.Result.UNKNOWN, ImeComputerConnection.Result.CONNECTION_FAILED,
            ImeComputerConnection.Result.TEXT_NOT_ALLOWED, ImeComputerConnection.Result.TARGET_UNAVAILABLE)) {
            val session = ImeComputerStrip.Session(peer)
            val values = listOf("OK", "甲", "\n", "\b", "乙")
            session.pending = values.size
            session.pendingBytes = values.joinToString("").toByteArray().size
            values.forEachIndexed { index, value ->
                val result = when (index) {
                    0 -> ImeComputerConnection.Result.OK
                    1 -> failure
                    else -> ImeComputerConnection.Result.CONNECTION_FAILED
                }
                assertTrue(session.settle(peer, session.batch, value, true, result))
            }
            assertTrue(session.stopped && session.manual)
            assertFalse(session.appendDraft("more"))
            assertEquals("甲乙", session.draft)
            assertEquals(0, session.pending)
            assertEquals(0, session.pendingBytes)
        }
    }

    @Test fun staleReceiptsCannotChangeReplacementDraftOrCounters() {
        val peer = ImeComputerConnection.Target("desktop")
        val session = ImeComputerStrip.Session(peer).apply {
            manual = true
            draft = "new"
            pending = 1
            pendingBytes = 3
        }
        val old = ImeComputerConnection.Target(peer.address)
        assertFalse(session.settle(old, session.batch, "old", true, ImeComputerConnection.Result.UNKNOWN))
        assertFalse(session.settle(peer, ImeComputerConnection.InputBatch(), "old", false, ImeComputerConnection.Result.OK))
        assertFalse(session.stopped)
        assertEquals("new", session.draft)
        assertEquals(1, session.pending)
        assertEquals(3, session.pendingBytes)
        assertTrue(session.settle(peer, session.batch, "new", false, ImeComputerConnection.Result.UNKNOWN))
        assertEquals("new", session.draft)
        assertTrue(session.stopped)
    }

    @Test fun manualDraftRejectsUnsendableEditsWithoutChangingPriorText() {
        val session = ImeComputerStrip.Session(null).apply { manual = true }
        assertTrue(session.appendDraft("  "))
        assertFalse(ImeComputerConnection.validText(session.draft))
        assertTrue(session.appendDraft("好"))
        for (value in listOf("\n第二行", "\t", "\u2028", "\u2029", "\uD800", "好".repeat(1364))) {
            assertFalse(session.appendDraft(value))
            assertEquals("  好", session.draft)
        }
        assertTrue(session.appendDraft("a".repeat(4091)))
        assertTrue(ImeComputerConnection.validText(session.draft))
        assertFalse(session.appendDraft("x"))
        assertEquals(4096, session.draft.toByteArray().size)
    }

    @Test fun manualDraftBackspaceKeepsWholeGlyphsAndShowsEditingEnd() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val session = ImeComputerStrip.Session(null).apply { manual = true }
            val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true }, {}, {}, session)
            val line = strip.findViewWithTag<android.widget.TextView>("ime-computer-status")
            val prefix = "订单42：".repeat(12)
            for (glyph in listOf("👩🏽‍💻", "🇨🇳", "e\u0301", "1️⃣", "好")) {
                session.draft = prefix + glyph
                session.pending = 1
                strip.deleteDraft()
                assertEquals(prefix + glyph, session.draft)
                session.pending = 0
                strip.deleteDraft()
                assertEquals(prefix, session.draft)
                assertEquals(android.text.TextUtils.TruncateAt.START, line.ellipsize)
            }
            session.manual = false
            strip.deleteDraft()
            assertEquals(prefix, session.draft)
        }
    }

    @Test fun computerOpensAsRaisedStripAboveVisibleKeys() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var extension = 0
            val panel = ImeTypingPanel(
                activity.get(), ImePalette.resolve(false), View(activity.get()),
                {}, {}, { false }, {},
                onExtensionHeightChanged = { extension = it },
            )
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            activity.get().setContentView(panel)
            layout(panel)
            assertEquals(0, extension)
            assertFalse(panel.computerPanelShowing)

            panel.openTool("computer")
            layout(panel)

            // Raised-strip contract: extension height reported to the host…
            assertTrue("extension height must be raised", extension > 0)
            assertEquals(
                panel.computerExtensionHeightPx,
                panel.toolExtensionHeightPx,
            )
            assertTrue(panel.computerPanelShowing)
            val title = views(panel).firstOrNull { it.tag == "ime-computer-title" }
            assertNotNull("computer strip title must exist", title)
            val status = views(panel).firstOrNull { it.tag == "ime-computer-status" }
            assertNotNull("computer strip status must exist", status)
            assertTrue((status as android.widget.TextView).text.toString().contains("配对"))
            assertNull(panel.computerStrip)
            panel.explainComputerInputUnavailable()
            val hint = org.robolectric.shadows.ShadowToast.getLatestToast()
            assertEquals("请先连接并选择电脑，再输入", org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
            panel.explainComputerInputUnavailable()
            assertSame(hint, org.robolectric.shadows.ShadowToast.getLatestToast())
            assertNull(panel.computerStrip)
            val link = panel.findViewWithTag<android.widget.TextView>("ime-computer-connect")
            assertEquals("连接电脑", link.text.toString())
            assertTrue(link.performClick())
            val launch = org.robolectric.Shadows.shadowOf(activity.get()).nextStartedActivity
            assertEquals(NativeKeyboardSettingsActivity::class.java.name, launch.component?.className)
            assertEquals("Computer", launch.getStringExtra("com.openless.app.keyboard.START"))
            assertFalse(panel.computerPanelShowing)
            panel.openTool("computer")
            layout(panel)

            // …and the key grid stays visible and tappable below the strip
            // (the old showLocal() replacement hid the keys entirely).
            val space = panel.findViewWithTag<View>("ime-key-space")
            assertNotNull(space)
            assertEquals(View.VISIBLE, space!!.visibility)
            // Panel-local geometry (getGlobalVisibleRect is empty under
            // Robolectric without a real window): the strip's bottom edge
            // must be at or above the space key's top edge.
            val reopenedTitle = requireNotNull(panel.findViewWithTag<View>("ime-computer-title"))
            val titleRect = android.graphics.Rect(0, 0, reopenedTitle.width, reopenedTitle.height)
            val keyRect2 = android.graphics.Rect(0, 0, space.width, space.height)
            panel.offsetDescendantRectToMyCoords(reopenedTitle, titleRect)
            panel.offsetDescendantRectToMyCoords(space, keyRect2)
            assertTrue(titleRect.height() > 0)
            assertTrue(keyRect2.height() > 0)
            assertTrue(
                "computer strip must sit above the keys: stripBottom=${titleRect.bottom} keyTop=${keyRect2.top}",
                titleRect.bottom <= keyRect2.top,
            )

            // Toggle: tapping the tool again closes the strip.
            panel.openTool("computer")
            layout(panel)
            assertFalse(panel.computerPanelShowing)

            // Close button also dismisses without touching the keys surface.
            panel.openTool("computer")
            layout(panel)
            assertTrue(panel.computerPanelShowing)
            assertTrue(extension > 0)
            val close = views(panel).firstOrNull { it.tag == "ime-computer-close" }
            assertNotNull(close)
            close!!.performClick()
            layout(panel)
            assertFalse(panel.computerPanelShowing)
            assertEquals(0, extension)
            assertEquals(View.VISIBLE, panel.findViewWithTag<View>("ime-key-space")!!.visibility)
        } finally {
            activity.pause().stop().destroy()
        }
    }

    @Test fun computerStripSurvivesPresentationRestore() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var extension = 0
            val panel = ImeTypingPanel(
                activity.get(), ImePalette.resolve(false), View(activity.get()),
                {}, {}, { false }, {},
                onExtensionHeightChanged = { extension = it },
            )
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            activity.get().setContentView(panel)
            layout(panel)
            panel.openTool("computer")
            layout(panel)
            val saved = panel.presentation()
            assertTrue(saved.computer)

            panel.closeTransientUi()
            layout(panel)
            assertFalse(panel.computerPanelShowing)
            assertEquals(0, extension)

            panel.restorePresentation(saved)
            layout(panel)
            assertTrue(panel.computerPanelShowing)
            assertTrue(extension > 0)
        } finally {
            activity.pause().stop().destroy()
        }
    }
}
