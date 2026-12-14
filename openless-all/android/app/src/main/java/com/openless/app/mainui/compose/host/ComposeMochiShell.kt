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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha

import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.components.dock.GlobalDockAndFab
import com.openless.app.mainui.compose.navigation.GlobalNavigationAccessibilityLabels
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.routes.home.HomeRoute
import com.openless.app.mainui.compose.routes.vocab.VocabularyRoute
import com.openless.app.mainui.compose.routes.settings.SettingsRoute
import com.openless.app.mainui.compose.routes.styles.StyleRoute
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryScreen
import com.openless.app.mainui.compose.history.HistoryScreen
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryDetailPhase
import com.openless.app.mainui.compose.history.HistoryIntent
import com.openless.app.mainui.components.DockLabels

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
private fun ComposeHostFallbackNotice(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
) {
    val notice = state.migrationNotice ?: state.hostError ?: return
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(tokens.spacing.page),
        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        BasicText(notice, style = tokens.typography.body)
        OpenLessSemanticButton(
            label = "Return to Views",
            state = OpenLessComponentState(),
            onClick = { onIntent(ComposeHostIntent.ReturnToViews) },
        )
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
        if (state.historySecondary != null) {
            Box(Modifier.fillMaxSize()) {
                val secondaryDetailOpen = state.historySecondary.detailOpen
                HistorySecondaryScreen(
                    state = state.historySecondary,
                    history = state.history,
                    records = state.history.items,
                    onQueryChange = { value -> onIntent(ComposeHostIntent.HistoryQueryChanged(value)) },
                    onRetry = { onIntent(ComposeHostIntent.History(HistoryIntent.Retry)) },
                    onIntent = { value -> onIntent(ComposeHostIntent.HistorySecondary(value)) },
                    onOpenRecord = { value -> onIntent(ComposeHostIntent.HistoryRecordOpened(value)) },
                    modifier = if (secondaryDetailOpen || state.history.detail != HistoryDetailPhase.Closed) {
                        Modifier
                            .fillMaxSize()
                            .semantics(mergeDescendants = true) { invisibleToUser() }
                    } else {
                        Modifier.fillMaxSize()
                    },
                )
                if (state.history.listPhase == HistoryListPhase.Ready && state.history.hasMore &&
                    state.historySecondary.detailOpen.not()
                ) {
                    OpenLessSemanticButton(
                        label = "Load more",
                        state = OpenLessComponentState(),
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .padding(bottom = tokens.spacing.dockClearance),
                        onClick = { onIntent(ComposeHostIntent.History(HistoryIntent.LoadMore)) },
                    )
                }
                if (state.history.detail != HistoryDetailPhase.Closed) {
                    HistoryScreen(
                        state = state.history,
                        onIntent = { onIntent(ComposeHostIntent.History(it)) },
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
            ComposeHostFallbackNotice(state, onIntent)
            return@Box
        }
        when (ComposeHostRouteRegistry.registrationFor(state.bridge.route)?.id) {
            PrimaryRouteId.HOME -> HomeRoute(
                state = overviewUiStateForHost(state.bridge, state.history),
                onIntent = { onIntent(ComposeHostIntent.Overview(it)) },
                initialScrollPosition = scrollPositionForRoute(state.bridge),
                onScrollPositionChanged = { position ->
                    onIntent(ComposeHostIntent.Bridge(scrollPositionRestoreIntent(state.bridge, position)))
                },
                modifier = Modifier.fillMaxSize(),
            )
            PrimaryRouteId.HISTORY -> HistoryScreen(
                state = state.history,
                onIntent = { onIntent(ComposeHostIntent.History(it)) },
                modifier = Modifier.fillMaxSize(),
            )
            PrimaryRouteId.VOCABULARY ->
                VocabularyRoute(
                    state = state.bridge,
                    filter = state.vocabularyFilter,
                    onIntent = { onIntent(ComposeHostIntent.Vocabulary(it)) },
                    onBridgeIntent = { onIntent(ComposeHostIntent.Bridge(it)) },
                    initialScrollPosition = scrollPositionForRoute(state.bridge),
                    onScrollPositionChanged = { position ->
                        onIntent(ComposeHostIntent.Bridge(scrollPositionRestoreIntent(state.bridge, position)))
                    },
                    modifier = Modifier.fillMaxSize(),
                )
            PrimaryRouteId.SETTINGS ->
                SettingsRoute(
                    state = state.settings,
                    onIntent = { onIntent(ComposeHostIntent.Settings(it)) },
                    modifier = Modifier.fillMaxSize(),
                )
            PrimaryRouteId.STYLES ->
                StyleRoute(
                    state = state.style,
                    onIntent = { onIntent(ComposeHostIntent.Style(it)) },
                    modifier = Modifier.fillMaxSize(),
                )
            else -> Column(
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
                    text = state.hostError ?: connectionCopy,
                    style = tokens.typography.body,
                )
                BasicText(
                    text = state.nativeControlsUnavailableNotice,
                    style = tokens.typography.footnote,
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

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            OpenLessSemanticButton(
                label = "Return to Views",
                state = OpenLessComponentState(),
                modifier = Modifier.weight(1f),
                onClick = { onIntent(ComposeHostIntent.ReturnToViews) },
            )
            if (state.hostError != null || state.bridge.error != null) {
                OpenLessSemanticButton(
                    label = "Retry",
                    state = OpenLessComponentState(),
                    modifier = Modifier.weight(1f),
                    onClick = { onIntent(ComposeHostIntent.Retry) },
                )
            }
        }

            Spacer(modifier = Modifier.weight(1f))
            }
        }

        ComposeHostFallbackNotice(state, onIntent)
        GlobalDockAndFab(
            state = state.primaryNavigation,
            labels = ComposeHostGlobalNavigationContract.labels,
            accessibilityLabels = ComposeHostGlobalNavigationContract.accessibilityLabels,
            onIntent = { onIntent(ComposeHostIntent.PrimaryNavigation(it)) },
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
