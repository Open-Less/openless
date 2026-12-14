package com.openless.app

import android.text.InputType
import android.view.inputmethod.EditorInfo
import org.junit.Assert.*
import org.junit.Test

class ImeHostSignalsTest {
    @Test fun sceneDoesNotOverrideSensitiveFieldsOrExplicitSearch() {
        val text = InputType.TYPE_CLASS_TEXT
        val app = "com.tencent.mm"
        assertEquals("chat", ImeHostScene.classify(app, text, 0))
        assertEquals("search", ImeHostScene.classify(app, text, EditorInfo.IME_ACTION_SEARCH))
        assertNull(ImeHostScene.classify(app, text, EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING))
        assertNull(ImeHostScene.classify(app, text or InputType.TYPE_TEXT_VARIATION_PASSWORD, 0))
        assertNull(ImeHostScene.classify(app, InputType.TYPE_CLASS_NUMBER, 0))
        assertNull(ImeHostScene.classify("unknown.app", text, 0))
    }

    @Test fun windowsExcludeSelectionAndKeepSurrogatePairsAtBothLimits() {
        val side = "🙂".repeat(128)
        val doc = "a${side}选中${side}z"
        assertEquals(side, AndroidImeLivePort.cursorWindow(doc, 1 + side.length, true))
        assertEquals(side, AndroidImeLivePort.cursorWindow(doc, 3 + side.length, false))
        assertEquals("", AndroidImeLivePort.cursorWindow(doc, 0, true))
        assertEquals("", AndroidImeLivePort.cursorWindow(doc, doc.length, false))
    }

    @Test fun oversizedPreeditUsesOnlyCompleteBoundedQueries() {
        val input = "nihao".repeat(30)
        assertEquals("你好".repeat(30), ImePinyinSpace.convert(input) { part ->
            assertTrue(part.length <= 128)
            assertEquals("nihao".repeat(part.length / 5), part)
            "你好".repeat(part.length / 5)
        })
    }

    @Test fun noPartialOrEchoCommitWhenAnyChunkFails() {
        var probes = 0
        assertNull(ImePinyinSpace.convert("nihao".repeat(30)) { if (++probes == 1) "你好" else it })
        assertEquals(2, probes)
        assertNull(ImePinyinSpace.convert("nihao") { it })
        assertNull(ImePinyinSpace.convert("a".repeat(513)) { error("unbounded") })
    }

    @Test fun mixedTrailingTokenKeepsItsCase() {
        assertEquals("帮我看下GitHub", ImePinyinSpace.convert("bangwokanxiaGitHub") {
            if (it == "bangwokanxia") "帮我看下" else null
        })
    }
}
