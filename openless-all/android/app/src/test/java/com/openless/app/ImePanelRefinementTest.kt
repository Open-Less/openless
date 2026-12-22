package com.openless.app

import android.app.Activity
import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.Rect
import android.inputmethodservice.InputMethodService
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import android.text.InputType
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.ScrollView
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE, qualifiers = "w1080dp-h1920dp-mdpi")
class ImePanelRefinementTest {
    private val palette = ImePalette.resolve(false)
    private fun layout(v: View, w: Int, h: Int) {
        fun exact(n: Int) = View.MeasureSpec.makeMeasureSpec(n, View.MeasureSpec.EXACTLY)
        v.measure(exact(w), exact(h)); v.layout(0, 0, w, h)
    }

    @Test fun editAndNormalSlotsShareBothEdgesIncludingOddWidthsAndEmptySlots() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            for (order in listOf("voice,translation,clipboard,polish", "polish,clipboard,voice,translation", "clipboard")) {
                prefs.edit().clear().putString("ime_toolbar_order", order)
                    .putString("ime_toolbar_hidden", (ImeToolbarConfig.labels.keys - order.split(',').toSet()).joinToString(",")).commit()
                val header = ImeKeyboardHeader(c, palette, View(c), null, {}, {}, {}, {})
                val editor = ImeToolbarEditor(c, palette, prefs, onChanged = {})
                for (width in listOf(321, 720, 1080, 1201)) {
                    fun edges(parent: ViewGroup, tag: String): List<Pair<Int, Int>> {
                        layout(parent, width, 400)
                        val slots = parent.findViewWithTag<ViewGroup>(tag)
                        assertEquals(4, slots.childCount)
                        return (0..3).map {
                            val tile = slots.getChildAt(it)
                            val r = Rect(); tile.getDrawingRect(r); parent.offsetDescendantRectToMyCoords(tile, r)
                            assertTrue(r.width() > 0)
                            r.left to r.right
                        }
                    }
                    assertEquals("$order at $width", edges(header, "ime-toolbar-fixed-slots"), edges(editor, "ime-toolbar-slots"))
                }
            }
        }
    }

    @Test fun spaceHoldPlacesFourRealTargetsAboveWaveAndPreservesExplicitCancel() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            var release: ImeVoiceSlide.Target? = null
            var starts = 0
            val panel = ImeTypingPanel(c, palette, View(c), {}, {}, { starts++; true }, {}, onVoiceRelease = { release = it })
            c.setContentView(android.widget.FrameLayout(c).apply {
                addView(panel, android.widget.FrameLayout.LayoutParams(400, 360))
            })
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            fun send(action: Int, x: Float, y: Float) {
                val now = SystemClock.uptimeMillis()
                val event = MotionEvent.obtain(now, now, action, x, y, 0)
                panel.dispatchTouchEvent(event); event.recycle()
            }
            shadowOf(Looper.getMainLooper()).idle()
            for (index in 0..3) {
                layout(panel, 400, 360)
                val key = panel.findViewWithTag<View>("ime-key-space")
                val k = Rect(); key.getDrawingRect(k); panel.offsetDescendantRectToMyCoords(key, k)
                send(MotionEvent.ACTION_DOWN, k.exactCenterX(), k.exactCenterY())
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(650))
                assertEquals("hold $index at $k, release=$release", index + 1, starts)
                panel.renderVoice("录音中", true, false, .75f); layout(panel, 400, 360)
                val sheet = panel.findViewWithTag<ViewGroup>("ime-voice-sheet")
                val row = sheet.findViewWithTag<ImeVoiceTargetRow>("ime-voice-slide-targets")
                assertEquals(4, row.childCount)
                val cancel = (0 until sheet.childCount).map { sheet.getChildAt(it) }
                    .filterIsInstance<TextView>().single { it.text == "取消" }
                assertTrue(cancel.isShown && cancel.isEnabled && cancel.isClickable)
                val wave = ImeVisibleGeometry.onScreen(sheet.findViewWithTag("ime-voice-waveform"))!!
                assertTrue(wave.height() > 24)
                val rect = row.visibleTargetRects()[index]
                assertTrue(rect.top >= ImeVisibleGeometry.onScreen(sheet)!!.top && rect.bottom <= wave.top)
                send(MotionEvent.ACTION_MOVE, rect.exactCenterX(), rect.exactCenterY())
                send(MotionEvent.ACTION_UP, rect.exactCenterX(), rect.exactCenterY())
                assertEquals(ImeVoiceSlide.Target.entries[index + 1], release)
                panel.renderVoice("", false, false)
            }
        }
    }

    @Test fun clipboardRowsAreVisibleScrollableAndReplaceEmptyStateWithoutLosingPayload() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            var pasted = ""
            val panel = ImeClipboardPanel(c, palette, View(c), false, { pasted = it }, { _, _, _ -> })
            c.setContentView(panel)
            val entries = (1..9).map { n -> "第 $n 条\n正文\n第三行" }
            panel.render(1, emptyList())
            layout(panel, 360, 290)
            panel.render(1, entries)
            layout(panel, 360, 290)
            val scroll = panel.findViewWithTag<ScrollView>("ime-clipboard-list")
            assertFalse(scroll.isVerticalScrollBarEnabled)
            assertTrue(scroll.isShown && scroll.height > 0)
            assertEquals(9, (scroll.getChildAt(0) as ViewGroup).childCount)
            for (i in entries.indices) {
                val row = panel.findViewWithTag<TextView>("ime-clip-item-$i")
                scroll.scrollTo(0, (row.parent as ImeSwipeCard).top)
                assertTrue(row.getGlobalVisibleRect(Rect()))
                assertEquals(2, row.maxLines)
                // Short multiline entries collapse whitespace in the preview only.
                assertEquals(entries[i].replace('\n', ' '), row.text.toString())
                assertTrue(row.layout.lineCount in 1..2)
                assertTrue(row.performClick())
                assertEquals(entries[i], pasted)
            }
            panel.render(2, emptyList())
            assertNull(panel.findViewWithTag<View>("ime-clip-item-0"))
        }
    }

    @Test fun rapidCopiesPersistInOrderWithoutTimestampThrottling() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val texts = (1..64).map { "rapid copy $it" } + "rapid copy 3"
        val done = java.util.concurrent.CountDownLatch(texts.size)
        texts.forEach { text -> OpenLessClipboardHistory.enqueueCopy(service, text) { done.countDown() } }
        assertTrue(done.await(10, java.util.concurrent.TimeUnit.SECONDS))
        val disk = org.json.JSONArray(service.filesDir.resolve("openless_clipboard_history.json").readText())
        assertEquals(texts.asReversed().distinct(), (0 until disk.length()).map { disk.getJSONObject(it).getString("text") })
    }

    @Test fun explicitHistoryImportAcceptsPlainTextButNotSecretsOrPrivateEditors() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val ime = InputMethodService::class.java
        for (name in listOf("mIsInputViewShown", "mDecorViewVisible")) ime.getDeclaredField(name).apply { isAccessible = true }.setBoolean(service, true)
        ime.getDeclaredField("mStartedInputConnection").apply { isAccessible = true }.set(service, BaseInputConnection(View(service), true))
        val editor = EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT }
        ime.getDeclaredField("mInputEditorInfo").apply { isAccessible = true }.set(service, editor)
        val type = OpenLessImeService::class.java
        type.getDeclaredField("inputMode").apply { isAccessible = true }.set(service, OpenLessImeService.InputMode.CLIPBOARD)
        val read = type.getDeclaredMethod("importPanelClip").apply { isAccessible = true }
        val manager = service.getSystemService(ClipboardManager::class.java)!!
        fun import(text: String, sensitive: Boolean = false): Boolean {
            manager.setPrimaryClip(ClipData.newPlainText("copy", text).apply {
                if (sensitive) description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
            })
            return read.invoke(service) as Boolean
        }
        assertTrue(import("plain text")); assertFalse(import("plain text"))
        assertFalse(import("private", true)); assertFalse(import("123456"))
        editor.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        assertFalse(import("password"))
        assertEquals(listOf("plain text"), OpenLessClipboardHistory.load(service).map { it.text })
    }
}
