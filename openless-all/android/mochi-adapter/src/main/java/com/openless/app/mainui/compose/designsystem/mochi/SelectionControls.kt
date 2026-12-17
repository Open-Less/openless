package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import ui.feice.mochi.basic.MochiBarIconButton
import ui.feice.mochi.basic.MochiButtonDefaults
import ui.feice.mochi.basic.MochiButtonColors
import ui.feice.mochi.basic.MochiCheckbox
import ui.feice.mochi.basic.MochiCheckboxDefaults
import ui.feice.mochi.basic.MochiSelectionToolbar
import ui.feice.mochi.icons.MochiLucideIcon

/** OpenLess-owned wrapper for the pinned fork's real selection checkbox. */
@Composable
fun OpenLessSelectionCheckbox(
    checked: Boolean,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onCheckedChange: ((Boolean) -> Unit)? = null,
) {
    MochiCheckbox(
        checked = checked,
        onCheckedChange = onCheckedChange,
        modifier = modifier,
        enabled = enabled,
        colors = MochiCheckboxDefaults.colors(),
    )
}

/**
 * OpenLess-owned wrapper for the pinned fork's real selection toolbar.
 * The feature supplies semantic colors and callbacks; Mochi owns toolbar layout,
 * action hit targets, and the checkbox/toolbar visual implementation.
 */
@Composable
fun OpenLessSelectionToolbar(
    title: String,
    edgeColor: Color,
    destructiveContentColor: Color,
    disabledContentColor: Color,
    shareEnabled: Boolean,
    deleteEnabled: Boolean,
    onShare: () -> Unit,
    onDelete: () -> Unit,
    deleteFocusRequester: FocusRequester? = null,
    modifier: Modifier = Modifier,
) {
    val barColors = MochiButtonDefaults.barColors()
    val deleteColors = barColors.copy(
        content = destructiveContentColor,
        disabledContent = disabledContentColor,
    )
    MochiSelectionToolbar(
        title = title,
        modifier = modifier,
        edgeColor = edgeColor,
        windowInsets = WindowInsets.navigationBars,
        leading = {
            SelectionToolbarIcon(
                label = "Share selected with keyboard",
                icon = "share",
                enabled = shareEnabled,
                colors = barColors,
                onClick = onShare,
            )
        },
        trailing = {
            SelectionToolbarIcon(
                label = "Delete selected",
                icon = "trash",
                enabled = deleteEnabled,
                colors = deleteColors,
                focusRequester = deleteFocusRequester,
                onClick = onDelete,
            )
        },
    )
}

@Composable
private fun SelectionToolbarIcon(
    label: String,
    icon: String,
    enabled: Boolean,
    colors: MochiButtonColors,
    focusRequester: FocusRequester? = null,
    onClick: () -> Unit,
) {
    MochiBarIconButton(
        onClick = onClick,
        enabled = enabled,
        colors = colors,
        modifier = Modifier
            .then(focusRequester?.let(Modifier::focusRequester) ?: Modifier)
            .semantics { contentDescription = label },
        contentKey = icon,
    ) {
        MochiLucideIcon(
            name = icon,
            tint = if (enabled) colors.content else colors.disabledContent,
            size = 18.dp,
            contentDescription = null,
        )
    }
}
