package com.openless.app.mainui.compose.host

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.components.dock.GlobalDockAndFab
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.routes.home.HomeRoute
import com.openless.app.mainui.compose.routes.vocab.VocabularyRoute
import com.openless.app.mainui.compose.routes.settings.SettingsRoute
import com.openless.app.mainui.compose.routes.styles.StyleRoute
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.components.MainDestination
import com.openless.app.mainui.components.MainDockModel
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import java.util.Locale
import com.openless.app.mainui.compose.navigation.GlobalNavigationAccessibilityLabels
import com.openless.app.mainui.components.DockLabels

internal object ComposeHostGlobalNavigationContract {
    val labels = DockLabels(
        overview = "Overview",
        history = "History",
        vocabulary = "Vocabulary",
        settings = "Settings",
        style = "Styles",
        myStyles = "My styles",
        marketplace = "Market",
        translation = "Translate",
    )
    val accessibilityLabels = GlobalNavigationAccessibilityLabels(
        dock = "Primary navigation",
        openFab = "Open navigation actions",
        closeFab = "Close navigation actions",
        fabMenu = "Navigation actions",
    )
}

/**
 * The explicit Compose candidate shell. It owns presentation only; feature
 * pages and Android capabilities remain on the Views/native fallback path.
 *
 * The shared canvas and atmosphere are siblings of the safe-area content. They
 * therefore remain fixed when a future shell surface applies a transition.
 */
@Composable
fun ComposeMochiShell(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    OpenLessTheme(tokens = OpenLessMochiAdapter.tokens()) {
        val tokens = OpenLessTheme.tokens
        Box(
            modifier = modifier
                .fillMaxSize()
                .background(tokens.colors.canvas),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(220.dp)
                    .alpha(if (tokens.colors.isFlat) 0f else 0.72f)
                    .background(tokens.colors.accentContainer),
            )
            ComposeMochiShellContent(
                state = state,
                onIntent = onIntent,
                modifier = Modifier
                    .fillMaxSize()
                    .safeDrawingPadding(),
            )
        }
    }
}

