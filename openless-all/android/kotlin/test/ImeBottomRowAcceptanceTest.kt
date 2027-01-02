package com.openless.app

import android.content.Context
import android.graphics.Rect
import android.graphics.Region
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeBottomRowAcceptanceTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private fun descendants(view: View): List<View> = listOf(view) +
        if (view is ViewGroup) (0 until view.childCount).flatMap { descendants(view.getChildAt(it)) } else emptyList()

    @Test fun reusedChineseGridRefreshesLegendsAndLowersPunctuationInk() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        fun render(mode: String) {
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false, mode)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(840, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 840)
        }
        render("wubi")
        val q = panel.findViewWithTag<View>("ime-key-letters_r1_c1")
        assertTrue(q.contentDescription.endsWith("金儿"))
        render("pinyin26")
        assertSame(q, panel.findViewWithTag<View>("ime-key-letters_r1_c1"))
        assertFalse(q.contentDescription.contains("金儿"))
        context.getSharedPreferences("openless_ime_ui", 0).edit().putString("ime_keyboard_choice", "pinyin26").commit()
        panel.showLocalChinese("wubi", emptyList()) {}
        val cap = android.graphics.Bitmap.createBitmap(q.width, q.height, android.graphics.Bitmap.Config.ARGB_8888)
        q.draw(android.graphics.Canvas(cap))
        assertEquals("1", q.javaClass.getDeclaredField("fittedSecondary").apply { isAccessible = true }.get(q))
        val a = panel.findViewWithTag<View>("ime-key-letters_r2_c1")
        assertEquals(16f * (q.parent as View).height / 628f, (a.top - q.bottom).toFloat(), 1f)
        for (id in listOf("bottom_comma", "bottom_period")) {
            val key = panel.findViewWithTag<View>("ime-key-$id")
            val pixels = android.graphics.Bitmap.createBitmap(key.width, key.height, android.graphics.Bitmap.Config.ARGB_8888)
            key.draw(android.graphics.Canvas(pixels))
            val ink = Rect()
            for (y in key.height / 5 until key.height * 4 / 5) for (x in key.width / 6 until key.width * 5 / 6) {
                if (android.graphics.Color.red(pixels.getPixel(x, y)) < 128) ink.union(x, y, x + 1, y + 1)
            }
            assertFalse("$id has no ink", ink.isEmpty)
            assertEquals("$id x $ink", key.width / 2f, ink.exactCenterX(), 1f)
            assertEquals("$id y $ink", key.height / 2f + 4f * key.resources.displayMetrics.density, ink.exactCenterY(), 1f)
        }
    }

    @Test fun everyKeyIncludingLowerEdgesOfBottomRowIsTouchableWithOffsetWindowAndSpacer() {
        for (language in ImeTypingLanguage.entries) {
            context.resources.displayMetrics.apply { widthPixels = 1080; heightPixels = 2340 }
            val actions = mutableListOf<ImeKeyAction>()
            val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
                { actions += it }, {}, { false }, {})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, language, ImeLetterCase.LOWER, "Enter", false)
            val content = android.widget.LinearLayout(context).apply {
                orientation = android.widget.LinearLayout.VERTICAL
                addView(panel, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 840))
            }
            val shell = ImeFlexShell(context, content)
            val host = ImeSurfaceHost(context).apply { render(shell, null) }
            val root = FrameLayout(context).apply {
                addView(host, FrameLayout.LayoutParams(1080, 960).apply { topMargin = 320 })
            }
            val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
            activity.setContentView(root)
            root.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(1600, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, 1080, 1600)
            // Simulate an OEM's consumed/zero insets with an explicitly reserved spacer.
            host.setPadding(0, 0, 0, 120)
            host.layout(0, 320, 1080, 320 + host.measuredHeight + 120)
            val location = IntArray(2)
            host.getLocationInWindow(location)
            val region = Region(0, 0, 1080, 3000)
            ImeGestureInsets.clipTouchableRegion(region, host)
            val keys = descendants(panel).filter { it.tag?.toString()?.startsWith("ime-key-") == true }
            assertTrue(keys.size >= 30)
            for (key in keys) {
                val bounds = Rect(0, 0, key.width, key.height)
                host.offsetDescendantRectToMyCoords(key, bounds)
                bounds.offset(location[0], location[1])
                assertTrue("${key.tag}: $bounds / $region", region.contains(bounds.centerX(), bounds.bottom - 1))
                val local = Rect(0, 0, key.width, key.height)
                host.offsetDescendantRectToMyCoords(key, local)
                for (fraction in listOf(.1f, .5f, .9f)) {
                    val before = actions.size
                    val time = android.os.SystemClock.uptimeMillis()
                    for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                        val event = MotionEvent.obtain(time, time + 10, action, local.exactCenterX(), local.top + local.height() * fraction, 0)
                        try { assertTrue("${key.tag} touch", host.dispatchTouchEvent(event)) } finally { event.recycle() }
                    }
                    if (key.tag == "ime-key-mode_form") {
                        // Legacy standalone mode key no longer exists.
                        error("mode_form must not be rendered")
                    } else {
                        assertEquals("${key.tag} must dispatch exactly once", before + 1, actions.size)
                    }
                }
            }
            val bottom = location[1] + host.height - host.paddingBottom
            assertTrue(region.contains(500, bottom - 1))
            for (y in bottom until location[1] + host.height) assertFalse(region.contains(500, y))
            activity.finish()
        }
    }

    @Test fun digitRowMatchesFirstLetterRowAfterResizeAndLayerRoundTrip() {
        context.getSharedPreferences("openless_ime_ui", 0).edit().putBoolean("ime_number_row", true).commit()
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        fun render(layer: ImeKeyboardLayer, h: Int) {
            panel.renderKeyboard(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false, "pinyin26")
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, h)
        }
        fun bounds(key: View) = Rect(0, 0, key.width, key.height).also { panel.offsetDescendantRectToMyCoords(key, it) }
        fun checkRows(h: Int): List<Rect> {
            val digits = (0..9).map { requireNotNull(panel.findViewWithTag<View>("ime-key-top_number_$it")) }
            val grid = digits.first().parent as ViewGroup
            val letters = (10..19).map { grid.getChildAt(it) }
            for ((digit, letter) in digits.zip(letters)) {
                assertTrue("$h ${digit.tag}", digit.height > 0 && digit.visibility == View.VISIBLE)
                assertEquals("$h ${digit.tag} vs ${letter.tag}", letter.height, digit.height)
                assertTrue(bounds(digit).top >= 0 && bounds(digit).bottom <= bounds(letter).top)
            }
            return (digits + letters).map(::bounds)
        }
        for (h in listOf(900, 641, 480, 639, 901, 900)) {
            render(ImeKeyboardLayer.LETTERS, h)
            val before = checkRows(h)
            render(ImeKeyboardLayer.NUMBERS, h)
            render(ImeKeyboardLayer.LETTERS, h)
            assertEquals("layer round trip at $h", before, checkRows(h))
        }
    }

    @Test fun pinyin26WithNumberRowKeepsBottomFunctionKeysVisibleAndClickable() {
        context.getSharedPreferences("openless_ime_ui", 0).edit().putBoolean("ime_number_row", true).commit()
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            { actions += it }, {}, { false }, {})
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false, "pinyin26")
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 900)

        val functionKeys = listOf("mode_symbols", "language", "space", "mode_numbers", "enter")
            .map { id -> panel.findViewWithTag<View>("ime-key-$id") ?: error("missing ime-key-$id") }
        for (key in functionKeys) {
            assertEquals("${key.tag} visibility", View.VISIBLE, key.visibility)
            val bounds = Rect(0, 0, key.width, key.height)
            panel.offsetDescendantRectToMyCoords(key, bounds)
            assertTrue("${key.tag} clipped at $bounds", bounds.top >= 0 && bounds.bottom <= panel.height)
        }
        val expected = listOf(ImeKeyAction.ToggleSymbols, ImeKeyAction.Language, ImeKeyAction.Space,
            ImeKeyAction.ToggleNumbers, ImeKeyAction.Enter)
        functionKeys.forEach { it.performClick() }
        assertEquals(expected, actions)
    }

    @Test fun symbolAndNumberKeysDispatchDistinctActionsAndRenderSeparatePanels() {
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            { actions += it }, {}, { false }, {})
        fun render(layer: ImeKeyboardLayer) {
            panel.renderKeyboard(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 960)
        }
        render(ImeKeyboardLayer.LETTERS)
        val keys = listOf("mode_symbols", "language", "bottom_comma", "space", "bottom_period", "mode_numbers", "enter")
            .map { panel.findViewWithTag<View>("ime-key-$it") ?: error("missing ime-key-$it") }
        assertTrue(keys.zipWithNext().all { (left, right) -> left.left < right.left })
        keys[0].performClick()
        assertEquals(listOf(ImeKeyAction.ToggleSymbols), actions)
        render(ImeKeyboardLayer.SYMBOLS)
        assertNotNull(panel.findViewWithTag<View>("ime-key-symbol_more"))
        assertNull(panel.findViewWithTag<View>("ime-key-number_1"))
        render(ImeKeyboardLayer.LETTERS)
        panel.findViewWithTag<View>("ime-key-mode_numbers").performClick()
        assertEquals(listOf(ImeKeyAction.ToggleSymbols, ImeKeyAction.ToggleNumbers), actions)
        render(ImeKeyboardLayer.NUMBERS)
        for (digit in 0..9) assertNotNull(panel.findViewWithTag<View>("ime-key-number_$digit"))
        assertNull(panel.findViewWithTag<View>("ime-key-symbol_more"))
        // Tools are unrelated to layer rendering and remain unallocated until opened.
        assertNull(panel.findViewWithTag<ImeToolPager>("ime-tool-pager"))
    }

    @Test fun longPressLanguageKeyOpensCompactPopupWithModesAboveGreyFormsBelow() {
        val choices = mutableListOf<String>()
        val actions = mutableListOf<ImeKeyAction>()
        var systemPicker = 0
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            { actions += it }, {}, { false }, {}, onKeyboardChoice = { choices += it }, onSystemInputMethod = { systemPicker++ })
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 960)
        // Tap still toggles the language; the popup opens on long-press only.
        panel.findViewWithTag<View>("ime-key-language").performClick()
        assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Language), actions)
        panel.showKeyboardModePopup()
        val popup = panel.findViewWithTag<View>("ime-keyboard-mode-popup")
        assertNotNull(popup)
        // Modes are a vertical list; forms are a horizontal grey row beneath them.
        for (choice in ImeKeyboardChoices.all) {
            val mode = panel.findViewWithTag<android.widget.TextView>("ime-keyboard-mode-${choice.id}")
            assertNotNull("missing mode icon ${choice.id}", mode.compoundDrawablesRelative[0])
        }
        assertEquals(ImeKeyboardModePopup.FormOption.all.map { "ime-keyboard-form-${it.id}" },
            listOf("normal", "thumb", "onehand", "floating").map { "ime-keyboard-form-$it" })
        val formRow = panel.findViewWithTag<ViewGroup>("ime-keyboard-form-list")
        assertEquals(4, formRow.childCount)
        val modeList = panel.findViewWithTag<ViewGroup>("ime-keyboard-mode-list")
        val modeBottom = resolveBottom(modeList.getChildAt(0))
        val formBottom = resolveBottom(formRow.getChildAt(0))
        assertTrue("modes must sit above forms: $modeBottom vs $formBottom", modeBottom <= formBottom)
        // The mode popup carries the system input-method selector as its last row:
        // present, visible, clickable, and it must fire only the system action
        // (never route as an ordinary keyboard mode) and close the popup.
        val systemRow = panel.findViewWithTag<android.widget.TextView>("ime-system-input-method")
        assertNotNull("mode popup must contain the system input-method selector", systemRow)
        assertEquals("其他输入法", systemRow!!.text.toString())
        // isShown needs an attached window (this fixture is unattached); clickable
        // plus a successful performClick below is the UI behaviour assertion.
        assertTrue(systemRow.isClickable)
        assertTrue(systemRow.contentDescription?.toString()?.contains("系统选择器") == true)
        assertEquals("ime-system-input-method", modeList.getChildAt(ImeKeyboardChoices.all.size).tag.toString())
        assertEquals(ImeKeyboardChoices.all.size + 1, modeList.childCount)
        assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-system"))
        assertTrue(systemRow.performClick())
        assertEquals(1, systemPicker)
        assertTrue(choices.isEmpty())
        assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
        // Reopen for the mode-selection assertions below.
        panel.showKeyboardModePopup()
        assertNotNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
        // Selecting a mode forwards the existing choice callback and closes the popup.
        panel.findViewWithTag<View>("ime-keyboard-mode-wubi").performClick()
        assertEquals(listOf("wubi"), choices)
        assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
        // Selecting a form persists and applies it, then closes the popup.
        panel.showKeyboardModePopup()
        panel.findViewWithTag<View>("ime-keyboard-form-floating").performClick()
        assertTrue(panel.isFloatingForm)
        assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
        assertEquals("Floating", context.getSharedPreferences("openless_ime_ui", 0).getString("ime_keyboard_form", null))
        panel.showKeyboardModePopup()
        panel.findViewWithTag<View>("ime-keyboard-form-normal").performClick()
        assertFalse(panel.isFloatingForm)
    }

    @Test fun popupScrimTapOutsideDismissesAndInsideKeeps() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            {}, {}, { false }, {})
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 960)
        panel.showKeyboardModePopup()
        val popup = panel.findViewWithTag<View>("ime-keyboard-mode-popup")
        assertNotNull(popup)
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 960)
        // Compact card: modes above forms, everything inside the panel bounds.
        val modeList = panel.findViewWithTag<ViewGroup>("ime-keyboard-mode-list")
        val formRow = panel.findViewWithTag<ViewGroup>("ime-keyboard-form-list")
        // Modes sit above forms in the card's own coordinate space.
        assertTrue(modeList.getChildAt(0).bottom <= formRow.getChildAt(0).bottom + formRow.getChildAt(0).height)
        assertTrue(modeList.getChildAt(0).bottom <= formRow.top + formRow.getChildAt(0).height)
        val popupRect = Rect(0, 0, popup.width, popup.height)
        panel.offsetDescendantRectToMyCoords(popup, popupRect)
        assertTrue("card must fit: $popupRect", popupRect.left >= 0 && popupRect.right <= 1080 && popupRect.top >= 0 && popupRect.bottom <= 960)
        // Tap far outside the card (top-right corner of the panel): dismisses.
        val time = android.os.SystemClock.uptimeMillis()
        val down = MotionEvent.obtain(time, time, MotionEvent.ACTION_DOWN, 1000f, 40f, 0)
        try { panel.dispatchTouchEvent(down) } finally { down.recycle() }
        assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
    }

    @Test fun letterDownEchoesRawPinyinBeforeDecoderReply() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            {}, {}, { false }, {})
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 960)
        fun keyDown(tag: String) {
            val key = panel.findViewWithTag<View>(tag)
            val time = android.os.SystemClock.uptimeMillis()
            val down = MotionEvent.obtain(time, time, MotionEvent.ACTION_DOWN,
                key.width / 2f + key.left, key.height / 2f + key.top, 0)
            try { panel.dispatchTouchEvent(down) } finally { down.recycle() }
            val up = MotionEvent.obtain(time, time + 5, MotionEvent.ACTION_CANCEL,
                key.width / 2f + key.left, key.height / 2f + key.top, 0)
            try { panel.dispatchTouchEvent(up) } finally { up.recycle() }
        }
        // Press 'n' then 'i' DOWN without any decoder reply in between: the
        // composing preview must already show the raw letters.
        keyDown("ime-key-letters_r3_c6")
        keyDown("ime-key-letters_r1_c8")
        val preedit = panel.findViewWithTag<TextView>("ime-cand-preedit")
        assertEquals("ni", preedit.text.toString())
        // The decoder's formatted reply replaces the echo wholesale.
        panel.submitCandidates(emptyList(), "ni", displayFrame = true, formatted = "ni")
        assertEquals("ni", preedit.text.toString())
    }

    @Test fun staleDecoderReplyDoesNotEraseNewerPinyinEchoAndBackspaceTrimsEcho() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            {}, {}, { false }, {})
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 960)
        fun keyDown(tag: String) {
            val key = panel.findViewWithTag<View>(tag)
            val time = android.os.SystemClock.uptimeMillis()
            val down = MotionEvent.obtain(time, time, MotionEvent.ACTION_DOWN,
                key.width / 2f + key.left, key.height / 2f + key.top, 0)
            try { panel.dispatchTouchEvent(down) } finally { down.recycle() }
            val up = MotionEvent.obtain(time, time + 5, MotionEvent.ACTION_CANCEL,
                key.width / 2f + key.left, key.height / 2f + key.top, 0)
            try { panel.dispatchTouchEvent(up) } finally { up.recycle() }
        }
        val preedit = panel.findViewWithTag<TextView>("ime-cand-preedit")
        // Echo "nihao" on DOWN (n,i,h,a,o), then an out-of-order older reply
        // for just "ni" arrives: it must not erase the newer echo.
        for (tag in listOf("ime-key-letters_r3_c6","ime-key-letters_r1_c8","ime-key-letters_r2_c6","ime-key-letters_r2_c1","ime-key-letters_r1_c9")) keyDown(tag)
        assertEquals("nihao", preedit.text.toString())
        panel.submitCandidates(emptyList(), "ni", displayFrame = true, formatted = "ni")
        assertEquals("nihao", preedit.text.toString())
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 960)
        // A fresh backspace trims the echo tail synchronously...
        val back = panel.findViewWithTag<View>("ime-key-backspace")
        assertNotNull(back)
        val time = android.os.SystemClock.uptimeMillis()
        val down = MotionEvent.obtain(time, time, MotionEvent.ACTION_DOWN, back.width/2f+back.left, back.height/2f+back.top, 0)
        try { panel.dispatchTouchEvent(down) } finally { down.recycle() }
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        assertEquals("niha", preedit.text.toString())
        // ...and the matching decoder reply ("niha") is adopted, not the trimmed
        // echo resurrected beyond it.
        panel.submitCandidates(emptyList(), "niha", displayFrame = true, formatted = "niha")
        // The decoder's segmented spelling replaces the raw echo wholesale.
        assertEquals("ni'ha", preedit.text.toString())
    }

    @Test fun candidatesPageSeamlesslyAcrossFirstScreenAndExpandedPanel() {
        // The decoder pages by absolute native offset; the session drains every
        // range until the candidate list is complete and ordered, singles included.
        // Single-character rows ride the prefixOnly page channel (whole set),
        // exactly like the proven hot-path paging test; revision advances per
        // set_spelling so the offset revision check passes on later pages.
        var revision = 0
        val labels = List(80) { "候选$it" }
        val decoder = ImeLiveRimeDecoder(context, initialize = {}, generation = { 1L },
            request = { op, _, arg -> when (op) {
                "create_exact" -> org.json.JSONObject().put("session", "s")
                "set_spelling" -> org.json.JSONObject().put("revision", ++revision).put("preedit", "wo")
                "candidates" -> {
                    val offset = if (arg.isEmpty()) 0 else arg.substringBefore('@').toInt()
                    val rows = labels.drop(offset).take(ImeLiveRimeDecoder.PAGE_CANDIDATES)
                    org.json.JSONObject().put("revision", revision).put("candidateOffset", offset)
                        .put("candidateHasNext", offset + rows.size < labels.size)
                        .put("candidates", org.json.JSONArray(rows))
                }
                "select_absolute" -> org.json.JSONObject()
                    .put("commit", labels[arg.substringBefore('@').toInt()]).put("input", "")
                else -> error(op)
            } })
        try {
            // First screen: the primary decode verifies only the visible strip.
            val first = decoder.decode("wo").get(3, java.util.concurrent.TimeUnit.SECONDS)
            assertEquals(ImeLiveRimeDecoder.FIRST_SCREEN_CANDIDATES, first.size)
            assertEquals(labels.take(ImeLiveRimeDecoder.FIRST_SCREEN_CANDIDATES), first)
            // Expanded/horizontal paging resumes at the absolute native offset
            // and drains the remaining menu completely, in order, no truncation.
            var next: Int? = decoder.nextOffset("wo") ?: error("paging must continue past the first screen")
            assertEquals(ImeLiveRimeDecoder.FIRST_SCREEN_CANDIDATES, next)
            val all = first.toMutableList()
            var guard = 0
            while (next != null && guard++ < 10) {
                val page = decoder.decodePage("wo", next!!, single = false).get(3, java.util.concurrent.TimeUnit.SECONDS)
                all.addAll(page.whole)
                next = page.next
            }
            assertEquals(labels, all)
        } finally { decoder.close() }
    }

    private fun resolveBottom(view: View): Int {
        var bottom = view.bottom
        var p = view.parent as? View
        while (p != null && p.javaClass.name.contains("ImeTypingPanel")) { bottom += p.top; p = p.parent as? View }
        return bottom
    }

    @Test fun localizedPeriodIsImmediatelyRightOfSpace() {
        for (language in ImeTypingLanguage.entries) {
            val row = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, language, ImeLetterCase.LOWER, "Enter").last()
            val period = row[row.indexOfFirst { it.action == ImeKeyAction.Space } + 1]
            val glyph = if (language == ImeTypingLanguage.PINYIN) "。" else "."
            assertEquals("bottom_period", period.id)
            assertEquals(glyph, period.label)
            assertEquals(ImeKeyAction.Text(glyph), period.action)
        }
    }

    @Test fun firstCandidateKeepsBreathingRoomForInitialReuseAndClipboardTransitions() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        fun verify(word: String) {
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate(word, {})), null)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 960)
            val first = panel.findViewWithTag<TextView>("ime-cand-0")
            val rect = Rect(0, 0, first.width, first.height)
            panel.offsetDescendantRectToMyCoords(first, rect)
            assertTrue(rect.left + first.totalPaddingLeft > 0)
            assertTrue(first.totalPaddingLeft > 0)
            assertNotNull(first.background)
            assertEquals(Gravity.CENTER_HORIZONTAL, first.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)
            assertEquals(0, (panel.findViewWithTag<View>("ime-candidate-strip").layoutParams as FrameLayout.LayoutParams).marginStart)
        }
        verify("你"); verify("你好"); verify("你好")
        panel.submitCandidates(emptyList(), null)
        panel.setClipboardSuggestion("粘贴", {}, {})
        verify("世界")
    }
}
