package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], qualifiers = "xxhdpi", application = Application::class, manifest = Config.NONE)
@org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
class ImeReferenceSurfaceTest {
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup) (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun measure(view: View, width: Int = 1080, height: Int = 868) {
        view.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, width, height)
    }
    @Test fun singleCompactToolbarAndOnDemandToolsReplaceBothPermanentRows() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get(); var hidden = 0; var voice = 0
            val palette = ImePalette.resolve(false)
            val modes = TextView(context).apply { text = "旧模式行" }
            val header = ImeKeyboardHeader(context, palette, modes, null, {}, {}, {}, {hidden++})
            val panel = ImeTypingPanel(context, palette, header, {}, {}, {false}, {}, onToolbarVoice = {voice++}, onHideKeyboard = {hidden++})
            context.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "前往", false)
            measure(panel)
            assertFalse(all(panel).filterIsInstance<TextView>().any { it.text == "OpenLess" || it.text == "旧模式行" || it.text == "切换" })
            assertEquals(View.GONE, panel.findViewWithTag<View>("ime-candidate-strip").visibility)
            panel.findViewWithTag<View>("ime-toolbar-more").performClick()
            assertEquals(View.VISIBLE, panel.findViewWithTag<View>("ime-tools-panel").visibility)
            assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, panel.findViewWithTag<View>("ime-key-space").parent.let { it as View }.importantForAccessibility)
            assertNull(panel.findViewWithTag<View>("ime-tools-back"))
            assertEquals("收起面板",panel.findViewWithTag<View>("ime-toolbar-more").contentDescription)
            panel.findViewWithTag<View>("ime-toolbar-more").performClick()
            assertEquals(View.GONE, panel.findViewWithTag<View>("ime-tools-panel").visibility)
            assertNull(panel.findViewWithTag<View>("ime-toolbar-voice")); assertEquals(0, voice)
            assertNull(panel.findViewWithTag<View>("ime-bottom-hide"))
            assertNull(panel.findViewWithTag<View>("ime-bottom-navigation"))
            panel.findViewWithTag<View>("ime-toolbar-hide").performClick(); assertEquals(1, hidden)
            // Outline toolbar buttons stay in bounds even on narrow/floating surfaces.
            for (width in listOf(1080, 720, 540)) {
                measure(panel, width)
                all(header).filterIsInstance<TextView>().forEach { assertTrue(it.width > 0) }
            }
        }
    }
    @Test fun referenceRowsKeepWideSpaceAndRealModeSwitchTargets() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get(); val actions = mutableListOf<ImeKeyAction>()
            val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), { actions.add(it) }, {}, {false}, {})
            context.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "前往", false)
            measure(panel)
            val rows = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "前往")
            assertEquals(listOf("mode_symbols", "language", "bottom_comma", "space", "bottom_period", "mode_numbers", "enter"), rows.last().map {it.id})
            val q = panel.findViewWithTag<View>("ime-key-letters_r1_c1")
            val a = panel.findViewWithTag<View>("ime-key-letters_r2_c1")
            assertTrue(a.left > q.left)
            val space = panel.findViewWithTag<View>("ime-key-space")
            assertTrue("space remains wider than three letter keys: ${space.width} vs ${q.width}", space.width > q.width * 3)
            panel.findViewWithTag<View>("ime-key-mode_symbols").performClick()
            assertEquals(ImeKeyAction.ToggleSymbols, actions.last())
            panel.renderKeyboard(ImeKeyboardLayer.SYMBOLS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "前往", false)
            panel.findViewWithTag<View>("ime-key-symbol_return").performClick()
            assertEquals(ImeKeyAction.ToggleNumbers, actions.last())
            assertEquals(868, panel.height)
        }
    }
    @Test fun numbersAndSymbolsRetainLiteralActionsAndHaveExplicitReturn() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get(); val actions = mutableListOf<ImeKeyAction>()
            val literals = mutableListOf<String>()
            val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {actions.add(it)}, {}, {false}, {}, onLiteral = { literals.add(it) })
            context.setContentView(panel)
            for (layer in listOf(ImeKeyboardLayer.NUMBERS, ImeKeyboardLayer.SYMBOLS)) {
                panel.renderKeyboard(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "前往", false)
                measure(panel)
                val beforeReturn = actions.size
                panel.findViewWithTag<View>(if(layer==ImeKeyboardLayer.NUMBERS) "ime-key-mode_numbers" else "ime-key-symbol_return").performClick()
                assertEquals(beforeReturn + 1, actions.size)
                assertEquals(ImeKeyAction.ToggleNumbers, actions.last())
                ImeKeyboardLayouts.rows(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "前往").flatten().forEach {
                    if (it.action is ImeKeyAction.Text) assertEquals(it.label, it.action.value)
                }
            }
            val beforeCategory = actions.size
            assertTrue(panel.findViewWithTag<View>("ime-key-symbol_more").performClick())
            assertTrue(panel.findViewWithTag<View>("ime-symbol-tab-拼音").performClick())
            assertEquals(beforeCategory, actions.size)
            assertTrue(panel.findViewWithTag<View>("ime-symbol-cell-0").performClick())
            assertEquals(listOf("ā"), literals)
            assertEquals(beforeCategory, actions.size)
            val quick = ImeKeyboardLayouts.rows(ImeKeyboardLayer.SYMBOLS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "前往")
            assertEquals("1234567890".map { it.toString() }, quick.first().map { it.label })
            val symbols = ImeKeyboardLayouts.symbolPage("常用")
            assertEquals(listOf("_", "—", ";", "|", "%", "+", "-", "×", "÷", "="), symbols.first().map {it.label})
            assertEquals(8, symbols.last().count {it.id.startsWith("symbol_category_")})
            for (category in ImeKeyboardLayouts.symbolCategories) {
                val page = ImeKeyboardLayouts.symbolPage(category)
                assertEquals(4, page.size)
                assertTrue(page.flatten().any {it.action == ImeKeyAction.Backspace})
                assertEquals(page.flatten().size, page.flatten().map {it.id}.toSet().size)
                page.flatten().forEach { key -> if(key.action is ImeKeyAction.Text) assertEquals(key.label, key.action.value) }
            }
        }
    }
    @Test fun nativeReferenceRenderingHasNoOverflowInAllLayers() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(context, palette, TextView(context), null, {}, {}, {}, {})
            val panel = ImeTypingPanel(context, palette, header, {}, {}, {false}, {})
            context.setContentView(panel)
            val target = java.io.File(System.getProperty("java.io.tmpdir"), "openless-ime-reference-renders").apply { mkdirs() }
            for (layer in ImeKeyboardLayer.entries) {
                panel.renderKeyboard(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.SHIFT, "前往", false)
                measure(panel, 1080, 868)
                val bitmap = android.graphics.Bitmap.createBitmap(1080, 868, android.graphics.Bitmap.Config.ARGB_8888)
                panel.draw(android.graphics.Canvas(bitmap))
                java.io.File(target, "${layer.name.lowercase()}.png").outputStream().use { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
                bitmap.recycle()
                all(panel).filter { it.tag?.toString()?.startsWith("ime-key-") == true }.forEach { assertTrue(it.width > 0 && it.height > 0) }
            }
        }
    }

    @Test fun emojiUsesGuardedInsertionAndKeepsAllKaomojiCategories() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get(); val inserted = mutableListOf<String>(); var accept = false; var closed = false
            val panel = ImeKaomojiPanel(context, ImePalette.resolve(false), { inserted.add(it); accept }, {closed = true})
            context.setContentView(panel); measure(panel)
            all(panel).filterIsInstance<TextView>().first {it.text == "😀"}.performClick()
            val prefs = context.getSharedPreferences("openless_ime_ui", 0)
            assertEquals("", prefs.getString("ime_kaomoji_recent", ""))
            accept = true
            all(panel).filterIsInstance<TextView>().first {it.text == "😀"}.performClick()
            assertEquals("😀", prefs.getString("ime_kaomoji_recent", ""))
            all(panel).filterIsInstance<TextView>().first {it.text == "开心"}.performClick()
            all(panel).filterIsInstance<TextView>().first {it.text == "(＾▽＾)"}.performClick()
            assertEquals("(＾▽＾)", inserted.last())
            all(panel).filterIsInstance<TextView>().first {it.contentDescription == "返回"}.performClick()
            assertTrue(closed)
        }
    }
}
