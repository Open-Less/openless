package com.openless.app.mainui.compose.foundation

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessAppearance
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessTokens as DesignSystemTokens

@Immutable
data class OpenLessColors(
    val canvas: Color,
    val surface: Color,
    val text: Color,
    val secondaryText: Color,
    val accent: Color,
    val accentSoft: Color,
    val outline: Color,
    val danger: Color,
    val onAccent: Color
) {
    companion object {
        fun light() = from(OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = false)))

        fun dark() = from(OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = true)))

        fun from(tokens: DesignSystemTokens) = OpenLessColors(
            canvas = tokens.colors.canvas,
            surface = tokens.colors.surface,
            text = tokens.colors.contentPrimary,
            secondaryText = tokens.colors.contentSecondary,
            accent = tokens.colors.accent,
            accentSoft = tokens.colors.accentContainer,
            outline = tokens.colors.outline,
            danger = tokens.colors.error,
            onAccent = tokens.colors.onAccent,
        )
    }
}

@Immutable
data class OpenLessTypography(
    val heading: TextStyle,
    val body: TextStyle,
    val secondary: TextStyle,
    val label: TextStyle,
    val action: TextStyle
) {
    companion object {
        /** Keeps the legacy foundation factory while sourcing all style metrics from the design system. */
        fun from(colors: OpenLessColors) = from(
            tokens = OpenLessMochiAdapter.tokens(),
            colors = colors,
        )

        fun from(tokens: DesignSystemTokens, colors: OpenLessColors = OpenLessColors.from(tokens)) =
            OpenLessTypography(
                heading = tokens.typography.headline.copy(color = colors.text),
                body = tokens.typography.body.copy(color = colors.text),
                secondary = tokens.typography.footnote.copy(color = colors.secondaryText),
                label = tokens.typography.subhead.copy(color = colors.secondaryText),
                action = tokens.typography.callout.copy(color = colors.onAccent),
            )
    }
}

@Immutable
data class OpenLessSpacing(
    val page: Dp = 16.dp,
    val section: Dp = 24.dp,
    val card: Dp = 16.dp,
    val control: Dp = 12.dp,
    val touchTarget: Dp = 48.dp,
    val rowMinHeight: Dp = 64.dp,
    val dockHeight: Dp = 62.dp,
    val dockGap: Dp = 10.dp,
    val dockClearance: Dp = 80.dp
)

@Immutable
data class OpenLessShapes(
    val card: RoundedCornerShape = RoundedCornerShape(26.dp),
    val control: RoundedCornerShape = RoundedCornerShape(12.dp),
    val row: RoundedCornerShape = RoundedCornerShape(12.dp),
    val sheet: RoundedCornerShape = RoundedCornerShape(32.dp),
)

@Immutable
data class OpenLessMotionPolicy(
    val reducedMotion: Boolean = false,
    val reducedTransparency: Boolean = false,
    val forcedColors: Boolean = false,
)

@Immutable
data class OpenLessTokens(
    val colors: OpenLessColors,
    val typography: OpenLessTypography,
    val spacing: OpenLessSpacing = OpenLessSpacing(),
    val shapes: OpenLessShapes = OpenLessShapes(),
    val motion: OpenLessMotionPolicy = OpenLessMotionPolicy()
) {
    companion object {
        fun from(tokens: DesignSystemTokens): OpenLessTokens {
            val colors = OpenLessColors.from(tokens)
            return OpenLessTokens(
                colors = colors,
                typography = OpenLessTypography.from(tokens, colors),
                spacing = OpenLessSpacing(
                    page = tokens.spacing.page,
                    section = tokens.spacing.section,
                    card = tokens.spacing.card,
                    touchTarget = tokens.spacing.touchTarget,
                    dockHeight = tokens.spacing.tabBar,
                    dockClearance = tokens.spacing.dockClearance,
                ),
                shapes = OpenLessShapes(
                    card = tokens.shapes.card,
                    control = tokens.shapes.control,
                    row = tokens.shapes.control,
                    sheet = tokens.shapes.sheet,
                ),
                // Keep implementation fallback separate from the accessibility
                // preference represented by the foundation motion policy.
                motion = OpenLessMotionPolicy(
                    reducedMotion = tokens.motion.reduced,
                    reducedTransparency = tokens.motion.reducedTransparency,
                    forcedColors = tokens.appearance.accessibility.forcedColors,
                ),
            )
        }

        fun light(): OpenLessTokens = from(
            OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = false)),
        )

        fun dark(): OpenLessTokens = from(
            OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = true)),
        )
    }
}

/** Stable state contract shared by product-owned interactive primitives. */
@Immutable
data class OpenLessComponentState(
    val enabled: Boolean = true,
    val selected: Boolean = false,
    val busy: Boolean = false,
    val contentDescription: String? = null,
    val heading: Boolean = false
)
