package com.openless.app

import com.openless.app.ImeDraftReplacement.DeleteAroundCaret
import com.openless.app.ImeDraftReplacement.ReplaceSelection
import com.openless.app.ImeDraftReplacement.SelectRange
import org.junit.Assert.*
import org.junit.Test

class ImeDraftReplacementTest {
    private fun plan(
        original: String,
        before: String,
        after: String = "",
        selected: String = "",
        caretOffset: Int? = before.length,
        hintStart: Int? = null,
    ) = ImeDraftReplacement.plan(original, before, selected, after, caretOffset, hintStart)

    @Test fun dictationRightBeforeTheCaretIsSelected() {
        assertEquals(SelectRange(3, 8), plan("今天天气好", before = "你好，今天天气好"))
    }

    @Test fun dictationIsStillFoundWhenTheCaretMovedAway() {
        assertEquals(SelectRange(3, 8), plan("今天天气好", before = "", after = "你好，今天天气好。"))
        assertEquals(SelectRange(3, 8), plan("今天天气好", before = "你好，今天", after = "天气好。"))
        assertEquals(SelectRange(3, 8), plan("今天天气好", before = "你好，今天天气好。后面又打了字"))
    }

    @Test fun selectionEqualToTheOriginalIsReplacedDirectly() {
        assertEquals(ReplaceSelection, plan("天气", before = "今天", selected = "天气", after = "好"))
        assertEquals(ReplaceSelection, plan("天气", before = "今天", selected = "天气", after = "好", caretOffset = null))
    }

    @Test fun lostSelectionUsesTheRememberedOffset() {
        val field = "你好今天好明天好"
        assertEquals(SelectRange(4, 5), plan("好", before = field, hintStart = 4))
        assertEquals(SelectRange(1, 2), plan("好", before = field, hintStart = 1))
        assertEquals(SelectRange(1, 2), plan("好", before = field.take(7), after = field.drop(7), hintStart = 1))
    }

    @Test fun changedSelectedOccurrenceDoesNotReplaceADuplicate() {
        assertNull(
            plan(
                "好",
                before = "你",
                selected = "好",
                after = "今天坏明天好",
                caretOffset = 1,
                hintStart = 4,
            ),
        )
    }

    @Test fun rememberedOffsetDoesNotReplaceAChangedOccurrenceWithADuplicate() {
        val field = "嗯，坏，明天见。好的，后天见。"
        assertNull(plan("好的", before = field, hintStart = 7))
    }

    @Test fun withoutARememberedOffsetTheOccurrenceNearestTheCaretWins() {
        val field = "你好今天好明天好"
        assertEquals(SelectRange(1, 2), plan("好", before = field.take(1), after = field.drop(1)))
        assertEquals(SelectRange(4, 5), plan("好", before = field.take(4), after = field.drop(4)))
        assertEquals(SelectRange(7, 8), plan("好", before = field))
    }

    @Test fun onATieTheLaterOccurrenceWins() {
        assertEquals(1, ImeDraftReplacement.locate("好好", "好", caret = 1, wanted = null))
        assertEquals(3, ImeDraftReplacement.locate("好一二好", "好", caret = 2, wanted = null))
    }

    @Test fun offsetsAreAbsoluteEvenWhenOnlyAWindowOfTheFieldWasRead() {
        assertEquals(SelectRange(996, 999), plan("天气好", before = "今天天气好。", caretOffset = 1000))
        assertEquals(SelectRange(996, 999), plan("天气好", before = "今天天气好。", caretOffset = 1000, hintStart = 996))
    }

    @Test fun selectedTextCountsAsPartOfTheField() {
        assertEquals(SelectRange(1, 5), plan("天天气好", before = "今天", selected = "天气", after = "好", caretOffset = 2))
    }

    @Test fun withoutOffsetsTextTouchingTheCaretIsDeletedAroundIt() {
        assertEquals(DeleteAroundCaret(5, 0), plan("今天天气好", before = "你好，今天天气好", caretOffset = null))
        assertEquals(DeleteAroundCaret(2, 3), plan("今天天气好", before = "你好，今天", after = "天气好。", caretOffset = null))
        assertEquals(DeleteAroundCaret(0, 5), plan("今天天气好", before = "你好，", after = "今天天气好。", caretOffset = null))
    }

    @Test fun withoutOffsetsTextAwayFromTheCaretIsLeftAlone() {
        assertNull(plan("今天天气好", before = "", after = "你好，今天天气好。", caretOffset = null))
        assertNull(plan("今天", before = "今天", selected = "天气", after = "好", caretOffset = null))
    }

    @Test fun missingOriginalNeverProducesAPlan() {
        assertNull(plan("今天天气好", before = "你好，今天天气不好"))
        assertNull(plan("今天天气好", before = "", after = ""))
        assertNull(plan("今天天气好", before = "你好，今天天气不好", caretOffset = null))
        assertNull(plan("", before = "你好"))
        assertEquals(-1, ImeDraftReplacement.locate("你好", "", caret = 0, wanted = null))
    }
}
