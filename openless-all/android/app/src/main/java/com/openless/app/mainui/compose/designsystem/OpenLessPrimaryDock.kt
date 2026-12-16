package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.mochi.MochiDockBar

/** DOCK-01 visible geometry, not the legacy tabBar layout slot or standalone page tail. */
internal object PrimaryDockLayout {
    val side = 14.dp
    val bottom = 22.dp
    val height = 56.dp
    val gap = 10.dp
    val inset = 4.dp
    val clearance = 104.dp
    val pageShift = 14.dp
    const val PageMillis = 200
}

@Composable
internal fun OpenLessPrimaryDock(
    labels: List<String>,
    selectedIndex: Int?,
    enabled: Boolean,
    onSelect: (Int) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val colors = tokens.colors
    // The product supplies one focus/semantics node per cell. Do not expose the
    // fork's transient two-tree glass animation as a second set of actions.
    BoxWithConstraints(Modifier.fillMaxSize().clearAndSetSemantics {}) {
        MochiDockBar(
            labels = labels,
            selectedIndex = selectedIndex,
            enabled = enabled,
            height = PrimaryDockLayout.height,
            itemWidth = maxWidth / labels.size,
            surface = colors.surfaceElevated,
            ink = if (enabled) colors.contentPrimary else colors.disabledContent,
            accent = if (enabled) colors.accent else colors.disabledContent,
            selection = colors.dockSelection,
            flat = colors.isFlat,
            sampled = tokens.glass.enabled,
            modifier = Modifier.fillMaxSize(),
            onSelect = onSelect,
        )
    }
}
