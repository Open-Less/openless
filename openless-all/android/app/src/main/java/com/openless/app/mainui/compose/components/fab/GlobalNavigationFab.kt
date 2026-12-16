package com.openless.app.mainui.compose.components.fab

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.semantics

import com.openless.app.mainui.compose.accessibility.OpenLessAccessibilitySemantics
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessFabIcon
import com.openless.app.mainui.compose.designsystem.OpenLessFloatingActionButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.navigation.FabRoute
import com.openless.app.mainui.compose.navigation.GlobalNavigationAccessibilityLabels
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState

/** Stable semantic/test identifiers for the typed FAB routes. */
object GlobalFabSemantics {
    const val ROOT = "openless.global_fab"

    fun route(route: FabRoute): String = "$ROOT.${route.stableId}"
}

/**
 * Global 56dp FAB. The viewport-owned portal renders the expanded menu so
 * opening it cannot remeasure or move the four dock items.
 */
@Composable
fun GlobalNavigationFab(
    state: PrimaryNavigationState,
    accessibilityLabels: GlobalNavigationAccessibilityLabels,
    onIntent: (PrimaryNavigationIntent) -> Unit,
    focusRequester: FocusRequester? = null,
    modifier: Modifier = Modifier,
) {
    if (!state.visible) {
        Box(
            modifier = modifier
                .testTag(GlobalFabSemantics.ROOT)
                .semantics(mergeDescendants = true) { invisibleToUser() },
        ) {}
        return
    }

    val tokens = OpenLessTheme.tokens
    val fabSemantics = OpenLessAccessibilitySemantics.action(
        label = if (state.fabMenuOpen) accessibilityLabels.closeFab else accessibilityLabels.openFab,
        selected = state.fabMenuOpen,
        enabled = state.enabled,
    )

    Box(modifier = modifier.size(tokens.spacing.fab).testTag(GlobalFabSemantics.ROOT)) {
        OpenLessFloatingActionButton(
            contentDescription = fabSemantics.contentDescription,
            state = OpenLessComponentState(
                enabled = fabSemantics.enabled,
                selected = fabSemantics.selected,
                contentDescription = fabSemantics.contentDescription,
            ),
            onClick = { onIntent(PrimaryNavigationIntent.ToggleFab) },
            modifier = Modifier
                .size(tokens.spacing.fab)
                .then(focusRequester?.let(Modifier::focusRequester) ?: Modifier)
                .semantics { contentDescription = fabSemantics.contentDescription },
        ) {
            OpenLessFabIcon(expanded = state.fabMenuOpen, enabled = fabSemantics.enabled)
        }
    }
}
