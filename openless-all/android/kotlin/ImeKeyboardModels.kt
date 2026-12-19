package com.openless.app

import android.content.Context
import android.view.View
import android.view.ViewGroup

/**
 * Five equal columns by four equal rows with a trailing-right/bottom merged
 * cell supported through [rowSpan]. Used by the T9 and stroke key surfaces so
 * the bottom row, side rails and the merged Enter stay pixel-aligned.
 */
internal class ImeFiveColumnBoard(context: Context) : ViewGroup(context) {
    private data class Slot(val view: View, val col: Int, val row: Int, val rowSpan: Int = 1)
    private val slots = mutableListOf<Slot>()

    init { tag = "ime-five-column-board" }

    fun addSlot(view: View, col: Int, row: Int, rowSpan: Int = 1) {
        slots.add(Slot(view, col, row, rowSpan))
        addView(view)
    }

    private fun gapPx(): Float = maxOf(3f * resources.displayMetrics.density, width / 150f)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        val h = MeasureSpec.getSize(heightMeasureSpec)
        val gap = maxOf(3f * resources.displayMetrics.density, w / 150f)
        val unitW = w / 5f
        val unitH = h / 4f
        slots.forEach { slot ->
            val cw = (unitW - gap).toInt().coerceAtLeast(1)
            val ch = (unitH * slot.rowSpan - gap).toInt().coerceAtLeast(1)
            slot.view.measure(
                MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(ch, MeasureSpec.EXACTLY),
            )
        }
        setMeasuredDimension(w, h)
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val gap = gapPx()
        val unitW = width / 5f
        val unitH = height / 4f
        slots.forEach { slot ->
            val left = (slot.col * unitW + gap / 2f).toInt()
            val right = ((slot.col + 1) * unitW - gap / 2f).toInt().coerceAtLeast(left + 1)
            val top = (slot.row * unitH + gap / 2f).toInt()
            val bottom = ((slot.row + slot.rowSpan) * unitH - gap / 2f).toInt().coerceAtLeast(top + 1)
            slot.view.layout(left, top, right, bottom)
        }
    }
}

// Pure keyboard layout and theme models for the IME presentation layer.

internal enum class ImeKeyboardLayer { LETTERS, NUMBERS, SYMBOLS }

internal enum class ImeLetterCase { LOWER, SHIFT, CAPS_LOCK }

internal enum class ImeTypingLanguage { ENGLISH, PINYIN }

internal sealed class ImeKeyAction {
    data class Text(val value: String, val literalDecimal: Boolean = false) : ImeKeyAction()
    data object Shift : ImeKeyAction()
    data object Backspace : ImeKeyAction()
    data object Space : ImeKeyAction()
    data object Language : ImeKeyAction()
    data object ToggleNumbers : ImeKeyAction()
    data object ToggleSymbols : ImeKeyAction()
    /** Opens the compact keyboard-mode/form popup anchored to the bottom row. */
    data object ShowKeyboardModes : ImeKeyAction()
    data object Enter : ImeKeyAction()
}

internal data class ImeKeySpec(
    val id: String,
    val label: String,
    val action: ImeKeyAction,
    val weight: Float = 1f,
    val secondary: String? = null,
    val auxiliary: Boolean = false,
    // LOWER and SHIFT share a label, but require different key redraws.
    val shiftCase: ImeLetterCase = ImeLetterCase.LOWER,
)

internal object ImeKeyboardLayouts {
    private const val SHIFT_WEIGHT = 1.5f
    private const val BACKSPACE_WEIGHT = 1.5f
    private const val ROW_TOGGLE_WEIGHT = 1.5f

    private val LETTER_ROW_1 = listOf("q", "w", "e", "r", "t", "y", "u", "i", "o", "p")
    private val LETTER_ROW_1_SECONDARY = listOf("1", "2", "3", "4", "5", "6", "7", "8", "9", "0")
    private val LETTER_ROW_2 = listOf("a", "s", "d", "f", "g", "h", "j", "k", "l")
    private val LETTER_ROW_2_SECONDARY = listOf("~", "@", "#", "!", "%", "&", "*", "(", ")")
    private val LETTER_ROW_3 = listOf("z", "x", "c", "v", "b", "n", "m")
    private val LETTER_ROW_3_SECONDARY = listOf("'", "/", "-", "_", ":", ";", "?")

    private val NUMBER_ROW_3 = listOf("。", "，", "、", "?", "!", ".")
    private val SYMBOL_ROW_1 = listOf("_", "—", ";", "|", "%", "+", "-", "×", "÷", "=")
    private val SYMBOL_ROW_2 = listOf("【", "】", "{", "}", "《", "》", "#", "$", "&", "·")
    private val SYMBOL_ROW_3 = listOf("「", "」", "<", ">", "^", "*")

