package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.collections.immutable.toImmutableList
import ui.feice.mochi.basic.MochiConfirmationDialogBox
import ui.feice.mochi.basic.MochiDialogAction
import ui.feice.mochi.basic.MochiDialogActionRole
import ui.feice.mochi.anim.LocalMochiReduceMotion
import ui.feice.mochi.basic.MochiAlign
import ui.feice.mochi.basic.MochiDropdown
import ui.feice.mochi.basic.MochiDropdownBehavior
import ui.feice.mochi.basic.MochiDropdownDefaults
import ui.feice.mochi.basic.MochiItem
import ui.feice.mochi.basic.MochiItemLayout
import ui.feice.mochi.basic.MochiOpenMode
import ui.feice.mochi.basic.MochiSheet
import ui.feice.mochi.basic.MochiSheetDetent
import ui.feice.mochi.basic.MochiToastHost
import ui.feice.mochi.basic.rememberMochiSheetState
import ui.feice.mochi.basic.rememberMochiToastState

/** The fork mounts in the existing DecorView, carrying the calling theme and rebinding IME/focus. */
@Composable
fun OverlaySheet(
    visible: Boolean,
    configuration: Boolean,
    busy: Boolean,
    surface: Color,
    onDismiss: () -> Unit,
    content: @Composable (Boolean) -> Unit,
) {
    val state = rememberMochiSheetState(detents = listOf(
        if (configuration) MochiSheetDetent.Large else MochiSheetDetent.Medium,
    ))
    val dismiss by rememberUpdatedState(onDismiss)
    // The fork owns gestures, Back, and its exit animation. A swipe is not cancellation of a write.
    LaunchedEffect(visible, busy) {
        if (visible && !state.isVisible) state.show()
        if (!visible && state.isVisible) state.hide()
    }
    MochiSheet(
        state = state, color = surface, grabber = false, hideNavigationBar = false,
        onDismiss = {
            if (visible && !state.isVisible) {
                if (busy) state.show() else dismiss()
            }
        },
    ) {
        content(visible && state.isVisible && !busy)
    }
}

data class OverlayChoice(val title: String, val enabled: Boolean, val destructive: Boolean)

@Composable
fun OverlayDropdown(
    expanded: Boolean,
    enabled: Boolean,
    choices: List<OverlayChoice>,
    highlighted: Int,
    surface: Color,
    ink: Color,
    danger: Color,
    width: Dp,
    modifier: Modifier,
    onExpandedChange: (Boolean) -> Unit,
    onChoice: (Int) -> Unit,
    button: @Composable () -> Unit,
) {
    val colors = MochiDropdownDefaults.dropdownColors(
        buttonColor = surface, buttonContentColor = ink, panelColor = surface,
        panelContentColor = ink, destructiveColor = danger,
    )
    val behavior = MochiDropdownBehavior(openMode = MochiOpenMode.Cover, align = MochiAlign.End,
        itemLayout = MochiItemLayout.Ios, dismissDelayMillis = 0L)
    // MochiItem.itemEnabled is internal. The fork exposes disabled rows on the same
    // DropdownCore through DialogAction. Keep an explicit, ordinary dismiss row:
    // ConfirmationDialogBox deliberately strips actions with role Cancel.
    if (choices.any { !it.enabled }) {
        val choose by rememberUpdatedState(onChoice)
        val actions = remember(choices, expanded, enabled) {
            choices.mapIndexed { index, item ->
                MochiDialogAction(label = item.title, enabled = enabled && item.enabled,
                    role = if (item.destructive) MochiDialogActionRole.Destructive else MochiDialogActionRole.Default,
                    onClick = { if (enabled && expanded && item.enabled) choose(index) })
            }.toImmutableList()
        }
        MochiConfirmationDialogBox(
            expanded = expanded, onExpandedChange = onExpandedChange, enabled = enabled,
            actions = actions, colors = colors, behavior = behavior, // fork fixes PopoverWidth for this overload.
            buttonPadding = PaddingValues(0.dp), modifier = modifier,
        ) { button() }
        return
    }
    val items = remember(choices) {
        choices.map { MochiItem(label = it.title, destructive = it.destructive, divider = it.destructive) }.toImmutableList()
    }
    MochiDropdown(
        expanded = expanded, enabled = enabled, items = items, selectedIndex = highlighted,
        modifier = modifier, menuWidth = width, buttonPadding = PaddingValues(0.dp),
        colors = colors, behavior = behavior,
        onExpandedChange = onExpandedChange,
        onItemClick = { if (expanded && enabled && it in choices.indices) onChoice(it) },
    ) { button() }
}

/** One host, replaced by event identity. The product owns the deadline and the -8dp entry. */
@Composable
fun OverlayToast(event: Any?, title: String, modifier: Modifier) {
    val host = rememberMochiToastState()
    // Null means dismiss on tap, not pointer pass-through. The pinned host has no passive flag.
    LaunchedEffect(event) {
        if (event == null) host.dismiss()
        else host.show(title = title, durationMillis = 2200L, onClick = null)
    }
    // Disable the fork's fly-in from above the status bar; its built-in 8dp margin is retained.
    CompositionLocalProvider(LocalMochiReduceMotion provides true) {
        MochiToastHost(state = host, modifier = modifier)
    }
}
