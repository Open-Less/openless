package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** 符号页对照小艺截图：分类在底行、唯一返回在右端独立键回字母键盘，顶部快捷行不放返回。 */
class ImeSymbolPageTest {

    private fun symbolKeys(category: String) =
        ImeKeyboardLayouts.symbolPage(category).flatten()

    @Test fun onlyOneReturnAndItIsBottomRightIndependentKey() {
        for (category in ImeKeyboardLayouts.symbolCategories) {
            val keys = symbolKeys(category)
            val returns = keys.filter { it.label == "返回" }
            assertEquals("category=$category", 1, returns.size)
            val ret = returns.single()
            assertEquals("symbol_return", ret.id)
            assertEquals(ImeKeyAction.ToggleNumbers, ret.action)
            assertTrue("return must be auxiliary/standalone", ret.auxiliary)
            // 右端独立键：分类行最后一个键
            assertEquals(ret, ImeKeyboardLayouts.symbolPage(category).last().last())
            // 分类行左端不再是返回箭头
            assertTrue(ImeKeyboardLayouts.symbolPage(category).last().first().id.startsWith("symbol_category_"))
            assertTrue(keys.none { it.label == "←" && it.id == "mode_numbers" })
        }
    }

    @Test fun categoriesRemainInOrderBeforeReturn() {
        val cats = ImeKeyboardLayouts.symbolPage("常用").last()
        assertEquals(ImeKeyboardLayouts.symbolCategories.size + 1, cats.size)
        assertEquals(ImeKeyboardLayouts.symbolCategories.indices.map { "symbol_category_$it" },
            cats.dropLast(1).map { it.id })
    }

    @Test fun symbolsLayerUsesSymbolPageWithSingleReturn() {
        val keys = ImeKeyboardLayouts.rows(
            ImeKeyboardLayer.SYMBOLS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter",
        ).flatten()
        assertEquals(1, keys.count { it.id == "symbol_return" })
        assertEquals(1, keys.count { it.id == "symbol_more" })
        assertEquals(listOf(10, 9, 9, 5), ImeKeyboardLayouts.symbolQuickPage("Enter").map { it.size })
        assertEquals(ImeKeyAction.ToggleNumbers, keys.single { it.id == "symbol_return" }.action)
        assertEquals(ImeKeyAction.Space, keys.single { it.id == "space" }.action)
        assertEquals("Enter", keys.last().label)
        assertEquals(ImeKeyAction.Enter, keys.last().action)
    }
}
