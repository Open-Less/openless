package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class OverlayDiagnosticsTest {
    @Test fun absentServiceReturnsSafeEmptySnapshot() {
        val snapshot = OpenLessOverlayService.overlayDiagnostics()
        assertFalse(snapshot.visible)
        assertEquals(0, snapshot.rootCount)
        assertEquals(0, snapshot.x)
        assertEquals(0, snapshot.y)
        assertEquals(0, snapshot.widthPx)
        assertEquals(0, snapshot.heightPx)
        assertEquals(0f, snapshot.widthDp, 0f)
        assertEquals(0f, snapshot.heightDp, 0f)
    }
}
