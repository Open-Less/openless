package com.openless.app.mainui.compose.navigation

internal enum class FoldSurface { UNKNOWN, COVER, INNER }
internal enum class DockPlacement { BOTTOM, LEFT, RIGHT }

/** Physical pixel bounds, not dp breakpoints. A split pane can be portrait on a landscape display.
 * Absence of a hinge is not evidence for COVER: phones and tablets report no hinge either.
 */
internal fun foldDockPlacement(
    surface: FoldSurface,
    displayWidth: Int,
    displayHeight: Int,
    split: Boolean = false,
    windowLeft: Int = 0,
    windowWidth: Int = displayWidth,
): DockPlacement {
    if (displayWidth <= 0 || displayHeight <= 0 || windowWidth <= 0) return DockPlacement.BOTTOM
    if (surface == FoldSurface.UNKNOWN ||
        (surface == FoldSurface.INNER && displayWidth <= displayHeight)
    ) return DockPlacement.BOTTOM
    val rightMargin = displayWidth.toLong() - windowWidth - windowLeft
    return if (split && windowLeft >= 0 && windowLeft < rightMargin) {
        DockPlacement.LEFT
    } else DockPlacement.RIGHT
}
