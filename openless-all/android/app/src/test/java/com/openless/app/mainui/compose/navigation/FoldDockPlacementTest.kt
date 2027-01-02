package com.openless.app.mainui.compose.navigation

import org.junit.Assert.assertEquals
import org.junit.Test

class FoldDockPlacementTest {
    @Test fun androidWindowNeedsBookHingeAndLandscapeDisplay() {
        assertEquals(DockPlacement.BOTTOM, innerDockPlacement(false, 951, 669, false, 0, 951))
        assertEquals(DockPlacement.BOTTOM, innerDockPlacement(true, 669, 951, false, 0, 669))
        assertEquals(DockPlacement.RIGHT, innerDockPlacement(true, 951, 669, false, 0, 951))
        assertEquals(DockPlacement.LEFT, innerDockPlacement(true, 951, 669, true, 0, 600))
    }

    @Test fun displayIdentityWinsOverSize() {
        assertEquals(DockPlacement.RIGHT, foldDockPlacement(FoldSurface.COVER, 466, 678))
        assertEquals(DockPlacement.RIGHT, foldDockPlacement(FoldSurface.INNER, 951, 669))
        assertEquals(DockPlacement.BOTTOM, foldDockPlacement(FoldSurface.INNER, 669, 951))
        for ((w, h) in listOf(466 to 678, 951 to 669, 1194 to 834, 507 to 744, 402 to 874)) {
            assertEquals(DockPlacement.BOTTOM, foldDockPlacement(FoldSurface.UNKNOWN, w, h))
        }
        assertEquals(DockPlacement.BOTTOM, foldDockPlacement(FoldSurface.COVER, 0, 678))
    }

    @Test fun splitUsesPhysicalOuterEdgeEvenWhenWindowIsNarrow() {
        fun at(left: Int, width: Int, split: Boolean = true) =
            foldDockPlacement(FoldSurface.INNER, 951, 669, split, left, width)
        assertEquals(DockPlacement.LEFT, at(0, 400))
        assertEquals(DockPlacement.RIGHT, at(551, 400))
        assertEquals(DockPlacement.LEFT, at(0, 660))
        assertEquals(DockPlacement.RIGHT, at(0, 400, false))
        assertEquals(DockPlacement.RIGHT, at(0, 951))
    }
}
