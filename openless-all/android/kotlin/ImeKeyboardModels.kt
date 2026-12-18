package com.openless.app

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
            // Xiaoyi-style bottom row: left-to-right 符号 → 中/英 → 键盘模式/形态切换,
            // punctuation flanks the space bar, 123 sits immediately left of Enter.
            add(ImeKeySpec("mode_symbols", "符", ImeKeyAction.ToggleSymbols, weight = 1f, auxiliary = true))
            add(ImeKeySpec("language", if (language == ImeTypingLanguage.PINYIN) "中" else "EN", ImeKeyAction.Language, weight = 1.1f, auxiliary = true))
            add(ImeKeySpec("mode_form", "⌨", ImeKeyAction.ShowKeyboardModes, weight = 1f, auxiliary = true))
            val comma = if (language == ImeTypingLanguage.PINYIN) "，" else ","
            val period = if (language == ImeTypingLanguage.PINYIN) "。" else "."
            add(ImeKeySpec("bottom_comma", comma, ImeKeyAction.Text(comma), weight = 1f))
            // Extra mode key joins the row, so widen Space to keep its share
            // of the row (≈30%) instead of squeezing the thumb target.
            add(ImeKeySpec("space", "Space", ImeKeyAction.Space, weight = 3.4f))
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
    val dark: Boolean get() = surface == 0xFF202020.toInt()
    val gradientEnd: Int get() = if (dark) surface else 0xFFD7D9DD.toInt()
    val candidateEnd: Int get() = if (dark) surface else 0xFFE1E3E8.toInt()
    val secondaryLabel: Int get() = if (dark) 0x4DFFFFFF else 0x4D000000
    fun shadow(auxiliary: Boolean, highlighted: Boolean = false): Int = when {
        highlighted && dark -> 0x3FFFFFFF
        dark -> 0x8C000000.toInt()
        auxiliary || highlighted -> 0x3F000000
        else -> 0x26000000
    }
    fun border(auxiliary: Boolean): Int = if (dark) {
        if (auxiliary) 0x0DFFFFFF else 0x1AFFFFFF
    } else if (auxiliary) 0x0D000000 else 0x1A000000
    // Design-space values use independent width/height channels, never fixed dp.
    fun keyRadius(widthPx: Float, heightPx: Float): Float = kotlin.math.round(16f * minOf(widthPx / 1080f, heightPx / 628f))

    companion object {
        fun resolve(dark: Boolean): ImePalette = ImeSemanticTokens.resolve(dark).palette
        internal fun base(dark: Boolean): ImePalette = if (dark) {
            ImePalette(
                surface = 0xFF202020L.toInt(),
                key = 0xFF5F5F5FL.toInt(),
                auxiliary = 0xFF414141L.toInt(),
                accent = 0xFF23C891L.toInt(),
                text = 0xE6FFFFFFL.toInt(),
                secondaryText = 0x66FFFFFFL.toInt(),
                separator = 0x1AFFFFFFL.toInt(),
                pressed = 0xFF414141L.toInt(),
                error = 0xFFFF453AL.toInt(),
            )
        } else {
            ImePalette(
                surface = 0xFFDADCE0L.toInt(),
                key = 0xFFFCFDFDL.toInt(),
                auxiliary = 0xFFBEC1C6L.toInt(),
                accent = 0xFF1CC58EL.toInt(),
                text = 0xE6000000L.toInt(),
                secondaryText = 0x66000000L.toInt(),
                separator = 0x1A000000L.toInt(),
                pressed = 0xFFB5BAC2L.toInt(),
                error = 0xFFD70015L.toInt(),
            )
        }
    }
}
