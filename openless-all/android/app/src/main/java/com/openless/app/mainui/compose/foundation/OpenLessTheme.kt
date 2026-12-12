package com.openless.app.mainui.compose.foundation

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import com.openless.app.mainui.compose.designsystem.currentOpenLessDesignTokens

private val LocalOpenLessTokens = staticCompositionLocalOf<OpenLessTokens?> { null }

/** Product-owned theme boundary; third-party component types do not cross it. */
object OpenLessTheme {
    val tokens: OpenLessTokens
        @Composable get() = LocalOpenLessTokens.current
            ?: OpenLessTokens.from(currentOpenLessDesignTokens())

    @Composable
    operator fun invoke(
        tokens: OpenLessTokens? = null,
        content: @Composable () -> Unit
    ) {
        CompositionLocalProvider(LocalOpenLessTokens provides tokens, content = content)
    }
}
