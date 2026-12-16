package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Dp
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import ui.feice.mochi.basic.MochiEmptyState
import ui.feice.mochi.effect.content.MochiCounterText
import ui.feice.mochi.icons.MochiLucide
import ui.feice.mochi.icons.MochiLucideIcon
import ui.feice.mochi.list.MochiListCard

/** Fork group card for the overview lower half. Static content keeps height animation off. */
@Composable
fun HomeListCard(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    MochiListCard(
        modifier = modifier,
        showDividers = false,
        animateHeight = false,
        content = content,
    )
}

/** Fork rolling counter. The caller supplies the product style and value; no sample text. */
@Composable
fun HomeCounterText(
    value: Long,
    style: TextStyle,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    format: (Long) -> String = { it.toString() },
) {
    MochiCounterText(
        value = value,
        modifier = modifier,
        color = color,
        style = style,
        format = format,
    )
}

/** Fork centered empty state. Icon and action slots stay caller-owned. */
@Composable
fun HomeEmptyState(
    title: String,
    modifier: Modifier = Modifier,
    message: String? = null,
    icon: (@Composable () -> Unit)? = null,
    action: (@Composable () -> Unit)? = null,
) {
    MochiEmptyState(
        title = title,
        modifier = modifier,
        message = message,
        icon = icon,
        action = action,
    )
}

// The measuring probes and the visible glyphs share one asset index. Never retain the
// Activity or let a cancelled preload mark the index as ready.
private val homeIconLoad = Mutex()
private var homeIconsReady by mutableStateOf(false)

/** Decorative Lucide glyph from the pinned fork. Callers own the accessible name. */
@Composable
fun HomeGlyph(name: String, size: Dp, tint: Color) {
    if (!homeIconsReady) {
        val context = LocalContext.current.applicationContext
        LaunchedEffect(context) {
            homeIconLoad.withLock {
                if (!homeIconsReady) {
                    MochiLucide.preload(context)
                    homeIconsReady = true
                }
            }
        }
        Spacer(Modifier.size(size))
        return
    }
    MochiLucideIcon(name = name, tint = tint, size = size, contentDescription = null)
}
