package com.openless.app.mainui.compose.host

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.SaveableStateHolder
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.semantics
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.compose.assembly.*
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.components.dock.DockRootPage
import com.openless.app.mainui.compose.components.dock.GlobalDockAndFab
import com.openless.app.mainui.compose.designsystem.PrimaryDockLayout
import com.openless.app.mainui.compose.designsystem.OpenLessCanvas
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessLightCanvas
import com.openless.app.mainui.compose.designsystem.OpenLessPageLayer
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.history.HistoryDetailPhase
import com.openless.app.mainui.compose.history.HistoryIntent
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryScreen
import com.openless.app.mainui.compose.navigation.FabRoute
import com.openless.app.mainui.compose.navigation.GlobalNavigationAccessibilityLabels
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.navigation.toFabRouteOrNull
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.routes.home.HomeRoute
import com.openless.app.mainui.compose.routes.settings.SettingsRoute
import com.openless.app.mainui.compose.routes.styles.StyleRoute
import com.openless.app.mainui.compose.routes.vocab.VocabularyRoute
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryEntry
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryScreen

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
 * The explicit Compose candidate shell owns presentation only. Android
 * capabilities stay with native owners and Views remains selectable.
 *
 * The shared canvas and atmosphere are siblings of the safe-area content. They
 * therefore remain fixed when a future shell surface applies a transition.
 */
@Composable
fun ComposeMochiShell(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    modifier: Modifier = Modifier,
    lightCanvas: OpenLessLightCanvas = OpenLessTheme.tokens.appearance.lightCanvas,
) {
    // Share the page's visibility decision with the sibling chrome, not its transform.
    val words = rememberPageEntry(state, WordEntry.entries)
    val preferences = rememberPageEntry(state, SettingsEntry.entries)
    val route = state.primaryNavigation.route
    val wordPage = route.id == PrimaryRouteId.VOCABULARY && words.value != null
    val settingsPage = preferences.value != null && (route.id == PrimaryRouteId.SETTINGS || route.id == PrimaryRouteId.HOME)
    val primary = !state.recoveryClosed && state.historySecondary == null && !wordPage && !settingsPage &&
        route.toFabRouteOrNull() != FabRoute.MARKET && route.toFabRouteOrNull() != FabRoute.TRANSLATION
    // HistoryDetailSheet is a real 82%-height sheet. The FAB flyout is not.
    val detail = !state.recoveryClosed && state.history.detail != HistoryDetailPhase.Closed && (state.historySecondary != null ||
        (primary && ComposeHostRouteRegistry.registrationFor(state.bridge.route)?.id == PrimaryRouteId.HISTORY))
    OpenLessCanvas(
        appearance = shellAppearance(state.settings, lightCanvas),
        hardwareAccelerated = LocalView.current.isHardwareAccelerated,
        modifier = modifier,
        receded = detail,
        floating = { if (primary) FloatingChrome(state, onIntent) },
    ) {
        OpenLessPageLayer(transparent = !wordPage) {
            DockRootPage(state.primaryNavigation.selectedDockItem.takeIf { primary }) {
                ShellStage {
                    key(state.bridge.route, state.bridge.section, state.historySecondary != null) {
                        val safe = Modifier.fillMaxSize().safeDrawingPadding()
                        val source = if (route.id == PrimaryRouteId.SETTINGS) {
                            Modifier.fillMaxSize().windowInsetsPadding(
                                WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom),
                            )
                        } else safe
                        ComposeMochiShellContent(state, onIntent, safe, source, words, preferences, primary, detail)
                    }
                }
            }
        }
    }
}

// rememberSaveable inputs invalidate live state, but do not validate a restored
// value. Save the owning route alongside the enum, never an editor draft.
@Composable
private fun <T : Enum<T>> rememberPageEntry(state: ComposeHostState, entries: List<T>): MutableState<T?> {
    val owner = listOf(state.bridge.route, state.bridge.section, (state.historySecondary != null).toString())
    val saver = Saver<MutableState<T?>, Any>(
        save = { page -> page.value?.let { ArrayList(owner + it.name) } },
        restore = { saved ->
            val fields = saved as? List<*>
            if (fields == null || fields.size != owner.size + 1 || fields.dropLast(1) != owner) null
            else mutableStateOf<T?>(entries.firstOrNull { it.name == fields.last() })
        },
    )
    return rememberSaveable(owner, saver = saver) { mutableStateOf<T?>(null) }
}