    fun rows(
        layer: ImeKeyboardLayer,
        language: ImeTypingLanguage,
        letterCase: ImeLetterCase,
        enterLabel: String,
        composing: Boolean = false,
    ): List<List<ImeKeySpec>> {
        val content = when (layer) {
            ImeKeyboardLayer.LETTERS -> lettersRows(letterCase, language, composing)
            ImeKeyboardLayer.NUMBERS -> numbersRows(enterLabel)
            ImeKeyboardLayer.SYMBOLS -> symbolsRows()
        }
        return when (layer) {
            ImeKeyboardLayer.SYMBOLS -> symbolPage("常用")
            ImeKeyboardLayer.NUMBERS -> content
            else -> content + listOf(bottomRow(layer, language, enterLabel))
        }
    }

    val symbolCategories = listOf("常用", "中", "英", "括号", "货币", "数学", "拼音", "日文")

    fun symbolPage(category: String): List<List<ImeKeySpec>> {
        val defaults = symbolsRows()
        val values = when (category) {
            "中" -> "， 。 、 ； ： ？ ！ … — · “ ” ‘ ’ （ ） 【 】 《 》 「 」 『 』 ﹏ ～".split(' ')
            "英" -> listOf(",", ".", "/", ";", ":", "?", "!", "'", "\"", "`", "~", "@", "#", "$", "%", "&", "*", "_", "-", "\\", "|", "(", ")", "[", "]", "{")
            "括号" -> "（ ） 【 】 《 》 「 」 『 』 ﹙ ﹚ ﹛ ﹜ 〔 〕 〈 〉 〖 〗 [ ] { } < >".split(' ')
            "货币" -> "¥ $ € £ ¢ ₩ ₽ ₹ ₫ ฿ ₱ ₺ ₴ ₦ ₲ ₡ ₵ ₭ ₮ ₸ ¤ ￥ ＄ ￡ ￠ ₿".split(' ')
            "数学" -> "+ − × ÷ = ≠ ≈ ≤ ≥ ± ∞ √ ∑ ∏ ∫ ∂ ∆ π ° ‰ ½ ¼ ¾ ² ³ %".split(' ')
            "拼音" -> "ā á ǎ à ē é ě è ī í ǐ ì ō ó ǒ ò ū ú ǔ ù ǖ ǘ ǚ ǜ ü ê".split(' ')
            "日文" -> "あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の ん".split(' ')
            else -> emptyList()
        }
        val content = if (values.isEmpty()) defaults else values.chunked(10).take(3).mapIndexed { row, chunk ->
            val keys = chunk.mapIndexed { column, value -> ImeKeySpec("symbol_page_${row}_$column", value, ImeKeyAction.Text(value)) }
            if (row == 2) listOf(ImeKeySpec("mode_numbers_row3", "123", ImeKeyAction.ToggleSymbols, weight = ROW_TOGGLE_WEIGHT, auxiliary = true)) + keys + backspaceKey() else keys
        }
        val categories = listOf(ImeKeySpec("mode_numbers", "←", ImeKeyAction.ToggleNumbers, weight = 1.35f)) + symbolCategories.mapIndexed { index, title ->
            ImeKeySpec("symbol_category_$index", when(title) { "常用" -> "◷"; "括号" -> "{}"; "货币" -> "$¥"; "数学" -> "+−"; "拼音" -> "ǎ"; "日文" -> "あ"; else -> title }, ImeKeyAction.ToggleSymbols)
        }
        return content + listOf(categories)
    }

