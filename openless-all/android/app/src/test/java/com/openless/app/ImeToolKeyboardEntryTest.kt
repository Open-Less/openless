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
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * Removing the redundant "键盘选择" (modes) tile from the common-tools grid:
 * the tile must be gone from the live tools panel, while keyboard choice
 * stays reachable through the mode/form popup (nine-key and full keyboards
 * as real choices), the popup keeps a clickable system input-method
 * selector, and a legacy pinned "modes" toolbar configuration/order must
 * survive (labels + openTool routing retained, history/order preserved).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeToolKeyboardEntryTest {
    private fun View.tree(): List<View> = listOf(this) +
        if (this is ViewGroup) (0 until childCount).flatMap { getChildAt(it).tree() } else emptyList()
    private fun View.sizePanel() {
        measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
        layout(0, 0, 1080, 900)
    }

    /** UI: opening common tools shows no keyboard-selection ("modes") entry. */
    @Test fun commonToolsPanelHasNoRedundantKeyboardSelectionEntry() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val c = host.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(c, palette, TextView(c), null, {}, {}, {}, {})
            val routed = mutableListOf<String>()
            val panel = ImeTypingPanel(c, palette, header, {}, {}, { false }, {}, onToolbarRoute = { routed += it })
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            panel.sizePanel()
            // Open the common-tools panel exactly like the logo toggle does.
            panel.findViewWithTag<View>("ime-toolbar-more").performClick()
            panel.sizePanel()
            val toolsPanel = panel.findViewWithTag<View>("ime-tools-panel")
            assertNotNull(toolsPanel)
            assertTrue("common tools panel must be shown", toolsPanel!!.isShown)
            assertNull("redundant keyboard-selection tile must be absent from common tools",
                panel.findViewWithTag<View>("ime-toolbar-modes"))
            assertFalse("modes must not be in the tools catalogue", "modes" in ImeToolbarConfig.tools)
            assertFalse("no tools tile may carry the 键盘选择 label",
                panel.tree().any { it.contentDescription?.toString() == "键盘选择" })
            // Every remaining common-tools tile is present and clickable through
            // to its route. Only the common-function pages carry ime-toolbar-*
            // tiles; later pager pages are 输入方式/键盘模式 grids, visited in the
            // popup test below, so they are not routed here.
            val pager = panel.findViewWithTag<ImeToolPager>("ime-tool-pager")
            assertNotNull(pager)
            val commonPages = (ImeToolbarConfig.tools.size + 7) / 8
            repeat(commonPages) { index ->
                pager!!.showPage(index, false); panel.sizePanel()
                val page = panel.findViewWithTag<View>("ime-tool-page-$index")
                    ?: error("common page $index must exist")
                val tiles = page.tree().filter { it.tag?.toString()?.startsWith("ime-toolbar-") == true }
                assertTrue("page $index must have tool tiles", tiles.isNotEmpty())
                for (tile in tiles) {
                    val id = tile.tag.toString().removePrefix("ime-toolbar-")
                    assertNotEquals("modes tile must never render in common tools", "modes", id)
                    assertTrue("$id must be a tools catalogue id", id in ImeToolbarConfig.tools)
                    assertTrue("$id tile must be clickable", tile.isClickable)
                    assertTrue(tile.performClick())
                }
            }
            assertEquals(ImeToolbarConfig.tools.keys.toList(), routed)
            assertFalse(routed.contains("modes"))
        }
    }

    /** UI: mode popup has clickable system selector; nine-key (pinyin9) and full (pinyin26) stay reachable from both surfaces. */
    @Test fun modePopupSystemSelectorClickableAndNineAndFullKeyboardsReachable() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val c = host.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(c, palette, TextView(c), null, {}, {}, {}, {})
            val choices = mutableListOf<String>()
            var systemPicker = 0
            val panel = ImeTypingPanel(c, palette, header, {}, {}, { false }, {},
                onKeyboardChoice = { choices += it }, onSystemInputMethod = { systemPicker++ })
            c.setContentView(panel)
            for (t9 in listOf(false, true)) {
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
                if (t9) panel.setExperimentalT9(true, emptyList())
                panel.sizePanel()
                choices.clear()
                // Full keyboard surface: long-press entry point exists.
                val langTag = if (t9) "ime-t9-language" else "ime-key-language"
                if (!t9) assertNotNull(panel.findViewWithTag<View>(langTag))
                panel.showKeyboardModePopup(
                    if (t9) panel.findViewWithTag<View>("ime-t9-language") else panel.findViewWithTag<View>("ime-key-language"))
                assertNotNull("mode popup must open (t9=$t9)", panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
                // System selector row: visible, clickable, routes only to system picker.
                val systemRow = panel.findViewWithTag<TextView>("ime-system-input-method")
                assertNotNull("system selector must exist in mode popup (t9=$t9)", systemRow)
                assertTrue("system selector must be shown (t9=$t9)", systemRow!!.isShown)
                assertTrue("system selector must be clickable (t9=$t9)", systemRow.isClickable)
                assertTrue(systemRow.performClick())
                assertEquals(1, systemPicker); systemPicker = 0
                assertTrue("system selector must not route as a keyboard mode (t9=$t9)", choices.isEmpty())
                assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
                // Nine-key and full keyboards are real, reachable choices in the popup.
                for (id in listOf("pinyin9", "pinyin26")) {
                    panel.showKeyboardModePopup()
                    val row = panel.findViewWithTag<View>("ime-keyboard-mode-$id")
                    assertNotNull("mode $id must be reachable from popup (t9=$t9)", row)
                    assertTrue("mode $id must be clickable (t9=$t9)", row!!.isClickable && row.isShown)
                    assertTrue(row.performClick())
                    assertEquals(listOf(id), choices)
                    choices.clear()
                    assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
                }
            }
        }
    }

    /** UI: narrow 360x300dp host — mode list scrolls to system row, four form keys fixed at bottom. */
    @Test fun modePopupAtNarrowHeightScrollsToSystemRowFormFooterFixed() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val c = host.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
            val density = 2.0f
            val metrics = c.resources.displayMetrics
            metrics.density = density; metrics.scaledDensity = density; metrics.densityDpi = 320
            metrics.widthPixels = 720; metrics.heightPixels = 600
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(c, palette, TextView(c), null, {}, {}, {}, {})
            var systemPicker = 0
            val panel = ImeTypingPanel(c, palette, header, {}, {}, { false }, {},
                onSystemInputMethod = { systemPicker++ })
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            fun size360() {
                panel.measure(View.MeasureSpec.makeMeasureSpec(720, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(600, View.MeasureSpec.EXACTLY))
                panel.layout(0, 0, 720, 600)
            }
            size360()
            val anchor = panel.findViewWithTag<View>("ime-key-language")
            assertNotNull(anchor)
            panel.showKeyboardModePopup(anchor)
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle(); size360()
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle(); size360()
            val popup = panel.findViewWithTag<View>("ime-keyboard-mode-popup")
            assertNotNull("mode popup must open at narrow height", popup)
            val scroll = panel.findViewWithTag<android.widget.ScrollView>("ime-keyboard-mode-scroll")
            assertNotNull("mode list must be inside a ScrollView at narrow height", scroll)
            val formList = panel.findViewWithTag<View>("ime-keyboard-form-list")
            assertNotNull(formList)
            assertTrue("form-list height >0 at narrow height: ${formList!!.height}", formList.height > 0)
            // R80: popup <=144dp wide (was 160dp), footer cells ~28dp (was
            // 36dp), and the mode ScrollView shows no scrollbar while still
            // scrolling below.
            assertTrue("popup width <=144dp R80: ${popup.width}px", popup.width <= (144 * density).toInt())
            assertFalse("R80: no visible vertical scrollbar", scroll!!.isVerticalScrollBarEnabled)
            assertFalse("R80: no visible horizontal scrollbar", scroll.isHorizontalScrollBarEnabled)
            assertTrue("form-list height ~30dp R80: ${formList.height}px", formList.height in (28 * density).toInt()..(34 * density).toInt())
            for (f in listOf("normal", "thumb", "onehand", "floating")) {
                val cell = panel.findViewWithTag<View>("ime-keyboard-form-$f")
                assertNotNull("form-$f at narrow height", cell)
                assertTrue("form-$f clickable", cell!!.isClickable)
                assertTrue("form-$f height >=20dp (${cell.height}px)", cell.height >= (20 * density).toInt())
                assertTrue("form-$f height ~28dp R80 (${cell.height}px)", cell.height in (26 * density).toInt()..(30 * density).toInt())
            }
            val content = scroll!!.getChildAt(0) as ViewGroup
            val maxScroll = (content.height - scroll.height).coerceAtLeast(0)
            assertTrue("mode list must be scrollable at narrow height (maxScroll=$maxScroll)", maxScroll > 0)
            // No half-rows at either end (360x300dp): the viewport height and
            // the maximum scroll offset must both be whole multiples of the
            // uniform mode-row pitch, so the initial screen (scrollY=0) shows
            // whole rows only and the last screen's first row is whole too.
            val rowCount = content.childCount
            assertTrue("mode list must have rows", rowCount > 0)
            val rowH = content.height / rowCount
            assertTrue("uniform mode-row pitch: content must divide evenly ($rowH x $rowCount = ${content.height})",
                rowH > 0 && rowH * rowCount == content.height)
            assertEquals("initial: scrollY must start row-aligned at the top", 0, scroll.scrollY)
            assertEquals("initial: viewport height must be whole rows (no half row at bottom)",
                0, scroll.height % rowH)
            assertEquals("end: maxScroll must be whole rows (no half row at top of last screen)",
                0, maxScroll % rowH)
            assertTrue("four whole rows must fit at 360x300dp (viewport=$rowH x ${scroll.height / rowH})",
                scroll.height / rowH >= 4)
            scroll.scrollTo(0, maxScroll)
            size360()
            val last = panel.findViewWithTag<View>("ime-system-input-method")
            assertNotNull("system row must exist", last)
            assertTrue("system row clickable after scroll", last!!.isClickable)
            fun absB(v: View): IntArray {
                var l = v.left; var t = v.top; var cur: View? = v.parent as? View
                while (cur != null) { l += cur.left - cur.scrollX; t += cur.top - cur.scrollY; cur = cur.parent as? View }
                return intArrayOf(l, t, l + v.width, t + v.height)
            }
            val lb = absB(last)
            assertTrue("system row fully inside 720x600 host at end: ${lb.contentToString()}",
                lb[0] >= 0 && lb[1] >= 0 && lb[2] <= 720 && lb[3] <= 600)
            assertTrue("system row height >=20dp: ${last.height}px", last.height >= (20 * density).toInt())
            assertTrue(last.performClick())
            assertEquals(1, systemPicker)
        }
    }

    /** Legacy pinned \"modes\" tool/order/history config must still resolve and persist unchanged. */
    @Test fun legacyModesToolbarOrderAndHistoryConfigArePreserved() {
        val context = RuntimeEnvironment.getApplication()
        val prefs = context.getSharedPreferences("ime-tool-entry-legacy", 0)
        val order = "modes,polish,translation,settings"
        val hidden = "kaomoji,system"
        prefs.edit().clear()
            .putString("ime_toolbar_order", order)
            .putString("ime_toolbar_hidden", hidden)
            .putString("ime_keyboard_choice", "pinyin9")
            .putString("ime_last_chinese_keyboard", "pinyin9")
            .commit()
        // labels keeps \"modes\" so old pins resolve instead of crashing.
        assertEquals("键盘选择", ImeToolbarConfig.labels["modes"])
        assertTrue("legacy order must keep modes", ImeToolbarConfig.order(prefs).contains("modes"))
        assertEquals(listOf("modes", "polish", "translation", "settings"), ImeToolbarConfig.visible(prefs))
        assertEquals(listOf("modes", "polish", "translation", "settings"),
            ImeToolbarConfig.order(prefs).take(4))
        assertEquals("pinyin9", prefs.getString("ime_keyboard_choice", null))
        assertEquals("pinyin9", prefs.getString("ime_last_chinese_keyboard", null))
        // Custom order round-trip: saveSlots appends the rest of the catalogue
        // after the pinned slots, so the full order must keep the legacy pins
        // first and everything else after (nothing dropped, choice preserved).
        val catalogue = ImeToolbarConfig.order(prefs)
        ImeToolbarConfig.saveSlots(prefs, listOf("modes", "polish", "translation", "settings"))
        assertEquals(catalogue, ImeToolbarConfig.order(prefs))
        assertEquals(listOf("modes", "polish", "translation", "settings"), catalogue.take(4))
        assertTrue(prefs.getString("ime_toolbar_hidden", "").orEmpty().split(',').none { it in listOf("modes", "polish", "translation", "settings") })
        assertEquals(listOf("modes", "polish", "translation", "settings"), ImeToolbarConfig.visible(prefs))
        // Reordering other tools keeps the legacy modes pin and choice.
        ImeToolbarConfig.saveSlots(prefs, listOf("polish", "modes", "translation", null))
        assertTrue(ImeToolbarConfig.order(prefs).contains("modes"))
        assertEquals("pinyin9", prefs.getString("ime_keyboard_choice", null))
        assertEquals("pinyin9", prefs.getString("ime_last_chinese_keyboard", null))
    }

    /** UI: a pinned legacy \"modes\" toolbar button still opens the picker (routing retained, not crashed/removed behaviour). */
    @Test fun legacyPinnedModesToolbarButtonStillOpensKeyboardPicker() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val c = host.get()
            val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().putString("ime_toolbar_order", "modes,polish,translation,settings")
                .putString("ime_toolbar_hidden", "kaomoji,numbers,language,clipboard,floating,onehand,handwriting,system,phrases,symbols")
                .commit()
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(c, palette, TextView(c), null, {}, {}, {}, {})
            val choices = mutableListOf<String>()
            val panel = ImeTypingPanel(c, palette, header, {}, {}, { false }, {}, onKeyboardChoice = { choices += it })
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            panel.sizePanel()
            header.refreshToolbar()
            panel.sizePanel()
            val modesButton = header.findViewWithTag<View>("ime-toolbar-modes")
            assertNotNull("legacy pinned modes toolbar button must still resolve", modesButton)
            assertTrue(modesButton!!.performClick())
            panel.sizePanel()
            val picker = panel.findViewWithTag<View>("ime-keyboard-picker")
            assertNotNull("legacy modes button must still open the keyboard picker", picker)
            val card = panel.findViewWithTag<View>("ime-keyboard-choice-pinyin9")
            assertNotNull("nine-key card reachable via legacy picker", card)
            assertTrue(card!!.performClick())
            assertEquals(listOf("pinyin9"), choices)
        }
    }
}
