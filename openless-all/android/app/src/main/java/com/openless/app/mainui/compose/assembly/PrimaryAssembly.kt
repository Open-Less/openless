package com.openless.app.mainui.compose.assembly

import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusProperties
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.compose.components.fab.GlobalFabSemantics
import com.openless.app.mainui.compose.designsystem.*
import com.openless.app.mainui.compose.host.ComposeHostIntent
import com.openless.app.mainui.compose.host.ComposeHostState
import com.openless.app.mainui.compose.navigation.*
import com.openless.app.mainui.compose.routes.settings.*
import com.openless.app.mainui.compose.routes.styles.StyleRouteIntent

@Composable
internal fun shellAppearance(
    settings: SettingsRouteState,
    lightCanvas: OpenLessLightCanvas,
): OpenLessAppearance {
    val inherited = OpenLessTheme.tokens
    // Observe above the canvas theme: its own true override would mask system recovery.
    val systemReduced = currentReducedMotion()
    val dark = when (settings.draft?.theme ?: (settings.load as? SettingsRouteLoad.Ready)?.snapshot?.theme) {
        SettingsRouteTheme.LIGHT -> false
        SettingsRouteTheme.DARK -> true
        else -> isSystemInDarkTheme()
    }
    return OpenLessAppearance(
        dark = dark,
        lightCanvas = lightCanvas,
        accessibility = shellAccessibility(inherited, systemReduced),
    )
}

internal fun shellAccessibility(inherited: OpenLessTokens, systemReduced: Boolean) =
    inherited.appearance.accessibility.copy(
        reduceMotion = inherited.motion.reduced || systemReduced,
        reduceTransparency = inherited.motion.reducedTransparency,
    )

@Composable
internal fun PrimaryBack(state: ComposeHostState, send: (ComposeHostIntent) -> Unit) {
    val route = state.primaryNavigation.route.id
    val dismiss = when {
        state.primaryNavigation.fabMenuOpen -> null // Activity closes the host-owned menu first.
        route == PrimaryRouteId.STYLES && state.style.editMode -> ComposeHostIntent.Style(StyleRouteIntent.ToggleEdit)
        route == PrimaryRouteId.STYLES && state.style.query.isNotEmpty() ->
            ComposeHostIntent.Style(StyleRouteIntent.SearchChanged(""))
        route == PrimaryRouteId.SETTINGS && state.settings.query.isNotEmpty() ->
            ComposeHostIntent.Settings(SettingsRouteIntent.SearchChanged(""))
        else -> null
    }
    if (dismiss != null) LocalBack(true) { send(dismiss) }
}

internal fun primaryLayer(masked: Boolean): Modifier = if (!masked) Modifier.fillMaxSize() else
    Modifier.fillMaxSize().focusProperties { canFocus = false }
        .onPreviewKeyEvent { true }.clearAndSetSemantics { invisibleToUser() }

internal fun FocusProperties.fabTraversal(targets: List<FocusRequester>, index: Int) {
    canFocus = true
    previous = targets[if (index == 0) targets.lastIndex else index - 1]
    next = targets[if (index == targets.lastIndex) 0 else index + 1]
    up = previous
    down = next
    left = previous
    right = next
}

@Composable
private fun FabAction(
    label: String,
    targets: List<FocusRequester>,
    index: Int,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    OpenLessSemanticButton(
        label, state = OpenLessComponentState(enabled = enabled, focused = focused), onClick = onClick,
        modifier = modifier.focusRequester(targets[index]).onFocusChanged { focused = it.isFocused }
            .focusProperties { fabTraversal(targets, index) },
    )
}

/** The fixed FAB slot cannot measure or hit-test a full flyout. Mount it at viewport scope. */
@Composable
internal fun FabPortal(
    labels: DockLabels,
    accessibilityLabels: GlobalNavigationAccessibilityLabels,
    enabled: Boolean,
    send: (PrimaryNavigationIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val menuRoutes = remember { FabRoute.entries }
    val targets = remember { List(menuRoutes.size + 1) { FocusRequester() } }
    val progress = remember { Animatable(0f) }
    LaunchedEffect(tokens.motion.reduced) {
        if (tokens.motion.reduced) progress.snapTo(1f)
        else progress.animateTo(1f, tween(tokens.motion.panelMillis))
    }
    Box(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().background(tokens.colors.canvas.copy(alpha =
            if (tokens.motion.reducedTransparency) 1f else 0.72f,
        )).focusProperties { canFocus = false }
            .clickable(onClickLabel = accessibilityLabels.closeFab) { send(PrimaryNavigationIntent.CloseFab) }
            .semantics { invisibleToUser() })
        OpenLessGlassSurface(
            modifier = Modifier.align(Alignment.BottomEnd).padding(tokens.spacing.page).graphicsLayer {
                alpha = progress.value
                translationY = (1f - progress.value) * tokens.spacing.fab.toPx()
            },
            contentDescription = accessibilityLabels.fabMenu,
            role = OpenLessFloatingRole.MENU,
        ) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(tokens.spacing.card),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
                menuRoutes.forEachIndexed { index, route ->
                    val label = when (route) {
                        FabRoute.CURRENT_PAGE -> labels.currentPage
                        FabRoute.MARKET -> labels.marketplace
                        FabRoute.TRANSLATION -> labels.translation
                        FabRoute.HISTORY -> labels.history
                    }
                    FabAction(
                        label = label,
                        targets = targets,
                        index = index,
                        modifier = Modifier.testTag(GlobalFabSemantics.route(route)),
                        enabled = enabled,
                    ) {
                        send(PrimaryNavigationIntent.OpenFabRoute(route))
                    }
                }
                FabAction(accessibilityLabels.closeFab, targets, targets.lastIndex) {
                    send(PrimaryNavigationIntent.CloseFab)
                }
            }
        }
    }
    // A newly mounted portal also receives ON_RESUME when the Activity is already resumed.
    val lifecycle = LocalView.current.findViewTreeOnBackPressedDispatcherOwner()?.lifecycle
    if (LocalWindowInfo.current.isWindowFocused) {
        DisposableEffect(lifecycle, targets) {
            val observer = LifecycleEventObserver { _, event ->
                if (event == Lifecycle.Event.ON_RESUME) targets.first().requestFocus()
            }
            if (lifecycle == null) targets.first().requestFocus() else lifecycle.addObserver(observer)
            onDispose { lifecycle?.removeObserver(observer) }
        }
    }
}
