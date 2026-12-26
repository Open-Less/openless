package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.progressBarRangeInfo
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
import com.openless.app.mainui.compose.designsystem.mochi.ActionPalette
import com.openless.app.mainui.compose.designsystem.mochi.MochiButtonContent
import com.openless.app.mainui.compose.designsystem.mochi.MochiFabGlyph
import com.openless.app.mainui.compose.designsystem.mochi.MochiFloatingMaterial
import com.openless.app.mainui.compose.designsystem.mochi.MochiIconAction
import com.openless.app.mainui.compose.designsystem.mochi.MochiProgress
import com.openless.app.mainui.compose.designsystem.mochi.MochiRoot
import com.openless.app.mainui.compose.designsystem.mochi.MochiSearchDecoration
import com.openless.app.mainui.compose.designsystem.mochi.MochiTextAction
import com.openless.app.mainui.compose.designsystem.mochi.OpenLessListRow as PinnedOpenLessListRow
import com.openless.app.mainui.compose.designsystem.mochi.OpenLessSegmentedControl as PinnedOpenLessSegmentedControl
import com.openless.app.mainui.compose.designsystem.mochi.OpenLessSelectionCheckbox as PinnedOpenLessSelectionCheckbox
import com.openless.app.mainui.compose.designsystem.mochi.OpenLessSelectionToolbar as PinnedOpenLessSelectionToolbar
import com.openless.app.mainui.compose.designsystem.mochi.OpenLessSwitch as PinnedOpenLessSwitch
import com.openless.app.mainui.compose.designsystem.mochi.OpenLessTextField as PinnedOpenLessTextField
import com.openless.app.mainui.compose.designsystem.mochi.currentMochiReduceMotion
import com.openless.app.mainui.compose.designsystem.mochi.hasBackdropSource
import com.openless.app.mainui.compose.designsystem.mochi.mochiAction

/**
 * Product-owned semantic appearance input. It is deliberately independent of
 * Android framework, Material, and Mochi implementation types.
 */
enum class OpenLessLightCanvas { SKY, PLAIN }

