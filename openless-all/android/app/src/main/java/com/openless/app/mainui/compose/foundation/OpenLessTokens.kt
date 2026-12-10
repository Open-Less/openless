package com.openless.app.mainui.compose.foundation

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.shape.RoundedCornerShape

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
        fun light() = OpenLessColors(
            canvas = Color(0xFFF9F9FC),
            surface = Color.White,
            text = Color(0xFF18181B),
            secondaryText = Color(0xFF52525B),
            accent = Color(0xFF2B5EED),
            accentSoft = Color(0xFFE9EFFE),
            outline = Color(0xFFE4E4E7),
            danger = Color(0xFFB91C1C),
            onAccent = Color.White
        )

        fun dark() = OpenLessColors(
            canvas = Color(0xFF131417),
            surface = Color(0xFF1E1E22),
            text = Color(0xFFF4F4F5),
            secondaryText = Color(0xFFB4B4BD),
            accent = Color(0xFF709EFF),
            accentSoft = Color(0xFF25314B),
            outline = Color(0xFF3F3F46),
            danger = Color(0xFFFF8787),
            onAccent = Color(0xFF131417)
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
        fun from(colors: OpenLessColors) = OpenLessTypography(
            heading = TextStyle(
                color = colors.text,
                fontFamily = FontFamily.SansSerif,
                fontSize = 28.sp,
                lineHeight = 34.sp,
                fontWeight = FontWeight.Medium
            ),
            body = TextStyle(
                color = colors.text,
                fontFamily = FontFamily.SansSerif,
                fontSize = 16.sp,
                lineHeight = 22.sp
            ),
            secondary = TextStyle(
                color = colors.secondaryText,
                fontFamily = FontFamily.SansSerif,
                fontSize = 13.sp,
                lineHeight = 19.sp
            ),
            label = TextStyle(
                color = colors.secondaryText,
                fontFamily = FontFamily.SansSerif,
                fontSize = 14.sp,
                lineHeight = 20.sp
            ),
            action = TextStyle(
                color = colors.onAccent,
                fontFamily = FontFamily.SansSerif,
                fontSize = 16.sp,
                lineHeight = 22.sp,
                fontWeight = FontWeight.Medium
            )
        )
    }
}

@Immutable
data class OpenLessSpacing(
    val page: Dp = 20.dp,
    val section: Dp = 24.dp,
    val card: Dp = 16.dp,
    val control: Dp = 12.dp,
    val touchTarget: Dp = 48.dp,
    val rowMinHeight: Dp = 64.dp,
    val dockHeight: Dp = 62.dp,
    val dockGap: Dp = 10.dp,
    val dockClearance: Dp = 78.dp
)

@Immutable
data class OpenLessShapes(
    val card: RoundedCornerShape = RoundedCornerShape(18.dp),
    val control: RoundedCornerShape = RoundedCornerShape(12.dp),
    val row: RoundedCornerShape = RoundedCornerShape(12.dp)
)

@Immutable
data class OpenLessMotionPolicy(
    val reducedMotion: Boolean = false,
    val reducedTransparency: Boolean = false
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
        fun light(): OpenLessTokens {
            val colors = OpenLessColors.light()
            return OpenLessTokens(colors, OpenLessTypography.from(colors))
        }

        fun dark(): OpenLessTokens {
            val colors = OpenLessColors.dark()
            return OpenLessTokens(colors, OpenLessTypography.from(colors))
        }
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
