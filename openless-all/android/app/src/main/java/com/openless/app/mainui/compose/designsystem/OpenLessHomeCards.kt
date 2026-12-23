package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.clickable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.key.*
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.HorizontalAlignmentLine
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextMotion
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.openless.app.mainui.compose.designsystem.mochi.HomeCounterText
import com.openless.app.mainui.compose.designsystem.mochi.HomeEmptyState
import com.openless.app.mainui.compose.designsystem.mochi.HomeGlyph
import com.openless.app.mainui.compose.designsystem.mochi.HomeListCard
import java.util.Locale
import kotlin.math.roundToInt

/**
 * One P01 lower-half statistic. A null value means the pinned presentation contract
 * has no authoritative snapshot for this aggregate; callers must never substitute a
 * sample value or a different time window.
 */
@Immutable
data class OpenLessStatistic(
    val label: String,
    val value: Long? = null,
    val unit: String,
    val loading: Boolean = false,
)

internal fun formatOpenLessStatistic(value: Long): String =
    String.format(Locale.ROOT, "%,d", value)

private fun statisticValueStyle(tokens: OpenLessTokens): TextStyle = tokens.typography.title.copy(
    fontSize = 24.sp,
    lineHeight = 1.1.em,
    fontWeight = FontWeight.Bold,
    letterSpacing = (-0.025).em,
    fontFeatureSettings = "tnum",
    textMotion = TextMotion.Animated,
    color = tokens.colors.contentPrimary,
)

private fun statisticCaptionStyle(tokens: OpenLessTokens): TextStyle = tokens.typography.caption.copy(
    fontSize = 12.5.sp,
    fontWeight = FontWeight.Medium,
    color = tokens.colors.contentSecondary,
    textAlign = TextAlign.Center,
)

// Align the value rows across columns even when only one label wraps.
private val StatisticBaseline = HorizontalAlignmentLine { a, b -> minOf(a, b) }

/** P01 lower half: three equal columns on one card; the product owns navigation. */
@Composable
fun OpenLessStatisticsCard(
    statistics: List<OpenLessStatistic>,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier
            .clip(tokens.shapes.card)
            .clickable(role = Role.Button, onClick = onClick),
    ) {
        HomeListCard(Modifier.fillMaxWidth()) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 18.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                statistics.forEach { statistic ->
                    StatisticColumn(statistic, Modifier.weight(1f).alignBy(StatisticBaseline))
                }
            }
        }
    }
}

@Composable
private fun StatisticColumn(statistic: OpenLessStatistic, modifier: Modifier) {
    val tokens = OpenLessTheme.tokens
    val caption = statisticCaptionStyle(tokens)
    val valueStyle = statisticValueStyle(tokens)
    // The fork draws each digit on a Spacer whose height comes from the glyph “0”. Measure
    // with the current font resolver, density, font scale and direction, not the count.
    val digit = if (!statistic.loading && statistic.value != null) {
        rememberTextMeasurer().measure("0", valueStyle, maxLines = 1)
    } else null
    Layout(
        // Contain only the wheel's extra blur/retirement paint, not oversized content.
        modifier = modifier.clipToBounds(),
        content = {
            BasicText(statistic.label, style = caption)
            val value = statistic.value
            StatisticGroups(value, digit?.firstBaseline, format = ::formatOpenLessStatistic) { part ->
                when {
                    statistic.loading -> BasicText(
                        "…",
                        modifier = Modifier.clearAndSetSemantics { contentDescription = "正在加载" },
                        style = valueStyle,
                    )
                    value != null -> HomeCounterText(
                        value = value,
                        style = valueStyle,
                        color = tokens.colors.contentPrimary,
                        modifier = Modifier.clearAndSetSemantics {},
                        format = { part },
                    )
                    else -> BasicText(
                        "—",
                        modifier = Modifier.clearAndSetSemantics { contentDescription = "暂无数据" },
                        style = valueStyle.copy(color = tokens.colors.contentTertiary),
                    )
                }
            }
            BasicText(statistic.unit, style = caption, maxLines = 1, softWrap = false)
        },
    ) { children, constraints ->
        val width = constraints.maxWidth
        val label = children[0].measure(Constraints.fixedWidth(width))
        val gap = 3.dp.roundToPx()
        val unit = children[2].measure(Constraints())
        val available = width - unit.width - gap
        // A triad plus comma needs about two digit widths even at half size.
        val minimum = if (digit == null) unit.height * 2 / 3 else digit.size.width * 2
        val stacked = available < minimum
        val budget = if (stacked) width else available
        val value = children[1].measure(if (digit == null) Constraints() else Constraints(maxWidth = budget))
        val fittedWidth = minOf(value.width, budget)
        val start = (budget - fittedWidth) / 2
        val x = if (layoutDirection == LayoutDirection.Ltr) start else width - start - fittedWidth

        // Only real text has a usable FirstBaseline. A grouped counter may inherit
        // the comma's line instead; its digit slots are centered in the actual Row.
        val rowHeight = if (digit == null) value.height else value[StatisticRowHeight]
        val valueLine = if (digit == null) value[FirstBaseline] else {
            Alignment.CenterVertically.align(digit.size.height, rowHeight) + digit.firstBaseline.roundToInt()
        }
        val unitLine = unit[FirstBaseline]
        val baseline = label.height + 6.dp.roundToPx() + maxOf(valueLine, unitLine)
        // Align the first line across columns, but keep the unit beside the final triad.
        val unitY = if (stacked) baseline - valueLine + value.height + gap
            else baseline + value.height - rowHeight - unitLine
        val height = maxOf(baseline - valueLine + value.height, unitY + unit.height)
        layout(width, height, mapOf(StatisticBaseline to baseline)) {
            label.place(0, 0)
            val y = baseline - valueLine
            if (fittedWidth == value.width) {
                value.place(x, y)
            } else {
                value.placeWithLayer(x, y) {
                    transformOrigin = TransformOrigin(0f, valueLine.toFloat() / value.height)
                    scaleX = fittedWidth.toFloat() / value.width
                    scaleY = scaleX
                }
            }
            if (unit.width > width) {
                unit.placeWithLayer(0, unitY) {
                    transformOrigin = TransformOrigin(0f, 0f)
                    scaleX = width.toFloat() / unit.width
                    scaleY = scaleX
                }
            } else unit.placeRelative(if (stacked) (width - unit.width) / 2 else start + fittedWidth + gap, unitY)
        }
    }
}

