package com.openless.app.mainui.compose.motion

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MotionPrimitivesTest {
    @Test
    fun policyMapsAllReducedModesAndSnapsProgressWithoutAnIntermediateFrame() {
        val policy = MotionPolicy.from(
            reduceMotion = true,
            reduceTransparency = true,
            forcedColors = true,
        )

        assertTrue(policy.isReducedMotion)
        assertTrue(policy.isReducedTransparency)
        assertTrue(policy.usesForcedColors)
        assertEquals(1f, policy.resolveProgress(0.18f))
        assertEquals(0, policy.resolveDuration(440))
        assertEquals(0, policy.resolveDelay(160))
        assertEquals(1f, morphProgress(0.18f, policy))
    }

    @Test
    fun invalidNormalProgressAndScrollUseTheStableFirstFrame() {
        val normal = MotionPolicy()
        assertEquals(0f, normal.resolveProgress(Float.NaN), 0.0001f)
        assertEquals(0f, normal.resolveProgress(Float.POSITIVE_INFINITY), 0.0001f)
        assertEquals(0f, searchMorphProgress(Float.NaN, normal).progress, 0.0001f)
        assertEquals(0f, titleCollapseProgress(Float.NaN, policy = normal).progress, 0.0001f)

        val reduced = MotionPolicy.from(reduceMotion = true)
        assertEquals(1f, reduced.resolveProgress(Float.NaN), 0.0001f)
        assertEquals(0f, titleCollapseProgress(Float.POSITIVE_INFINITY, policy = reduced).progress, 0.0001f)
    }

    @Test
    fun springParametersRejectNonFiniteValues() {
        assertThrows(IllegalArgumentException::class.java) {
            InterruptibleSpringSpec(stiffness = Float.POSITIVE_INFINITY)
        }
        assertThrows(IllegalArgumentException::class.java) {
            InterruptibleSpringSpec(damping = Float.NaN)
        }
        assertThrows(IllegalArgumentException::class.java) {
            InterruptibleSpringSpec(mass = Float.NEGATIVE_INFINITY)
        }
    }

    @Test
    fun interruptibleSpringStartsAtCurrentValueAndRetargetsToTarget() {
        val spring = InterruptibleSpringSpec().retarget(
            currentValue = 0.42f,
            currentVelocity = 1.5f,
            targetValue = 1f,
        )

        assertEquals(0.42f, spring.valueAt(0), 0.0001f)
        assertTrue(spring.valueAt(32) > 0.42f)
        assertEquals(1f, spring.valueAt(10_000), 0.01f)

        val reduced = spring.copy(policy = MotionPolicy.from(reduceMotion = true))
        assertEquals(1f, reduced.valueAt(0), 0.0001f)
        assertEquals(1f, reduced.valueAt(32), 0.0001f)
    }

    @Test
    fun flipUsesCenterOriginToRestoreSourceBoundsAndReachesIdentity() {
        val from = MotionBounds(left = 20f, top = 30f, width = 100f, height = 50f)
        val to = MotionBounds(left = 0f, top = 0f, width = 200f, height = 100f)
        val first = flipTransform(from, to, 0f)
        val last = flipTransform(from, to, 1f)

        assertEquals(-30f, first.translationX, 0.0001f)
        assertEquals(5f, first.translationY, 0.0001f)
        assertEquals(0.5f, first.scaleX, 0.0001f)
        assertEquals(0.5f, first.scaleY, 0.0001f)
        val transformedCenterX = to.left + to.width / 2f + first.translationX
        val transformedCenterY = to.top + to.height / 2f + first.translationY
        val restoredLeft = transformedCenterX - to.width * first.scaleX / 2f
        val restoredTop = transformedCenterY - to.height * first.scaleY / 2f
        val restoredRight = transformedCenterX + to.width * first.scaleX / 2f
        val restoredBottom = transformedCenterY + to.height * first.scaleY / 2f
        assertEquals(from.left, restoredLeft, 0.0001f)
        assertEquals(from.top, restoredTop, 0.0001f)
        assertEquals(from.left + from.width, restoredRight, 0.0001f)
        assertEquals(from.top + from.height, restoredBottom, 0.0001f)
        assertEquals(0f, last.translationX, 0.0001f)
        assertEquals(0f, last.translationY, 0.0001f)
        assertEquals(1f, last.scaleX, 0.0001f)
        assertEquals(1f, last.scaleY, 0.0001f)

        val reduced = flipTransform(from, to, 0.18f, MotionPolicy.from(reduceMotion = true))
        assertEquals(last, reduced)
        assertEquals(1f, containerTransformProgress(0.18f, MotionPolicy.from(reduceMotion = true)))
    }

    @Test
    fun cascadeUsesNamedDesignTokensAndReducedMotionRemovesDelay() {
        assertEquals(160, cascadeDelayMillis(0))
        assertEquals(184, cascadeDelayMillis(1))
        assertEquals(280, cascadeDelayMillis(99))
        assertEquals(0, cascadeDelayMillis(4, MotionPolicy.from(reduceMotion = true)))
    }

    @Test
    fun titleAndSearchHelpersUseStableWireframeProgress() {
        val titleAtStart = titleCollapseProgress(0f)
        val titleAtEnd = titleCollapseProgress(36f)
        assertEquals(0f, titleAtStart.progress, 0.0001f)
        assertEquals(1f, titleAtStart.largeTitleAlpha, 0.0001f)
        assertEquals(0.52f, titleAtStart.centeredTitleAlpha, 0.0001f)
        assertEquals(1f, titleAtEnd.progress, 0.0001f)
        assertEquals(0f, titleAtEnd.largeTitleAlpha, 0.0001f)
        assertEquals(1f, titleAtEnd.centeredTitleAlpha, 0.0001f)

        val reduced = MotionPolicy.from(reduceMotion = true)
        assertEquals(0f, titleCollapseProgress(0f, policy = reduced).progress, 0.0001f)
        assertEquals(0f, titleCollapseProgress(18f, policy = reduced).progress, 0.0001f)
        assertEquals(1f, titleCollapseProgress(19f, policy = reduced).progress, 0.0001f)
        assertEquals(1f, titleCollapseProgress(36f, policy = reduced).progress, 0.0001f)

        val search = searchMorphProgress(0.25f)
        assertEquals(0.25f, search.progress, 0.0001f)
        assertEquals(0.75f, search.sourceAlpha, 0.0001f)
        assertEquals(0.25f, search.destinationAlpha, 0.0001f)
        assertEquals(1f, searchMorphProgress(0f, MotionPolicy.from(reduceMotion = true)).progress, 0.0001f)
    }

    @Test
    fun edgeBackCommitsOnDisplacementOrForwardVelocityAndReboundsOtherwise() {
        val controller = EdgeBackController(EdgeBackConfig.fromMeasuredPixels(400f, 28f))
        val initial = controller.initialState()
        val tracking = controller.reduce(initial, EdgeBackEvent.Begin(pointerId = 7L, positionPx = 12f))
        val moved = controller.reduce(tracking, EdgeBackEvent.Update(7L, 160f))
        val committed = controller.reduce(moved, EdgeBackEvent.End(7L))
        assertEquals(EdgeBackDecision.COMMIT, committed.decision)
        assertEquals(1f, committed.progress, 0.0001f)
        assertTrue(committed.isStable)

        val velocityTracking = controller.reduce(initial, EdgeBackEvent.Begin(8L, 12f))
        val velocityCommit = controller.reduce(
            velocityTracking,
            EdgeBackEvent.End(8L, MotionTokens.EdgeBackCommitVelocityPxPerSecond),
        )
        assertEquals(EdgeBackDecision.COMMIT, velocityCommit.decision)

        val reboundTracking = controller.reduce(initial, EdgeBackEvent.Begin(9L, 12f))
        val reboundMoved = controller.reduce(reboundTracking, EdgeBackEvent.Update(9L, 80f))
        val rebound = controller.reduce(reboundMoved, EdgeBackEvent.End(9L))
        assertEquals(EdgeBackDecision.REBOUND, rebound.decision)
        assertEquals(0f, rebound.progress, 0.0001f)

        val shortFastTracking = controller.reduce(initial, EdgeBackEvent.Begin(10L, 12f))
        val shortFastMoved = controller.reduce(
            shortFastTracking,
            EdgeBackEvent.Update(10L, 20f, MotionTokens.EdgeBackCommitVelocityPxPerSecond),
        )
        val shortFastCommit = controller.reduce(shortFastMoved, EdgeBackEvent.End(10L))
        assertEquals(EdgeBackDecision.COMMIT, shortFastCommit.decision)
    }

    @Test
    fun edgeBackCancellationAndReentryStartFromAStableFirstFrame() {
        val controller = EdgeBackController(EdgeBackConfig.fromMeasuredPixels(400f, 28f))
        val tracking = controller.reduce(controller.initialState(), EdgeBackEvent.Begin(11L, 10f))
        val cancelled = controller.reduce(
            tracking,
            EdgeBackEvent.Cancel(11L, EdgeBackCancelReason.POINTER_CANCEL),
        )
        assertEquals(EdgeBackDecision.CANCELLED, cancelled.decision)
        assertEquals(tracking.startPositionPx, cancelled.currentPositionPx, 0.0001f)
        assertEquals(0f, cancelled.displacementPx, 0.0001f)
        assertEquals(0f, cancelled.progress, 0.0001f)
        assertFalse(cancelled.isTracking)

        val touchTracking = controller.reduce(cancelled, EdgeBackEvent.Begin(14L, 10f))
        val touchMoved = controller.reduce(touchTracking, EdgeBackEvent.Update(14L, 120f, 900f))
        val touchCancelled = controller.reduce(
            touchMoved,
            EdgeBackEvent.Cancel(14L, EdgeBackCancelReason.TOUCH_CANCEL),
        )
        assertEquals(10f, touchCancelled.currentPositionPx, 0.0001f)
        assertEquals(0f, touchCancelled.displacementPx, 0.0001f)
        assertEquals(0f, touchCancelled.progress, 0.0001f)

        val reentry = controller.reduce(cancelled, EdgeBackEvent.Begin(12L, 10f))
        assertTrue(reentry.isTracking)
        assertEquals(0f, reentry.progress, 0.0001f)
        assertEquals(0f, reentry.displacementPx, 0.0001f)
        assertEquals(EdgeBackDecision.NONE, reentry.decision)

        val outside = controller.reduce(reentry, EdgeBackEvent.Update(99L, 100f))
        assertEquals(reentry, outside)
        val rejected = controller.reduce(cancelled, EdgeBackEvent.Begin(13L, 40f))
        assertEquals(EdgeBackDecision.IGNORED, rejected.decision)
    }
}
