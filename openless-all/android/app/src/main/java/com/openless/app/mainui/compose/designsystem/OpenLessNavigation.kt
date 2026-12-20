package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import com.openless.app.mainui.compose.designsystem.mochi.NavigationBackAction
import com.openless.app.mainui.compose.designsystem.mochi.ScrollingTitle

internal const val NAVIGATION_BACK = "openless.navigation.back"
internal val LocalBackButtonHit = staticCompositionLocalOf<Modifier> { Modifier }

@Composable
internal fun OpenLessBackButton(onBack: () -> Unit) {
    NavigationBackAction(
        modifier = Modifier.testTag(NAVIGATION_BACK).actionTarget(
            OpenLessComponentState(), null, OpenLessTheme.tokens.shapes.pill, onBack,
        ).then(LocalBackButtonHit.current),
        onClick = onBack,
    )
}

/** The list row owns taps and accessibility activation; actionTarget adds keyboard and focus. */
@Composable
internal fun OpenLessNavigationRow(
    title: String,
    description: String,
    modifier: Modifier,
    subtitle: String?,
    onClick: (() -> Unit)?,
) {
    val state = OpenLessComponentState(enabled = onClick != null)
    // The fork keys its tap detector to row identity, which outlives a covered source.
    val currentClick = rememberUpdatedState(onClick)
    com.openless.app.mainui.compose.designsystem.mochi.OpenLessListRow(
        title = title,
        modifier = modifier.actionTarget(state, description, OpenLessTheme.tokens.shapes.control) { currentClick.value?.invoke() },
        subtitle = subtitle,
        enabled = state.enabled,
        onClick = if (onClick == null) null else ({ currentClick.value?.invoke() }),
    )
}

/** The scaffold owns status-bar padding and scrolling. Never wrap a lazy list in this slot. */
@Composable
internal fun OpenLessLargeTitlePage(
    title: String,
    modifier: Modifier = Modifier,
    navigationIcon: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val accessibility = tokens.appearance.accessibility
    ScrollingTitle(
        title = title,
        modifier = modifier.semantics { paneTitle = title },
        scroll = rememberScrollState(),
        canvas = tokens.colors.canvas,
        spacing = tokens.spacing.card,
        allowBlur = LocalView.current.isHardwareAccelerated && !accessibility.reduceTransparency &&
            !accessibility.forcedColors && !tokens.colors.isFlat,
        navigationIcon = navigationIcon,
        content = content,
    )
}