@Composable
private fun ComposeMochiShellContent(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    modifier: Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val connectionCopy = when (state.bridge.connection) {
        ConnectionState.IDLE -> "Compose host is idle."
        ConnectionState.CONNECTING -> "Connecting native presentation bridge…"
        ConnectionState.READY -> "Typed native bridge is ready. Feature pages remain in the Views fallback."
        ConnectionState.FAILED -> "Native presentation bridge failed; no silent fallback was performed."
    }

    Box(modifier = modifier) {
        val registeredRoute = state.primaryNavigation.route.id
        if (registeredRoute == com.openless.app.mainui.compose.navigation.PrimaryRouteId.STYLES) {
            Column(modifier = Modifier.fillMaxSize()) {
                StyleRoute(
                    state = if (state.primaryNavigation.route is com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.Styles &&
                        state.primaryNavigation.route.section != com.openless.app.mainui.components.StyleSection.MY_STYLES
                    ) state.style.copy(
                        content = com.openless.app.mainui.compose.routes.styles.StyleRouteContent.Unavailable(
                            "${state.primaryNavigation.route.section.name.lowercase()} is not connected in this native slice.",
                        ),
                    ) else state.style,
                    onIntent = { value -> onIntent(ComposeHostIntent.Style(value)) },
                    modifier = Modifier.weight(1f),
                )
                ComposeHostChrome(state = state, onIntent = onIntent)
            }
        } else if (registeredRoute == com.openless.app.mainui.compose.navigation.PrimaryRouteId.SETTINGS) {
            Column(modifier = Modifier.fillMaxSize()) {
                SettingsRoute(
                    state = state.settings,
                    onIntent = { value -> onIntent(ComposeHostIntent.Settings(value)) },
                    modifier = Modifier.weight(1f),
                )
                ComposeHostChrome(state = state, onIntent = onIntent)
            }
        } else {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(
                        start = tokens.spacing.page,
                        top = tokens.spacing.section,
                        end = tokens.spacing.page,
                        bottom = tokens.spacing.dockClearance,
                    ),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            ) {
                when (ComposeHostRouteRegistry.registrationFor(state.bridge.route)?.id) {
                    PrimaryRouteId.HOME -> key(state.bridge.route, state.bridge.section) {
                        HomeRoute(
                            state = state.overview,
                            onIntent = { value -> onIntent(ComposeHostIntent.Overview(value)) },
                            initialScrollPosition = scrollPositionForRoute(state.bridge),
                            onScrollPositionChanged = { position ->
                                onIntent(ComposeHostIntent.Bridge(scrollPositionRestoreIntent(state.bridge, position)))
                            },
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    PrimaryRouteId.VOCABULARY -> key(state.bridge.route, state.bridge.section) {
                        VocabularyRoute(
                            state = state.bridge,
                            onIntent = { value -> onIntent(ComposeHostIntent.Vocabulary(value)) },
                            onBridgeIntent = { value -> onIntent(ComposeHostIntent.Bridge(value)) },
                            initialScrollPosition = scrollPositionForRoute(state.bridge),
                            onScrollPositionChanged = { position ->
                                onIntent(ComposeHostIntent.Bridge(scrollPositionRestoreIntent(state.bridge, position)))
                            },
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    else -> {
                        BasicText(
                            text = "OpenLess",
                            modifier = Modifier.semantics { heading() },
                            style = tokens.typography.largeTitle,
                        )
                        BasicText(
                            text = "Compose host candidate",
                            style = tokens.typography.title,
                        )
                        OpenLessGlassSurface(
                            modifier = Modifier.fillMaxWidth(),
                            contentDescription = "Compose host status",
                        ) {
                            Column(
                                modifier = Modifier.padding(tokens.spacing.card),
                                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
                            ) {
                                BasicText(
                                    text = "${state.bridge.route} · ${state.bridge.section}",
                                    style = tokens.typography.headline,
                                )
                                BasicText(
                                    text = connectionCopy,
                                    style = tokens.typography.body,
                                )
                                BasicText(
                                    text = state.nativeControlsUnavailableNotice,
                                    style = tokens.typography.footnote,
                                )
                            }
                        }
                        Spacer(modifier = Modifier.weight(1f))
                    }
                }
                ComposeHostChrome(state = state, onIntent = onIntent)
            }
        }

        GlobalDockAndFab(
            state = state.primaryNavigation,
            labels = ComposeHostGlobalNavigationContract.labels,
            accessibilityLabels = ComposeHostGlobalNavigationContract.accessibilityLabels,
            onIntent = { value -> onIntent(ComposeHostIntent.PrimaryNavigation(value)) },
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(
                    start = tokens.spacing.page,
                    end = tokens.spacing.page,
                    bottom = tokens.spacing.page,
                ),
        )
    }
}

@Composable
private fun ComposeHostChrome(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = tokens.spacing.page),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        state.hostError?.let { error ->
            OpenLessGlassSurface(
                modifier = Modifier.fillMaxWidth(),
                contentDescription = "Compose host error",
            ) {
                BasicText(
                    text = error,
                    modifier = Modifier.padding(tokens.spacing.card),
                    style = tokens.typography.body,
                )
            }
        }
        state.migrationNotice?.let { notice ->
            OpenLessGlassSurface(
                modifier = Modifier.fillMaxWidth(),
                contentDescription = "Migration notice",
            ) {
                Column(
                    modifier = Modifier.padding(tokens.spacing.card),
                    verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
                ) {
                    BasicText(notice, style = tokens.typography.body)
                    OpenLessSemanticButton(
                        label = "OK",
                        state = OpenLessComponentState(),
                        onClick = { onIntent(ComposeHostIntent.DismissMigrationNotice) },
                    )
                }
            }
        }
        if (state.hostError != null || state.bridge.error != null) {
            OpenLessSemanticButton(
                label = "Retry",
                state = OpenLessComponentState(),
                modifier = Modifier.fillMaxWidth(),
                onClick = { onIntent(ComposeHostIntent.Retry) },
            )
        }
        OpenLessSemanticButton(
            label = "Return to Views",
            state = OpenLessComponentState(),
            modifier = Modifier.fillMaxWidth(),
            onClick = { onIntent(ComposeHostIntent.ReturnToViews) },
        )
    }
}
