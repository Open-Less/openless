package com.openless.app.mainui.compose.foundation

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf

private val LocalOpenLessTokens = staticCompositionLocalOf { OpenLessTokens.light() }

/** Product-owned theme boundary; third-party component types do not cross it. */
object OpenLessTheme {
    val tokens: OpenLessTokens
        @Composable get() = LocalOpenLessTokens.current

    @Composable
    operator fun invoke(
        tokens: OpenLessTokens = OpenLessTokens.light(),
        content: @Composable () -> Unit
    ) {
        CompositionLocalProvider(LocalOpenLessTokens provides tokens, content = content)
    }
}
