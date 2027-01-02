package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.MotionEvent
import android.view.View
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowToast

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = Application::class)
class ImeC4PhrasesTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private val text = "你好，收到后请回复。\n".repeat(20)
    private val pasted = mutableListOf<String>()
    private val edits = mutableListOf<String?>()
    private val polished = mutableListOf<Pair<String, Boolean>>()
    private lateinit var panel: ImeClipboardPanel

    private fun withPanel(block: () -> Unit) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            panel = ImeClipboardPanel(c, ImePalette.resolve(false), View(c), false,
                { pasted.add(it) }, { value, choose, valid ->
                    assertTrue(valid()); polished.add(value to choose)
                }, editPhrase = { edits.add(it) })
            c.setContentView(panel)
            panel.render(1, listOf(text, "second"))
            layout()
            block()
        }
    }

    private fun layout() {
        fun exact(n: Int) = View.MeasureSpec.makeMeasureSpec(n, View.MeasureSpec.EXACTLY)
        panel.measure(exact(420), exact(320)); panel.layout(0, 0, 420, 320)
    }
    private fun view(tag: String) = requireNotNull(panel.findViewWithTag<View>("ime-$tag")) { tag }
    private fun click(tag: String) {
        assertTrue(tag, view(tag).isShown)
        assertTrue(view(tag).performClick()); layout()
    }
    private fun swipe(kind: String, action: String, index: Int = 0) {
        val row = view("$kind-item-$index").parent as View
        val tag = "$kind-$action-$index"
        assertFalse(view(tag).isShown)
        fun send(code: Int, x: Float) {
            val event = MotionEvent.obtain(0, 10, code, row.width * x, row.height / 2f, 0)
            row.dispatchTouchEvent(event); event.recycle()
        }
        send(MotionEvent.ACTION_DOWN, .95f); send(MotionEvent.ACTION_MOVE, .4f); send(MotionEvent.ACTION_UP, .05f)
        val button = view(tag)
        assertTrue(button.isShown && button.width > 0 && button.height == row.height)
        assertTrue((view("$kind-item-$index").translationX) < 0)
        click(tag)
    }

    @Test fun tabsEllipsisAndPastePreservePayload() = withPanel {
        val card = view("clip-item-0") as TextView
        assertEquals(3, card.maxLines)
        // The logical preview preserves line breaks; width fitting is grapheme-safe.
        assertNull(card.ellipsize)
        assertEquals(text.lines().take(3).joinToString("\n") + "…", card.text.toString())
        click("clip-item-0"); click("tab-phrases"); click("phrase-add")
        assertEquals(listOf<String?>(null), edits)
        click("tab-clips"); assertTrue(view("tab-clips").isSelected)
        assertEquals(listOf(text), pasted)
        val singleLine = text.replace("\n", "")
        panel.render(2, listOf(singleLine)); layout()
        assertEquals(singleLine.take(96) + "…", (view("clip-item-0") as TextView).text.toString())
        click("clip-item-0")
        assertEquals(listOf(text, singleLine), pasted)
    }

    @Test fun historyRetainsNewestTwoHundredAndSwipeDeletesPersistently() {
        repeat(201) { OpenLessClipboardHistory.recordCopy(context, "clip number $it") }
        val rows = OpenLessClipboardHistory.load(context)
        assertEquals(200, rows.size); assertEquals("clip number 1", rows.last().text)
        OpenLessClipboardHistory.recordCopy(context, text)
        withPanel {
            swipe("clip", "delete")
            assertFalse(OpenLessClipboardHistory.load(context).any { it.text == text })
            assertEquals("second", (view("clip-item-0") as TextView).text.toString())
            assertTrue(pasted.isEmpty())
        }
    }

    @Test fun swipePolishRequiresExplicitDefaultOrStyleChoice() = withPanel {
        for (choice in listOf("default", "choose")) {
            swipe("clip", "polish")
            click("clipboard-polish-$choice")
        }
        assertEquals(listOf(text to false, text to true), polished)
        assertTrue(pasted.isEmpty())
    }

    @Test fun swipeSavePinEditUnpinDeleteAndPaste() = withPanel {
        swipe("clip", "save")
        assertTrue(view("tab-phrases").isSelected)
        assertEquals("已保存为常用语", ShadowToast.getTextOfLatestToast())
        click("tab-clips"); swipe("clip", "save", 1)
        swipe("phrase", "pin", 1)
        val store = ImeQuickPhrases(context)
        assertEquals(ImeQuickPhrases.Entry(text, true), store.entries().first())
        click("phrase-item-0"); assertEquals(listOf(text), pasted)
        swipe("phrase", "edit"); assertEquals(listOf(text), edits)
        swipe("phrase", "pin"); assertFalse(store.entries().first().pinned)
        swipe("phrase", "delete"); assertEquals(listOf("second"), store.entries().map { it.text })
    }

    @Test fun pinOrdersMatchingCandidatesAndEditPreservesPinWithoutDuplicates() {
        val store = ImeQuickPhrases(context)
        assertFalse(store.save("  "))
        store.save("hello there"); store.save("hello again"); store.toggle("hello there")
        assertEquals(listOf("hello there", "hello again", "help"), store.rank("hel", listOf("hello again", "help")))
        assertTrue(store.save("hello friend", "hello there"))
        assertEquals(ImeQuickPhrases.Entry("hello friend", true), ImeQuickPhrases(context).entries().first())
        assertFalse(store.save("stale", "hello there"))
        assertEquals(listOf("hello friend", "hello again"), store.rank("hell", emptyList()))
    }

    @Test fun externalEditRequiresFreshTapAndExternalPinInvalidatesSwipe() = withPanel {
        val other = ImeQuickPhrases(context)
        other.save("old phrase")
        click("tab-phrases")
        assertTrue(other.save("new phrase", "old phrase"))
        click("phrase-item-0")
        assertTrue(pasted.isEmpty())
        click("phrase-item-0")
        assertEquals(listOf("new phrase"), pasted)
        other.toggle("new phrase")
        swipe("phrase", "delete")
        assertEquals(ImeQuickPhrases.Entry("new phrase", true), other.entries().first())
        other.delete("new phrase")
        click("phrase-item-0")
        assertEquals(listOf("new phrase"), pasted)
    }

    @Test fun newEditorAndBlockedPanelRevokePhraseAccess() = withPanel {
        swipe("clip", "save")
        val old = view("phrase-item-0")
        panel.render(2, emptyList())
        panel.setBlocked(true)
        old.performClick(); view("tab-phrases").performClick()
        assertTrue(pasted.isEmpty()); assertTrue(view("tab-clips").isSelected)
        assertNull(panel.findViewWithTag<View>("ime-phrase-item-0"))
    }

    @Test fun independentDecoderIndexFollowsSaveEditAndDeleteWithoutRestart() {
        val store = ImeQuickPhrases(context)
        val decoder = ImeLiveRimeDecoder(context, allowSavedPhrases = true)
        store.save("你好世界")
        assertEquals(listOf("你好世界", "泥"), decoder.rankSaved("niha", listOf("泥")))
        assertEquals(listOf("你好世界"), decoder.rankSaved("nhs", emptyList()))
        assertTrue(ImeLiveRimeDecoder(context).rankSaved("niha", emptyList()).isEmpty())
        assertTrue(store.save("email@example.com", "你好世界"))
        assertTrue(decoder.rankSaved("niha", emptyList()).isEmpty())
        assertEquals(listOf("email@example.com", "em"), decoder.rankSaved("em", listOf("em")))
        store.delete("email@example.com")
        assertTrue(decoder.rankSaved("em", emptyList()).isEmpty())
    }
}
