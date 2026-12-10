package com.openless.app.mainui.compose.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.weight
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.components.MainDockEntry
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import com.openless.app.mainui.compose.navigation.MainDockIntent
import com.openless.app.mainui.compose.navigation.MainDockUiState

/** Stateless Compose dock: immutable state down, typed intent up. */
@Composable
fun MainDock(
    state: MainDockUiState,
    onIntent: (MainDockIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    if (!state.visible) {
        // Do not retain hidden buttons in the semantics tree.
        Box(
            modifier = modifier
                .testTag(MainDockSemantics.ROOT)
                .semantics(mergeDescendants = true) { invisibleToUser() },
        )
        return
    }

    Row(
        modifier = modifier
            .testTag(MainDockSemantics.ROOT)
            .heightIn(min = tokens.spacing.dockHeight)
            .semantics { },
        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.dockGap),
    ) {
        DockPlatter(
            entries = state.plan.primary,
            state = state,
            onIntent = onIntent,
            modifier = Modifier.weight(1f),
        )
        DockPlatter(
            entries = state.plan.styles,
            state = state,
            onIntent = onIntent,
            modifier = Modifier.weight(1f),
        )
    }
}

/** Host layout seam for reserving the overlay tail without embedding a blank slab in the dock. */
@Composable
fun MainDockClearance(modifier: Modifier = Modifier) {
    Spacer(modifier.height(OpenLessTheme.tokens.spacing.dockClearance))
}

@Composable
private fun DockPlatter(
    entries: List<MainDockEntry>,
    state: MainDockUiState,
    onIntent: (MainDockIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = modifier
            .heightIn(min = tokens.spacing.dockHeight)
            .background(tokens.colors.surface, tokens.shapes.control)
            .border(1.dp, tokens.colors.outline, tokens.shapes.control)
            .padding(4.dp),
        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.dockGap),
    ) {
        entries.forEach { entry ->
            DockButton(entry, state, onIntent, Modifier.weight(1f))
        }
    }
}

@Composable
private fun DockButton(
    entry: MainDockEntry,
    state: MainDockUiState,
    onIntent: (MainDockIntent) -> Unit,
    modifier: Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val label = com.openless.app.mainui.components.MainDockModel.label(entry, state.labels)
    val selected = state.isSelected(entry)
    val tag = entry.destination?.let(MainDockSemantics::destination)
        ?: entry.section?.let(MainDockSemantics::style)
        ?: error("Dock entry has no target")
    val intent = entry.destination?.let(MainDockIntent::Navigate)
        ?: MainDockIntent.SelectStyleSection(checkNotNull(entry.section))

    Box(
        modifier = modifier
            .testTag(tag)
            .defaultMinSize(
                minWidth = tokens.spacing.touchTarget,
                minHeight = tokens.spacing.touchTarget,
            )
            .background(
                color = if (selected) tokens.colors.accentSoft else tokens.colors.surface,
                shape = tokens.shapes.control,
            )
            .clickable(
                enabled = state.enabled,
                role = Role.Button,
                onClick = { if (!selected) onIntent(intent) },
            )
            .semantics {
                role = Role.Button
                this.selected = selected
                contentDescription = label
            }
            .padding(horizontal = tokens.spacing.control, vertical = 8.dp),
    ) {
        BasicText(
            text = label,
            style = tokens.typography.label.copy(
                color = if (selected) tokens.colors.accent else tokens.colors.text,
            ),
        )
    }
}
