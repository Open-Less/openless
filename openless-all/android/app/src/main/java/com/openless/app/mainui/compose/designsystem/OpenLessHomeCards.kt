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
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.openless.app.mainui.compose.designsystem.mochi.HomeCounterText
import com.openless.app.mainui.compose.designsystem.mochi.HomeEmptyState
import com.openless.app.mainui.compose.designsystem.mochi.HomeGlyph
import com.openless.app.mainui.compose.designsystem.mochi.HomeListCard
import java.util.Locale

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
    lineHeight = 27.sp,
    fontWeight = FontWeight.Bold,
    letterSpacing = (-0.6).sp,
    color = tokens.colors.contentPrimary,
)

private fun statisticUnitStyle(tokens: OpenLessTokens): TextStyle =
    tokens.typography.caption.copy(color = tokens.colors.contentSecondary, fontWeight = FontWeight.Medium)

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
                    StatisticColumn(statistic, Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
private fun StatisticColumn(statistic: OpenLessStatistic, modifier: Modifier) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = modifier,
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        BasicText(
            statistic.label,
            style = tokens.typography.caption.copy(
                color = tokens.colors.contentSecondary,
                fontWeight = FontWeight.Medium,
            ),
        )
        Row(
            verticalAlignment = Alignment.Bottom,
            horizontalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            val value = statistic.value
            when {
                statistic.loading -> BasicText(
                    "…",
                    modifier = Modifier.clearAndSetSemantics { contentDescription = "正在加载" },
                    style = statisticValueStyle(tokens),
                )
                value != null -> HomeCounterText(
                    value = value,
                    style = statisticValueStyle(tokens),
                    color = tokens.colors.contentPrimary,
                    format = ::formatOpenLessStatistic,
                )
                else -> BasicText(
                    "—",
                    modifier = Modifier.clearAndSetSemantics { contentDescription = "暂无数据" },
                    style = statisticValueStyle(tokens).copy(color = tokens.colors.contentTertiary),
                )
            }
            BasicText(statistic.unit, style = statisticUnitStyle(tokens))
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

/** P01 settings shortcut card: decorative glyph, title and chevron on one list card. */
@Composable
fun OpenLessHomeShortcutCard(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: @Composable (Color) -> Unit = {},
) {
    val tokens = OpenLessTheme.tokens
    val interactions = remember { MutableInteractionSource() }
    val pressed by interactions.collectIsPressedAsState()
    val compression = if (tokens.motion.reduced) null else animateFloatAsState(
        targetValue = if (pressed) 1f else 0f,
        animationSpec = if (pressed) ShortcutPress else ShortcutRelease,
        label = "home shortcut press",
    )
    Box(
        modifier
            .clickable(
                interactionSource = interactions,
                indication = null,
                role = Role.Button,
                onClick = onClick,
            )
            // Transform the card and indication together, not the focus or touch target.
            .graphicsLayer {
                val amount = compression?.value ?: 0f
                scaleX = 1f - .04f * amount
                scaleY = 1f - .055f * amount
                translationY = 1.dp.toPx() * amount
                shape = tokens.shapes.card
                clip = true
            }
            .indication(interactions, LocalIndication.current),
    ) {
        HomeListCard(Modifier.fillMaxWidth()) {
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
}

/** Decorative Lucide glyph resolved by the adapter from the pinned fork. */
@Composable
fun OpenLessGlyph(name: String, size: Dp, tint: Color) {
    HomeGlyph(name, size, tint)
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
    onAction: (() -> Unit)? = null,
) {
    val tokens = OpenLessTheme.tokens
    val iconSlot: (@Composable () -> Unit)? = iconName?.let { name ->
        { OpenLessGlyph(name, 28.dp, tokens.colors.contentSecondary) }
    }
    val actionSlot: (@Composable () -> Unit)? = if (actionLabel != null && onAction != null) {
        { OpenLessSemanticButton(label = actionLabel, onClick = onAction) }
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
