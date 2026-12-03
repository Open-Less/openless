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
    fun everyLayoutHasExactlyOneSpaceEnterAndLanguageKey() {
        for (layer in ImeKeyboardLayer.entries) {
            for (language in ImeTypingLanguage.entries) {
                val keys = allKeys(layer = layer, language = language)
                assertEquals(1, keys.count { it.action == ImeKeyAction.Space })
                assertEquals(1, keys.count { it.action == ImeKeyAction.Enter })
                assertEquals(1, keys.count { it.action == ImeKeyAction.Language })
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
