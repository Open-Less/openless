package com.openless.app.mainui.compose.components.dock

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.designsystem.PrimaryDockLayout
import com.openless.app.mainui.compose.navigation.GlobalDockItem

/** Only the entering root moves. Never keep a second interactive page or animate the backdrop. */
@Composable
internal fun DockRootPage(item: GlobalDockItem?, content: @Composable () -> Unit) {
    val pages = rememberSaveableStateHolder()
    val previous = remember { mutableStateOf<GlobalDockItem?>(null) }
    val from = remember(item) { previous.value }
    SideEffect { previous.value = item }
    if (item == null) {
        content()
        return
    }
    val reduced = OpenLessTheme.tokens.motion.reduced
    val direction = if (from == null) 0 else item.ordinal.compareTo(from.ordinal)
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val progress = remember(item) { Animatable(if (reduced || direction == 0) 1f else 0f) }
    LaunchedEffect(progress, reduced) {
        if (reduced) progress.snapTo(1f)
        else if (progress.value < 1f) progress.animateTo(1f, tween(PrimaryDockLayout.PageMillis))
    }
    pages.SaveableStateProvider(item.stableId) {
        Box(Modifier.fillMaxSize().padding(bottom = PrimaryDockLayout.clearance).graphicsLayer {
            val t = if (reduced) 1f else progress.value
            alpha = 0.45f + 0.55f * (2f * t).coerceAtMost(1f)
            translationX = PrimaryDockLayout.pageShift.toPx() * (1f - t) * (if (rtl) -direction else direction)
        }) { content() }
    }
}
