package com.openless.app

// Pure keyboard layout and theme models for the IME presentation layer.

internal enum class ImeKeyboardLayer { LETTERS, NUMBERS, SYMBOLS }

internal enum class ImeLetterCase { LOWER, SHIFT, CAPS_LOCK }

internal enum class ImeTypingLanguage { ENGLISH, PINYIN }

internal sealed class ImeKeyAction {
    data class Text(val value: String) : ImeKeyAction()
    data object Shift : ImeKeyAction()
    data object Backspace : ImeKeyAction()
    data object Space : ImeKeyAction()
    data object Language : ImeKeyAction()
    data object ToggleNumbers : ImeKeyAction()
    data object ToggleSymbols : ImeKeyAction()
    data object Enter : ImeKeyAction()
}

internal data class ImeKeySpec(
    val id: String,
    val label: String,
    val action: ImeKeyAction,
    val weight: Float = 1f,
    val secondary: String? = null,
    val auxiliary: Boolean = false,
)

internal object ImeKeyboardLayouts {
    private const val SHIFT_WEIGHT = 1.5f
    private const val BACKSPACE_WEIGHT = 1.5f
    private const val ROW_TOGGLE_WEIGHT = 1.5f
    private const val BOTTOM_MODE_WEIGHT = 1.3f
    private const val LANGUAGE_WEIGHT = 1.1f
    private const val BOTTOM_PUNCT_WEIGHT = 0.9f
    private const val SPACE_WEIGHT = 3.5f
    private const val SPACE_WIDE_WEIGHT = 4.6f
    private const val ENTER_WEIGHT = 1.8f

    private val LETTER_ROW_1 = listOf("q", "w", "e", "r", "t", "y", "u", "i", "o", "p")
    private val LETTER_ROW_1_SECONDARY = listOf("1", "2", "3", "4", "5", "6", "7", "8", "9", "0")
    private val LETTER_ROW_2 = listOf("a", "s", "d", "f", "g", "h", "j", "k", "l")
    private val LETTER_ROW_2_SECONDARY = listOf("~", "@", "#", "!", "%", "&", "*", "(", ")")
    private val LETTER_ROW_3 = listOf("z", "x", "c", "v", "b", "n", "m")
    private val LETTER_ROW_3_SECONDARY = listOf("'", "/", "-", "_", ":", ";", "?")

    private val NUMBER_ROW_1 = listOf("1", "2", "3", "4", "5", "6", "7", "8", "9", "0")
    private val NUMBER_ROW_2 = listOf("-", "/", ":", ";", "(", ")", "$", "&", "@", "\"")
    private val NUMBER_ROW_3 = listOf(".", ",", "?", "!", "'")
    private val SYMBOL_ROW_1 = listOf("[", "]", "{", "}", "#", "%", "^", "*", "+", "=")
    private val SYMBOL_ROW_2 = listOf("_", "\\", "|", "~", "<", ">", "€", "£", "¥", "•")
    private val SYMBOL_ROW_3 = listOf(".", ",", "?", "!", "'")

    fun rows(
        layer: ImeKeyboardLayer,
        language: ImeTypingLanguage,
        letterCase: ImeLetterCase,
        enterLabel: String,
    ): List<List<ImeKeySpec>> {
        val content = when (layer) {
            ImeKeyboardLayer.LETTERS -> lettersRows(letterCase)
            ImeKeyboardLayer.NUMBERS -> numbersRows()
            ImeKeyboardLayer.SYMBOLS -> symbolsRows()
        }
        return content + listOf(bottomRow(layer, language, enterLabel))
    }

    private fun lettersRows(letterCase: ImeLetterCase): List<List<ImeKeySpec>> {
        val upper = letterCase != ImeLetterCase.LOWER
        val row1 = LETTER_ROW_1.mapIndexed { index, key ->
            letterKey("letters_r1_c${index + 1}", key, upper, LETTER_ROW_1_SECONDARY[index])
        }
        val row2 = LETTER_ROW_2.mapIndexed { index, key ->
            letterKey("letters_r2_c${index + 1}", key, upper, LETTER_ROW_2_SECONDARY[index])
        }
        val row3 = buildList {
            add(
                ImeKeySpec(
                    id = "shift",
                    label = if (letterCase == ImeLetterCase.CAPS_LOCK) "⇪" else "⇧",
                    action = ImeKeyAction.Shift,
                    weight = SHIFT_WEIGHT,
                    auxiliary = true,
                ),
            )
            LETTER_ROW_3.forEachIndexed { index, key ->
                add(letterKey("letters_r3_c${index + 1}", key, upper, LETTER_ROW_3_SECONDARY[index]))
            }
            add(backspaceKey())
        }
        return listOf(row1, row2, row3)
    }

