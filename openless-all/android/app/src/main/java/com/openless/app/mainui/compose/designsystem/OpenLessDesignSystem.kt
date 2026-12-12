package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * Product-owned semantic appearance input. It is deliberately independent of
 * Android framework, Material, and Mochi implementation types.
 */
@Immutable
data class OpenLessAppearance(
    val dark: Boolean = false,
    val accessibility: OpenLessAccessibilityPreferences = OpenLessAccessibilityPreferences(),
)

@Immutable
data class OpenLessAccessibilityPreferences(
    val reduceMotion: Boolean = false,
    val reduceTransparency: Boolean = false,
    val forcedColors: Boolean = false,
    val flatDark: Boolean = false,
)

@Immutable
data class OpenLessColors(
    val canvas: Color,
    val surface: Color,
    val surfaceElevated: Color,
    val surfaceMuted: Color,
    val contentPrimary: Color,
    val contentSecondary: Color,
    val contentTertiary: Color,
    val accent: Color,
    val onAccent: Color,
    val accentContainer: Color,
    val onAccentContainer: Color,
    val outline: Color,
    val divider: Color,
    val success: Color,
    val onSuccess: Color,
    val error: Color,
    val onError: Color,
    val focusIndicator: Color,
    val disabledContent: Color,
    val disabledContainer: Color,
    val glassContainer: Color,
    val glassPressed: Color,
    val glassBorder: Color,
    val dockSelection: Color,
) {
    val isFlat: Boolean get() = glassContainer == surface

    companion object {
        private val Light = OpenLessColors(
            canvas = Color(0xFFECEEF2),
            surface = Color(0xFFF8F9FB),
            surfaceElevated = Color.White,
            surfaceMuted = Color(0xFFE3E6EC),
            contentPrimary = Color(0xFF17191F),
            contentSecondary = Color(0xFF5E6572),
            contentTertiary = Color(0xFF8A919D),
            accent = Color(0xFF2B5EED),
            onAccent = Color.White,
            accentContainer = Color(0xFFE1E8FF),
            onAccentContainer = Color(0xFF12327F),
            outline = Color(0xFFCBD0D9),
            divider = Color(0x1A0F172A),
            success = Color(0xFF1B8A4B),
            onSuccess = Color.White,
            error = Color(0xFFD92D20),
            onError = Color.White,
            focusIndicator = Color(0xFF0B3CE8),
            disabledContent = Color(0x665E6572),
            disabledContainer = Color(0x1A5E6572),
            glassContainer = Color(0xB3FFFFFF),
            glassPressed = Color(0xD9FFFFFF),
            glassBorder = Color(0xB8FFFFFF),
            dockSelection = Color(0x24787880),
        )

        private val Dark = OpenLessColors(
            canvas = Color.Black,
            surface = Color(0xFF1C1C1E),
            surfaceElevated = Color(0xFF2C2C2E),
            surfaceMuted = Color(0xFF3A3A3C),
            contentPrimary = Color.White,
            contentSecondary = Color(0x99EBEBF5),
            contentTertiary = Color(0x4DEBEBF5),
            accent = Color(0xFF0A84FF),
            onAccent = Color.White,
            accentContainer = Color(0x332B84FF),
            onAccentContainer = Color(0xFFB7D6FF),
            outline = Color(0x14FFFFFF),
            divider = Color(0xA6545458),
            success = Color(0xFF30D158),
            onSuccess = Color.Black,
            error = Color(0xFFFF453A),
            onError = Color.White,
            focusIndicator = Color(0xFF64B5FF),
            disabledContent = Color(0x5CEBEBF5),
            disabledContainer = Color(0x1AEBEBF5),
            glassContainer = Color(0xDB222224),
            glassPressed = Color(0xF02F2F34),
            glassBorder = Color(0x1FFFFFFF),
            dockSelection = Color(0x24FFFFFF),
        )

        private val ForcedLight = Light.copy(
            canvas = Color.White,
            surface = Color.White,
            surfaceElevated = Color.White,
            surfaceMuted = Color(0xFFE6E6E6),
            contentPrimary = Color.Black,
            contentSecondary = Color(0xFF202020),
            contentTertiary = Color(0xFF404040),
            accent = Color(0xFF0037FF),
            accentContainer = Color(0xFFD9E2FF),
            onAccentContainer = Color.Black,
            outline = Color.Black,
            divider = Color.Black,
            focusIndicator = Color.Black,
            disabledContent = Color(0xFF505050),
            disabledContainer = Color(0xFFE0E0E0),
            glassContainer = Color.White,
            glassPressed = Color(0xFFE6E6E6),
            glassBorder = Color.Black,
            dockSelection = Color(0xFFD9E2FF),
        )

        private val ForcedDark = Dark.copy(
            canvas = Color.Black,
            surface = Color.Black,
            surfaceElevated = Color.Black,
            surfaceMuted = Color(0xFF202020),
            contentPrimary = Color.White,
            contentSecondary = Color.White,
            contentTertiary = Color(0xFFDFDFDF),
            accent = Color(0xFF8AB4FF),
            onAccent = Color.Black,
            accentContainer = Color(0xFF173A7A),
            onAccentContainer = Color.White,
            outline = Color.White,
            divider = Color.White,
            focusIndicator = Color.White,
            disabledContent = Color(0xFFBDBDBD),
            disabledContainer = Color(0xFF303030),
            glassContainer = Color.Black,
            glassPressed = Color(0xFF202020),
            glassBorder = Color.White,
            dockSelection = Color(0xFF173A7A),
        )

        fun forAppearance(appearance: OpenLessAppearance): OpenLessColors {
            val preferences = appearance.accessibility
            val dark = appearance.dark || preferences.flatDark
            if (preferences.forcedColors) return if (dark) ForcedDark else ForcedLight
            if (preferences.reduceTransparency) {
                return (if (dark) Dark else Light).copy(
                    glassContainer = if (dark) Dark.surface else Light.surface,
                    glassPressed = if (dark) Dark.surfaceMuted else Light.surfaceMuted,
                    glassBorder = if (dark) Dark.outline else Light.outline,
                )
            }
            return if (dark) Dark else Light
        }
    }
}

