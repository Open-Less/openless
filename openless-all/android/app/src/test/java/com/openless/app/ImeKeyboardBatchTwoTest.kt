package com.openless.app

import android.app.Activity
import android.app.Application
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CompletableFuture

/** Batch 2: the six-tile keyboard picker, feature-time toolbar and keyboard restore. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeKeyboardBatchTwoTest {
    private fun layout(v: View, w: Int = 420, h: Int = 600) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
    /** Visibility of [v] and every ancestor, without needing a real window. */
    private fun visible(v: View): Boolean {
        var current: View? = v
        while (current != null) {
            if (current.visibility != View.VISIBLE) return false
            current = current.parent as? View
        }
        return true
    }

    // ---- Task 1: six picker options are a perfectly regular 3 x 2 grid. ----
    @Test fun pickerSixCardsShareOneRowPitchColumnPitchAndBaselineAcrossAllSizes() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            for (dark in listOf(false, true)) for ((width, height) in listOf(
                320 to 420, 360 to 520, 480 to 640, 1080 to 900, 1080 to 300,
            )) {
                val picker = ImeKeyboardPicker(activity, ImePalette.resolve(dark), "double") {}
                activity.setContentView(picker)
                layout(picker, width, height)
                val grid = picker.getChildAt(0) as ViewGroup
                val cards = (0 until grid.childCount).map { grid.getChildAt(it) as android.widget.TextView }
                assertEquals(6, cards.size)
                // One single line of text per card: a long label may not wrap to a lower line.
                assertTrue(cards.all { it.lineCount <= 1 })
                // Identical square cells.
                assertEquals(1, cards.map { it.width }.distinct().size)
                assertEquals(1, cards.map { it.height }.distinct().size)
                assertEquals(cards.first().width, cards.first().height)
                // Each row shares one top/bottom; each column shares one left/width.
                for (row in 0..1) {
                    val cells = cards.subList(row * 3, row * 3 + 3)
                    assertEquals(1, cells.map { it.top }.distinct().size)
                    assertEquals(1, cells.map { it.bottom }.distinct().size)
                }
                for (column in 0..2) {
                    assertEquals(cards[column].left, cards[column + 3].left)
                    assertEquals(cards[column].width, cards[column + 3].width)
                }
                // Equal horizontal and vertical gaps.
                val hGap = cards[1].left - cards[0].right
                assertEquals(hGap, cards[2].left - cards[1].right)
                assertEquals(hGap, cards[4].left - cards[3].right)
                assertEquals(hGap, cards[5].left - cards[4].right)
                val vGap = cards[3].top - cards[0].bottom
                assertEquals(vGap, cards[4].top - cards[1].bottom)
                assertEquals(vGap, cards[5].top - cards[2].bottom)
                // The whole block is centred in the viewport on both axes.
                assertEquals(width.toFloat(), (cards[0].left + cards[2].right).toFloat(), 1f)
                assertEquals(height.toFloat(), (cards[0].top + cards[5].bottom).toFloat(), 1f)
                cards.forEach { card -> assertEquals(android.view.Gravity.CENTER, card.gravity) }
            }
        }
    }

    // ---- Task 2a: toolbar stays visible and clickable while polish/translation is open. ----
    @Test fun toolbarStaysVisibleClickableAndBelowTheExtensionWhilePolishOrTranslationIsOpen() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val prefs = activity.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putString("ime_toolbar_order", "polish,translation,settings").commit()
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(activity, palette, View(activity), null, {}, {}, {}, {})
            val model = fakeModel()
            val routed = mutableListOf<String>()
            val panel = ImeTypingPanel(activity, palette, header, {}, {}, { false }, {},
                onRequestFeature = { model },
                onToolbarRoute = { routed += it })
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            activity.setContentView(panel)
            layout(panel)
            val slots = header.findViewWithTag<View>("ime-toolbar-fixed-slots")
            try {
                for (tool in listOf("polish", "translation")) {
                    panel.openTool(tool)
                    layout(panel)
                    val editor = panel.findViewWithTag<View>("ime-${tool}-extension")
                    assertNotNull(editor)
                    assertTrue(editor!!.isShown)
                    assertEquals(View.VISIBLE, header.visibility)
                    assertTrue(header.isShown)
                    assertEquals("toolbar row must not collapse for the upper extension",
                        View.VISIBLE, slots.visibility)
                    // The extension is a separate upper strip; it never covers the toolbar.
                    val editorRect = android.graphics.Rect(); editor.getDrawingRect(editorRect)
                    val headerRect = android.graphics.Rect(); header.getDrawingRect(headerRect)
                    panel.offsetDescendantRectToMyCoords(editor, editorRect)
                    panel.offsetDescendantRectToMyCoords(header, headerRect)
                    assertTrue(editorRect.bottom <= headerRect.top)
                    for (id in ImeToolbarConfig.visible(prefs) + "hide") {
                        val button = header.findViewWithTag<View>("ime-toolbar-$id")
                        assertNotNull("missing toolbar button $id", button)
                        assertTrue("$id must stay visible during $tool", button!!.isShown)
                        assertTrue("$id must stay clickable during $tool", button.isClickable)
                        assertTrue("$id must stay enabled during $tool", button.isEnabled)
                    }
                    for (id in ImeToolbarConfig.visible(prefs)) {
                        routed.clear()
                        header.findViewWithTag<View>("ime-toolbar-$id")!!.performClick()
                        assertTrue("$id must route while $tool is open", routed.contains(id))
                        layout(panel)
                    }
                    panel.closeTransientUi()
                    layout(panel)
                    assertEquals(View.VISIBLE, slots.visibility)
                    assertTrue(header.findViewWithTag<View>("ime-toolbar-polish")!!.isShown)
                }
            } finally {
                model.close(); activity.setContentView(View(activity))
            }
        }
    }

    @Test fun reTappingPolishOrTranslationFromTheToolbarReopensTheSameTool() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(activity, palette, View(activity), null, {}, {}, {}, {})
            val model = fakeModel()
            val panel = ImeTypingPanel(activity, palette, header, {}, {}, { false }, {},
                onRequestFeature = { model }, onExitFeature = { model.leaveTool(false) })
            activity.setContentView(panel)
            layout(panel)
            try {
                panel.openTool("polish")
                layout(panel)
                header.findViewWithTag<View>("ime-toolbar-polish")!!.performClick()
                layout(panel)
                assertNotNull(panel.findViewWithTag<View>("ime-polish-extension"))
                header.findViewWithTag<View>("ime-toolbar-translation")!!.performClick()
                layout(panel)
                assertNotNull(panel.findViewWithTag<View>("ime-translation-extension"))
                assertNull(panel.findViewWithTag<View>("ime-polish-extension"))
            } finally {
                model.close(); activity.setContentView(View(activity))
            }
        }
    }

    // ---- Task 2b: closing polish/translation restores the pre-feature keyboard. ----
    @Test fun closingPolishOrTranslationRestoresEachLocalKeyboardInsteadOfFallingBackTo26Keys() {
        for (mode in listOf("pinyin9", "double", "wubi", "handwriting")) {
            serviceFixture { service, panel, model ->
                val prefs = service.getSharedPreferences("openless_ime_ui", 0)
                ImeKeyboardModeConfig.activate(prefs, mode)
                val before = prefs.all.toMap()
                assertEquals(mode, service.keyboardModeBeforeTool("polish"))
                openToolFeature(service, panel, model, "polish")
                panel.closeTransientUi()
                // The tool actor is retired; the local keyboard owns the surface again.
                assertNull(readField(service, "liveIme"))
                assertEquals(mode, service.selectedKeyboardChoice())
                assertEquals(mode, readField(panel, "localMode"))
                assertNull(readField(service, "temporaryFeature"))
                assertEquals("closing a tool must not rewrite the saved keyboard", before, prefs.all)
                if (mode == "pinyin9") {
                    val punctuation = panel.findViewWithTag<View>("ime-t9-punctuation")
                    assertNotNull("九键 surface must return", punctuation)
                    assertTrue(visible(punctuation!!))
                }
                if (mode == "handwriting") {
                    val board = panel.findViewWithTag<View>("ime-handwriting-language")
                    assertNotNull("handwriting board must return", board)
                    assertTrue(visible(board!!))
                }
            }
        }
    }

    @Test fun closingTranslationFromAnOrdinaryTypingActorKeepsThatActor() {
        serviceFixture { service, panel, model ->
            val prefs = service.getSharedPreferences("openless_ime_ui", 0)
            ImeKeyboardModeConfig.activate(prefs, "pinyin26")
            assertNull("26 keys is the base keyboard, not a local mode", service.keyboardModeBeforeTool("translation"))
            openToolFeature(service, panel, model, "translation")
            panel.closeTransientUi()
            assertSame("a normal typing actor must not be retired by closing the tool", model, readField(service, "liveIme"))
        }
    }

    // ---- helpers ----
    private fun fakeModel() = ImeLiveSession(
        { _, _, _ -> "{\"ok\":true,\"response\":\"{\\\"events\\\":[]}\"}" },
        object : ImeLivePort {
            override fun capture() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(null)
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) =
                CompletableFuture.completedFuture(ImeLiveReceipt("not_applied", null, ""))
            override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
        },
        object : ImeLiveDecoder { override fun decode(raw: String) = CompletableFuture.completedFuture(emptyList<String>()) },
        { _, _, _ -> }, {}, proConfig = "{\"ai_panel\":true,\"translation\":true,\"tool_editor\":true}")

    private fun readField(target: Any, name: String): Any? =
        target.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(target)

    private fun writeField(target: Any, name: String, value: Any?) =
        target.javaClass.getDeclaredField(name).apply { isAccessible = true }.set(target, value)

    /** Service + panel bound to a plain text field, without a live native actor. */
    private fun serviceFixture(body: (OpenLessImeService, ImeTypingPanel, ImeLiveSession) -> Unit) {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val connection = object : android.view.inputmethod.BaseInputConnection(View(service), true) {
            val document = android.text.SpannableStringBuilder("前文")
            override fun getEditable() = document
            override fun getExtractedText(request: android.view.inputmethod.ExtractedTextRequest?, flags: Int) =
                android.view.inputmethod.ExtractedText().apply {
                    text = android.text.SpannedString(document)
                    startOffset = 0; partialStartOffset = -1; partialEndOffset = -1
                    selectionStart = document.length; selectionEnd = document.length
                }
        }
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply { isAccessible = true }.set(service, connection)
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply { isAccessible = true }
            .set(service, EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT })
        service.inputMode = OpenLessImeService.InputMode.ENGLISH
        val latin = OpenLessImeService::class.java.getDeclaredField("latinInputMode").apply { isAccessible = true }
        latin.set(service, latin.type.enumConstants.single { (it as Enum<*>).name == "PINYIN" })
        val model = fakeModel()
        val header = ImeKeyboardHeader(service, ImePalette.resolve(false), View(service), null, {}, {}, {}, {})
        val panel = ImeTypingPanel(service, ImePalette.resolve(false), header, {}, {}, { false }, {},
            onRequestFeature = { model }, onExitFeature = { service.exitTypingFeature() },
            selectedKeyboard = { service.selectedKeyboardChoice() })
        writeField(service, "typingPanel", panel)
        layout(panel)
        try { body(service, panel, model) } finally {
            (readField(service, "liveIme") as? ImeLiveSession)?.close()
            model.close()
        }
    }

    /** Reproduces requestTypingFeature's ownership without needing the native actor. */
    private fun openToolFeature(service: OpenLessImeService, panel: ImeTypingPanel, model: ImeLiveSession, tool: String) {
        writeField(service, "liveIme", model)
        writeField(service, "temporaryFeature", tool)
        writeField(service, "keyboardModeBeforeFeature", service.keyboardModeBeforeTool(tool))
        panel.openTool(tool)
        layout(panel)
        assertNotNull(panel.findViewWithTag<View>("ime-$tool-extension"))
    }
}