    private fun lettersRows(letterCase: ImeLetterCase, language:ImeTypingLanguage, composing: Boolean): List<List<ImeKeySpec>> {
        val upper = language == ImeTypingLanguage.PINYIN || letterCase != ImeLetterCase.LOWER
        val row1 = LETTER_ROW_1.mapIndexed { index, key ->
            letterKey("letters_r1_c${index + 1}", key, upper, LETTER_ROW_1_SECONDARY[index])
        }
        val row2 = LETTER_ROW_2.mapIndexed { index, key ->
            letterKey("letters_r2_c${index + 1}", key, upper, LETTER_ROW_2_SECONDARY[index])
        }
        val row3 = buildList {
            add(
                ImeKeySpec(
                    id = if(language == ImeTypingLanguage.PINYIN && composing) "syllable_separator" else "shift",
                    label = if(language == ImeTypingLanguage.PINYIN && composing) "分词" else if (letterCase == ImeLetterCase.CAPS_LOCK) "⇪" else "⇧",
                    action = if(language == ImeTypingLanguage.PINYIN && composing) ImeKeyAction.Text("'") else ImeKeyAction.Shift,
                    weight = SHIFT_WEIGHT,
                    shiftCase = if (language == ImeTypingLanguage.PINYIN && composing) ImeLetterCase.LOWER else letterCase,
                    auxiliary = true,
                ),
            )
            LETTER_ROW_3.forEachIndexed { index, key ->
                add(letterKey("letters_r3_c${index + 1}", key, upper, LETTER_ROW_3_SECONDARY[index]))
            }
            add(backspaceKey())
        }
        return listOf(row1, row2, row3).map { row -> row.map { key ->
            if (language == ImeTypingLanguage.PINYIN && key.id.startsWith("letters_"))
                key.copy(action = ImeKeyAction.Text(key.label.lowercase())) else key
        } }
    }

    private fun numbersRows(enterLabel: String): List<List<ImeKeySpec>> = listOf(
        listOf(numericSymbol("+"), numericDigit("1"), numericDigit("2"), numericDigit("3"), backspaceKey().copy(label = "删除", weight = 1f)),
        listOf(numericSymbol("-"), numericDigit("4"), numericDigit("5"), numericDigit("6"), numericSymbol("@")),
        listOf(numericSymbol("*"), numericDigit("7"), numericDigit("8"), numericDigit("9"), numericSymbol(".")),
        listOf(numericSymbol("/")),
        listOf(ImeKeySpec("mode_symbols", "符号", ImeKeyAction.ToggleSymbols, auxiliary = true),
            ImeKeySpec("space", "空格", ImeKeyAction.Space), numericDigit("0"),
            ImeKeySpec("mode_numbers", "返回", ImeKeyAction.ToggleNumbers, auxiliary = true),
            ImeKeySpec("enter", "回车", ImeKeyAction.Enter)),
    )

    private fun numericDigit(value: String) = ImeKeySpec("number_$value", value, ImeKeyAction.Text(value))
    private fun numericSymbol(value: String) = ImeKeySpec("numeric_symbol_$value", value, ImeKeyAction.Text(value, literalDecimal = value == "."), auxiliary = true)

    private fun symbolsRows(): List<List<ImeKeySpec>> {
        val row1 = SYMBOL_ROW_1.mapIndexed { index, value ->
            ImeKeySpec(id = "symbols_r1_c${index + 1}", label = value, action = ImeKeyAction.Text(value))
        }
        val row2 = SYMBOL_ROW_2.mapIndexed { index, value ->
            ImeKeySpec(id = "symbols_r2_c${index + 1}", label = value, action = ImeKeyAction.Text(value))
        }
        val row3 = buildList {
            add(
                ImeKeySpec(
                    id = "mode_numbers_row3",
                    label = "123",
                    action = ImeKeyAction.ToggleSymbols,
                    weight = ROW_TOGGLE_WEIGHT,
                    auxiliary = true,
                ),
            )
            addAll(numberActionKeys(SYMBOL_ROW_3))
            add(backspaceKey())
        }
        return listOf(row1, row2, row3)
    }

    private fun numberActionKeys(values: List<String> = NUMBER_ROW_3): List<ImeKeySpec> = values.mapIndexed { index, value ->
        ImeKeySpec(
            id = "punct_r3_c${index + 1}",
            label = value,
            action = ImeKeyAction.Text(value),
        )
    }