@Immutable
data class OpenLessTypography(
    val largeTitle: TextStyle,
    val title: TextStyle,
    val navTitle: TextStyle,
    val headline: TextStyle,
    val callout: TextStyle,
    val body: TextStyle,
    val subhead: TextStyle,
    val footnote: TextStyle,
    val caption: TextStyle,
    val captionSmall: TextStyle,
) {
    companion object {
        fun from(colors: OpenLessColors): OpenLessTypography {
            fun style(size: Int, line: Int, weight: FontWeight = FontWeight.Normal) =
                TextStyle(
                    color = colors.contentPrimary,
                    fontFamily = FontFamily.SansSerif,
                    fontSize = size.sp,
                    lineHeight = line.sp,
                    fontWeight = weight,
                )
            return OpenLessTypography(
                largeTitle = style(34, 41, FontWeight.Bold),
                title = style(22, 28),
                navTitle = style(17, 22, FontWeight.SemiBold),
                headline = style(17, 22, FontWeight.SemiBold),
                callout = style(16, 21),
                body = style(17, 22),
                subhead = style(15, 20),
                footnote = style(13, 18),
                caption = style(12, 16),
                captionSmall = style(11, 16, FontWeight.Medium),
            )
        }
    }
}

@Immutable
data class OpenLessSpacing(
    val page: Dp = 16.dp,
    val section: Dp = 24.dp,
    val card: Dp = 16.dp,
    val dockClearance: Dp = 80.dp,
    val touchTarget: Dp = 48.dp,
    val statusBar: Dp = 54.dp,
    val navigationBar: Dp = 52.dp,
    val tabBar: Dp = 62.dp,
    val fab: Dp = 56.dp,
    val searchBar: Dp = 48.dp,
)

@Immutable
data class OpenLessShapes(
    val card: RoundedCornerShape = RoundedCornerShape(26.dp),
    val pill: RoundedCornerShape = RoundedCornerShape(50),
    val iconTile: RoundedCornerShape = RoundedCornerShape(12.dp),
    val sheet: RoundedCornerShape = RoundedCornerShape(32.dp),
    val control: RoundedCornerShape = RoundedCornerShape(12.dp),
)