@Composable
private fun ComposeHostFallbackNotice(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    modifier: Modifier,
    content: @Composable BoxScope.() -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val history = state.historySecondary
    val covered = state.history.detail != HistoryDetailPhase.Closed ||
        history?.detailOpen == true || history?.menuOpen == true ||
        history?.liftedRecordId != null || history?.selection?.isSelecting == true
    Column(modifier) {
        Box(Modifier.weight(1f).fillMaxWidth(), content = content)
        if (!covered && (state.migrationNotice != null || state.connectionNotice != null)) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(tokens.spacing.page),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            ) {
                HostRecovery(state, onIntent)
                OpenLessSemanticButton(
                    label = "Return to Views",
                    onClick = { onIntent(ComposeHostIntent.ReturnToViews) },
                )
            }
        }
    }
}

@Composable
private fun ComposeMochiShellContent(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    modifier: Modifier,
    sourceModifier: Modifier,
    wordState: MutableState<WordEntry?>,
    preferencesState: MutableState<SettingsEntry?>,
    primary: Boolean,
    detail: Boolean,
) {
    // A terminal host only accepts ReturnToViews. A restored sheet or FAB must not trap focus.
    if (state.recoveryClosed) {
        Box(modifier.padding(vertical = OpenLessTheme.tokens.spacing.section)) {
            ComposeHostChrome(state = state, onIntent = onIntent)
        }
        return
    }
    var words by wordState
    var preferences by preferencesState
    val section = preferences
    val entry = words
    val route = state.primaryNavigation.route
    val wordList = rememberSaveableStateHolder()
    val history = state.historySecondary != null
    val settings = route.id == PrimaryRouteId.SETTINGS
    // A statistic card, dictionary overlay or detail sheet owns its own transform.
    // Only an actual hierarchy is allowed to translate both layers.
    val fromFab = state.historySecondary?.route?.entry == HistorySecondaryEntry.GLOBAL_FAB
    val stylePage = route.toFabRouteOrNull() == FabRoute.MARKET || route.toFabRouteOrNull() == FabRoute.TRANSLATION
    val hierarchy = !detail && (settings || fromFab || stylePage || (route.id == PrimaryRouteId.HOME && section != null))
    ShellLevel(open = !primary, push = hierarchy, source = {
        // Keep the exact settings scroll/focus subtree, not a second copy of its business state.
        // Other host destinations own their own saveable list/route restoration.
        if (primary || settings || (route.id == PrimaryRouteId.HOME && (section != null || fromFab))) {
            Box(sourceModifier) {
                if (primary) PrimaryBack(state, onIntent)
                PrimaryContent(state, onIntent, { words = it }, { preferences = it }, wordList)
            }
        }
    }) {
        key(state.bridge.route, state.bridge.section, history, section, entry) {
            Box(modifier = modifier) {
                if (state.historySecondary != null) {
                    ComposeHostFallbackNotice(state, onIntent, Modifier.fillMaxSize()) {
                        val tokens = OpenLessTheme.tokens
                        HistoryFrame(
                        state = state.historySecondary,
                        items = state.history.items,
                        detailMounted = detail,
                        clearQuery = { onIntent(ComposeHostIntent.HistoryQueryChanged("")) },
                        dispatch = { onIntent(ComposeHostIntent.HistorySecondary(it)) },
                    ) { records, dispatch ->
                        val secondaryDetailOpen = state.historySecondary.detailOpen
                        val detailMounted = state.history.detail != HistoryDetailPhase.Closed
                        HistorySecondaryScreen(
                            state = state.historySecondary,
                            history = state.history,
                            records = records,
                            onQueryChange = { value -> onIntent(ComposeHostIntent.HistoryQueryChanged(value)) },
                            onRetry = { onIntent(ComposeHostIntent.History(HistoryIntent.Retry)) },
                            onIntent = dispatch,
                            onOpenRecord = { value -> onIntent(ComposeHostIntent.HistoryRecordOpened(value)) },
                            modifier = when {
                                // Keep the filtered list and scroll position mounted. Only the later
                                // HistoryScreen draws a list; its full-size scrim owns dismissal.
                                detailMounted -> primaryLayer(masked = true).alpha(0f)
                                secondaryDetailOpen -> Modifier.fillMaxSize()
                                    .semantics(mergeDescendants = true) { invisibleToUser() }
                                else -> Modifier.fillMaxSize()
                            },
                        )
                        if (state.history.listPhase == HistoryListPhase.Ready && state.history.hasMore &&
                            !detailMounted && !secondaryDetailOpen && !state.historySecondary.menuOpen &&
                            state.historySecondary.liftedRecordId == null && !state.historySecondary.selection.isSelecting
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
                        if (detailMounted) {
                            HistoryScreen(
                                state = state.history,
                                onIntent = { onIntent(ComposeHostIntent.History(it)) },
                                modifier = Modifier.fillMaxSize(),
                            )
                        }
                    }
                    }
                    return@Box
                }
                when {
                    route.id == PrimaryRouteId.VOCABULARY && entry != null -> {
                        val refresh = { onIntent(ComposeHostIntent.Vocabulary(VocabularyRouteIntent.Refresh)) }
                        VocabularyPage(state, entry, refresh) { words = null; refresh() }
                    }
                    section != null && (route.id == PrimaryRouteId.SETTINGS || route.id == PrimaryRouteId.HOME) ->
                        SecondarySettings(section, { onIntent(ComposeHostIntent.ReturnToViews) }) { preferences = null }
                    route.toFabRouteOrNull() == FabRoute.MARKET -> MarketPage()
                    route.toFabRouteOrNull() == FabRoute.TRANSLATION -> TranslationPage()
                    else -> Unit
                }
            }
        }
    }
}

@Composable
private fun PrimaryContent(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    openWords: (WordEntry) -> Unit,
    openSettings: (SettingsEntry) -> Unit,
    wordList: SaveableStateHolder,
) {
    val tokens = OpenLessTheme.tokens
    val connectionCopy = when (state.bridge.connection) {
        ConnectionState.IDLE -> "Compose host is idle."
        ConnectionState.CONNECTING -> "Connecting native presentation bridge…"
        ConnectionState.READY -> "Typed native bridge is ready. Views remains available."
        ConnectionState.FAILED -> "Native presentation bridge failed; no silent fallback was performed."
    }
    Box(primaryLayer(state.primaryNavigation.fabMenuOpen)) {
        val registeredRoute = state.primaryNavigation.route.id
        if (registeredRoute == com.openless.app.mainui.compose.navigation.PrimaryRouteId.STYLES) {
            Column(
                modifier = Modifier.fillMaxSize(),
            ) {
                StyleRoute(
                    reserveDockClearance = false,
                    state = state.style,
                    onIntent = { value -> onIntent(ComposeHostIntent.Style(value)) },
                    modifier = Modifier.weight(1f),
                )
                ComposeHostChrome(state = state, onIntent = onIntent)
            }
        } else if (registeredRoute == com.openless.app.mainui.compose.navigation.PrimaryRouteId.SETTINGS) {
            Column(
                modifier = Modifier.fillMaxSize(),
            ) {
                SettingsRoute(
                    reserveDockClearance = false,
                    state = state.settings,
                    onIntent = { value -> onIntent(ComposeHostIntent.Settings(value)) },
                    modifier = Modifier.weight(1f),
                )
                SettingsLinks(openSettings) { onIntent(ComposeHostIntent.Overview(OverviewIntent.OpenHistory)) }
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
                        bottom = if (registeredRoute == PrimaryRouteId.HISTORY) tokens.spacing.dockClearance else 0.dp,
                    ),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            ) {
                when (ComposeHostRouteRegistry.registrationFor(state.bridge.route)?.id) {
                    PrimaryRouteId.HOME -> key(state.bridge.route, state.bridge.section) {
                        HomeRoute(
                            reserveDockClearance = false,
                            state = overviewUiStateForHost(state.bridge, state.history),
                            onIntent = { value -> onIntent(ComposeHostIntent.Overview(value)) },
                            onShortcut = { destination -> openSettings(settingsEntryForShortcut(destination)) },
                            initialScrollPosition = scrollPositionForRoute(state.bridge),
                            onScrollPositionChanged = { position ->
                                onIntent(ComposeHostIntent.Bridge(scrollPositionRestoreIntent(state.bridge, position)))
                            },
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    PrimaryRouteId.HISTORY -> key(state.bridge.route, state.bridge.section) {
                        HistoryScreen(
                            state = state.history,
                            onIntent = { value -> onIntent(ComposeHostIntent.History(value)) },
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    PrimaryRouteId.VOCABULARY -> key(state.bridge.route, state.bridge.section) {
                        // Close refreshes the dictionary. Never let the short loading layout
                        // consume and clamp the saved LazyColumn index and row offset.
                        val placeholder = state.bridge.vocabularyLoading ||
                            state.bridge.connection == ConnectionState.CONNECTING || state.bridge.vocabulary.isEmpty()
                        val render: @Composable (ScrollPositionPx) -> Unit = { initial ->
                            VocabularyRoute(
                                reserveDockClearance = false,
                                state = state.bridge,
                                filter = state.vocabularyFilter,
                                onIntent = { value ->
                                    when (value) {
                                        VocabularyRouteIntent.Add -> openWords(WordEntry.Add)
                                        VocabularyRouteIntent.Menu -> openWords(WordEntry.Menu)
                                        else -> {
                                            if (placeholder && value is VocabularyRouteIntent.SetFilter &&
                                                value.filter != state.vocabularyFilter
                                            ) wordList.removeState("words")
                                            onIntent(ComposeHostIntent.Vocabulary(value))
                                        }
                                    }
                                },
                                onBridgeIntent = { value -> onIntent(ComposeHostIntent.Bridge(value)) },
                                initialScrollPosition = initial,
                                onScrollPositionChanged = { position ->
                                    onIntent(ComposeHostIntent.Bridge(scrollPositionRestoreIntent(state.bridge, position)))
                                },
                                modifier = Modifier.weight(1f).fillMaxWidth(),
                            )
                        }
                        if (placeholder) {
                            render(ScrollPositionPx(0))
                        } else wordList.SaveableStateProvider("words") {
                            val initial = rememberSaveable(saver = InitialWordScroll) {
                                scrollPositionForRoute(state.bridge)
                            }
                            render(initial)
                        }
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
    }
}

@Composable
private fun FloatingChrome(state: ComposeHostState, onIntent: (ComposeHostIntent) -> Unit) {
    val chinese = LocalConfiguration.current.locales[0]?.language == "zh"
    val labels = ComposeHostGlobalNavigationContract.labels
    val descriptions = ComposeHostGlobalNavigationContract.accessibilityLabels
    val fabFocusRequester = androidx.compose.runtime.remember { androidx.compose.ui.focus.FocusRequester() }
    androidx.compose.runtime.LaunchedEffect(state.primaryNavigation.fabMenuOpen) {
        if (!state.primaryNavigation.fabMenuOpen) fabFocusRequester.requestFocus()
    }
    Box(Modifier.fillMaxSize().safeDrawingPadding()) {
        Box(primaryLayer(state.primaryNavigation.fabMenuOpen)) {
            GlobalDockAndFab(
                state = state.primaryNavigation.copy(
                    fabMenuOpen = false,
                    enabled = state.primaryNavigation.enabled && !state.primaryNavigation.fabMenuOpen,
                ),
                labels = if (chinese) labels.copy(
                    overview = "概览", vocabulary = "词典", style = "风格", settings = "设置",
                    currentPage = "当前页面",
                ) else labels,
                accessibilityLabels = if (chinese) descriptions.copy(
                    dock = "主导航", openFab = "打开更多菜单", closeFab = "关闭更多菜单",
                ) else descriptions,
                onIntent = { onIntent(ComposeHostIntent.PrimaryNavigation(it)) },
                fabFocusRequester = fabFocusRequester,
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(
                        start = PrimaryDockLayout.side,
                        end = PrimaryDockLayout.side,
                        bottom = PrimaryDockLayout.bottom,
                    ),
            )
        }
        if (state.primaryNavigation.fabMenuOpen) {
            FabPortal(
                labels = if (chinese) labels.copy(
                    overview = "概览", vocabulary = "词典", style = "风格", settings = "设置",
                    currentPage = "当前页面",
                ) else labels,
                accessibilityLabels = if (chinese) descriptions.copy(
                    dock = "主导航", openFab = "打开更多菜单", closeFab = "关闭更多菜单",
                    fabMenu = "更多导航操作",
                ) else descriptions,
                enabled = state.primaryNavigation.enabled,
            ) { value ->
                onIntent(ComposeHostIntent.PrimaryNavigation(value))
            }
        }
    }
}

// A restored LazyListState already owns the position. Never scrollBy bridge pixels again.
private val InitialWordScroll = Saver<ScrollPositionPx, Int>(save = { 0 }, restore = { ScrollPositionPx(it) })

@Composable
private fun ComposeHostChrome(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = tokens.spacing.page),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        if (state.hostError != null || state.migrationNotice != null || state.bridge.error != null) {
            HostRecovery(state, onIntent)
        } else if (state.connectionNotice != null || state.recoveryClosed) {
            HostRecovery(state, onIntent)
        } else return@Column
        OpenLessSemanticButton(
            label = "Return to Views",
            state = OpenLessComponentState(),
            modifier = Modifier.fillMaxWidth(),
            onClick = { onIntent(ComposeHostIntent.ReturnToViews) },
        )
    }
}