package com.openless.app.mainui.compose.motion

import kotlin.math.max

/** Physical edge from which the global back gesture begins. */
enum class EdgeBackSide {
    LEFT,
    RIGHT,
}

data class EdgeBackConfig(
    val containerWidthPx: Float,
    val edgeZonePx: Float,
    val side: EdgeBackSide = EdgeBackSide.LEFT,
    val commitDisplacementFraction: Float = MotionTokens.EdgeBackCommitDisplacementFraction,
    val commitVelocityPxPerSecond: Float = MotionTokens.EdgeBackCommitVelocityPxPerSecond,
) {
    init {
        require(containerWidthPx.isFinite() && containerWidthPx > 0f) {
            "containerWidthPx must be finite and positive"
        }
        require(edgeZonePx.isFinite() && edgeZonePx > 0f && edgeZonePx <= containerWidthPx) {
            "edgeZonePx must be within the container"
        }
        require(commitDisplacementFraction in 0f..1f) {
            "commitDisplacementFraction must be between 0 and 1"
        }
        require(commitVelocityPxPerSecond >= 0f) {
            "commitVelocityPxPerSecond must not be negative"
        }
    }

    companion object {
        fun fromMeasuredPixels(
            containerWidthPx: Float,
            edgeZonePx: Float,
            side: EdgeBackSide = EdgeBackSide.LEFT,
            commitDisplacementFraction: Float = MotionTokens.EdgeBackCommitDisplacementFraction,
            commitVelocityPxPerSecond: Float = MotionTokens.EdgeBackCommitVelocityPxPerSecond,
        ): EdgeBackConfig = EdgeBackConfig(
            containerWidthPx = containerWidthPx,
            edgeZonePx = edgeZonePx,
            side = side,
            commitDisplacementFraction = commitDisplacementFraction,
            commitVelocityPxPerSecond = commitVelocityPxPerSecond,
        )

        fun fromDensity(
            containerWidthPx: Float,
            density: Float,
            side: EdgeBackSide = EdgeBackSide.LEFT,
            commitDisplacementFraction: Float = MotionTokens.EdgeBackCommitDisplacementFraction,
            commitVelocityPxPerSecond: Float = MotionTokens.EdgeBackCommitVelocityPxPerSecond,
        ): EdgeBackConfig {
            require(density.isFinite() && density > 0f) {
                "density must be finite and positive"
            }
            return fromMeasuredPixels(
                containerWidthPx = containerWidthPx,
                edgeZonePx = MotionTokens.EdgeBackEdgeZoneDp * density,
                side = side,
                commitDisplacementFraction = commitDisplacementFraction,
                commitVelocityPxPerSecond = commitVelocityPxPerSecond,
            )
        }
    }
}

enum class EdgeBackPhase {
    IDLE,
    TRACKING,
}

enum class EdgeBackDecision {
    NONE,
    COMMIT,
    REBOUND,
    CANCELLED,
    IGNORED,
}

enum class EdgeBackCancelReason {
    POINTER_CANCEL,
    TOUCH_CANCEL,
    EXPLICIT,
}

data class EdgeBackState(
    val phase: EdgeBackPhase = EdgeBackPhase.IDLE,
    val pointerId: Long? = null,
    val startPositionPx: Float = 0f,
    val currentPositionPx: Float = 0f,
    val displacementPx: Float = 0f,
    val velocityPxPerSecond: Float = 0f,
    val progress: Float = 0f,
    val decision: EdgeBackDecision = EdgeBackDecision.NONE,
    val cancelReason: EdgeBackCancelReason? = null,
) {
    val isTracking: Boolean get() = phase == EdgeBackPhase.TRACKING
    val isStable: Boolean get() = phase == EdgeBackPhase.IDLE
}

sealed class EdgeBackEvent {
    data class Begin(
        val pointerId: Long,
        val positionPx: Float,
    ) : EdgeBackEvent()

    data class Update(
        val pointerId: Long,
        val positionPx: Float,
        val velocityPxPerSecond: Float = 0f,
    ) : EdgeBackEvent()

    data class End(
        val pointerId: Long,
        val velocityPxPerSecond: Float? = null,
    ) : EdgeBackEvent()

    data class Cancel(
        val pointerId: Long?,
        val reason: EdgeBackCancelReason,
    ) : EdgeBackEvent()
}

/**
 * Pure reducer for the single global edge-back owner. A screen should delegate
 * all begin/update/end/cancel events to this controller rather than installing
 * its own listener. The controller holds no mutable platform state.
 */