    private fun numbersRows(): List<List<ImeKeySpec>> {
        val row1 = NUMBER_ROW_1.mapIndexed { index, value ->
            ImeKeySpec(id = "numbers_r1_c${index + 1}", label = value, action = ImeKeyAction.Text(value))
        }
        val row2 = NUMBER_ROW_2.mapIndexed { index, value ->
            ImeKeySpec(id = "numbers_r2_c${index + 1}", label = value, action = ImeKeyAction.Text(value))
        }
        val row3 = buildList {
            add(
                ImeKeySpec(
                    id = "mode_symbols",
                    label = "#+=",
                    action = ImeKeyAction.ToggleSymbols,
                    weight = ROW_TOGGLE_WEIGHT,
                    auxiliary = true,
                ),
            )
            addAll(numberActionKeys())
            add(backspaceKey())
        }
        return listOf(row1, row2, row3)
    }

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
            addAll(numberActionKeys())
            add(backspaceKey())
        }
        return listOf(row1, row2, row3)
    }

    private fun numberActionKeys(): List<ImeKeySpec> = NUMBER_ROW_3.mapIndexed { index, value ->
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
        add(
            ImeKeySpec(
                id = "mode_numbers",
                label = if (layer == ImeKeyboardLayer.LETTERS) "123" else "ABC",
                action = ImeKeyAction.ToggleNumbers,
                weight = BOTTOM_MODE_WEIGHT,
                auxiliary = true,
            ),
        )
        add(
            ImeKeySpec(
                id = "language",
                label = if (language == ImeTypingLanguage.PINYIN) "中" else "EN",
                action = ImeKeyAction.Language,
                weight = LANGUAGE_WEIGHT,
                auxiliary = true,
            ),
        )
        if (layer == ImeKeyboardLayer.LETTERS) {
            val comma = if (language == ImeTypingLanguage.PINYIN) "，" else ","
            add(
                ImeKeySpec(
                    id = "bottom_comma",
                    label = comma,
                    action = ImeKeyAction.Text(comma),
                    weight = BOTTOM_PUNCT_WEIGHT,
                    auxiliary = true,
                ),
            )
        }
        add(
            ImeKeySpec(
                id = "space",
                label = "Space",
                action = ImeKeyAction.Space,
                weight = if (layer == ImeKeyboardLayer.LETTERS) SPACE_WEIGHT else SPACE_WIDE_WEIGHT,
            ),
        )
        if (layer == ImeKeyboardLayer.LETTERS) {
            val period = if (language == ImeTypingLanguage.PINYIN) "。" else "."
            add(
                ImeKeySpec(
                    id = "bottom_period",
                    label = period,
                    action = ImeKeyAction.Text(period),
                    weight = BOTTOM_PUNCT_WEIGHT,
                    auxiliary = true,
                ),
            )
        }
        add(
            ImeKeySpec(
                id = "enter",
                label = enterLabel,
                action = ImeKeyAction.Enter,
                weight = ENTER_WEIGHT,
            ),
        )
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
    val gradientEnd: Int get() = if (dark) surface else 0xFFD5D7DD.toInt()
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
        fun resolve(dark: Boolean): ImePalette = if (dark) {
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
                surface = 0xFFE5E6EBL.toInt(),
                key = 0xFFFCFCFCL.toInt(),
                auxiliary = 0xFFB7BCC4L.toInt(),
                accent = 0xFF23C891L.toInt(),
                text = 0xE6000000L.toInt(),
                secondaryText = 0x66000000L.toInt(),
                separator = 0x1A000000L.toInt(),
                pressed = 0xFFB7BCC4L.toInt(),
                error = 0xFFD70015L.toInt(),
            )
        }
    }
}
