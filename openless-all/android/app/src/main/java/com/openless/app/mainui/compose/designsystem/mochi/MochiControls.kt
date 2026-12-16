// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Modified by OpenLess: solid-only action feedback and content from
// MochiFloatingActionButton.kt, MochiButton.kt and MochiSearchBar.kt.
// Only the FAB retains the Foundation click owner; text actions use the fork's ButtonCore.
package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessTheme

// Share the solid FAB's enabled container and raised/lifted distinction. Read
// press state in the layer, not composition. Never animate or resize the hit box.
@Composable
internal fun Modifier.mochiAction(
    state: OpenLessComponentState,
    shape: Shape,
    onClick: () -> Unit,
): Modifier {
    val tokens = OpenLessTheme.tokens
    val enabled = state.enabled && !state.busy
    val container = if (enabled) tokens.colors.accent else tokens.colors.disabledContainer
    val interactions = remember { MutableInteractionSource() }
    val pressed = interactions.collectIsPressedAsState()
    return this
        .graphicsLayer {
            this.shape = shape
            shadowElevation = if (enabled && !tokens.motion.reduced && !tokens.colors.isFlat && pressed.value) {
                2.dp.toPx()
            } else {
                0f
            }
        }
        .background(container, shape)
        .clickable(
            interactionSource = interactions,
            indication = LocalIndication.current,
            enabled = enabled,
            role = Role.Button,
            onClick = { if (enabled) onClick() },
        )
        .semantics {
            role = Role.Button
            selected = state.selected
            if (!enabled) disabled()
            if (state.busy) progressBarRangeInfo = ProgressBarRangeInfo.Indeterminate
        }
}

@Composable
internal fun MochiButtonContent(
    label: String,
    state: OpenLessComponentState,
    content: (@Composable RowScope.() -> Unit)?,
) {
    if (content != null) {
        Row(content = content)
        return
    }
    val tokens = OpenLessTheme.tokens
    val color = when {
        !state.enabled || state.busy -> tokens.colors.disabledContent
        state.selected -> tokens.colors.onAccentContainer
        state.accent -> tokens.colors.accent
        else -> tokens.colors.onAccent
    }
    Row(horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
        MochiMeasuredText(
            text = label,
            style = tokens.typography.headline.copy(color = color),
            singleLine = LocalDensity.current.fontScale <= 1f && '\n' !in label,
        )
    }
}

@Composable
internal fun MochiSearchDecoration(query: String, placeholder: String, field: @Composable () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Box(contentAlignment = Alignment.CenterStart) {
        if (query.isEmpty()) {
            // The outer editor owns the accessible name, including caller overrides.
            MochiMeasuredText(
                text = placeholder,
                style = tokens.typography.subhead.copy(color = tokens.colors.contentSecondary),
                modifier = Modifier.clearAndSetSemantics { },
            )
        }
        field()
    }
}
