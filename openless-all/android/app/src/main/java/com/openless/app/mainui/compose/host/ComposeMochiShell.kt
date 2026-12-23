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
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.SaveableStateHolder
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalConfiguration
import com.openless.app.NativeKeyboardSettingsActivity.Destination
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.compose.assembly.*
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.components.dock.DockRootPage
import com.openless.app.mainui.compose.components.dock.GlobalDockAndFab
import com.openless.app.mainui.compose.designsystem.HomeShortcutOwner
import com.openless.app.mainui.compose.designsystem.PrimaryDockLayout
import com.openless.app.mainui.compose.designsystem.OpenLessCanvas
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessEmptyState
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
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.navigation.reducePrimaryNavigation
import com.openless.app.mainui.compose.navigation.toFabRouteOrNull
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewShortcutDestination
import com.openless.app.mainui.compose.routes.home.HomeRoute
import com.openless.app.mainui.compose.routes.settings.SettingsRoute
import com.openless.app.mainui.compose.routes.settings.SettingsRouteLoad
import com.openless.app.mainui.compose.routes.settings.SettingsRowDestination
import com.openless.app.mainui.compose.routes.settings.settingsRouteSearchSections
import com.openless.app.mainui.compose.routes.styles.StyleRoute
import com.openless.app.mainui.compose.routes.vocab.VocabularyRoute
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryEntry
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryScreen
import com.openless.app.mainui.screens.MainUiCopy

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
internal fun ComposeMochiShell(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    modifier: Modifier = Modifier,
    lightCanvas: OpenLessLightCanvas = OpenLessTheme.tokens.appearance.lightCanvas,
    openKeyboardSettings: ((Destination) -> Unit)? = null,
    enableKeyboard: (() -> Unit)? = null,
) {
    // Share the page's visibility decision with the sibling chrome, not its transform.
    val words = rememberPageEntry(state, WordEntry.entries)
    val preferences = rememberPageEntry(state, SettingsEntry.entries)
    val about = rememberPageEntry(state, aboutDestinations)
    val route = state.primaryNavigation.route
    val wordPage = route.id == PrimaryRouteId.VOCABULARY && words.value != null
    val settingsPage = preferences.value != null && (route.id == PrimaryRouteId.SETTINGS || route.id == PrimaryRouteId.HOME)
    val aboutPage = route.id == PrimaryRouteId.SETTINGS && about.value != null
    val primary = !state.recoveryClosed && state.historySecondary == null && !wordPage && !settingsPage && !aboutPage &&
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
            ShellStage {
                ComposeMochiShellContent(state, onIntent, words, preferences, about, primary, detail,
                    openKeyboardSettings, enableKeyboard)
            }
        }
    }
}

