package com.openless.app.mainui.compose.motion

import org.junit.Assert.assertEquals
import org.junit.Test

class EdgeBackControllerTest {
    @Test
    fun rightEdgeUsesReversePhysicalDirectionWithoutChangingTheContract() {
        val controller = EdgeBackController(
            EdgeBackConfig(
                containerWidthPx = 400f,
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
        val controller = EdgeBackController()
        val tracking = controller.reduce(
            controller.initialState(),
            EdgeBackEvent.Begin(pointerId = 3L, positionPx = 8f),
        )
        val unchanged = controller.reduce(tracking, EdgeBackEvent.End(pointerId = 4L))

        assertEquals(tracking, unchanged)
    }

    @Test
    fun lateGlobalOrMismatchedCancelCannotOverwriteStableDecision() {
        val controller = EdgeBackController(EdgeBackConfig(containerWidthPx = 400f))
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
}
