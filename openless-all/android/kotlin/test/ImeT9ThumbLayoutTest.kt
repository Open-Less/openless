package com.openless.app

import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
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
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeT9ThumbLayoutTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()

    private fun descendants(view: View): List<View> = listOf(view) +
        if (view is ViewGroup) (0 until view.childCount).flatMap { descendants(view.getChildAt(it)) } else emptyList()

    private fun measureLayout(panel: ImeTypingPanel, widthPx: Int) {
        panel.measure(
            View.MeasureSpec.makeMeasureSpec(widthPx, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(840, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, widthPx, 840)
    }

    private fun texts(view: View): List<String> =
        descendants(view).filterIsInstance<TextView>().map { it.text.toString() }

    @Test fun normalNineKeyRailsNarrowedToTwentyOnePercent() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Normal)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        measureLayout(panel, 1080)
        val space = panel.findViewWithTag<View>("ime-t9-space")
        assertNotNull("normal T9 space must exist", space)
        // 21% rail on 1080px ≈ 227px; middle key (58%/3) ≈ 209px.
        assertTrue("space width ${space.width}", space.width in 180..240)
        assertNull(panel.findViewWithTag<View>("ime-t9-split"))
    }

    @Test fun thumbSplitroutesChineseLeftDigitsRightWithSwap() {
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            { actions += it }, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Split)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        measureLayout(panel, 1080)
        val split = panel.findViewWithTag<View>("ime-t9-split")
        assertNotNull("thumb T9 split row must be routed", split)
        assertNotNull(panel.findViewWithTag<View>("ime-t9-swap"))
        assertNotNull(panel.findViewWithTag<View>("ime-t9-space"))
        // Chinese keys (2 ABC) and digit keys (1) both present.
        val labels = descendants(split).filter { it.tag?.toString()?.startsWith("ime-key-") == true }
            .mapNotNull { (it as? android.widget.TextView)?.text?.toString() }
        assertTrue("ABC key present: $labels", labels.any { it.contains("ABC") })
        assertTrue("digit 1 present: $labels", labels.any { it.trim() == "1" })
        // Swap flips the halves: digit pad moves to the left half tags stay.
        val swap = panel.findViewWithTag<View>("ime-t9-swap")!!
        swap.performClick()
        measureLayout(panel, 1080)
        assertNotNull(panel.findViewWithTag<View>("ime-t9-split"))
    }

    @Test fun thumbSplitMatchesXiaoyiReferenceLayout() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Split)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        measureLayout(panel, 1080)
        val split = panel.findViewWithTag<ViewGroup>("ime-t9-split")!!
        val order = (0 until split.childCount).map { split.getChildAt(it).tag.toString() }
        assertEquals(listOf("ime-t9-punctuation", "ime-t9-digits", "ime-t9-swap-gap", "ime-t9-pinyin", "ime-t9-actions"), order)
        assertTrue((0 until split.childCount - 1).all { split.getChildAt(it).left < split.getChildAt(it + 1).left })

        // Left: punctuation rail ，。？！ with 符号 below, plus numeric keypad 1-9 / 0.
        val punctuation = panel.findViewWithTag<View>("ime-t9-punctuation")!!
        assertEquals(listOf("，", "。", "？", "！", "符号"), texts(punctuation))
        val symbols = panel.findViewWithTag<View>("ime-t9-symbols")!!
        val marksRail = (punctuation as ViewGroup).getChildAt(0)
        assertTrue("符号 must sit below the punctuation rail", symbols.top >= marksRail.bottom)
        for (n in 0..9) assertNotNull("numeric key $n", panel.findViewWithTag<View>("ime-key-t9-digit-$n"))

        // Right: nine-key pinyin pad plus 0空格 / . / 表情.
        val pinyin = panel.findViewWithTag<View>("ime-t9-pinyin")!!
        val pinyinLabels = texts(pinyin)
        for (label in listOf("分词", "ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ", "空格", "。", "表情")) {
            assertTrue("missing $label in $pinyinLabels", pinyinLabels.contains(label))
        }
        assertNotNull(panel.findViewWithTag<View>("ime-t9-space"))
        assertNotNull(panel.findViewWithTag<View>("ime-t9-emoji"))
        for (digit in 2..9) {
            val group = ImeChineseCodes.groups[digit - 2].lowercase()
            assertNotNull("missing pinyin key $digit $group", panel.findViewWithTag<View>("ime-key-t9-$digit $group"))
        }

        // Far right: 退格 / 清空 / 换行, with 换行 spanning two rows.
        val actions = panel.findViewWithTag<ViewGroup>("ime-t9-actions")!!
        assertEquals(3, actions.childCount)
        assertEquals("ime-t9-delete", actions.getChildAt(0).tag.toString())
        assertEquals("ime-t9-clear", actions.getChildAt(1).tag.toString())
        assertEquals("ime-t9-enter", actions.getChildAt(2).tag.toString())
        assertEquals(listOf("⌫", "清空", "换行"), (0 until actions.childCount).map { (actions.getChildAt(it) as TextView).text.toString() })
        assertTrue("换行 must span two rows: delete=${actions.getChildAt(0).height} enter=${actions.getChildAt(2).height}",
            actions.getChildAt(2).height > actions.getChildAt(0).height * 1.5f)
    }

    @Test fun thumbSplitRightBottomRowAlignsWithNineKeyColumns() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Split)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        measureLayout(panel, 1080)
        val pinyin = panel.findViewWithTag<ViewGroup>("ime-t9-pinyin")!!
        val rows = (0 until pinyin.childCount).map { pinyin.getChildAt(it) as ViewGroup }
        assertEquals(4, rows.size)
        val columns = rows.map { row -> (0 until row.childCount).map { row.getChildAt(it) } }
        for (c in 0..2) {
            val reference = columns[0][c]
            for (r in 1..3) {
                val key = columns[r][c]
                assertEquals("col $c row $r left", reference.left, key.left)
                assertEquals("col $c row $r right", reference.right, key.right)
                assertEquals("col $c row $r width", reference.width, key.width)
            }
        }
        assertEquals("空格", (columns[3][0] as TextView).text.toString())
        assertEquals("。", (columns[3][1] as TextView).text.toString())
        assertEquals("表情", (columns[3][2] as TextView).text.toString())
    }

    @Test fun thumbSplitLeftBottomRowHasLanguageSystemAndZero() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val actions = mutableListOf<ImeKeyAction>()
            var system = 0
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c),
                { actions += it }, {}, { false }, {}, onSystemInputMethod = { system++ })
            c.setContentView(panel)
            panel.setKeyboardForm(ImeKeyboardForm.Split)
            panel.showLocalChinese("pinyin9", emptyList()) {}
            measureLayout(panel, 1080)
            val lang = panel.findViewWithTag<View>("ime-t9-language")!!
            val systemKey = panel.findViewWithTag<View>("ime-t9-system")!!
            val zero = panel.findViewWithTag<View>("ime-key-t9-digit-0")!!
            val nine = panel.findViewWithTag<View>("ime-key-t9-digit-9")!!
            val seven = panel.findViewWithTag<View>("ime-key-t9-digit-7")!!
            assertTrue("language left of system left of 0", lang.left < systemKey.left && systemKey.left < zero.left)
            assertEquals("0 aligns under 9", nine.left, zero.left)
            assertEquals(nine.right, zero.right)
            assertEquals("language aligns under 7", seven.left, lang.left)
            lang.performClick()
            systemKey.performClick()
            assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Language), actions)
            assertEquals(1, system)
        }
    }

    @Test fun thumbSplitSwapFlipsMiddlePadsAndKeepsSideRails() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val actions = mutableListOf<ImeKeyAction>()
            var cleared = 0
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c),
                { actions += it }, {}, { false }, {}, onClearPreedit = { cleared++ })
            c.setContentView(panel)
            panel.setKeyboardForm(ImeKeyboardForm.Split)
            panel.showLocalChinese("pinyin9", emptyList()) {}
            measureLayout(panel, 1080)
            val split = panel.findViewWithTag<ViewGroup>("ime-t9-split")!!
            assertEquals(listOf("ime-t9-punctuation", "ime-t9-digits", "ime-t9-swap-gap", "ime-t9-pinyin", "ime-t9-actions"),
                (0 until split.childCount).map { split.getChildAt(it).tag.toString() })
            val punctuationLeft = split.getChildAt(0).left
            val actionsLeft = split.getChildAt(4).left
            val digitsLeft = split.getChildAt(1).left
            val pinyinLeft = split.getChildAt(3).left
            assertTrue(digitsLeft < pinyinLeft)

            panel.findViewWithTag<View>("ime-t9-swap")!!.performClick()
            measureLayout(panel, 1080)
            val swapped = panel.findViewWithTag<ViewGroup>("ime-t9-split")!!
            assertEquals(listOf("ime-t9-punctuation", "ime-t9-pinyin", "ime-t9-swap-gap", "ime-t9-digits", "ime-t9-actions"),
                (0 until swapped.childCount).map { swapped.getChildAt(it).tag.toString() })
            assertEquals("punctuation rail stays in place", punctuationLeft, swapped.getChildAt(0).left)
            assertEquals("action rail stays in place", actionsLeft, swapped.getChildAt(4).left)
            assertEquals("pinyin pad moves to the digit side", digitsLeft, swapped.getChildAt(1).left)
            assertEquals("digit pad moves to the pinyin side", pinyinLeft, swapped.getChildAt(3).left)

            panel.findViewWithTag<View>("ime-key-t9-digit-1")!!.performClick()
            panel.findViewWithTag<View>("ime-key-t9-2 abc")!!.performClick()
            panel.findViewWithTag<View>("ime-t9-clear")!!.performClick()
            panel.findViewWithTag<View>("ime-t9-enter")!!.performClick()
            assertEquals(listOf<ImeKeyAction>(
                ImeKeyAction.Text("1", literalDecimal = true),
                ImeKeyAction.Text("2"),
                ImeKeyAction.Enter,
            ), actions)
            assertEquals(1, cleared)
            panel.findViewWithTag<View>("ime-t9-emoji")!!.performClick()
            assertNotNull("emoji key opens the local emoji panel", panel.findViewWithTag<View>("ime-kaomoji-panel"))
        }
    }

    @Test fun thumbSplitDigitKeysUseWhiteKeyBackgroundLikePinyinKeys() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Split)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        measureLayout(panel, 1080)
        val palette = ImePalette.resolve(false)
        fun fillColor(view: View): Int {
            val bitmap = Bitmap.createBitmap(view.width.coerceAtLeast(1), view.height.coerceAtLeast(1), Bitmap.Config.ARGB_8888)
            view.draw(Canvas(bitmap))
            val color = bitmap.getPixel((view.width * 0.12f).toInt().coerceAtLeast(1), (view.height * 0.5f).toInt())
            bitmap.recycle()
            return color
        }
        val pinyinColor = fillColor(panel.findViewWithTag<View>("ime-key-t9-2 abc")!!)
        assertEquals("pinyin key uses palette.key", palette.key, pinyinColor)
        assertNotEquals("pinyin key must be white, not gray auxiliary", palette.auxiliary, pinyinColor)
        for (n in 0..9) {
            val color = fillColor(panel.findViewWithTag<View>("ime-key-t9-digit-$n")!!)
            assertEquals("digit $n must match pinyin key background", pinyinColor, color)
            assertNotEquals("digit $n must not be gray auxiliary", palette.auxiliary, color)
            assertEquals("digit $n background is palette.key", palette.key, color)
        }
    }

    @Test fun thumbSplitCandidatesStayVisibleAndClickable() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val clicked = mutableListOf<String>()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, { false }, {})
            c.setContentView(panel)
            panel.setKeyboardForm(ImeKeyboardForm.Split)
            panel.showLocalChinese("pinyin9", emptyList()) {}
            panel.submitCandidates(listOf(
                ImeTypingPanel.Candidate("你好", { clicked += "你好" }),
                ImeTypingPanel.Candidate("拟好", { clicked += "拟好" }),
            ), "64", displayFrame = true)
            measureLayout(panel, 1080)
            val strip = panel.findViewWithTag<View>("ime-candidate-strip")
            assertEquals(View.VISIBLE, strip.visibility)
            val first = panel.findViewWithTag<TextView>("ime-cand-0")
            val second = panel.findViewWithTag<TextView>("ime-cand-1")
            assertEquals("你好", first.text.toString())
            assertEquals("拟好", second.text.toString())
            first.performClick()
            second.performClick()
            assertEquals(listOf("你好", "拟好"), clicked)
            assertNotNull("thumb T9 board remains rendered under the candidate strip",
                panel.findViewWithTag<View>("ime-t9-split"))
        }
    }

    @Test fun narrowScreenThumbSplitFits() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Split)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        // ~360dp wide phone in px at density 1 for determinism: use 720px.
        measureLayout(panel, 720)
        val split = panel.findViewWithTag<View>("ime-t9-split")
        assertNotNull(split)
        val keys = descendants(split).filter { it.tag?.toString()?.startsWith("ime-key-") == true }
        assertTrue(keys.isNotEmpty())
        for (key in keys) {
            assertTrue("${key.tag} fits: ${key.left}..${key.right}", key.left >= 0 && key.right <= 720)
            assertTrue("${key.tag} has size", key.width > 0)
        }
    }

    @Test fun strokePanelWildcardIsGlyphKey() {
        val panel = ImeStrokePanel(context, ImePalette.resolve(false), View(context), false, {}, {}, {}) 
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(840, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 840)
        val wild = panel.findViewWithTag<View>("ime-stroke-key-6")
        assertNotNull("stroke wildcard key must exist", wild)
        assertEquals("*", (wild as android.widget.TextView).text.toString())
    }
}
