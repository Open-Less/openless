package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class OverlayBallFrameTest {
    private val idle = BallFrame(available = true)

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
