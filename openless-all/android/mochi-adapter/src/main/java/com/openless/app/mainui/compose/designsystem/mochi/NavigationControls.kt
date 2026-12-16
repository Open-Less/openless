package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import ui.feice.mochi.navigation.MochiLargeTitleScaffold
import ui.feice.mochi.theme.MochiMaterialsScope
import ui.feice.mochi.theme.MochiScrollEdge
import ui.feice.mochi.theme.MochiTheme
import ui.feice.mochi.theme.MochiTopBarStyle

/** One vertical owner. Keep the scroll-edge effect local to this scaffold. */
@Composable
fun ScrollingTitle(
    title: String,
    modifier: Modifier,
    scroll: ScrollState,
    canvas: Color,
    spacing: Dp,
    allowBlur: Boolean,
    navigationIcon: (@Composable () -> Unit)?,
    content: @Composable ColumnScope.() -> Unit,
) {
    val materials = MochiTheme.materials
    val blur = allowBlur && supportsBackdropSampling()
    val scoped = remember(materials, blur) {
        materials.copy(scrollEdge = if (blur) MochiScrollEdge.of(MochiTopBarStyle.GradientBlur) else null)
    }
    MochiMaterialsScope(scoped) {
        MochiLargeTitleScaffold(
            title = title,
            modifier = modifier,
            scrollState = scroll,
            navigationIcon = navigationIcon,
            background = canvas,
            contentSpacing = spacing,
            content = content,
        )
    }
}
