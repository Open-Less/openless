package com.openless.app

import android.app.Activity
import android.os.Looper
import android.view.inputmethod.BaseInputConnection
import android.widget.Button
import android.widget.EditText
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.CompletableFuture

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class ImeG1ToolTest {
    private fun <T> CompletableFuture<T>.flush(): T {
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(isDone)
        return get()
    }
    private fun grant(text: String) = JSONObject().put("text", text)
        .put("replace", JSONObject().put("start", 0).put("end", 0))

    @Test fun bothPanelsEditAndSendWithoutExtractedTextOrSelectionContext() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            for (polish in listOf(true, false)) for ((start, end) in listOf(0 to 0, 2 to 2, 0 to 4, 3 to 1, -1 to -1)) {
                val host = EditText(activity).apply {
                    setText(if (start == 0 && end == 0) "" else "abcd")
                    if (start >= 0) setSelection(start, end) else android.text.Selection.removeSelection(text)
                }
                val connection = object : BaseInputConnection(host, true) {
                    override fun getEditable() = host.text
                }
                var writes = 0
                val port = ImeToolPort("1", { true }) { writes++; connection.commitText(it, 1) }
                val snapshot = checkNotNull(port.capture().flush())
                assertEquals("", snapshot.state.getString("document"))
                assertEquals(0, snapshot.state.getJSONObject("selection").getInt("end"))
                var draft = ""
                var requested = ""
                val panel = ImeToolEditor(activity, ImePalette.resolve(false), polish, { draft = it },
                    { requested = "polish:$draft" }, { requested = "translate:$draft" }, {}, {}, {})
                activity.setContentView(panel)
                panel.source.setText("我的草稿")
                panel.render(ImeStudioState(draft, "zh", "en", null, "", emptyList()), false)
                val send = panel.findViewWithTag<Button>("ime-tool-send")
                assertTrue(send.isEnabled); assertTrue(send.performClick())
                assertEquals(if (polish) "polish:我的草稿" else "translate:我的草稿", requested)
                assertEquals(0, writes)
                if (polish) {
                    assertEquals("applied", port.execute(grant("结果")) { true }.flush().outcome)
                } else {
                    assertTrue(port.previewTranslation("结果").flush()); assertEquals(0, writes)
                    assertTrue(port.finishTranslation().flush()); assertFalse(port.finishTranslation().flush())
                }
                assertEquals(1, writes); assertTrue(host.text.contains("结果"))
            }
        }
    }

    @Test fun restoringLanguageOnEmptyPanelDoesNotRecaptureOrTranslate() {
        var checks = 0
        val port = ImeToolPort("1", { checks++; true }) { error("unexpected host insertion") }
        val transport = ImeD4LiveTest.Transport(tool = true, panel = port, translation = true)
        try {
            transport.model.selectTranslationTarget("ja", initial = true)
            val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
            while ("ja" !in transport.targets && System.nanoTime() < deadline) {
                shadowOf(Looper.getMainLooper()).idle()
                java.util.concurrent.locks.LockSupport.parkNanos(1_000_000)
            }
            assertTrue("ja" in transport.targets)
            assertEquals(1, checks)
            assertTrue(transport.sources.isEmpty())
            assertTrue(transport.claims.isEmpty())
        } finally { transport.model.close() }
    }

    @Test fun unavailableToolRetriesSameFeatureOnlyOnExplicitTap() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val attempts = mutableListOf<String>()
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), android.view.View(activity),
                {}, {}, { false }, {}, onRequestFeature = { attempts.add(it); null })
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            panel.featureUnavailableReason = { "测试：请先确认拼音" }
            fun find(v: android.view.View, text: String): android.view.View? {
                if (v is android.widget.TextView && v.text.toString() == text && v.isShown) return v
                if (v is android.view.ViewGroup) for (i in 0 until v.childCount) find(v.getChildAt(i), text)?.let { return it }
                return null
            }
            for ((id, title) in listOf("translation" to "翻译", "polish" to "润色")) {
                attempts.clear()
                panel.openTool(id)
                assertTrue(find(panel, "测试：请先确认拼音") != null)
                assertEquals(listOf(id), attempts)
                checkNotNull(find(panel, "重新打开$title")).performClick()
                assertEquals(listOf(id, id), attempts)
                checkNotNull(find(panel, "返回键盘")).performClick()
                assertTrue(find(panel, "重新打开$title") == null)
            }
        }
    }

    @Test fun retryAfterTemporaryFailureMountsExactlyOneToolAndExitRetiresIt() {
        for ((id, title) in listOf("translation" to "翻译", "polish" to "润色")) {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val activity = owner.get()
                val port = ImeToolPort("1", { true }) { error("retry must not insert into host") }
                val transport = ImeD4LiveTest.Transport(tool = true, panel = port, translation = id == "translation")
                try {
                    var requests = 0
                    var exits = 0
                    val panel = ImeTypingPanel(activity, ImePalette.resolve(false), android.view.View(activity),
                        {}, {}, { false }, {}, onRequestFeature = { feature ->
                            assertEquals(id, feature)
                            if (++requests == 1) null else transport.model
                        }, onExitFeature = { exits++ })
                    activity.setContentView(panel)
                    panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
                    fun visible(v: android.view.View): List<android.view.View> {
                        if (!v.isShown) return emptyList()
                        if (v !is android.view.ViewGroup) return listOf(v)
                        return listOf(v) + (0 until v.childCount).flatMap { visible(v.getChildAt(it)) }
                    }
                    panel.openTool(id)
                    val retry = visible(panel).filterIsInstance<android.widget.TextView>().single { it.text.toString() == "重新打开$title" }
                    val back = visible(panel).filterIsInstance<android.widget.TextView>().single { it.text.toString() == "返回键盘" }
                    retry.performClick()
                    // A queued click from the retired recovery screen must not
                    // reopen or dismiss the new private editor.
                    retry.performClick()
                    back.performClick()
                    assertEquals(2, requests)
                    assertEquals(0, exits)
                    assertFalse(retry.isShown)
                    assertTrue(visible(panel).filterIsInstance<ImeToolEditor>().single().isAttachedToWindow)
                    panel.closeTransientUi()
                    assertEquals(1, exits)
                    assertTrue(visible(panel).none { it is ImeToolEditor })
                    assertTrue(transport.claims.isEmpty())
                } finally { transport.model.close() }
            }
        }
    }

    @Test fun translationShowsSpellingUntilCandidateIsAdopted() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val port = ImeToolPort("1", { true }) { error("unexpected host insertion") }
            val transport = ImeD4LiveTest.Transport(tool = true, panel = port, translation = true)
            try {
                val panel = ImeTypingPanel(activity, ImePalette.resolve(false), android.view.View(activity),
                    {}, {}, { false }, {}, onRequestFeature = { transport.model })
                activity.setContentView(panel)
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
                panel.openTool("translation")
                val pill = panel.preeditHeadroom.findViewWithTag<android.view.View>("ime-preedit-pill")
                panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好", {})), "nihao", displayFrame = true)
                assertTrue(pill.isShown)
                panel.submitCandidates(emptyList(), "你好", displayFrame = true)
                assertFalse(pill.isShown)
                panel.submitCandidates(emptyList(), "n", displayFrame = true)
                assertTrue(pill.isShown)
                panel.submitCandidates(emptyList(), null, displayFrame = true)
                assertFalse(pill.isShown)
            } finally { transport.model.close() }
        }
    }

    @Test fun sessionSendsOnlyPanelSourceAndAcknowledgesEachProviderResultOnce() {
        for (translate in listOf(false, true)) {
            val writes = mutableListOf<String>()
            val port = ImeToolPort("1", { true }) { writes.add(it) }
            val transport = ImeD4LiveTest.Transport(tool = true, panel = port, translation = translate)
            try {
                transport.model.editToolSource("独立草稿")
                if (translate) transport.model.sendToolTranslation() else transport.model.sendToolPolish()
                val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
                while ("已发送" !in transport.statuses && System.nanoTime() < deadline) {
                    shadowOf(Looper.getMainLooper()).idle()
                    java.util.concurrent.locks.LockSupport.parkNanos(1_000_000)
                }
                assertTrue(transport.statuses.toString(), "已发送" in transport.statuses)
                assertFalse(transport.model.blocked)
                assertEquals(setOf("独立草稿"), transport.sources.toSet())
                assertEquals(1, transport.claims.size)
                assertEquals(listOf(if (translate) "Translated" else "润色结果。"), writes)
            } finally { transport.model.close() }
        }
    }

    @Test fun revokedOwnerRejectedClaimAndCancelledPreviewNeverWrite() {
        var active = true
        val port = ImeToolPort("1", { active }) { error("unexpected insertion") }
        assertEquals("not_applied", port.execute(grant("结果")) { false }.flush().outcome)
        assertTrue(port.previewTranslation("译文").flush()); port.clearTranslation().flush()
        assertFalse(port.finishTranslation().flush())
        assertTrue(port.previewTranslation("译文").flush())
        active = false
        assertNull(port.capture().flush()); assertFalse(port.finishTranslation().flush())
        assertEquals("not_applied", port.execute(grant("结果")) { true }.flush().outcome)
    }
}