private val StatisticRowHeight = HorizontalAlignmentLine { a, b -> maxOf(a, b) }

// Keep a counter per thousands group, anchored from the right even as higher slots retire.
// A grouped number is read once, in numeric order, regardless of the surrounding direction.
@Composable
private fun StatisticGroups(value: Long?, line: Float?, format: (Long) -> String, content: @Composable (String) -> Unit) {
    if (value == null || line == null) return content("")
    val number = format(value)
    val groups = number.split(',').asReversed()
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    Layout(
        modifier = Modifier.clearAndSetSemantics { text = AnnotatedString(number) },
        content = {
            CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                // Four stable positions cover the full admitted count, including 1 billion.
                repeat(maxOf(4, groups.size)) { i ->
                    content(groups.getOrNull(i)?.let { if (i == 0) it else "$it," }.orEmpty())
                }
            }
        },
    ) { children, constraints ->
        val parts = children.map { it.measure(Constraints()) }.asReversed()
        val limit = constraints.maxWidth
        val total = parts.sumOf { it.width }
        // Break only at real commas before fitting would make the whole string too small.
        val wrap = total * 0.55f > limit
        val natural = if (wrap) parts.maxOf { it.width } else total
        val width = minOf(natural, limit)
        val scale = width.toFloat() / natural.coerceAtLeast(1)
        val h = parts.maxOf { it.height }
        val rows = if (wrap) parts.count { it.width > 0 } else 1
        layout(width, rows * h, mapOf(StatisticRowHeight to h)) {
            var offset = 0
            var y = 0
            for (part in parts) {
                val left = if (wrap && !rtl) natural - part.width else offset
                val x = left * scale
                part.placeWithLayer(x.roundToInt(), y + Alignment.CenterVertically.align(part.height, h)) {
                    transformOrigin = TransformOrigin(0f, line / part.height.coerceAtLeast(1))
                    translationX = x - x.roundToInt()
                    scaleX = scale
                    scaleY = scale
                }
                if (!wrap) offset += part.width else if (part.width > 0) y += h
            }
        }
    }
}

// P01 uses the wireframe's linear() override for --ease-q-bounce, including overshoot.
private object ShortcutBounce : Easing {
    private val stops = floatArrayOf(0f, .42f, .92f, 1.08f, 1.04f, 1.005f, .995f, 1f)

    override fun transform(fraction: Float): Float {
        if (!fraction.isFinite() || fraction >= 1f) return 1f
        if (fraction <= 0f) return 0f
        val position = fraction * stops.lastIndex
        val index = position.toInt()
        return stops[index] + (stops[index + 1] - stops[index]) * (position - index)
    }
}

private val ShortcutPress = tween<Float>(90, easing = CubicBezierEasing(0f, 0f, .58f, 1f))
private val ShortcutRelease = tween<Float>(360, easing = ShortcutBounce)

internal class HomeShortcutOwner(val allowFocusHandoff: Boolean)

private class HomeInput {
    val requester = FocusRequester()
    var focused = false
    val down = mutableSetOf<Key>()
}

