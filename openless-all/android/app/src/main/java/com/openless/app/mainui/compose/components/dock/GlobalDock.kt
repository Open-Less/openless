package com.openless.app.mainui.compose.components.dock

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.weight
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.compose.accessibility.AccessibilityRole
import com.openless.app.mainui.compose.accessibility.OpenLessAccessibilitySemantics
import com.openless.app.mainui.compose.components.fab.GlobalNavigationFab
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.motion.MotionPolicy
import com.openless.app.mainui.compose.motion.MotionTokens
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
    val tokens = OpenLessTheme.tokens
    if (!state.visible) {
        Box(
            modifier = modifier
                .height(tokens.spacing.tabBar)
                .fillMaxWidth()
                .testTag(GlobalDockSemantics.ROOT)
                .semantics(mergeDescendants = true) { invisibleToUser() },
        ) {}
        return
    }

    val selectedIndex = GlobalDockContract.selectedIndex(state.route)
    val motionPolicy = remember(tokens.motion.reduced) {
        MotionPolicy.from(reduceMotion = tokens.motion.reduced)
    }

    BoxWithConstraints(
        modifier = modifier
            .height(tokens.spacing.tabBar)
            .fillMaxWidth()
            .testTag(GlobalDockSemantics.ROOT),
    ) {
        val tabWidth = maxWidth / GlobalDockContract.items.size
        val animatedIndex by animateFloatAsState(
            targetValue = selectedIndex?.toFloat() ?: 0f,
            animationSpec = if (motionPolicy.isReducedMotion) {
                snap()
            } else {
                spring(
                    stiffness = MotionTokens.DefaultSpringStiffness,
                    dampingRatio = Spring.DampingRatioLowBouncy,
                )
            },
            label = "global-dock-active-indicator",
        )

        OpenLessGlassSurface(
            modifier = Modifier.fillMaxSize(),
            contentDescription = accessibilityLabels.dock,
        ) {
            Box(Modifier.fillMaxSize()) {
                Box(
                    modifier = Modifier
                        .offset(x = 4.dp + tabWidth * animatedIndex)
                        .width(tabWidth - 8.dp)
                        .fillMaxHeight()
                        .padding(vertical = 4.dp)
                        .alpha(if (selectedIndex == null) 0f else 1f)
                        .background(tokens.colors.dockSelection, tokens.shapes.pill),
                )
                Row(Modifier.fillMaxSize()) {
                    GlobalDockContract.items.forEach { item ->
                        val label = GlobalDockContract.label(item, labels)
                        val selected = item == state.selectedDockItem
                        val semantics = OpenLessAccessibilitySemantics.action(
                            label = label,
                            role = AccessibilityRole.TAB,
                            enabled = state.enabled,
                            selected = selected,
                        )
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxHeight()
                                .defaultMinSize(minWidth = tokens.spacing.touchTarget)
                                .testTag(GlobalDockSemantics.item(item))
                                .clickable(
                                    enabled = semantics.enabled,
                                    role = Role.Tab,
                                    onClick = {
                                        if (!selected) onIntent(PrimaryNavigationIntent.SelectDock(item))
                                    },
                                )
                                .semantics {
                                    role = Role.Tab
                                    this.selected = semantics.selected
                                    contentDescription = semantics.contentDescription
                                    if (!semantics.enabled) disabled()
                                }
                                .padding(horizontal = 2.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            BasicText(
                                text = label,
                                style = tokens.typography.captionSmall.copy(
                                    color = if (selected) {
                                        tokens.colors.accent
                                    } else {
                                        tokens.colors.contentSecondary
                                    },
                                ),
                            )
                        }
                    }
                }
            }
        }
    }
}

/** Reserve the wireframe's 80dp overlay tail without moving dock items. */
@Composable
fun GlobalDockClearance(modifier: Modifier = Modifier) {
    Spacer(modifier.height(OpenLessTheme.tokens.spacing.dockClearance))
}

/** Dock and FAB share a fixed row; FAB menu content is drawn above it as an overlay. */
@Composable
fun GlobalDockAndFab(
    state: PrimaryNavigationState,
    labels: DockLabels,
    accessibilityLabels: GlobalNavigationAccessibilityLabels,
    onIntent: (PrimaryNavigationIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = modifier
            .fillMaxWidth()
            .height(tokens.spacing.tabBar),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        GlobalDock(
            state = state,
            labels = labels,
            accessibilityLabels = accessibilityLabels,
            onIntent = onIntent,
            modifier = Modifier.weight(1f),
        )
        Spacer(modifier = Modifier.width(10.dp))
        Box(
            modifier = Modifier
                .width(tokens.spacing.fab)
                .height(tokens.spacing.tabBar),
            contentAlignment = Alignment.Center,
        ) {
            GlobalNavigationFab(
                state = state,
                labels = labels,
                accessibilityLabels = accessibilityLabels,
                onIntent = onIntent,
            )
        }
    }
}
