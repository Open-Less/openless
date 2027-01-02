package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeNumericGeometryTest {
    private val rows = ImeKeyboardLayouts.rows(ImeKeyboardLayer.NUMBERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter")
    @Test fun exactKeysAndActions() {
        assertEquals(listOf("符号", "空格", "0", "返回", "回车"), rows.last().map { it.label })
        // 数字层底行 "0" 是字面数字，必须明确 literalDecimal=true。
        assertEquals(listOf(ImeKeyAction.ToggleSymbols, ImeKeyAction.Space, ImeKeyAction.Text("0", literalDecimal = true), ImeKeyAction.ToggleNumbers, ImeKeyAction.Enter), rows.last().map { it.action })
        assertEquals(1, rows.flatten().count { it.label == "." && (it.action as? ImeKeyAction.Text)?.literalDecimal == true })
        assertEquals(listOf("+", "-", "*", "/"), rows.take(4).map { it.first().label })
        assertEquals(listOf("删除", "@", "."), rows.take(3).map { it.last().label })
        assertEquals(ImeKeyAction.Backspace, rows[0].last().action)
        // 数字层全部数字键（1-9、0）与小数点 "." 明确 literalDecimal=true；
        // 运算符 + - * / 与 @ 保持普通 Text（literalDecimal=false）。
        rows.flatten().filter { it.id.startsWith("number_") }.forEach { key ->
            val action = key.action as ImeKeyAction.Text
            assertEquals(key.label, action.value)
            assertTrue("number key ${key.id} must be literalDecimal", action.literalDecimal)
        }
        assertEquals(10, rows.flatten().count { it.id.startsWith("number_") })
        val dot = rows[2].last().action as ImeKeyAction.Text
        assertEquals(".", dot.value)
        assertTrue("numeric '.' must be literalDecimal", dot.literalDecimal)
        (rows.take(4).map { it.first() } + rows[1].last()).forEach { key ->
            val action = key.action as ImeKeyAction.Text
            assertFalse("operator ${key.label} must not be literalDecimal", action.literalDecimal)
        }
        // 普通字母层（含普通 T9 所用的字母 Text）不带 literalDecimal，不受数字层影响。
        for (language in listOf(ImeTypingLanguage.ENGLISH, ImeTypingLanguage.PINYIN)) {
            for (letterCase in listOf(ImeLetterCase.LOWER, ImeLetterCase.SHIFT)) {
                val letterRows = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, language, letterCase, "Enter")
                letterRows.flatten().mapNotNull { it.action as? ImeKeyAction.Text }.forEach { action ->
                    assertFalse("letter/T9 text ${action.value} must not be literalDecimal", action.literalDecimal)
                }
            }
        }
    }
    @Test fun operatorsDigitsAndRightRailShareSameUpperHeightAndBottomRowIsFlush() {
        val boxes = ImeNumericGeometry.boxes(rows, 1000f, 800f)
        for ((i, symbol) in listOf("+", "-", "*", "/").withIndex()) {
            assertEquals(ImeNumericGeometry.Box(0f, i * 150f, 200f, (i + 1) * 150f), boxes["numeric_symbol_$symbol"])
        }
        for (n in 1..9) {
            val col = (n - 1) % 3 + 1; val row = (n - 1) / 3
            assertEquals(ImeNumericGeometry.Box(col * 200f, row * 200f, (col + 1) * 200f, (row + 1) * 200f), boxes["number_$n"])
        }
        listOf("backspace", "numeric_symbol_@", "numeric_symbol_.").forEachIndexed { i, id ->
            assertEquals(ImeNumericGeometry.Box(800f, i * 200f, 1000f, (i + 1) * 200f), boxes[id])
        }
        rows.last().forEachIndexed { i, key ->
            assertEquals(ImeNumericGeometry.Box(i * 200f, 600f, (i + 1) * 200f, 800f), boxes[key.id])
        }
    }
    @Test fun scaledPadsTileWithoutOverlap() {
        for ((width, height) in listOf(1080f to 628f, 720f to 500f, 280f to 210f, 180f to 130f)) {
            val boxes = ImeNumericGeometry.boxes(rows, width, height)
            assertEquals(rows.flatten().size, boxes.size)
            val cells = boxes.values.toList()
            for ((i, a) in cells.withIndex()) {
                assertTrue(a.left >= 0 && a.top >= 0 && a.right <= width && a.bottom <= height)
                assertTrue(a.right > a.left && a.bottom > a.top)
                for (b in cells.drop(i + 1)) assertFalse(a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom)
            }
            assertEquals(width * height, cells.sumOf { ((it.right-it.left)*(it.bottom-it.top)).toDouble() }.toFloat(), width * height * .00001f)
            assertEquals(boxes.getValue("numeric_symbol_/").bottom, boxes.getValue("number_9").bottom, .001f)
            assertEquals(1, rows.flatten().count { it.action == ImeKeyAction.Backspace })
        }
    }
}
