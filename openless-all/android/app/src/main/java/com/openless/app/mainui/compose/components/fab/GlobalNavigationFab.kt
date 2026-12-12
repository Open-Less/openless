package com.openless.app.mainui.compose.components.fab

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.compose.accessibility.OpenLessAccessibilitySemantics
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessFloatingActionButton
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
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
 * Global 56dp FAB. Its expanded menu is an overlay child of the fixed FAB
 * bounds, so opening it cannot remeasure or move the four dock items.
 */
@Composable
fun GlobalNavigationFab(
    state: PrimaryNavigationState,
    labels: DockLabels,
    accessibilityLabels: GlobalNavigationAccessibilityLabels,
    onIntent: (PrimaryNavigationIntent) -> Unit,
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

    Box(
        modifier = modifier
            .size(tokens.spacing.fab)
            .testTag(GlobalFabSemantics.ROOT),
    ) {
        if (state.fabMenuOpen) {
            OpenLessGlassSurface(
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .offset(y = -(tokens.spacing.fab + 10.dp))
                    .width(202.dp)
                    .padding(8.dp)
                    .testTag("$ROOT_MENU.$ROOT_MENU_PANEL"),
                contentDescription = accessibilityLabels.fabMenu,
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    FabRoute.values().forEach { route ->
                        val label = route.label(labels)
                        OpenLessSemanticButton(
                            label = label,
                            state = OpenLessComponentState(
                                enabled = state.enabled,
                                contentDescription = label,
                            ),
                            modifier = Modifier
                                .fillMaxWidth()
                                .testTag(GlobalFabSemantics.route(route)),
                            onClick = {
                                onIntent(PrimaryNavigationIntent.OpenFabRoute(route))
                            },
                            content = {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.Start,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    BasicText(label, style = tokens.typography.body)
                                }
                            },
                        )
                    }
                }
            }
        }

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
                .semantics { contentDescription = fabSemantics.contentDescription },
        ) {
            BasicText(
                text = if (state.fabMenuOpen) "×" else "+",
                style = tokens.typography.title.copy(color = tokens.colors.onAccent),
            )
        }
    }
}

private const val ROOT_MENU = "openless.global_fab_menu"
private const val ROOT_MENU_PANEL = "panel"

private fun FabRoute.label(labels: DockLabels): String = when (this) {
    FabRoute.MARKET -> labels.marketplace
    FabRoute.TRANSLATION -> labels.translation
    FabRoute.HISTORY -> labels.history
}
