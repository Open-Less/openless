package com.openless.app.mainui.compose.foundation

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

@Immutable
data class OpenLessFoundationState(
    val title: String,
    val actionLabel: String,
    val action: OpenLessComponentState = OpenLessComponentState()
)

sealed interface OpenLessFoundationIntent {
    data object ActionClick : OpenLessFoundationIntent
}

@Composable
fun OpenLessFoundationPreview(
    state: OpenLessFoundationState,
    onIntent: (OpenLessFoundationIntent) -> Unit,
    modifier: Modifier = Modifier
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(tokens.colors.canvas)
            .padding(tokens.spacing.page),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)
    ) {
        BasicText(
            text = state.title,
            modifier = Modifier.semantics { heading() },
            style = tokens.typography.heading
        )
        OpenLessSemanticAction(
            label = state.actionLabel,
            state = state.action,
            onClick = { onIntent(OpenLessFoundationIntent.ActionClick) }
        )
    }
}

@Composable
fun OpenLessSemanticAction(
    label: String,
    state: OpenLessComponentState,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit = {
        BasicText(label, style = OpenLessTheme.tokens.typography.action)
    }
) {
    val tokens = OpenLessTheme.tokens
    val shape = tokens.shapes.control
    val clickable = state.enabled && !state.busy
    Box(
        modifier = modifier
            .defaultMinSize(minWidth = tokens.spacing.touchTarget, minHeight = tokens.spacing.touchTarget)
            .background(tokens.colors.accent, shape)
            .border(1.dp, Color.Transparent, shape)
            .clickable(enabled = clickable, role = Role.Button, onClick = onClick)
            .semantics {
                role = Role.Button
                selected = state.selected
                state.contentDescription?.let { contentDescription = listOf(it) }
                if (state.heading) heading()
            }
            .padding(horizontal = tokens.spacing.card, vertical = 10.dp)
    ) {
        Row(content = content)
    }
}
