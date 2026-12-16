package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.runtime.Composable
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.PointerInputModifierNode
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlinx.collections.immutable.toImmutableList
import ui.feice.mochi.basic.MochiTabBar
import ui.feice.mochi.basic.MochiTabBarDefaults
import ui.feice.mochi.basic.MochiTabItem
import ui.feice.mochi.icons.MochiLucide
import ui.feice.mochi.icons.MochiLucideIcon
import ui.feice.mochi.theme.MochiTheme

private val glyphs = listOf("chart-column", "book-open", "sparkles", "sliders-horizontal")

/** Controlled tab bar in the existing host. The host owns insets, the FAB and tab focus. */
@Composable
fun MochiDockBar(
    labels: List<String>,
    selectedIndex: Int?,
    enabled: Boolean,
    height: Dp,
    itemWidth: Dp,
    surface: Color,
    ink: Color,
    accent: Color,
    selection: Color,
    flat: Boolean,
    sampled: Boolean,
    modifier: Modifier,
    onSelect: (Int) -> Unit,
) {
    require(labels.size == glyphs.size && (selectedIndex == null || selectedIndex in labels.indices))
    val context = LocalContext.current
    val ready = produceState(false, context) {
        MochiLucide.preload(context)
        value = true
    }
    val items = remember(labels, ready) {
        labels.mapIndexed { index, label ->
            MochiTabItem(label = label) { tint ->
                if (ready.value) {
                    MochiLucideIcon(name = glyphs[index], tint = tint, size = 20.dp, contentDescription = null)
                }
            }
        }.toImmutableList()
    }
    // Direct History has no selected tab. The fork needs a valid layout index even
    // then: suppress its highlight and route the first item's reselect as a tap.
    val colors = MochiTabBarDefaults.colors(
        container = surface,
        content = ink,
        selectedContent = if (selectedIndex == null) ink else accent,
        indicator = if (selectedIndex == null) Color.Transparent else selection,
    )
    val release = remember(enabled, selectedIndex) { DockRelease() }
    val select: (Int) -> Unit = { index ->
        if (enabled && release.allowed && index != selectedIndex) onSelect(index)
    }
    MochiTabBar(
        selectedIndex = selectedIndex ?: 0,
        onSelect = select,
        onReselect = if (selectedIndex == null) select else null,
        items = items,
        modifier = modifier.then(WatchDockRelease(release)),
        enabled = enabled,
        colors = if (flat) colors.copy(shadow = Color.Transparent) else colors,
        behavior = MochiTabBarDefaults.behavior(height = height, itemWidth = itemWidth, showLabels = true),
        windowInsets = WindowInsets(0, 0, 0, 0),
        material = if (sampled && hasBackdropSource()) MochiTheme.materials.bar else null,
    )
}

// Both fork variants treat !pressed as a release, including synthetic cancellation.
// Admit only the owner's real up during Main. Moves consumed by the bar itself are
// legitimate sliding selections. Keyboard and accessibility have separate actions.
private class DockRelease {
    var owner: PointerId? = null
    var allowed = false
}

private data class WatchDockRelease(val release: DockRelease) : ModifierNodeElement<DockReleaseNode>() {
    override fun create() = DockReleaseNode(release)
    override fun update(node: DockReleaseNode) { node.release = release }
}

private class DockReleaseNode(var release: DockRelease) : Modifier.Node(), PointerInputModifierNode {
    override fun onPointerEvent(pointerEvent: PointerEvent, pass: PointerEventPass, bounds: IntSize) {
        if (pass == PointerEventPass.Final) {
            release.allowed = false
            if (pointerEvent.changes.none { it.pressed }) release.owner = null
            return
        }
        if (pass != PointerEventPass.Initial) return
        release.allowed = false
        val change = pointerEvent.changes.singleOrNull()
        if (change == null || change.isConsumed || change.position.x !in 0f..bounds.width.toFloat() ||
            change.position.y !in 0f..bounds.height.toFloat()
        ) {
            release.owner = null
        } else if (change.changedToDown()) {
            release.owner = change.id
        } else if (change.id == release.owner && change.changedToUp()) {
            release.allowed = true
        }
    }

    override fun onCancelPointerInput() {
        release.owner = null
        release.allowed = false
    }

    override fun onDetach() = onCancelPointerInput()
}