    private fun bottomRow(
        layer: ImeKeyboardLayer,
        language: ImeTypingLanguage,
        enterLabel: String,
    ): List<ImeKeySpec> = buildList {
        if (layer == ImeKeyboardLayer.LETTERS) {
            // Xiaoyi-style bottom row with the language key merged with the
            // keyboard-mode/form switch: short tap toggles 中/英, long press
            // opens the compact mode popup. Punctuation flanks Space, then
            // 123 immediately left of Enter. Space runs slightly narrower
            // (3.4 -> 3.0) so the flanking keys breathe instead of crowding.
            add(ImeKeySpec("mode_symbols", "符", ImeKeyAction.ToggleSymbols, weight = 1f, auxiliary = true))
            add(ImeKeySpec("language", if (language == ImeTypingLanguage.PINYIN) "中" else "EN", ImeKeyAction.Language, weight = 1.1f, auxiliary = true))
            val comma = if (language == ImeTypingLanguage.PINYIN) "，" else ","
            val period = if (language == ImeTypingLanguage.PINYIN) "。" else "."
            add(ImeKeySpec("bottom_comma", comma, ImeKeyAction.Text(comma), weight = 1f))
            add(ImeKeySpec("space", "Space", ImeKeyAction.Space, weight = 3.0f))
            add(ImeKeySpec("bottom_period", period, ImeKeyAction.Text(period), weight = 1f))
            add(ImeKeySpec("mode_numbers", "123", ImeKeyAction.ToggleNumbers, weight = 1f, auxiliary = true))
            add(ImeKeySpec("enter", enterLabel, ImeKeyAction.Enter, weight = 1.6f))
            return@buildList
        }
        add(ImeKeySpec("mode_numbers", "←", ImeKeyAction.ToggleNumbers, weight = 1.4f, auxiliary = true))
        // UI-only panel navigation is intercepted by KeyGrid, never committed as text.
        add(ImeKeySpec("numeric_emoji", "☺", ImeKeyAction.ToggleSymbols, auxiliary = true))
        add(ImeKeySpec("language", if (language == ImeTypingLanguage.PINYIN) "中" else "EN", ImeKeyAction.Language))
        add(ImeKeySpec("space", "Space", ImeKeyAction.Space, weight = 3f))
        add(ImeKeySpec("enter", enterLabel, ImeKeyAction.Enter, weight = 1.6f))
    }

    private fun letterKey(
        id: String,
        key: String,
        upper: Boolean,
        secondary: String?,
    ): ImeKeySpec {
        val value = if (upper) key.uppercase() else key
        return ImeKeySpec(
            id = id,
            label = value,
            action = ImeKeyAction.Text(value),
            secondary = secondary,
        )
    }

    private fun backspaceKey(): ImeKeySpec = ImeKeySpec(
        id = "backspace",
        label = "⌫",
        action = ImeKeyAction.Backspace,
        weight = BACKSPACE_WEIGHT,
        auxiliary = true,
    )
}

/** Opaque ARGB semantic palette for the keyboard UI. */
internal data class ImePalette(
    val surface: Int,
    val key: Int,
    val auxiliary: Int,
    val accent: Int,
    val text: Int,
    val secondaryText: Int,
    val separator: Int,
    val pressed: Int,
    val error: Int,
) {
    val dark: Boolean get() = surface == 0xFF1D1D20.toInt()
    val gradientEnd: Int get() = if (dark) surface else 0xFFC9CCD1.toInt()
    val candidateEnd: Int get() = if (dark) surface else 0xFFD8DAE0.toInt()
    val secondaryLabel: Int get() = if (dark) 0x4DFFFFFF else 0x4D000000
    fun shadow(auxiliary: Boolean, highlighted: Boolean = false): Int = when {
        highlighted && dark -> 0x4DFFFFFF
        dark -> 0xA6000000.toInt()
        auxiliary || highlighted -> 0x59000000
        else -> 0x38000000
    }
    fun border(auxiliary: Boolean): Int = if (dark) {
        if (auxiliary) 0x14FFFFFF else 0x26FFFFFF
    } else if (auxiliary) 0x14000000 else 0x26000000
    // Design-space values use independent width/height channels, never fixed dp.
    fun keyRadius(widthPx: Float, heightPx: Float): Float = kotlin.math.round(16f * minOf(widthPx / 1080f, heightPx / 628f))

    companion object {
        fun resolve(dark: Boolean): ImePalette = ImeSemanticTokens.resolve(dark).palette
        internal fun base(dark: Boolean): ImePalette = if (dark) {
            ImePalette(
                surface = 0xFF1D1D20L.toInt(),
                key = 0xFF626268L.toInt(),
                auxiliary = 0xFF3A3A3FL.toInt(),
                accent = 0xFF23C891L.toInt(),
                text = 0xE6FFFFFFL.toInt(),
                secondaryText = 0x73FFFFFFL.toInt(),
                separator = 0x26FFFFFFL.toInt(),
                pressed = 0xFF343438L.toInt(),
                error = 0xFFFF453AL.toInt(),
            )
        } else {
            ImePalette(
                surface = 0xFFD3D5DAL.toInt(),
                key = 0xFFFFFFFFL.toInt(),
                auxiliary = 0xFFB2B6BDL.toInt(),
                accent = 0xFF1CC58EL.toInt(),
                text = 0xE6000000L.toInt(),
                secondaryText = 0x73000000L.toInt(),
                separator = 0x26000000L.toInt(),
                pressed = 0xFFA5AAB3L.toInt(),
                error = 0xFFD70015L.toInt(),
            )
        }
    }
}
