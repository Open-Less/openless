package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp

/** The route owns the decision. Neither the canvas nor an overlay saves a second open flag. */
internal enum class OpenLessOverlay {
    None, LightInput, Configuration, Menu, Destructive;

    val recessesPage get() = this == Configuration
}

internal val LocalOpenLessPortal = staticCompositionLocalOf<OpenLessPortalHost?> { null }

/** One outlet after the sampled body. An outgoing owner can only unregister its own slot. */
internal class OpenLessPortalHost {
    class Slot(val kind: State<OpenLessOverlay>, val draw: State<@Composable () -> Unit>)
    private val owners = mutableStateListOf<Slot>()
    val recessed get() = owners.lastOrNull()?.kind?.value?.recessesPage == true
    fun isTop(slot: Slot) = owners.lastOrNull() === slot
    fun attach(slot: Slot) { owners.add(slot) }
    fun detach(slot: Slot) { owners.remove(slot) }

    @Composable
    fun Render(floating: @Composable () -> Unit) {
        floating()
        owners.lastOrNull()?.let { slot -> key(slot) { slot.draw.value.invoke() } }
    }
}

/** Wrap only the currently presented page, never the persistent background or a navigation stack. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun OpenLessOverlayPage(
    kind: OpenLessOverlay,
    modifier: Modifier = Modifier,
    floating: @Composable () -> Unit,
    page: @Composable BoxScope.() -> Unit,
) {
    val host = LocalOpenLessPortal.current
    val surface = rememberUpdatedState(kind)
    val draw = rememberUpdatedState(floating)
    val slot = remember { OpenLessPortalHost.Slot(surface, draw) }
    DisposableEffect(host, slot) {
        host?.attach(slot)
        onDispose { host?.detach(slot) }
    }
    val motion = OpenLessTheme.tokens.motion
    val target = if (kind.recessesPage && (host == null || host.isTop(slot))) 1f else 0f
    val progress = animateFloatAsState(target, tween(motion.panelMillis,
        easing = CubicBezierEasing(.32f, .72f, 0f, 1f)), label = "active page recess")
    val density = LocalDensity.current
    val top = WindowInsets.safeDrawing.getTop(density)
    var consumedTop by remember { mutableIntStateOf(0) }
    Box(Modifier.fillMaxSize().onConsumedWindowInsetsChanged {
        consumedTop = it.getTop(density)
    }.graphicsLayer {
        val p = if (motion.reduced) target else progress.value
        transformOrigin = TransformOrigin(.5f, 0f)
        scaleX = 1f - .075f * p
        scaleY = scaleX
        translationY = ((top - consumedTop).coerceAtLeast(0) + 6.dp.toPx()) * p
        shape = RoundedCornerShape(22.dp * p)
        clip = p > 0f
    }.then(modifier), content = page)
    // A standalone composition (e.g. a component test) has no canvas recording to escape.
    if (host == null) floating()
}