@Immutable
data class OpenLessMotion(
    val reduced: Boolean,
    val reducedTransparency: Boolean = false,
    val pressMillis: Int = if (reduced) 0 else 180,
    val controlMillis: Int = if (reduced) 0 else 300,
    val screenMillis: Int = if (reduced) 0 else 440,
    val panelMillis: Int = if (reduced) 0 else 340,
    val indicatorMillis: Int = if (reduced) 0 else 360,
)

@Immutable
data class OpenLessGlass(
    val enabled: Boolean,
    val container: Color,
    val pressedContainer: Color,
    val border: Color,
    val blurRadius: Dp = 20.dp,
) {
    val usesSolidFallback: Boolean get() = !enabled
}

@Immutable
data class OpenLessTokens(
    val colors: OpenLessColors,
    val typography: OpenLessTypography,
    val spacing: OpenLessSpacing,
    val shapes: OpenLessShapes,
    val motion: OpenLessMotion,
    val glass: OpenLessGlass,
    val baselineWidth: Int = 393,
    val baselineHeight: Int = 852,
) {
    companion object {
        fun from(appearance: OpenLessAppearance): OpenLessTokens {
            val colors = OpenLessColors.forAppearance(appearance)
            return OpenLessTokens(
                colors = colors,
                typography = OpenLessTypography.from(colors),
                spacing = OpenLessSpacing(),
                shapes = OpenLessShapes(),
                motion = OpenLessMotion(
                    reduced = appearance.accessibility.reduceMotion,
                    reducedTransparency = appearance.accessibility.reduceTransparency,
                ),
                // The current owned seam has no backdrop sampler or blur modifier.
                // Keep the contract honest until an implementation is added.
                glass = OpenLessGlass(
                    enabled = false,
                    container = colors.surface,
                    pressedContainer = colors.surfaceElevated,
                    border = colors.outline,
                    blurRadius = 0.dp,
                ),
            )
        }
    }
}

/** Stable product-facing seam for a replaceable visual implementation. */
interface OpenLessVisualAdapter {
    fun tokens(appearance: OpenLessAppearance = OpenLessAppearance()): OpenLessTokens
}

/**
 * Mochi mapping seam. No Mochi class, enum, or Compose implementation type is
 * exposed here; a future isolated dependency adapter can replace this mapping.
 */
object OpenLessMochiAdapter : OpenLessVisualAdapter {
    const val PINNED_SOURCE_REVISION = "ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3"

    override fun tokens(appearance: OpenLessAppearance): OpenLessTokens =
        OpenLessTokens.from(appearance)
}

internal val LocalOpenLessTokens = staticCompositionLocalOf { OpenLessMochiAdapter.tokens() }

@Composable
internal fun currentOpenLessDesignTokens(): OpenLessTokens = LocalOpenLessTokens.current

object OpenLessTheme {
    val tokens: OpenLessTokens
        @Composable get() = LocalOpenLessTokens.current

    @Composable
    operator fun invoke(
        tokens: OpenLessTokens = OpenLessMochiAdapter.tokens(),
        content: @Composable () -> Unit,
    ) {
        androidx.compose.runtime.CompositionLocalProvider(
            LocalOpenLessTokens provides tokens,
            content = content,
        )
    }
}

@Immutable
data class OpenLessComponentState(
    val enabled: Boolean = true,
    val selected: Boolean = false,
    val busy: Boolean = false,
    val focused: Boolean = false,
    val error: String? = null,
    val contentDescription: String? = null,
    val stateDescription: String? = null,
)

object OpenLessSemantics {
    const val BUTTON = "openless.designsystem.button"
    const val SEARCH = "openless.designsystem.search"
    const val DOCK = "openless.designsystem.dock"
    const val FAB = "openless.designsystem.fab"
    const val GLASS = "openless.designsystem.glass"
}

