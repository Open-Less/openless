package com.openless.app.mainui.compose.assembly

import android.animation.ValueAnimator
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
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.compose.components.fab.GlobalFabSemantics
import com.openless.app.mainui.compose.designsystem.*
import com.openless.app.mainui.compose.host.ComposeHostIntent
import com.openless.app.mainui.compose.host.ComposeHostState
import com.openless.app.mainui.compose.navigation.*
import com.openless.app.mainui.compose.routes.settings.*
import com.openless.app.mainui.compose.routes.styles.StyleRouteIntent

@Composable
internal fun shellAppearance(settings: SettingsRouteState): OpenLessAppearance {
    val inherited = OpenLessTheme.tokens.motion
    val dark = when (settings.draft?.theme ?: (settings.load as? SettingsRouteLoad.Ready)?.snapshot?.theme) {
        SettingsRouteTheme.LIGHT -> false
        SettingsRouteTheme.DARK -> true
        else -> isSystemInDarkTheme()
    }
    return OpenLessAppearance(dark, OpenLessAccessibilityPreferences(
        reduceMotion = inherited.reduced || !ValueAnimator.areAnimatorsEnabled(),
        reduceTransparency = inherited.reducedTransparency,
    ))
}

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
    Modifier.fillMaxSize().onPreviewKeyEvent { true }.clearAndSetSemantics { invisibleToUser() }

/** The fixed FAB slot cannot measure or hit-test a full flyout. Mount it at viewport scope. */
@Composable
internal fun FabPortal(labels: DockLabels, send: (PrimaryNavigationIntent) -> Unit) {
    val tokens = OpenLessTheme.tokens
    val progress = remember { Animatable(0f) }
    LaunchedEffect(tokens.motion.reduced) {
        if (tokens.motion.reduced) progress.snapTo(1f)
        else progress.animateTo(1f, tween(tokens.motion.panelMillis))
    }
    Box(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().background(tokens.colors.canvas.copy(alpha =
            if (tokens.motion.reducedTransparency) 1f else 0.72f,
        )).clickable(onClickLabel = "Close navigation actions") { send(PrimaryNavigationIntent.CloseFab) })
        OpenLessGlassSurface(
            modifier = Modifier.align(Alignment.BottomEnd).padding(tokens.spacing.page).graphicsLayer {
                alpha = progress.value
                translationY = (1f - progress.value) * tokens.spacing.fab.toPx()
            },
            contentDescription = "Navigation actions",
        ) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(tokens.spacing.card),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
                FabRoute.entries.forEach { route ->
                    val label = when (route) {
                        FabRoute.MARKET -> labels.marketplace
                        FabRoute.TRANSLATION -> labels.translation
                        FabRoute.HISTORY -> labels.history
                    }
                    OpenLessSemanticButton(label, modifier = Modifier.testTag(GlobalFabSemantics.route(route)),
                        onClick = { send(PrimaryNavigationIntent.OpenFabRoute(route)) })
                }
                OpenLessSemanticButton("Close", onClick = { send(PrimaryNavigationIntent.CloseFab) })
            }
        }
    }
}