@Immutable
data class OpenLessAppearance(
    val dark: Boolean = false,
    val accessibility: OpenLessAccessibilityPreferences = OpenLessAccessibilityPreferences(),
    val lightCanvas: OpenLessLightCanvas = OpenLessLightCanvas.SKY,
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
    val isDark: Boolean = false,
    val isFlat: Boolean = isDark,
) {

    internal fun solid() = copy(
        glassContainer = surface,
        glassPressed = surfaceMuted,
        glassBorder = outline,
    )

    companion object {
        private val Light = OpenLessColors(
            canvas = Color(0xFFECEEF2),
            surface = Color(0xFFF8F9FB),
            surfaceElevated = Color.White,
            surfaceMuted = Color(0xFFE3E6EC),
            contentPrimary = Color(0xFF111827),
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
            disabledContent = Color(0xFF626976),
            disabledContainer = Color(0xFFE3E6EC),
            glassContainer = Color(0xA8FFFFFF),
            glassPressed = Color(0xCCFFFFFF),
            glassBorder = Color(0xB8FFFFFF),
            dockSelection = Color(0x24787880),
        )

        private val Dark = OpenLessColors(
            isDark = true,
            canvas = Color.Black,
            surface = Color(0xFF1C1C1E),
            surfaceElevated = Color(0xFF2C2C2E),
            surfaceMuted = Color(0xFF3A3A3C),
            contentPrimary = Color.White,
            contentSecondary = Color(0x99EBEBF5),
            contentTertiary = Color(0x4DEBEBF5),
            accent = Color(0xFF0A84FF),
            onAccent = Color.Black,
            accentContainer = Color(0x332B84FF),
            onAccentContainer = Color(0xFFB7D6FF),
            outline = Color(0x14FFFFFF),
            divider = Color(0xA6545458),
            success = Color(0xFF30D158),
            onSuccess = Color.Black,
            error = Color(0xFFFF453A),
            onError = Color.White,
            focusIndicator = Color(0xFF64B5FF),
            disabledContent = Color(0xFFA6A6AE),
            disabledContainer = Color(0xFF303034),
            glassContainer = Color(0xDB222224),
            glassPressed = Color(0xF02F2F34),
            glassBorder = Color(0x1FFFFFFF),
            dockSelection = Color(0x24FFFFFF),
        )

        private val Sky = Light.copy(canvas = Color(0xFFEFF4FA))
        private val Plain = Light.copy(isFlat = true)

        private val ForcedLight = Light.copy(
            isFlat = true,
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
            val palette = when {
                dark -> Dark
                appearance.lightCanvas == OpenLessLightCanvas.PLAIN -> Plain
                else -> Sky
            }
            return if (preferences.reduceTransparency) palette.solid() else palette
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
    val titleSmall: TextStyle,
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
                titleSmall = style(20, 25, FontWeight.SemiBold),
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
    val control: Dp = 12.dp,
    val icon: Dp = 22.dp,
    val progress: Dp = 20.dp,
)

@Immutable
data class OpenLessShapes(
    val card: RoundedCornerShape = RoundedCornerShape(26.dp),
    val pill: RoundedCornerShape = RoundedCornerShape(50),
    val iconTile: RoundedCornerShape = RoundedCornerShape(12.dp),
    val sheetRadius: Dp = 32.dp,
    val sheet: RoundedCornerShape = RoundedCornerShape(sheetRadius),
    val controlRadius: Dp = 12.dp,
    val control: RoundedCornerShape = RoundedCornerShape(controlRadius),
    val menuRadius: Dp = 26.dp,
    val compactCard: RoundedCornerShape = RoundedCornerShape(24.dp),
    val compactSheet: RoundedCornerShape = RoundedCornerShape(28.dp),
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
    val backdropMillis: Int = if (reduced) 0 else 280,
    val skyMillis: Int = if (reduced) 0 else 220,
    val skyExitMillis: Int = if (reduced) 0 else 110,
)

@Immutable
data class OpenLessGlass(
    val enabled: Boolean,
    val container: Color,
    val pressedContainer: Color,
    val border: Color,
) {
    // The library selects the optical recipe by style, API and actual surface size.
    val blurRadius: Dp get() = if (enabled) Dp.Unspecified else 0.dp
    val usesSolidFallback: Boolean get() = !enabled

    companion object {
        fun from(colors: OpenLessColors, enabled: Boolean) = OpenLessGlass(
            enabled = enabled,
            container = if (enabled) colors.glassContainer else colors.surface,
            pressedContainer = if (enabled) colors.glassPressed else colors.surfaceElevated,
            border = if (enabled) colors.glassBorder else colors.outline,
        )
    }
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
    val appearance: OpenLessAppearance = OpenLessAppearance(),
) {
    companion object {
        fun from(appearance: OpenLessAppearance, backdropAvailable: Boolean = false): OpenLessTokens {
            val preferences = appearance.accessibility
            val sampled = backdropAvailable && !preferences.reduceTransparency && !preferences.forcedColors
            val palette = OpenLessColors.forAppearance(appearance)
            val colors = if (sampled) palette else palette.solid()
            return OpenLessTokens(
                colors = colors,
                typography = OpenLessTypography.from(colors),
                spacing = OpenLessSpacing(),
                shapes = OpenLessShapes(),
                motion = OpenLessMotion(
                    reduced = appearance.accessibility.reduceMotion,
                    reducedTransparency = appearance.accessibility.reduceTransparency,
                ),
                glass = OpenLessGlass.from(colors, sampled),
                appearance = appearance,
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
 * exposed here. Sampling is opt-in at a real composition root, never inferred from a preference.
 */
object OpenLessMochiAdapter : OpenLessVisualAdapter {
    const val PINNED_SOURCE_REVISION = "ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3"

    override fun tokens(appearance: OpenLessAppearance): OpenLessTokens = OpenLessTokens.from(appearance)

    fun tokens(appearance: OpenLessAppearance, backdropAvailable: Boolean): OpenLessTokens =
        OpenLessTokens.from(appearance, backdropAvailable)
}

internal val LocalOpenLessTokens = staticCompositionLocalOf { OpenLessMochiAdapter.tokens() }

@Composable
internal fun currentOpenLessDesignTokens(): OpenLessTokens = LocalOpenLessTokens.current

@Composable
internal fun currentReducedMotion(): Boolean = currentMochiReduceMotion()

object OpenLessTheme {
    val tokens: OpenLessTokens
        @Composable get() = LocalOpenLessTokens.current

    @Composable
    operator fun invoke(
        tokens: OpenLessTokens = OpenLessMochiAdapter.tokens(),
        content: @Composable () -> Unit,
    ) {
        val colors = tokens.colors
        MochiRoot(
            dark = colors.isDark,
            accent = colors.accent,
            onAccent = colors.onAccent,
            surface = colors.surface,
            onSurface = colors.contentPrimary,
            sampled = tokens.glass.enabled,
            flat = colors.isFlat,
            reducedMotion = tokens.motion.reduced,
        ) {
            androidx.compose.runtime.CompositionLocalProvider(LocalOpenLessTokens provides tokens, content = content)
        }
    }
}

@Immutable
data class OpenLessComponentState(
    val enabled: Boolean = true,
    val selected: Boolean = false,
    /** Visual accent only; unlike [selected], this does not publish selection semantics. */
    val accent: Boolean = false,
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

private val OpenLessComponentState.interactive: Boolean get() = enabled && !busy

private fun OpenLessTokens.palette(state: OpenLessComponentState) = ActionPalette(
    fill = if (state.selected || state.accent) colors.accentContainer else colors.accent,
    ink = when {
        state.selected -> colors.onAccentContainer
        state.accent -> colors.accent
        else -> colors.onAccent
    },
    disabledFill = colors.disabledContainer,
    disabledInk = colors.disabledContent,
    pressed = colors.contentPrimary.copy(alpha = 0.16f),
    flat = colors.isFlat || motion.reduced,
)

/** ButtonCore handles touch and semantics, but does not install a keyboard focus target. */
@Composable
internal fun Modifier.actionTarget(
    state: OpenLessComponentState,
    description: String?,
    shape: RoundedCornerShape,
    onClick: () -> Unit,
): Modifier {
    val tokens = OpenLessTheme.tokens
    val enabled = state.interactive
    var focused by remember { mutableStateOf(false) }
    var armed by remember(enabled) { mutableStateOf<Key?>(null) }
    val outline = when {
        focused || state.focused -> tokens.colors.focusIndicator
        state.error != null -> tokens.colors.error
        state.selected -> tokens.colors.accent
        else -> Color.Transparent
    }
    return this
        .defaultMinSize(tokens.spacing.touchTarget, tokens.spacing.touchTarget)
        .border(if (focused || state.focused) 2.dp else 1.dp, outline, shape)
        .semantics(mergeDescendants = true) {
            selected = state.selected
            description?.let { contentDescription = it }
            state.stateDescription?.let { stateDescription = it }
            state.error?.let { error(it) }
            if (state.busy) progressBarRangeInfo = ProgressBarRangeInfo.Indeterminate
        }
        .onFocusChanged {
            focused = it.isFocused
            if (!focused) armed = null
        }
        .onKeyEvent { event ->
            if (!enabled || !focused) return@onKeyEvent false
            when (event.key) {
                Key.Enter, Key.NumPadEnter, Key.Spacebar, Key.DirectionCenter -> {
                    if (event.type == KeyEventType.KeyDown && event.nativeKeyEvent.repeatCount == 0) armed = event.key
                    if (event.type == KeyEventType.KeyUp && armed == event.key) {
                        armed = null
                        if (!event.nativeKeyEvent.isCanceled) onClick()
                    }
                    true
                }
                else -> false
            }
        }
        .focusable(enabled = enabled)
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
    val description = state.contentDescription ?: label.takeIf { content != null }
    MochiTextAction(
        modifier = modifier.actionTarget(state, description, tokens.shapes.control, onClick),
        palette = tokens.palette(state),
        enabled = state.interactive,
        target = tokens.spacing.touchTarget,
        radius = tokens.shapes.controlRadius,
        onClick = onClick,
    ) {
        if (state.busy && content == null) {
            MochiProgress(null, Modifier.clearAndSetSemantics { }, tokens.spacing.progress,
                tokens.colors.disabledContent, tokens.motion.reduced)
        }
        MochiButtonContent(label, state, content)
    }
}

/** A single named action. The icon is decorative and receives the resolved ink. */
@Composable
fun OpenLessIconButton(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    state: OpenLessComponentState = OpenLessComponentState(),
    icon: @Composable (Color) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val palette = tokens.palette(state)
    MochiIconAction(
        modifier = modifier.actionTarget(state, state.contentDescription ?: label, tokens.shapes.pill, onClick),
        palette = palette,
        enabled = state.interactive,
        target = tokens.spacing.touchTarget,
        onClick = onClick,
    ) {
        Box(Modifier.size(tokens.spacing.icon).clearAndSetSemantics { }, contentAlignment = Alignment.Center) {
            icon(if (state.interactive) palette.ink else palette.disabledInk)
        }
    }
}

/** Null is indeterminate. Do not announce a malformed reading as completion. */
@Composable
fun OpenLessProgress(label: String, value: Float?, modifier: Modifier = Modifier) {
    val tokens = OpenLessTheme.tokens
    MochiProgress(
        value = value?.takeIf { it.isFinite() }?.coerceIn(0f, 1f),
        modifier = modifier.semantics { contentDescription = label },
        size = tokens.spacing.progress,
        color = tokens.colors.accent,
        reduced = tokens.motion.reduced,
    )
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
            .heightIn(min = tokens.spacing.searchBar)
            .fillMaxWidth()
            .background(tokens.colors.surfaceMuted, tokens.shapes.pill)
            .semantics {
                this.contentDescription = contentDescription
                if (!enabled) disabled()
            }
            .padding(horizontal = tokens.spacing.card, vertical = 8.dp),
        decorationBox = { field -> MochiSearchDecoration(query, placeholder, field) },
    )
}

@Composable
fun OpenLessFabIcon(expanded: Boolean, enabled: Boolean) {
    MochiFabGlyph(expanded, enabled, OpenLessTheme.tokens.colors.disabledContent)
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
    Box(
        modifier = modifier
            .size(tokens.spacing.fab)
            .mochiAction(state, CircleShape, onClick)
            .semantics { this.contentDescription = contentDescription },
        contentAlignment = Alignment.Center,
        content = content,
    )
}

enum class OpenLessFloatingRole { BAR, MENU, SHEET }

/** Legacy content cards live in the source subtree and must stay opaque. */
@Composable
fun OpenLessGlassSurface(
    modifier: Modifier = Modifier,
    contentDescription: String? = null,
    role: OpenLessFloatingRole = OpenLessFloatingRole.BAR,
    content: @Composable BoxScope.() -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val body = LocalCanvasBody.current
    val sampled = !body && tokens.glass.enabled && hasBackdropSource()
    val shape = when {
        body -> tokens.shapes.card
        role == OpenLessFloatingRole.SHEET -> tokens.shapes.sheet
        role == OpenLessFloatingRole.MENU -> tokens.shapes.card
        else -> tokens.shapes.pill
    }
    val border = if (sampled) tokens.glass.border else tokens.colors.outline
    Box(modifier.border(1.dp, border, shape).semantics {
        contentDescription?.let { this.contentDescription = it }
    }) {
        if (sampled) {
            MochiFloatingMaterial(
                modifier = Modifier.matchParentSize(),
                menu = role == OpenLessFloatingRole.MENU,
                radius = when (role) {
                    OpenLessFloatingRole.BAR -> null
                    OpenLessFloatingRole.MENU -> tokens.shapes.menuRadius
                    OpenLessFloatingRole.SHEET -> tokens.shapes.sheetRadius
                },
            )
        } else {
            Box(Modifier.matchParentSize().background(tokens.colors.surface, shape))
        }
        content()
    }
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

/** Public OpenLess facade over the pinned fork's segmented control. */
@Composable
fun OpenLessSegmentedControl(
    selectedIndex: Int,
    labels: List<String>,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    semanticsModifier: Modifier = Modifier,
    onSelect: (Int) -> Unit,
) {
    PinnedOpenLessSegmentedControl(
        selectedIndex = selectedIndex,
        labels = labels,
        modifier = modifier,
        enabled = enabled,
        semanticsModifier = semanticsModifier,
        onSelect = onSelect,
    )
}

/** Public OpenLess facade over the pinned fork's list row. */
@Composable
fun OpenLessListRow(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    enabled: Boolean = true,
    trailing: (@Composable () -> Unit)? = null,
    semanticsModifier: Modifier = Modifier,
) {
    PinnedOpenLessListRow(
        title = title,
        modifier = modifier,
        subtitle = subtitle,
        enabled = enabled,
        trailing = trailing,
        semanticsModifier = semanticsModifier,
    )
}

/** Public OpenLess facade over the pinned fork's switch. */
@Composable
fun OpenLessSwitch(
    checked: Boolean,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onCheckedChange: (Boolean) -> Unit,
) {
    PinnedOpenLessSwitch(
        checked = checked,
        enabled = enabled,
        modifier = modifier,
        onCheckedChange = onCheckedChange,
    )
}

/** Public OpenLess facade over the pinned fork's text field. */
@Composable
fun OpenLessTextField(
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    enabled: Boolean = true,
    error: String? = null,
    supportingText: String? = null,
    maxLength: Int = 20,
    textStyle: TextStyle,
) {
    PinnedOpenLessTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier,
        placeholder = placeholder,
        enabled = enabled,
        error = error,
        supportingText = supportingText,
        maxLength = maxLength,
        textStyle = textStyle,
    )
}

/** Public OpenLess facade over the pinned fork's selection checkbox. */
@Composable
fun OpenLessSelectionCheckbox(
    checked: Boolean,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onCheckedChange: ((Boolean) -> Unit)? = null,
) {
    PinnedOpenLessSelectionCheckbox(
        checked = checked,
        enabled = enabled,
        modifier = modifier,
        onCheckedChange = onCheckedChange,
    )
}

/** Public OpenLess facade over the pinned fork's selection toolbar. */
@Composable
fun OpenLessSelectionToolbar(
    title: String,
    edgeColor: Color,
    destructiveContentColor: Color,
    disabledContentColor: Color,
    shareAvailable: Boolean,
    shareEnabled: Boolean,
    deleteEnabled: Boolean,
    onShare: () -> Unit,
    onDelete: () -> Unit,
    deleteFocusRequester: FocusRequester? = null,
    modifier: Modifier = Modifier,
) {
    PinnedOpenLessSelectionToolbar(
        title = title,
        edgeColor = edgeColor,
        destructiveContentColor = destructiveContentColor,
        disabledContentColor = disabledContentColor,
        shareAvailable = shareAvailable,
        shareEnabled = shareEnabled,
        deleteEnabled = deleteEnabled,
        onShare = onShare,
        onDelete = onDelete,
        deleteFocusRequester = deleteFocusRequester,
        modifier = modifier,
    )
}