class OpenLessEdgeBackController(
    val config: EdgeBackConfig,
) {
    fun initialState(): EdgeBackState = EdgeBackState()

    fun reduce(state: EdgeBackState, event: EdgeBackEvent): EdgeBackState = when (event) {
        is EdgeBackEvent.Begin -> begin(state, event.pointerId, event.positionPx)
        is EdgeBackEvent.Update -> update(
            state,
            event.pointerId,
            event.positionPx,
            event.velocityPxPerSecond,
        )

        is EdgeBackEvent.End -> end(
            state,
            event.pointerId,
            event.velocityPxPerSecond ?: state.velocityPxPerSecond,
        )
        is EdgeBackEvent.Cancel -> cancel(state, event.pointerId, event.reason)
    }

    fun begin(state: EdgeBackState, pointerId: Long, positionPx: Float): EdgeBackState {
        if (state.isTracking || !positionPx.isFinite()) return state
        if (!isInsideEdgeZone(positionPx)) {
            return stable(state, EdgeBackDecision.IGNORED)
        }
        return EdgeBackState(
            phase = EdgeBackPhase.TRACKING,
            pointerId = pointerId,
            startPositionPx = positionPx,
            currentPositionPx = positionPx,
            displacementPx = 0f,
            velocityPxPerSecond = 0f,
            progress = 0f,
            decision = EdgeBackDecision.NONE,
        )
    }

    fun update(
        state: EdgeBackState,
        pointerId: Long,
        positionPx: Float,
        velocityPxPerSecond: Float = 0f,
    ): EdgeBackState {
        if (!state.isTracking || state.pointerId != pointerId || !positionPx.isFinite()) {
            return state
        }
        val displacement = max(0f, direction * (positionPx - state.startPositionPx))
        return state.copy(
            currentPositionPx = positionPx,
            displacementPx = displacement,
            velocityPxPerSecond = velocityPxPerSecond,
            progress = (displacement / config.containerWidthPx).coerceIn(0f, 1f),
        )
    }

    fun end(
        state: EdgeBackState,
        pointerId: Long,
        velocityPxPerSecond: Float = state.velocityPxPerSecond,
    ): EdgeBackState {
        if (!state.isTracking || state.pointerId != pointerId) return state
        val forwardVelocity = direction * velocityPxPerSecond
        val commit = state.displacementPx >= config.containerWidthPx * config.commitDisplacementFraction ||
            forwardVelocity >= config.commitVelocityPxPerSecond
        return if (commit) {
            stable(
                state,
                decision = EdgeBackDecision.COMMIT,
                currentPositionPx = state.startPositionPx + direction * config.containerWidthPx,
                displacementPx = config.containerWidthPx,
                velocityPxPerSecond = velocityPxPerSecond,
                progress = 1f,
            )
        } else {
            stable(
                state,
                decision = EdgeBackDecision.REBOUND,
                currentPositionPx = state.startPositionPx,
                displacementPx = 0f,
                velocityPxPerSecond = velocityPxPerSecond,
                progress = 0f,
            )
        }
    }

    fun cancel(
        state: EdgeBackState,
        pointerId: Long?,
        reason: EdgeBackCancelReason,
    ): EdgeBackState {
        if (!state.isTracking) return state
        if (state.isTracking && pointerId != null && state.pointerId != pointerId) return state
        return stable(
            state,
            decision = EdgeBackDecision.CANCELLED,
            currentPositionPx = state.startPositionPx,
            displacementPx = 0f,
            velocityPxPerSecond = 0f,
            progress = 0f,
            cancelReason = reason,
        )
    }

    private val direction: Float
        get() = if (config.side == EdgeBackSide.LEFT) 1f else -1f

    private fun isInsideEdgeZone(positionPx: Float): Boolean = when (config.side) {
        EdgeBackSide.LEFT -> positionPx in 0f..config.edgeZonePx
        EdgeBackSide.RIGHT -> positionPx in
            (config.containerWidthPx - config.edgeZonePx)..config.containerWidthPx
    }

    private fun stable(
        state: EdgeBackState,
        decision: EdgeBackDecision,
        currentPositionPx: Float = state.currentPositionPx,
        displacementPx: Float = state.displacementPx,
        velocityPxPerSecond: Float = state.velocityPxPerSecond,
        progress: Float = state.progress,
        cancelReason: EdgeBackCancelReason? = null,
    ): EdgeBackState = state.copy(
        phase = EdgeBackPhase.IDLE,
        pointerId = null,
        currentPositionPx = currentPositionPx,
        displacementPx = displacementPx,
        velocityPxPerSecond = velocityPxPerSecond,
        progress = progress,
        decision = decision,
        cancelReason = cancelReason,
    )
}

/** Short product-facing name without exposing any platform gesture type. */
typealias EdgeBackController = OpenLessEdgeBackController
