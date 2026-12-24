package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * R80 regression: expanding/closing the resident 输入到电脑 strip must not
 * discard an in-progress polish/translation tool draft. Drafts are synthetic;
 * no real remote connection is made (the computer strip opens unpaired,
 * which still exercises the panel toggle callbacks).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeComputerDraftPreservationTest {
    private fun layout(panel: ImeTypingPanel) {
        panel.measure(
            View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(640, View.MeasureSpec.AT_MOST),
        )
        panel.layout(0, 0, panel.measuredWidth, panel.measuredHeight)
    }

    /** Minimal real port: a snapshot-valid document so editToolSource runs. */
    private class FakePort : ImeLivePort {
        private var version = 1L
        private fun snapshot(): ImeLiveSnapshot = ImeLiveSnapshot(JSONObject()
            .put("editor", "10")
            .put("document_revision", version.toString())
            .put("selection", JSONObject().put("start", 0).put("end", 0))
            .put("field", "normal").put("verified", true)
            .put("composing_region", false).put("document", ""), "", "")
        override fun capture() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot())
        override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt> {
            val snap = snapshot()
            return CompletableFuture.completedFuture(
                if (claim(snap)) ImeLiveReceipt("applied", snap, "") else ImeLiveReceipt("not_applied", snap, ""))
        }
        override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
    }

    private fun fakeModel(
        studio: (ImeStudioState) -> Unit,
        exited: () -> Unit = {},
        preserve: (String, String) -> Unit = { _, _ -> },
    ): ImeLiveSession = ImeLiveSession(
        { op, handle, payload ->
            when (op) {
                "capabilities" -> "{\"ok\":true,\"protocol\":1}"
                else -> "{\"ok\":true,\"response\":\"{\\\"events\\\":[]}\"}"
            }
        },
        FakePort(),
        object : ImeLiveDecoder {
            override fun decode(raw: String) = CompletableFuture.completedFuture(emptyList<String>())
        },
        { _, _, _ -> }, exited,
        proConfig = "{\"ai_panel\":true,\"translation\":true,\"tool_editor\":true}",
        studio = studio, preserveDraft = preserve, requireNativeFullPinyin = false,
    )

    private fun awaitStudio(queue: LinkedBlockingQueue<ImeStudioState>, predicate: (ImeStudioState) -> Boolean): ImeStudioState {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        var last: ImeStudioState? = null
        while (System.nanoTime() < deadline) {
            val state = queue.poll(100, TimeUnit.MILLISECONDS) ?: continue
            last = state
            if (predicate(state)) return state
        }
        fail("timed out waiting for studio state; last=$last")
        error("unreachable")
    }

    @Test fun openingAndClosingComputerStripKeepsTranslationAndPolishDrafts() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val header = ImeKeyboardHeader(activity, ImePalette.resolve(false), View(activity), null, {}, {}, {}, {})
            val studioStates = LinkedBlockingQueue<ImeStudioState>()
            val preserved = LinkedBlockingQueue<String>()
            var exits = 0
            val exited = LinkedBlockingQueue<String>()
            // Production requestTypingFeature starts a fresh session per open
            // (a retired model is never reused); mirror that here so the
            // second loop iteration gets a live model after explicit close.
            var model = fakeModel(
                studio = { studioStates.offer(it) },
                exited = { exits++; exited.offer("exit") },
                preserve = { text, _ -> preserved.offer(text) },
            )
            var retired = false
            fun freshModel(): ImeLiveSession {
                // Real-interface signal: leaveTool(true) (via onExitFeature
                // below) retires the session, after which production starts
                // a fresh one. No production test getter is used.
                if (retired) {
                    retired = false
                    model = fakeModel(
                        studio = { studioStates.offer(it) },
                        exited = { exits++; exited.offer("exit") },
                        preserve = { text, _ -> preserved.offer(text) },
                    )
                }
                return model
            }
            // Same wiring as production: a tool exit goes through
            // exitTypingFeature -> leaveTool(true).
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), header, {}, {}, { false }, {},
                onRequestFeature = { freshModel() },
                onExitFeature = { exits++; retired = true; model.leaveTool(true) })
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            try {
                for ((tool, draft) in listOf("translation" to "你好世界 synthetic draft", "polish" to "请润色这句话 synthetic")) {
                    studioStates.clear()
                    panel.openTool(tool)
                    layout(panel)
                    val editor = panel.findViewWithTag<ImeToolEditor>("ime-$tool-extension")
                    assertNotNull("$tool editor must open", editor)
                    editor!!.source.setText(draft)
                    layout(panel)
                    awaitStudio(studioStates) { it.raw == draft }
                    assertEquals(draft, editor.source.text.toString())

                    // Expand the resident computer bar while the tool draft exists.
                    panel.openTool("computer")
                    layout(panel)
                    assertTrue("computer strip must show", panel.computerPanelShowing)

                    // Close it again (second tap toggling the strip).
                    panel.openTool("computer")
                    layout(panel)
                    assertFalse("computer strip must close on second tap", panel.computerPanelShowing)

                    // Reopen the tool: its draft must be restored from the
                    // session studio state, not lost.
                    panel.openTool(tool)
                    layout(panel)
                    val restored = panel.findViewWithTag<ImeToolEditor>("ime-$tool-extension")
                    assertNotNull("reopened $tool editor", restored)
                    val state = awaitStudio(studioStates) { it.raw == draft }
                    restored!!.render(state, false)
                    assertEquals("draft must survive computer expand/close", draft, restored.source.text.toString())

                    // Explicit close (× on the tool editor) is the legal exit:
                    // it retires the tool and is distinguished from the above.
                    val beforeExits = exits
                    val closeBtn = restored.findViewWithTag<View>("ime-tool-close")
                    assertNotNull(closeBtn)
                    closeBtn!!.performClick()
                    layout(panel)
                    assertTrue("explicit × must exit the feature", exits > beforeExits)
                    assertNull("explicit × closes the tool editor",
                        panel.findViewWithTag<ImeToolEditor>("ime-$tool-extension"))
                    // Next iteration reopens via onRequestFeature, which
                    // supplies a fresh model once this one is retired.
                }
            } finally {
                model.close()
                // Drain any preserved-export/exit callbacks so Robolectric
                // does not complain about queued runnables.
                while (exited.poll() != null) Unit
            }
        }
    }

    // ---- Guard negative cases (all synthetic data, real panel/model APIs) ----

    private fun openAndType(panel: ImeTypingPanel, states: LinkedBlockingQueue<ImeStudioState>, tool: String, draft: String) {
        panel.openTool(tool); layout(panel)
        val editor = panel.findViewWithTag<ImeToolEditor>("ime-$tool-extension")
        assertNotNull("$tool editor must open", editor)
        editor!!.source.setText(draft); layout(panel)
        awaitStudio(states) { it.raw == draft }
    }

    private fun assertEditorEmptyAfterReopen(panel: ImeTypingPanel, tool: String, draft: String) {
        layout(panel)
        val editor = panel.findViewWithTag<ImeToolEditor>("ime-$tool-extension")
        assertNotNull("reopened $tool editor", editor)
        assertNotEquals("preserved draft must not replay", draft, editor!!.source.text.toString())
        assertTrue("reopened $tool draft must be empty, was '${editor.source.text}'",
            editor.source.text.isEmpty())
    }

    @Test fun explicitCloseDoesNotReplayDraftIntoSameModel() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val draft = "synthetic explicit-close draft"
            val holder = arrayOfNulls<ImeLiveSession>(1); val states = LinkedBlockingQueue<ImeStudioState>()
            val model = fakeModel({ states.offer(it) }, {})
            holder[0] = model
            val header = ImeKeyboardHeader(activity, ImePalette.resolve(false), View(activity), null, {}, {}, {}, {})
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), header, {}, {}, { false }, {},
                onRequestFeature = { model }, onExitFeature = { model.leaveTool(true) })
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            try {
                openAndType(panel, states, "polish", draft)
                panel.findViewWithTag<View>("ime-tool-close")!!.performClick(); layout(panel)
                // Same (retired) model reopened: guard must not replay. Production
                // starts a fresh session here; the panel guard is what is tested.
                panel.openTool("polish")
                assertEditorEmptyAfterReopen(panel, "polish", draft)
            } finally { model.close() }
        }
    }

    @Test fun rebuiltModelDoesNotReceivePreservedDraft() {
        // Cross-session: draft preserved for model A across 컴퓨터 switch,
        // then a rebuilt model B is supplied — B must stay empty.
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val draft = "synthetic rebuilt-model draft"
            val statesA = LinkedBlockingQueue<ImeStudioState>()
            val statesB = LinkedBlockingQueue<ImeStudioState>()
            val modelA = fakeModel({ statesA.offer(it) }, {})
            val modelB = fakeModel({ statesB.offer(it) }, {})
            var current = modelA
            val header = ImeKeyboardHeader(activity, ImePalette.resolve(false), View(activity), null, {}, {}, {}, {})
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), header, {}, {}, { false }, {},
                onRequestFeature = { current }, onExitFeature = { current.leaveTool(true) })
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            try {
                openAndType(panel, statesA, "translation", draft)
                panel.openTool("computer"); layout(panel) // preserve for A
                panel.openTool("computer"); layout(panel)
                current = modelB // rebuilt / different session
                panel.openTool("translation")
                assertEditorEmptyAfterReopen(panel, "translation", draft)
                // B must never publish A's draft either.
                val stray = statesB.poll(300, TimeUnit.MILLISECONDS)
                assertTrue("different model must not publish preserved draft", stray == null || stray.raw != draft)
            } finally { modelA.close(); modelB.close() }
        }
    }

    @Test fun differentToolDoesNotReceivePreservedDraft() {
        // Translation -> polish: production requestTypingFeature hands off the
        // old session and starts a fresh one for a different tool. The
        // preserved translation snapshot (bound to translation+old model)
        // must not replay into the polish editor on the fresh model.
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val draft = "synthetic translation-only draft"
            val statesA = LinkedBlockingQueue<ImeStudioState>()
            val statesB = LinkedBlockingQueue<ImeStudioState>()
            val modelA = fakeModel({ statesA.offer(it) }, {})
            val modelB = fakeModel({ statesB.offer(it) }, {})
            var current = modelA
            val header = ImeKeyboardHeader(activity, ImePalette.resolve(false), View(activity), null, {}, {}, {}, {})
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), header, {}, {}, { false }, {},
                onRequestFeature = { current }, onExitFeature = { current.leaveTool(true) })
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            try {
                openAndType(panel, statesA, "translation", draft)
                panel.openTool("computer"); layout(panel) // preserve (translation, A)
                panel.openTool("computer"); layout(panel)
                current = modelB // different tool gets a fresh session in production
                panel.openTool("polish")
                assertEditorEmptyAfterReopen(panel, "polish", draft)
            } finally { modelA.close(); modelB.close() }
        }
    }

    @Test fun clearExperimentDoesNotReplayPreservedDraft() {
        // Editor switch (clearExperiment, the stopLiveIme/sensitive path into
        // the panel) must clear any preserved draft.
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val draft = "synthetic editor-switch draft"
            val statesA = LinkedBlockingQueue<ImeStudioState>()
            val statesB = LinkedBlockingQueue<ImeStudioState>()
            val modelA = fakeModel({ statesA.offer(it) }, {})
            val modelB = fakeModel({ statesB.offer(it) }, {})
            var current = modelA
            val header = ImeKeyboardHeader(activity, ImePalette.resolve(false), View(activity), null, {}, {}, {}, {})
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), header, {}, {}, { false }, {},
                onRequestFeature = { current }, onExitFeature = { current.leaveTool(true) })
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            try {
                openAndType(panel, statesA, "polish", draft)
                panel.openTool("computer"); layout(panel) // preserve for A
                panel.openTool("computer"); layout(panel)
                panel.clearExperiment() // editor switch / sensitive retirement
                current = modelB
                panel.openTool("polish")
                assertEditorEmptyAfterReopen(panel, "polish", draft)
            } finally { modelA.close(); modelB.close() }
        }
    }

    @Test fun explicitToolCloseStillRetiresTool() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val header = ImeKeyboardHeader(activity, ImePalette.resolve(false), View(activity), null, {}, {}, {}, {})
            var exits = 0
            val model = fakeModel({}, {})
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), header, {}, {}, { false }, {},
                onRequestFeature = { model },
                onExitFeature = { exits++; model.leaveTool(true) })
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            try {
                panel.openTool("polish")
                layout(panel)
                val editor = panel.findViewWithTag<ImeToolEditor>("ime-polish-extension")
                assertNotNull(editor)
                editor!!.source.setText("explicit cancel draft")
                layout(panel)
                val before = exits
                editor.findViewWithTag<View>("ime-tool-close")!!.performClick()
                layout(panel)
                assertTrue("explicit × must exit the feature", exits > before)
                assertNull(panel.findViewWithTag<ImeToolEditor>("ime-polish-extension"))
            } finally {
                model.close()
            }
        }
    }
}
