package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeKeyboardModelsTest {

    private fun rows(
        layer: ImeKeyboardLayer = ImeKeyboardLayer.LETTERS,
        language: ImeTypingLanguage = ImeTypingLanguage.ENGLISH,
        letterCase: ImeLetterCase = ImeLetterCase.LOWER,
        enterLabel: String = "Enter",
    ): List<List<ImeKeySpec>> = ImeKeyboardLayouts.rows(layer, language, letterCase, enterLabel)

    private fun allKeys(
        layer: ImeKeyboardLayer = ImeKeyboardLayer.LETTERS,
        language: ImeTypingLanguage = ImeTypingLanguage.ENGLISH,
        letterCase: ImeLetterCase = ImeLetterCase.LOWER,
    ): List<ImeKeySpec> = rows(layer, language, letterCase).flatten()

    private fun List<ImeKeySpec>.findByLabel(label: String): ImeKeySpec? =
        firstOrNull { it.label == label }

    private fun textValue(action: ImeKeyAction): String? = (action as? ImeKeyAction.Text)?.value

    @Test
    fun bottomRowMergesLanguageAndModeIntoOneKeyThen123BeforeEnter() {
        for (language in ImeTypingLanguage.entries) {
            val bottom = rows(language = language).last()
            // Left-to-right: 符号 → 中/英(长按切模式) → ， → 空格 → 。 → 123 → 回车.
            // The old standalone mode key is gone; the language key carries both.
            assertEquals(listOf("mode_symbols", "language", "bottom_comma", "space", "bottom_period", "mode_numbers", "enter"),
                bottom.map { it.id })
            assertEquals(listOf("符号", if (language == ImeTypingLanguage.PINYIN) "中" else "EN",
                if (language == ImeTypingLanguage.PINYIN) "，" else ",",
                "Space", if (language == ImeTypingLanguage.PINYIN) "。" else ".", "123", "Enter"), bottom.map { it.label })
            assertEquals(ImeKeyAction.ToggleSymbols, bottom[0].action)
            assertEquals(ImeKeyAction.Language, bottom[1].action)
            assertEquals(ImeKeyAction.ToggleNumbers, bottom[5].action)
            assertEquals(ImeKeyAction.Enter, bottom[6].action)
            // Space runs slightly narrower than before, giving neighbours room.
            assertEquals(3.0f, bottom[3].weight, 0.001f)
            val numericRows = rows(layer = ImeKeyboardLayer.NUMBERS, language = language)
            assertEquals(listOf(listOf("1", "2", "3"), listOf("4", "5", "6"), listOf("7", "8", "9")),
                numericRows.take(3).map { row -> row.drop(1).take(3).map { it.label } })
            assertEquals(10, numericRows.flatten().count { it.id.startsWith("number_") })
            assertTrue(numericRows.flatten().none { it.id.startsWith("symbol_category_") })
            val symbols = rows(layer = ImeKeyboardLayer.SYMBOLS, language = language).flatten()
            assertEquals(1, symbols.count { it.id == "symbol_more" })
            assertEquals(10, symbols.count { it.id.startsWith("symbol_quick_0_") && (it.action as ImeKeyAction.Text).literalDecimal })
            assertTrue(symbols.none { it.id.startsWith("number_") })
        }
    }

    @Test
    fun numericLayerDigitsAreActiveLiteralDigits() {
        // The 123 layer must produce active literal digits (literalDecimal=true)
        // so nine-key pure digits stay digits and never turn into Han.
        val digits = rows(layer = ImeKeyboardLayer.NUMBERS).flatten()
            .filter { it.id.startsWith("number_") }
        assertEquals(10, digits.size)
        for (spec in digits) {
            val action = spec.action as ImeKeyAction.Text
            assertEquals(spec.id.removePrefix("number_"), action.value)
            assertTrue("${spec.id} must be literal", action.literalDecimal)
        }
        // The decimal point on the numeric layer is likewise literal.
        val dot = rows(layer = ImeKeyboardLayer.NUMBERS).flatten().single { it.id == "numeric_symbol_." }
        assertTrue((dot.action as ImeKeyAction.Text).literalDecimal)
    }

    @Test
    fun englishOneShotShiftRedrawsAsOffAfterLetter() {
        val before = allKeys(letterCase = ImeLetterCase.SHIFT)
        val active = before.single { it.action == ImeKeyAction.Shift }
        assertEquals(ImeLetterCase.SHIFT, active.shiftCase)
        assertEquals("A", textValue(before.first { it.label == "A" }.action))

        // consumeShiftOnce publishes LOWER; updateSpec skips equal keys.
        val after = allKeys(letterCase = ImeLetterCase.LOWER)
        val off = after.single { it.action == ImeKeyAction.Shift }
        assertEquals("a", textValue(after.first { it.label == "a" }.action))
        assertEquals(ImeLetterCase.LOWER, off.shiftCase)
        assertTrue(active != off)
    }

    @Test
    fun textValuesFollowLetterCase() {
        val lower = allKeys(letterCase = ImeLetterCase.LOWER).findByLabel("q")
        val shift = allKeys(letterCase = ImeLetterCase.SHIFT).findByLabel("Q")
        val caps = allKeys(letterCase = ImeLetterCase.CAPS_LOCK).findByLabel("Q")
        assertEquals("q", lower?.let { textValue(it.action) })
        assertEquals("Q", shift?.let { textValue(it.action) })
        assertEquals("Q", caps?.let { textValue(it.action) })
        assertEquals("Q", shift?.label)
        assertEquals("Q", caps?.label)
    }

    @Test
    fun letterCaseDoesNotAlterPunctuationOrSecondaries() {
        val shifted = allKeys(letterCase = ImeLetterCase.SHIFT)
        val q = shifted.findByLabel("Q")
        assertEquals("1", q?.secondary)
        val a = shifted.findByLabel("A")
        assertEquals("~", a?.secondary)

        val numbers = allKeys(layer = ImeKeyboardLayer.NUMBERS, letterCase = ImeLetterCase.SHIFT)
        assertEquals("1", numbers.findByLabel("1")?.let { textValue(it.action) })
    }

    @Test
    fun everyLayoutHasSpaceEnterAndExplicitLanguageSwitches() {
        // The full symbol sheet uses a category navigation row, like the reference;
        // Space/Enter/language remain one tap away on the numeric/letter keyboard.
        for (layer in listOf(ImeKeyboardLayer.LETTERS, ImeKeyboardLayer.NUMBERS)) {
            for (language in ImeTypingLanguage.entries) {
                val keys = allKeys(layer = layer, language = language)
                assertEquals(1, keys.count { it.action == ImeKeyAction.Space })
                assertEquals(1, keys.count { it.action == ImeKeyAction.Enter })
                // Numeric mode is language-neutral; only letters has a language key.
                assertEquals(if(layer==ImeKeyboardLayer.LETTERS)1 else 0, keys.count { it.action == ImeKeyAction.Language })
            }
        }
    }

    @Test
    fun idsAreUniqueAndStableAcrossEveryConfiguration() {
        for (layer in ImeKeyboardLayer.entries) {
            for (language in ImeTypingLanguage.entries) {
                for (letterCase in ImeLetterCase.entries) {
                    val ids = allKeys(layer = layer, language = language, letterCase = letterCase)
                        .map { it.id }
                    assertEquals(
                        "duplicate id in $layer/$language/$letterCase",
                        ids.size,
                        ids.toSet().size,
                    )
                    assertTrue("blank id in $layer/$language/$letterCase", ids.none { it.isBlank() })
                }
            }
        }
    }

    @Test
    fun allWeightsArePositive() {
        for (layer in ImeKeyboardLayer.entries) {
            for (letterCase in ImeLetterCase.entries) {
                allKeys(layer = layer, letterCase = letterCase).forEach { key ->
                    assertTrue("non-positive weight on ${key.id}", key.weight > 0f)
                    assertTrue("unexpectedly large weight on ${key.id}", key.weight <= 5f)
                }
            }
        }
    }

    @Test
    fun textActionsKeepTheirVisibleValue() {
        for (layer in ImeKeyboardLayer.entries) {
            for (letterCase in ImeLetterCase.entries) {
                allKeys(layer = layer, letterCase = letterCase).forEach { key ->
                    val value = textValue(key.action)
                    if (value != null) {
                        assertEquals("label/action mismatch on ${key.id}", key.label, value)
                    }
                }
            }
        }
    }

    @Test
    fun secondariesOnlyAppearOnLetterLayers() {
        for (layer in listOf(ImeKeyboardLayer.NUMBERS, ImeKeyboardLayer.SYMBOLS)) {
            assertTrue(allKeys(layer = layer).all { it.secondary == null })
        }
    }
}