@Composable
private fun Modifier.homeInputFocus(owner: Any?): Modifier {
    // Each surviving control owns this slot outside its keyed input. Cover, removal
    // or leaving the started foreground forgets it, including any pending keys.
    if (owner !is HomeShortcutOwner || !owner.allowFocusHandoff) return this
    val input = remember(owner) { HomeInput() }
    val previous = remember { mutableStateOf(input) }
    if (previous.value !== input) {
        // Sample before detach clears focus. Request once in this same apply, never on a later frame.
        val transfer = previous.value.focused
        val window = LocalWindowInfo.current
        val mode = LocalInputModeManager.current
        SideEffect {
            previous.value = input
            if (transfer && window.isWindowFocused && mode.inputMode == InputMode.Keyboard) {
                input.requester.requestFocus()
            }
        }
    }
    return focusRequester(input.requester).onFocusChanged {
        input.focused = it.isFocused
        if (!it.isFocused) input.down.clear()
    }.onPreviewKeyEvent { event ->
        // Transfer focus, never an old repeat or release. Activation stays with the real control.
        val key = event.key
        when {
            key != Key.Enter && key != Key.NumPadEnter && key != Key.DirectionCenter && key != Key.Spacebar -> false
            event.type == KeyEventType.KeyUp -> !input.down.remove(key)
            event.nativeKeyEvent.repeatCount != 0 -> key !in input.down
            event.type == KeyEventType.KeyDown -> { input.down.add(key); false }
            else -> false
        }
    }
}

/** P01 settings shortcut card: decorative glyph, title and chevron on one list card. */
@Composable
fun OpenLessHomeShortcutCard(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: @Composable (Color) -> Unit = {},
) = OpenLessHomeShortcutCard(Unit, label, onClick, modifier, icon)

@Composable
internal fun OpenLessHomeShortcutCard(
    actionKey: Any?,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier,
    icon: @Composable (Color) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val interactions = remember { MutableInteractionSource() }
    val pressed by interactions.collectIsPressedAsState()
    val compression = if (tokens.motion.reduced) null else animateFloatAsState(
        targetValue = if (pressed) 1f else 0f,
        animationSpec = if (pressed) ShortcutPress else ShortcutRelease,
        label = "home shortcut press",
    )
    // Move the same face between input nodes. The source still draws during the push.
    val face = remember { movableContentOf<@Composable () -> Unit> { it() } }
    val visual = Modifier.fillMaxWidth()
        .graphicsLayer {
            val amount = compression?.value ?: 0f
            scaleX = 1f - .04f * amount
            scaleY = 1f - .055f * amount
            translationY = 1.dp.toPx() * amount
            shape = tokens.shapes.card
            clip = true
        }
        .indication(interactions, LocalIndication.current)
    val content: @Composable () -> Unit = {
        HomeListCard(visual) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 18.dp, end = 18.dp, top = 18.dp, bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(18.dp),
            ) {
                Box(Modifier.size(30.dp), contentAlignment = Alignment.Center) {
                    icon(tokens.colors.contentPrimary)
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    BasicText(label, style = tokens.typography.callout.copy(fontWeight = FontWeight.Medium))
                    OpenLessGlyph("chevron-right", 18.dp, tokens.colors.contentTertiary)
                }
            }
        }
    }
    // A captured semantics action reads its clickable node's latest callback. Never
    // update that node in place with the next foreground's authority.
    val target = modifier.homeInputFocus(actionKey)
    key(actionKey) {
        Box(
            target.clickable(
                interactionSource = interactions,
                indication = null,
                role = Role.Button,
                onClick = onClick,
            ),
        ) { face(content) }
    }
}

/** Decorative Lucide glyph resolved by the adapter from the pinned fork. */
@Composable
fun OpenLessGlyph(name: String, size: Dp, tint: Color) {
    HomeGlyph(name, size, tint)
}

// Different mounts compare by identity, but returning to the same owner keeps the
// composite key hash used by the shell's focus restorer.
private class EmptyActionMount(private val focusPath: Int) {
    override fun hashCode(): Int = focusPath
}

/**
 * Card-styled empty or unavailable state. The fork empty state owns layout and its
 * entrance; the product owns copy and any typed action.
 */
@Composable
fun OpenLessEmptyState(
    title: String,
    modifier: Modifier = Modifier,
    message: String? = null,
    iconName: String? = null,
    actionLabel: String? = null,
    actionKey: Any? = Unit,
    onAction: (() -> Unit)? = null,
) {
    val tokens = OpenLessTheme.tokens
    val iconSlot: (@Composable () -> Unit)? = iconName?.let { name ->
        { OpenLessGlyph(name, 28.dp, tokens.colors.contentSecondary) }
    }
    val actionSlot: (@Composable () -> Unit)? = if (actionLabel != null && onAction != null) {
        {
            // Cover revokes the action, not ButtonCore's running spring and glow.
            // Only a new foreground may acquire a fresh currentOnClick holder.
            val candidate = remember(actionKey) { EmptyActionMount(actionKey.hashCode()) }
            val outgoing = remember { mutableStateOf(candidate) }
            if (actionKey != null) SideEffect { outgoing.value = candidate }
            val target = Modifier.homeInputFocus(actionKey)
            key(if (actionKey == null) outgoing.value else candidate) {
                OpenLessSemanticButton(label = actionLabel, modifier = target, onClick = { if (actionKey != null) onAction() })
            }
        }
    } else {
        null
    }
    HomeListCard(modifier.fillMaxWidth()) {
        HomeEmptyState(
            title = title,
            modifier = Modifier.fillMaxWidth(),
            message = message,
            icon = iconSlot,
            action = actionSlot,
        )
    }
}