@Composable
fun OpenLessSemanticButton(
    label: String,
    state: OpenLessComponentState = OpenLessComponentState(),
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
    content: (@Composable RowScope.() -> Unit)? = null,
) {
    val tokens = OpenLessTheme.tokens
    val clickable = state.enabled && !state.busy
    val resolvedContent = content ?: {
        BasicText(
            label,
            style = tokens.typography.headline.copy(
                color = if (clickable) tokens.colors.onAccent else tokens.colors.disabledContent,
            ),
        )
    }
    Box(
        modifier = modifier
            .defaultMinSize(tokens.spacing.touchTarget, tokens.spacing.touchTarget)
            .background(
                if (clickable) tokens.colors.accent else tokens.colors.disabledContainer,
                tokens.shapes.control,
            )
            .border(
                width = if (state.focused) 2.dp else 1.dp,
                color = if (state.focused) tokens.colors.focusIndicator else Color.Transparent,
                shape = tokens.shapes.control,
            )
            .clickable(enabled = clickable, role = Role.Button, onClick = onClick)
            .semantics {
                role = Role.Button
                selected = state.selected
                state.contentDescription?.let { contentDescription = it }
                state.stateDescription?.let { stateDescription = it }
                state.error?.let { error(it) }
                if (!clickable) disabled()
            }
            .padding(horizontal = tokens.spacing.card, vertical = 10.dp),
    ) {
        Row(content = resolvedContent)
    }
}

@Composable
fun OpenLessSearchField(
    query: String,
    onQueryChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    contentDescription: String = placeholder,
) {
    val tokens = OpenLessTheme.tokens
    BasicTextField(
        value = query,
        onValueChange = onQueryChange,
        enabled = enabled,
        singleLine = true,
        textStyle = tokens.typography.body.copy(color = tokens.colors.contentPrimary),
        modifier = modifier
            .height(tokens.spacing.searchBar)
            .fillMaxWidth()
            .background(tokens.colors.surfaceMuted, tokens.shapes.pill)
            .semantics {
                this.contentDescription = contentDescription
                if (!enabled) disabled()
            }
            .padding(horizontal = tokens.spacing.card, vertical = 8.dp),
        decorationBox = { field ->
            if (query.isEmpty()) {
                BasicText(placeholder, style = tokens.typography.subhead.copy(color = tokens.colors.contentSecondary))
            }
            field()
        },
    )
}

@Composable
fun OpenLessFloatingActionButton(
    contentDescription: String,
    state: OpenLessComponentState = OpenLessComponentState(),
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
    content: @Composable BoxScope.() -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val clickable = state.enabled && !state.busy
    Box(
        modifier = modifier
            .size(tokens.spacing.fab)
            .background(
                if (clickable) tokens.colors.accent else tokens.colors.disabledContainer,
                CircleShape,
            )
            .semantics {
                role = Role.Button
                this.contentDescription = contentDescription
                selected = state.selected
                if (!clickable) disabled()
            }
            .clickable(enabled = clickable, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
        content = content,
    )
}

@Composable
fun OpenLessGlassSurface(
    modifier: Modifier = Modifier,
    contentDescription: String? = null,
    content: @Composable BoxScope.() -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier = modifier
            .background(tokens.glass.container, tokens.shapes.control)
            .border(1.dp, tokens.glass.border, tokens.shapes.control)
            .semantics {
                contentDescription?.let { this.contentDescription = it }
            },
        content = content,
    )
}

@Composable
fun OpenLessDock(
    labels: List<String>,
    selectedIndex: Int,
    onSelected: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = modifier
            .height(tokens.spacing.tabBar)
            .fillMaxWidth()
            .background(tokens.glass.container, tokens.shapes.pill)
            .semantics { this.contentDescription = "Primary navigation" },
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        labels.forEachIndexed { index, label ->
            OpenLessDockEntry(
                label = label,
                selected = index == selectedIndex,
                modifier = Modifier.weight(1f),
                onClick = { if (index != selectedIndex) onSelected(index) },
            )
        }
    }
}

@Composable
private fun OpenLessDockEntry(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier = modifier
            .defaultMinSize(
                minWidth = tokens.spacing.touchTarget,
                minHeight = tokens.spacing.touchTarget,
            )
            .background(
                color = if (selected) tokens.colors.dockSelection else Color.Transparent,
                shape = tokens.shapes.control,
            )
            .clickable(role = Role.Button, onClick = onClick)
            .semantics {
                role = Role.Button
                this.selected = selected
                contentDescription = label
            }
            .padding(horizontal = tokens.spacing.card, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        BasicText(
            label,
            style = tokens.typography.caption.copy(
                color = if (selected) tokens.colors.accent else tokens.colors.contentSecondary,
            ),
        )
    }
}