// The root's saveable slot and bottom clearance belong to the source, never to
// the full-screen destination. Covering a root does not change its identity.
@Composable
private fun DockSource(state: ComposeHostState, primary: Boolean, content: @Composable (Modifier) -> Unit) {
    DockRootPage(state.primaryNavigation.selectedDockItem.takeIf { primary }) {
        key(state.bridge.route, state.primaryNavigation.route) {
            val source = if (state.primaryNavigation.route.id == PrimaryRouteId.SETTINGS) {
                Modifier.fillMaxSize().windowInsetsPadding(
                    WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom),
                )
            } else Modifier.fillMaxSize().safeDrawingPadding()
            content(source)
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
    val history = state.historySecondary
    val covered = state.history.detail != HistoryDetailPhase.Closed ||
        history?.detailOpen == true || history?.menuOpen == true ||
        history?.liftedRecordId != null || history?.selection?.isSelecting == true
    Column(modifier) {
        Box(Modifier.weight(1f).fillMaxWidth(), content = content)
        if (!covered) ComposeHostChrome(state, onIntent, secondary = true)
    }
}

private val aboutDestinations = listOf(
    SettingsRowDestination.Help, SettingsRowDestination.ReleaseNotes,
    SettingsRowDestination.Privacy, SettingsRowDestination.Licenses,
)

// Market and Translation change the bridge route. Project the same predecessor
// as host Back without dispatching it or retaining a second business snapshot.
private fun ComposeHostState.stylePageSource(): ComposeHostState {
    val previous = reducePrimaryNavigation(primaryNavigation.copy(fabMenuOpen = false), PrimaryNavigationIntent.Back).state
    val navigate = bridgeIntentForPrimaryRoute(previous.route) as Issue14UiIntent.Navigate
    return copy(
        primaryNavigation = previous,
        bridge = bridge.copy(route = navigate.route, section = primaryRouteBackSection(previous.route, bridge.section)),
    )
}

@Composable
private fun ComposeMochiShellContent(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    wordState: MutableState<WordEntry?>,
    preferencesState: MutableState<SettingsEntry?>,
    aboutState: MutableState<SettingsRowDestination?>,
    primary: Boolean,
    detail: Boolean,
    openKeyboardSettings: ((Destination) -> Unit)?,
    enableKeyboard: (() -> Unit)?,
) {
    val modifier = Modifier.fillMaxSize().safeDrawingPadding()
    // A terminal host only accepts ReturnToViews. A restored sheet or FAB must not trap focus.
    if (state.recoveryClosed) {
        Box(modifier.padding(vertical = OpenLessTheme.tokens.spacing.section)) {
            ComposeHostChrome(state = state, onIntent = onIntent)
        }
        return
    }
    var words by wordState
    var preferences by preferencesState
    val latestPreferences by rememberUpdatedState(preferencesState)
    val section = preferences
    val info = aboutState.value
    val entry = words
    val route = state.primaryNavigation.route
    val history = state.historySecondary != null
    val settings = route.id == PrimaryRouteId.SETTINGS
    val fromFab = state.historySecondary?.route?.entry == HistorySecondaryEntry.GLOBAL_FAB
    val stylePage = route.toFabRouteOrNull() == FabRoute.MARKET || route.toFabRouteOrNull() == FabRoute.TRANSLATION
    val source = if (stylePage) state.stylePageSource() else state
    val statisticHistory = route.id == PrimaryRouteId.HOME &&
        state.historySecondary?.route?.entry == HistorySecondaryEntry.STATISTIC_CARD
    val hierarchy = !detail && (settings || fromFab || stylePage || statisticHistory ||
        (route.id == PrimaryRouteId.HOME && section != null))
    // VocabularyPage advertises the exact LocalPageExit only for its unavailable page, never its portal.
    val returnOnly = !detail && route.id == PrimaryRouteId.VOCABULARY && entry != null
    ShellLevel(
        open = !primary, push = hierarchy, returnOnly = returnOnly,
        sourceKey = source.primaryNavigation.route,
        sourceMenuOpen = state.primaryNavigation.fabMenuOpen, fromFab = fromFab || stylePage,
        source = {
            DockSource(source, primary = source.primaryNavigation.selectedDockItem != null) { sourceModifier ->
                val wordList = rememberSaveableStateHolder()
                Box(sourceModifier) {
                    if (primary) PrimaryBack(state, onIntent)
                    val interactive = primary && !state.primaryNavigation.fabMenuOpen
                    PrimaryContent(source, { if (interactive) forwardPrimaryIntent(it, latestPreferences, onIntent) }, primary, detail,
                        preferencesState, { if (interactive) aboutState.value = it },
                        { if (interactive) words = it }, { entry ->
                            if (interactive) {
                                val destination = entry.keyboardDestination
                                when {
                                    destination != null && openKeyboardSettings != null -> openKeyboardSettings(destination)
                                    entry == SettingsEntry.Installation && enableKeyboard != null -> enableKeyboard()
                                    else -> preferences = entry
                                }
                            }
                        }, wordList)
                }
            }
        },
    ) {
        key(state.bridge.route, state.bridge.section, history, section, entry, info) {
            Box(modifier = modifier) {
                if (state.historySecondary != null) {
                    ComposeHostFallbackNotice(state, onIntent, Modifier.fillMaxSize()) {
                        val tokens = OpenLessTheme.tokens
                        HistoryFrame(
                            allowPageDrag = hierarchy || returnOnly,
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
                        val close = { words = null; refresh() }
                        CompositionLocalProvider(LocalPageExit provides close) {
                            VocabularyPage(state, entry, refresh, close)
                        }
                    }
                    settings && info != null -> ChildPage(onBack = { aboutState.value = null }, popsPage = true) {
                        val ready = state.settings.load as? SettingsRouteLoad.Ready
                        val row = ready?.let { settingsRouteSearchSections(it.snapshot, "").about }
                            ?.firstOrNull { it.destination == info }
                        OpenLessEmptyState(title = row?.title ?: info.name, message = "Not available in this version.")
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

// A Home shortcut covers the source without changing the host route. Read its live slot
// at release, even if the shortcut opened before the shell could recompose.
internal fun forwardPrimaryIntent(
    intent: ComposeHostIntent,
    preferences: State<SettingsEntry?>,
    onIntent: (ComposeHostIntent) -> Unit,
) {
    if (intent is ComposeHostIntent.Overview && intent.value == OverviewIntent.RetryStartup &&
        preferences.value != null
    ) return
    onIntent(intent)
}

private fun interactiveHome(state: ComposeHostState, primary: Boolean) =
    primary && state.primaryNavigation.route.id == PrimaryRouteId.HOME &&
        !state.primaryNavigation.fabMenuOpen && state.bridge.lifecycle != LifecycleState.DISPOSED

// Bind only while this HOME is in front. A retained source can outlive a push,
// and the same saveable slot can be empty again after Back.
@Composable
internal fun rememberHomeShortcut(
    state: ComposeHostState,
    primary: Boolean,
    slot: MutableState<SettingsEntry?>,
    openSettings: ((SettingsEntry) -> Unit)? = null,
): (OverviewShortcutDestination) -> Unit {
    if (!interactiveHome(state, primary)) return {}

    // A stopped adapter can coexist with a visible recovery UI. Invalidate its
    // previous callbacks without requiring backend readiness for local navigation.
    val current = remember(slot, state.bridge.lifecycle) { mutableStateOf(true) }
    DisposableEffect(current) { onDispose { current.value = false } }
    val latestOpen by rememberUpdatedState(openSettings)
    return { destination ->
        // UI callbacks can arrive in one turn, before primary is recomputed.
        if (current.value && slot.value == null) {
            val open = latestOpen
            if (open == null) slot.value = settingsEntryForShortcut(destination)
            else open(settingsEntryForShortcut(destination))
        }
    }
}

@Composable
private fun PrimaryContent(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    primary: Boolean,
    detail: Boolean,
    preferencesState: MutableState<SettingsEntry?>,
    openAbout: (SettingsRowDestination) -> Unit,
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
        // A retained source is not the foreground, even if its notice is still current.
        val showRecovery = primary && !state.primaryNavigation.fabMenuOpen
        if (registeredRoute == com.openless.app.mainui.compose.navigation.PrimaryRouteId.STYLES) {
            Column(modifier = Modifier.fillMaxSize()) {
                StyleRoute(
                    reserveDockClearance = false,
                    state = state.style,
                    onIntent = { value -> onIntent(ComposeHostIntent.Style(value)) },
                    modifier = Modifier.weight(1f),
                )
                if (showRecovery) ComposeHostChrome(state = state, onIntent = onIntent)
            }
        } else if (registeredRoute == com.openless.app.mainui.compose.navigation.PrimaryRouteId.SETTINGS) {
            Column(modifier = Modifier.fillMaxSize()) {
                SettingsRoute(
                    reserveDockClearance = false,
                    state = state.settings,
                    onIntent = { value -> onIntent(ComposeHostIntent.Settings(value)) },
                    onDestination = { destination ->
                        when (destination) {
                            // "Add OpenLess Keyboard" is installation, not the preferences link.
                            SettingsRowDestination.Keyboard -> openSettings(SettingsEntry.Installation)
                            SettingsRowDestination.Voice -> openSettings(SettingsEntry.Voice)
                            SettingsRowDestination.Schemes -> openSettings(SettingsEntry.Schemes)
                            SettingsRowDestination.Layout -> openSettings(SettingsEntry.Layout)
                            SettingsRowDestination.Feedback -> openSettings(SettingsEntry.Feedback)
                            SettingsRowDestination.Typing -> openSettings(SettingsEntry.Typing)
                            SettingsRowDestination.Hardware -> openSettings(SettingsEntry.Hardware)
                            SettingsRowDestination.Computer -> openSettings(SettingsEntry.Computer)
                            in aboutDestinations -> openAbout(destination)
                            else -> Unit // Appearance and retention controls edit in place.
                        }
                    },
                    modifier = Modifier.weight(1f),
                )
                SettingsLinks(openSettings) { onIntent(ComposeHostIntent.Overview(OverviewIntent.OpenHistory)) }
                if (showRecovery) ComposeHostChrome(state = state, onIntent = onIntent)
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
                    // Back to Home carries the last style section, not a new Home page.
                    PrimaryRouteId.HOME -> key(state.bridge.route) {
                        // Keep the mutable slot in the shell. The same foreground key after
                        // Back preserves focus paths, with a distinct (null) key while covered.
                        val owner = remember(preferencesState, state.bridge.lifecycle) {
                            HomeShortcutOwner(allowFocusHandoff = state.bridge.lifecycle == LifecycleState.STARTED)
                        }
                        HomeRoute(
                            reserveDockClearance = false,
                            state = overviewUiStateForHost(state, primary),
                            onIntent = { value -> onIntent(ComposeHostIntent.Overview(value)) },
                            onShortcut = rememberHomeShortcut(state, primary, preferencesState, openSettings),
                            shortcutOwner = owner.takeIf { interactiveHome(state, primary) },
                            initialScrollPosition = scrollPositionForRoute(state.bridge),
                            onScrollPositionChanged = { position ->
                                onIntent(ComposeHostIntent.Bridge(scrollPositionRestoreIntent(state.bridge, position)))
                            },
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    PrimaryRouteId.HISTORY -> key(state.bridge.route, state.bridge.section) {
                        HistoryScreen(
                            // Only the foreground history owns the detail sheet.
                            state = if (primary || !detail) state.history else state.history.copy(detail = HistoryDetailPhase.Closed),
                            onIntent = { value -> onIntent(ComposeHostIntent.History(value)) },
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    PrimaryRouteId.VOCABULARY -> key(state.bridge.route) {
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
                // Only this branch mounts the primary HistoryScreen and its scrim.
                if (showRecovery && !detail) ComposeHostChrome(state = state, onIntent = onIntent)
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
                onIntent = { value -> onIntent(ComposeHostIntent.PrimaryNavigation(value)) },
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
    secondary: Boolean = false,
) {
    // CLOSED is itself a notice, even when a restored sheet or FAB is still in state.
    if (state.connectionNotice == null && state.migrationNotice == null) return
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .testTag("host.recovery")
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = tokens.spacing.page, vertical = if (secondary) tokens.spacing.page else 0.dp),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        HostRecovery(state, onIntent)
        OpenLessSemanticButton(
            label = MainUiCopy().text("返回原界面", "Return to original interface"),
            state = OpenLessComponentState(),
            modifier = if (secondary) Modifier else Modifier.fillMaxWidth(),
            onClick = { onIntent(ComposeHostIntent.ReturnToViews) },
        )
    }
}
