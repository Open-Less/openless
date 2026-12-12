package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeKeyLabelsTest {
    @Test fun numberRowHidesOnlyDuplicateLegendsAndRestoresOnDisable() {
        for (case in ImeLetterCase.entries) {
            val rows = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, case, "Enter", false)
            for (key in rows.flatten()) {
                val value = (key.action as? ImeKeyAction.Text)?.value?.lowercase()
                val duplicate = value?.length == 1 && "qwertyuiop".contains(value) && key.secondary in "1234567890".map { it.toString() }
                assertEquals(key.secondary, ImeKeyLabels.secondary(key, false))
                assertEquals(if (duplicate) null else key.secondary, ImeKeyLabels.secondary(key, true))
                if (duplicate) assertNotNull(key.secondary) // Gestures still have their digit.
            }
        }
    }
}
