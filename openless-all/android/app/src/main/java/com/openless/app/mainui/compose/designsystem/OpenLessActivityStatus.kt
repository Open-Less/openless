package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import com.openless.app.mainui.compose.designsystem.mochi.ActivityIndicator

/** One announcement for the visible label and indeterminate progress, never a second action. */
@Composable
internal fun OpenLessActivityStatus(label: String, modifier: Modifier = Modifier) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ActivityIndicator(Modifier, size = tokens.spacing.progress, color = tokens.colors.accent)
        BasicText(label, style = tokens.typography.body)
    }
}
