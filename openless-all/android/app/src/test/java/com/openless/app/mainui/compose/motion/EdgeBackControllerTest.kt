package com.openless.app.mainui.compose.motion

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class EdgeBackControllerTest {
    @Test
    fun rightEdgeUsesReversePhysicalDirectionWithoutChangingTheContract() {
        val controller = EdgeBackController(
            EdgeBackConfig(
                containerWidthPx = 400f,
                edgeZonePx = 28f,
                side = EdgeBackSide.RIGHT,
            ),
        )
        val initial = controller.initialState()
        val tracking = controller.reduce(initial, EdgeBackEvent.Begin(1L, 390f))
        val moved = controller.reduce(tracking, EdgeBackEvent.Update(1L, 250f))
        val ended = controller.reduce(moved, EdgeBackEvent.End(1L))

        assertEquals(EdgeBackDecision.COMMIT, ended.decision)
        assertEquals(1f, ended.progress, 0.0001f)
    }

    @Test
    fun mismatchedEndCannotCommitAnotherPointer() {
        val controller = EdgeBackController(EdgeBackConfig.fromMeasuredPixels(393f, 28f))
        val tracking = controller.reduce(
            controller.initialState(),
            EdgeBackEvent.Begin(pointerId = 3L, positionPx = 8f),
        )
        val unchanged = controller.reduce(tracking, EdgeBackEvent.End(pointerId = 4L))

        assertEquals(tracking, unchanged)
    }

    @Test
    fun lateGlobalOrMismatchedCancelCannotOverwriteStableDecision() {
        val controller = EdgeBackController(EdgeBackConfig.fromMeasuredPixels(400f, 28f))
        val committed = controller.reduce(
            controller.reduce(
                controller.initialState(),
                EdgeBackEvent.Begin(5L, 8f),
            ),
            EdgeBackEvent.End(5L, MotionTokens.EdgeBackCommitVelocityPxPerSecond),
        )

        assertEquals(EdgeBackDecision.COMMIT, committed.decision)
        assertEquals(
            committed,
            controller.reduce(committed, EdgeBackEvent.Cancel(null, EdgeBackCancelReason.EXPLICIT)),
        )
        assertEquals(
            committed,
            controller.reduce(committed, EdgeBackEvent.Cancel(5L, EdgeBackCancelReason.POINTER_CANCEL)),
        )

        val rebound = controller.reduce(
            controller.reduce(
                controller.initialState(),
                EdgeBackEvent.Begin(6L, 8f),
            ),
            EdgeBackEvent.End(6L),
        )
        assertEquals(EdgeBackDecision.REBOUND, rebound.decision)
        assertEquals(
            rebound,
            controller.reduce(rebound, EdgeBackEvent.Cancel(null, EdgeBackCancelReason.TOUCH_CANCEL)),
        )
    }

    @Test
    fun productionConstructionRequiresMeasuredPixelsOrExplicitDensityConversion() {
        val measured = EdgeBackConfig.fromMeasuredPixels(1080f, 84f)
        assertEquals(1080f, measured.containerWidthPx, 0.0001f)
        assertEquals(84f, measured.edgeZonePx, 0.0001f)

        val densityAware = EdgeBackConfig.fromDensity(containerWidthPx = 1080f, density = 3f)
        assertEquals(1080f, densityAware.containerWidthPx, 0.0001f)
        assertEquals(84f, densityAware.edgeZonePx, 0.0001f)
        assertEquals(MotionTokens.EdgeBackEdgeZoneDp * 3f, densityAware.edgeZonePx, 0.0001f)
        assertNotEquals(MotionTokens.EdgeBackEdgeZoneDp, densityAware.edgeZonePx, 0.0001f)
        assertThrows(IllegalArgumentException::class.java) {
            EdgeBackConfig.fromDensity(containerWidthPx = 1080f, density = Float.NaN)
        }
    }
}
