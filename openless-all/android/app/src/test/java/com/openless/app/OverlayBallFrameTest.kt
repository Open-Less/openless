package com.openless.app

import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import com.openless.app.mainui.compose.designsystem.overlayLegendAnchors
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class OverlayBallFrameTest {
    private val idle = BallFrame(available = true)

    @Test fun unavailableVoiceEditIsDistinctFromNoneInEverySlot() {
        val directions = listOf("up", "left", "right", "down")
        val zh = listOf("上", "左", "右", "下")
        val en = listOf("Up", "Left", "Right", "Down")
        for (slot in directions.indices) {
            val actions = directions.associateWith { if (it == directions[slot]) "voice_edit" else "none" }
            val guide = OverlaySwipeGuide { actions.getValue(it) }

            assertEquals(directions.indices.map { if (it == slot) "pencil-off" else "minus" }, guide.legend)
            assertEquals(zh.indices.joinToString { i ->
                if (i == slot) "${zh[i]}: 语音编辑不可用" else "${zh[i]}: 无"
            }, guide.status(zh = true))
            assertEquals(en.indices.joinToString { i ->
                if (i == slot) "${en[i]}: Voice edit unavailable" else "${en[i]}: None"
            }, guide.status(zh = false))
        }
    }

    @Test fun unavailableDirectionKeepsTranslationAndCancellationInPlace() {
        val actions = mapOf("left" to "translation", "right" to "voice_edit", "down" to "none", "up" to "cancel")
        val guide = OverlaySwipeGuide { actions.getValue(it) }
        assertEquals(listOf("ban", "languages", "pencil-off", "minus"), guide.legend)
        assertEquals("上: 取消, 左: 翻译, 右: 语音编辑不可用, 下: 无", guide.status(zh = true))
        assertEquals("Up: Cancel, Left: Translate, Right: Voice edit unavailable, Down: None", guide.status(zh = false))
    }

    @Test fun guideIconsStayOnTheirPhysicalSwipeEdgesInLtrAndRtl() {
        val actions = mapOf("up" to "cancel", "left" to "translation", "right" to "voice_edit", "down" to "none")
        val guide = OverlaySwipeGuide { actions.getValue(it) }
        val glyph = IntSize(20, 20)
        val panel = IntSize(100, 100)
        val expected = listOf(
            "ban" to IntOffset(40, 0),
            "languages" to IntOffset(0, 40),
            "pencil-off" to IntOffset(80, 40),
            "minus" to IntOffset(40, 80),
        )
        for (direction in listOf(LayoutDirection.Ltr, LayoutDirection.Rtl)) {
            val positions = guide.legend.mapIndexed { index, icon ->
                icon to overlayLegendAnchors[index].align(glyph, panel, direction)
            }
            assertEquals(direction.name, expected, positions)
        }
    }

    @Test fun supportedDirectionsKeepTheirOwnIconsAndLabels() {
        val actions = mapOf("up" to "quick_note", "left" to "style_pack", "right" to "cancel", "down" to "translation")
        val guide = OverlaySwipeGuide { actions.getValue(it) }
        assertEquals(listOf("notebook-pen", "palette", "ban", "languages"), guide.legend)
        assertEquals("上: 速记, 左: 风格, 右: 取消, 下: 翻译", guide.status(zh = true))
        assertEquals("Up: Quick note, Left: Style, Right: Cancel, Down: Translate", guide.status(zh = false))
    }

    @Test fun tapAndGuideHaveDisjointReleases() {
        assertEquals(BallFrame.Release.Voice, idle.release(true, false))
        assertEquals(BallFrame.Release.Expand, idle.release(true, true))
        val panel = idle.copy(expanded = true)
        assertFalse(panel.mayExpand)
        assertEquals(BallFrame.Release.Close, panel.release(false, false))
        assertEquals(BallFrame.Release.Close, panel.release(true, true))
    }

    @Test fun dragSwipeHoldAndMirrorDoNotAcquireTapAuthority() {
        for (held in listOf(false, true)) {
            assertEquals(BallFrame.Release.Ignore, idle.release(false, held))
            assertEquals(BallFrame.Release.Ignore, idle.copy(tapMode = false).release(true, held))
            assertEquals(BallFrame.Release.Ignore, idle.copy(available = false).release(true, held))
        }
        val live = idle.copy(active = true, visual = OverlayVisualState.Recording)
        assertFalse(live.mayExpand)
        assertEquals(BallFrame.Release.Voice, live.release(true, true))
        assertFalse(idle.copy(visual = OverlayVisualState.Processing).mayExpand)
    }
}
