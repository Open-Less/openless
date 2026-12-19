package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeChineseCandidateOrderTest {
    @Test fun chineseMenuIsStrictlyLongToShort() {
        val rows = listOf("你", "你好世界", "你好", "好", "欢迎来到北京")
        val ordered = ImeChineseCandidateOrder.byLengthDesc(rows)
        assertEquals(listOf("欢迎来到北京", "你好世界", "你好", "你", "好"), ordered)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(ordered))
    }

    @Test fun equalLengthKeepsProviderOrder() {
        val rows = listOf("你好", "中国", "世界")
        assertEquals(rows, ImeChineseCandidateOrder.byLengthDesc(rows))
    }

    @Test fun crossPageAppendResortsWholeMenu() {
        // Page 1 already sorted; page 2 brings a longer word late.
        val page1 = ImeChineseCandidateOrder.byLengthDesc(listOf("你好", "你"))
        val merged = ImeChineseCandidateOrder.byLengthDesc(page1 + listOf("我", "大家好"))
        assertEquals(listOf("大家好", "你好", "你", "我"), merged)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(merged))
    }

    @Test fun nonChineseListUntouched() {
        val rows = listOf("hello", "hi", "world")
        assertEquals(rows, ImeChineseCandidateOrder.byLengthDesc(rows))
    }

    @Test fun expandedSpanWrapUsesMeasuredLinesNotOneLine() {
        // A grapheme-guarded 3-char label in a narrow cell wraps to its
        // measured line count instead of sharing a one-line row height.
        val grid = ImeExpandedRows.build(2, columns = 4, columnWidth = 60, fullWidth = 240, lineHeight = 46,
            width = { 180 }, wrappedLines = { _, s -> if (s == 1) 3 else 1 }, graphemes = { 3 })
        assertEquals(1, grid.span[0])
        assertEquals(3, grid.lines[0])
        assertEquals(46 * 3, grid.rowHeight[0])
    }
}
