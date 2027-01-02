package com.openless.app.mainui.compose.navigation

import android.app.Activity
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker
import androidx.window.layout.WindowMetricsCalculator
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map

// A horizontal crease can be a clamshell in tabletop posture. Only a vertical
// book hinge in a landscape display qualifies for the Duo inner-screen rail.
internal fun innerDockPlacement(
    verticalHinge: Boolean,
    displayWidth: Int,
    displayHeight: Int,
    multiWindow: Boolean,
    left: Int,
    width: Int,
): DockPlacement = foldDockPlacement(
    if (verticalHinge) FoldSurface.INNER else FoldSurface.UNKNOWN,
    displayWidth, displayHeight, multiWindow, left, width,
)

/** Cold flow: collecting it owns the AndroidX listener; cancellation detaches it. */
internal fun Activity.foldWindowPlacements(): Flow<DockPlacement> = flow {
    val metrics = WindowMetricsCalculator.getOrCreate()
    WindowInfoTracker.getOrCreate(this@foldWindowPlacements)
        .windowLayoutInfo(this@foldWindowPlacements)
        .map { layout ->
            layout.displayFeatures.any { it is FoldingFeature && it.orientation == FoldingFeature.Orientation.VERTICAL }
        }
        .collect { vertical ->
            val full = metrics.computeMaximumWindowMetrics(this@foldWindowPlacements).bounds
            val current = metrics.computeCurrentWindowMetrics(this@foldWindowPlacements).bounds
            emit(innerDockPlacement(vertical, full.width(), full.height(), isInMultiWindowMode,
                current.left - full.left, current.width()))
        }
}.catch { error ->
    if (error !is RuntimeException && error !is LinkageError) throw error
    emit(DockPlacement.BOTTOM)
}.distinctUntilChanged()
