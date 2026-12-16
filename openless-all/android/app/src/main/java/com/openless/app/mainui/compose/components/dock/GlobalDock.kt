package com.openless.app.mainui.compose.components.dock

import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.matchParentSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.compose.accessibility.AccessibilityRole
import com.openless.app.mainui.compose.accessibility.OpenLessAccessibilitySemantics
import com.openless.app.mainui.compose.components.fab.GlobalNavigationFab
import com.openless.app.mainui.compose.designsystem.OpenLessPrimaryDock
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.designsystem.PrimaryDockLayout
import com.openless.app.mainui.compose.navigation.GlobalDockContract
import com.openless.app.mainui.compose.navigation.GlobalDockItem
import com.openless.app.mainui.compose.navigation.GlobalNavigationAccessibilityLabels
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState

/** Stable semantic/test identifiers for the four permanent dock targets. */
object GlobalDockSemantics {
    const val ROOT = "openless.global_dock"

    fun item(item: GlobalDockItem): String = "$ROOT.${item.stableId}"
}

/**
 * Four-item global dock: home, vocabulary, styles, and settings. History is
 * intentionally not rendered here; its shared destination remains reachable
 * through the typed FAB route.
 */
@Composable
fun GlobalDock(
    state: PrimaryNavigationState,
    labels: DockLabels,
    accessibilityLabels: GlobalNavigationAccessibilityLabels,
    onIntent: (PrimaryNavigationIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val frame = modifier.height(PrimaryDockLayout.height).fillMaxWidth().testTag(GlobalDockSemantics.ROOT)
    if (!state.visible) {
        Box(frame.semantics(mergeDescendants = true) { invisibleToUser() }) {}
        return
    }
    val items = GlobalDockContract.items
    val titles = remember(labels) { items.map { GlobalDockContract.label(it, labels) } }
    val selectedIndex = GlobalDockContract.selectedIndex(state.route)
    val select: (Int) -> Unit = { index ->
        if (state.enabled && index in items.indices && index != selectedIndex) {
            onIntent(PrimaryNavigationIntent.SelectDock(items[index]))
        }
    }
    Box(frame.semantics { contentDescription = accessibilityLabels.dock }) {
        OpenLessPrimaryDock(titles, selectedIndex, state.enabled, select)
        // The fork owns all visuals and pointer gestures. Its cell slots do not
        // expose a Modifier; align keyboard and TalkBack targets to the same grid.
        Row(Modifier.matchParentSize().padding(PrimaryDockLayout.inset).selectableGroup()) {
            items.forEachIndexed { index, item ->
                val action = OpenLessAccessibilitySemantics.action(
                    label = titles[index],
                    role = AccessibilityRole.TAB,
                    enabled = state.enabled,
                    selected = index == selectedIndex,
                )
                val activate = { select(index) }
                Box(
                    Modifier.weight(1f).fillMaxHeight()
                        .testTag(GlobalDockSemantics.item(item))
                        .semantics {
                            role = Role.Tab
                            selected = action.selected
                            contentDescription = action.contentDescription
                            if (action.enabled) onClick { activate(); true } else disabled()
                        }
                        .dockKeyboardTarget(action.enabled, activate),
                ) {}
            }
        }
    }
}

@Composable
private fun Modifier.dockKeyboardTarget(enabled: Boolean, activate: () -> Unit): Modifier {
    val tokens = OpenLessTheme.tokens
    var focused by remember { mutableStateOf(false) }
    var armed by remember(enabled) { mutableStateOf<Key?>(null) }
    return then(if (focused) Modifier.border(2.dp, tokens.colors.focusIndicator, tokens.shapes.pill) else Modifier)
        .onFocusChanged {
            focused = it.isFocused
            if (!focused) armed = null
        }
        .onKeyEvent { event ->
            if (!enabled || !focused) return@onKeyEvent false
            when (event.key) {
                Key.Enter, Key.NumPadEnter, Key.Spacebar, Key.DirectionCenter -> {
                    if (event.type == KeyEventType.KeyDown && event.nativeKeyEvent.repeatCount == 0) armed = event.key
                    if (event.type == KeyEventType.KeyUp && armed == event.key) {
                        armed = null
                        if (!event.nativeKeyEvent.isCanceled) activate()
                    }
                    true
                }
                else -> false
            }
        }
        .focusable(enabled = enabled)
}

/** Dock and FAB share a fixed row; FAB menu content is drawn above it as an overlay. */
@Composable
fun GlobalDockAndFab(
    state: PrimaryNavigationState,
    labels: DockLabels,
    accessibilityLabels: GlobalNavigationAccessibilityLabels,
    onIntent: (PrimaryNavigationIntent) -> Unit,
    fabFocusRequester: FocusRequester? = null,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = modifier
            .fillMaxWidth()
            .height(PrimaryDockLayout.height),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        GlobalDock(
            state = state,
            labels = labels,
            accessibilityLabels = accessibilityLabels,
            onIntent = onIntent,
            modifier = Modifier.weight(1f),
        )
        Spacer(modifier = Modifier.width(PrimaryDockLayout.gap))
        Box(
            modifier = Modifier
                .width(tokens.spacing.fab)
                .height(PrimaryDockLayout.height),
            contentAlignment = Alignment.Center,
        ) {
            GlobalNavigationFab(
                state = state,
                accessibilityLabels = accessibilityLabels,
                onIntent = onIntent,
                focusRequester = fabFocusRequester,
            )
        }
    }
}
