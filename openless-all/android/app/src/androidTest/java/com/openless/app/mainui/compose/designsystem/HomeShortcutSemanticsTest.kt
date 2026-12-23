package com.openless.app.mainui.compose.designsystem

import android.view.KeyEvent
import android.view.View
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.assembly.SettingsEntry
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.components.fab.GlobalFabSemantics
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.host.ComposeHostState
import com.openless.app.mainui.compose.host.ComposeMochiShell
import com.openless.app.mainui.compose.host.rememberHomeShortcut
import com.openless.app.mainui.compose.navigation.FabRoute
import com.openless.app.mainui.compose.overview.OverviewShortcutDestination
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.routes.home.HomeRoute
import com.openless.app.mainui.compose.routes.home.HomeRouteSemantics
import com.openless.app.mainui.compose.routes.home.rememberFirstUseAction
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeFalse
import org.junit.Rule
import org.junit.Test

class HomeShortcutSemanticsTest {
    @get:Rule
    val rule = createComposeRule()

    // The unmerged label moves with the card; the merged button remains a stable hit target.
    private fun labelBounds(label: String) =
        rule.onNodeWithText(label, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot

    @Test
    fun heldCardAloneCompressesAndBouncesBackOnCancelThenAcceptsOneTap() {
        val clicks = mutableListOf<String>()
        rule.setContent {
            OpenLessTheme {
                Column {
                    OpenLessHomeShortcutCard("语音设置", { clicks.add("voice") })
                    OpenLessHomeShortcutCard("键盘设置", { clicks.add("keyboard") })
                }
            }
        }
        val button = rule.onNodeWithText("语音设置").assertHasClickAction()
        val hit = button.fetchSemanticsNode().boundsInRoot
        val rest = labelBounds("语音设置")
        val neighbor = labelBounds("键盘设置")
        rule.mainClock.autoAdvance = false
        button.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(288L)
        val held = labelBounds("语音设置")
        assertEquals(rest.width * .96f, held.width, .1f)
        assertEquals(rest.height * .945f, held.height, .1f)
        val scaledY = hit.center.y + (rest.center.y - hit.center.y) * .945f
        assertEquals(scaledY + with(rule.density) { 1.dp.toPx() }, held.center.y, .1f)
        assertEquals(hit, button.fetchSemanticsNode().boundsInRoot)
        assertEquals(neighbor, labelBounds("键盘设置"))
        button.performTouchInput { cancel() }
        rule.mainClock.advanceTimeBy(192L)
        assertTrue(labelBounds("语音设置").width > rest.width)
        rule.mainClock.advanceTimeBy(256L)
        assertEquals(rest, labelBounds("语音设置"))
        rule.runOnIdle { assertTrue(clicks.isEmpty()) }
        button.performTouchInput { click() }
        rule.runOnIdle { assertEquals(listOf("voice"), clicks) }
    }

    @Test
    fun successfulTouchKeepsThePressedFaceReleasingUnderTheSettingsPush() {
        val host = ComposeHostState(bridge = Issue14UiState(lifecycle = LifecycleState.STARTED))
        var reduced = false
        rule.setContent {
            val systemReduced = currentReducedMotion()
            SideEffect { reduced = systemReduced }
            ComposeMochiShell(host, {})
        }
        assumeFalse(rule.runOnIdle { reduced })
        val tag = HomeRouteSemantics.shortcut(OverviewShortcutDestination.TypingPrefs)
        val card = rule.onNodeWithTag(tag).performScrollTo()
        val stale = requireNotNull(card.fetchSemanticsNode().config[SemanticsActions.OnClick].action)
        // The pushed page repeats the title. Measure only the transformed text under HOME's mask.
        val label = rule.onNode(hasAnyAncestor(hasTestTag(tag)) and hasText("打字设置"), useUnmergedTree = true)
        val id = label.fetchSemanticsNode().id
        fun width(): Float = label.fetchSemanticsNode().let {
            assertEquals(id, it.id)
            it.boundsInRoot.width
        }
        val rest = width()
        val neighbor = labelBounds("添加键盘").width
        val back = rule.onNodeWithTag(NAVIGATION_BACK)
        val clock = rule.mainClock
        clock.autoAdvance = false
        try {
            card.performTouchInput { down(center) }
            clock.advanceTimeBy(288L)
            val held = width()
            assertEquals(rest * .96f, held, .1f)
            card.performTouchInput { up() }
            clock.advanceTimeBy(64L)
            card.assertDoesNotExist() // masked from the merged tree, but still placed during push
            val entering = back.fetchSemanticsNode().positionInRoot.x
            val releasing = width()
            assertTrue(held < releasing && releasing < rest)
            clock.advanceTimeBy(128L)
            assertTrue(back.fetchSemanticsNode().positionInRoot.x < entering)
            assertTrue(width() > rest)
            assertEquals(neighbor, labelBounds("添加键盘").width, .1f)
        } finally {
            clock.autoAdvance = true
        }
        rule.onNodeWithText("当前版本尚未提供打字设置。", useUnmergedTree = true).assertExists()
        back.performClick()
        assertEquals(rest, width(), .1f)
        rule.runOnIdle { stale() }
        back.assertDoesNotExist()
        card.performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithText("当前版本尚未提供打字设置。", useUnmergedTree = true).assertExists()
    }

    @Test
    fun scrollTakesOverInsideTheCardWithoutOpeningIt() {
        val scroll = ScrollState(0)
        var clicks = 0
        rule.setContent {
            OpenLessTheme {
                Column(Modifier.height(180.dp).verticalScroll(scroll)) {
                    OpenLessHomeShortcutCard("键盘设置", { clicks++ })
                    // Limit travel so the label is still visible after a fling.
                    Spacer(Modifier.height(112.dp))
                }
            }
        }
        val button = rule.onNodeWithText("键盘设置")
        val rest = labelBounds("键盘设置")
        button.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(288L)
        assertTrue(labelBounds("键盘设置").width < rest.width)
        button.performTouchInput {
            moveTo(center - Offset(0f, height * .3f))
            moveTo(center - Offset(0f, height * .4f))
            advanceEventTime(200L)
            up()
        }
        rule.waitForIdle()
        rule.runOnIdle {
            assertTrue(scroll.value > 0)
            assertEquals(0, clicks)
        }
        assertEquals(rest.width, labelBounds("键盘设置").width, .1f)
    }

    @Test
    fun removalDropsPressAndReducedMotionKeepsTheCardStill() {
        val visible = mutableStateOf(true)
        val reduced = mutableStateOf(false)
        var clicks = 0
        rule.setContent {
            val prefs = OpenLessAccessibilityPreferences(reduceMotion = reduced.value)
            OpenLessTheme(OpenLessTokens.from(OpenLessAppearance(accessibility = prefs))) {
                Column(Modifier.fillMaxSize()) {
                    if (visible.value) OpenLessHomeShortcutCard("添加键盘", { clicks++ })
                }
            }
        }
        val button = rule.onNodeWithText("添加键盘")
        val rest = labelBounds("添加键盘")
        button.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(288L)
        assertTrue(labelBounds("添加键盘").width < rest.width)
        rule.runOnIdle { visible.value = false }
        button.assertDoesNotExist()
        rule.onRoot().performTouchInput { up() }
        rule.runOnIdle { visible.value = true }
        assertEquals(rest, labelBounds("添加键盘"))
        rule.runOnIdle { reduced.value = true }
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false
        button.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(288L)
        assertEquals(rest, labelBounds("添加键盘"))
        button.performTouchInput { up() }
        rule.mainClock.advanceTimeBy(192L)
        assertEquals(rest, labelBounds("添加键盘"))
        rule.runOnIdle { assertEquals(1, clicks) }
    }

    @Test
    fun shellKeepsTheFirstDestinationUntilBackAcrossCardAndFirstUseActions() {
        val host = ComposeHostState(
            bridge = Issue14UiState(lifecycle = LifecycleState.STARTED),
            history = HistoryUiState(listPhase = HistoryListPhase.Empty),
        )
        rule.setContent { ComposeMochiShell(host, {}) }
        val typing = rule.onNodeWithTag(HomeRouteSemantics.shortcut(OverviewShortcutDestination.TypingPrefs))
        val add = rule.onNodeWithTag(HomeRouteSemantics.shortcut(OverviewShortcutDestination.Installation))
        val start = rule.onNodeWithText("开始使用")
        fun action(node: SemanticsNodeInteraction) =
            requireNotNull(node.assertHasClickAction().fetchSemanticsNode().config[SemanticsActions.OnClick].action)

        fun submit(first: SemanticsNodeInteraction, second: SemanticsNodeInteraction, expected: String) {
            // Resolve the non-lazy nodes before the UI turn. No idle wait or frame between deliveries.
            val a = action(first)
            val b = action(second)
            rule.runOnIdle {
                assertTrue(a())
                assertTrue(b())
            }
            rule.onNodeWithText(expected, useUnmergedTree = true).assertExists()
            rule.onNodeWithTag(NAVIGATION_BACK).performClick()
            rule.onNodeWithTag(NAVIGATION_BACK).assertDoesNotExist()
            typing.assertHasClickAction()
        }

        submit(typing, add, "当前版本尚未提供打字设置。")
        submit(add, typing, "当前版本尚未提供添加键盘步骤。")
        submit(start, typing, "当前版本尚未提供添加键盘步骤。")
        submit(typing, start, "当前版本尚未提供打字设置。")
    }

    @Test
    fun firstUseReleasesUnderTheInstallationPushAndRebindsOnlyOnReturn() {
        val home = ComposeHostState(
            bridge = Issue14UiState(lifecycle = LifecycleState.STARTED),
            history = HistoryUiState(listPhase = HistoryListPhase.Empty),
        )
        var reduced = false
        rule.setContent {
            val systemReduced = currentReducedMotion()
            SideEffect { reduced = systemReduced }
            ComposeMochiShell(home, {})
        }
        assumeFalse(rule.runOnIdle { reduced })
        val start = rule.onNodeWithText("开始使用").performScrollTo()
        val original = start.fetchSemanticsNode()
        val stale = requireNotNull(original.config[SemanticsActions.OnClick].action)
        val back = rule.onNodeWithTag(NAVIGATION_BACK)
        // The fork scales the label inside its hit target, not the merged button bounds.
        fun width() = labelBounds("开始使用").width
        val rest = width()
        val clock = rule.mainClock
        clock.autoAdvance = false
        try {
            start.performTouchInput { down(center) }
            clock.advanceTimeBy(400L)
            val held = width()
            assertTrue(held > rest)
            start.performTouchInput { up() }
            clock.advanceTimeBy(32L)
            start.assertDoesNotExist() // HOME is masked but its outgoing content is still placed.
            val entering = back.fetchSemanticsNode().positionInRoot.x
            val releasing = width()
            assertTrue(rest < releasing && releasing < held)
            clock.advanceTimeBy(32L)
            assertTrue(back.fetchSemanticsNode().positionInRoot.x < entering)
            val later = width()
            assertTrue(rest < later && later < releasing)
        } finally {
            clock.autoAdvance = true
        }
        val installation = rule.onNodeWithText("当前版本尚未提供添加键盘步骤。", useUnmergedTree = true)
        installation.assertExists()
        back.performClick()
        assertTrue(original.id != start.assertHasClickAction().fetchSemanticsNode().id)
        assertEquals(rest, width(), .1f)
        rule.runOnIdle { stale() }
        back.assertDoesNotExist()
        start.performSemanticsAction(SemanticsActions.OnClick)
        installation.assertExists()
    }

    @Test
    fun retainedSemanticsCannotOpenSettingsAfterBackButFreshActionsCan() {
        val home = ComposeHostState(
            bridge = Issue14UiState(lifecycle = LifecycleState.STARTED),
            history = HistoryUiState(listPhase = HistoryListPhase.Empty),
        )
        val host = mutableStateOf(home)
        rule.setContent { ComposeMochiShell(host.value, {}) }
        val start = rule.onNodeWithText("开始使用")
        val typing = rule.onNodeWithTag(HomeRouteSemantics.shortcut(OverviewShortcutDestination.TypingPrefs))
        val back = rule.onNodeWithTag(NAVIGATION_BACK)
        val root = rule.onNodeWithTag(HomeRouteSemantics.ROOT).fetchSemanticsNode().id
        val emptyCard = rule.onNodeWithTag(HomeRouteSemantics.STATISTICS_EMPTY, useUnmergedTree = true)
        val title = rule.onNodeWithText("还没有输入数据", useUnmergedTree = true)
        val emptyId = emptyCard.fetchSemanticsNode().id
        val titleId = title.fetchSemanticsNode().id
        fun assertOnlyActionRebound(previousButton: Int) {
            // The title is inside the fork's entrance, not just the card's outer modifier.
            assertEquals(emptyId, emptyCard.fetchSemanticsNode().id)
            assertEquals(titleId, title.fetchSemanticsNode().id)
            assertTrue(previousButton != start.assertHasClickAction().fetchSemanticsNode().id)
        }
        fun capture(node: SemanticsNodeInteraction) =
            requireNotNull(node.fetchSemanticsNode().config[SemanticsActions.OnClick].action)
        val initialButton = start.fetchSemanticsNode().id
        val staleStart = capture(start)
        val staleCards = OverviewShortcutDestination.entries.map {
            capture(rule.onNodeWithTag(HomeRouteSemantics.shortcut(it)))
        }
        typing.performScrollTo()
        val y = typing.fetchSemanticsNode().positionInRoot.y
        typing.performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithText("当前版本尚未提供打字设置。", useUnmergedTree = true).assertExists()
        back.performClick()
        back.assertDoesNotExist()
        assertOnlyActionRebound(initialButton)
        assertEquals(y, typing.fetchSemanticsNode().positionInRoot.y, .5f)
        for (stale in listOf(staleStart) + staleCards) {
            rule.runOnIdle { stale() }
            back.assertDoesNotExist()
            assertEquals(root, rule.onNodeWithTag(HomeRouteSemantics.ROOT).fetchSemanticsNode().id)
            start.assertHasClickAction()
        }
        start.performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithText("当前版本尚未提供添加键盘步骤。", useUnmergedTree = true).assertExists()
        back.performClick()
        back.assertDoesNotExist()
        val beforeFabButton = start.fetchSemanticsNode().id
        val beforeFab = capture(start)
        val beforeFabCard = capture(typing)
        rule.runOnIdle { host.value = home.copy(primaryNavigation = home.primaryNavigation.copy(fabMenuOpen = true)) }
        start.assertDoesNotExist()
        assertEquals(titleId, title.fetchSemanticsNode().id)
        rule.runOnIdle { host.value = home }
        assertOnlyActionRebound(beforeFabButton)
        rule.runOnIdle { beforeFab(); beforeFabCard() }
        back.assertDoesNotExist()
        typing.performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithText("当前版本尚未提供打字设置。", useUnmergedTree = true).assertExists()
        back.performClick()
        back.assertDoesNotExist()
        start.performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithText("当前版本尚未提供添加键盘步骤。", useUnmergedTree = true).assertExists()
        back.performClick()
        back.assertDoesNotExist()
        val beforeReplacement = capture(start)
        val beforeSlot = capture(typing)
        rule.runOnIdle { host.value = home.copy(bridge = home.bridge.copy(section = "other")) }
        rule.runOnIdle { beforeReplacement(); beforeSlot() }
        back.assertDoesNotExist()
        val firstUse = capture(start)
        val card = capture(typing)
        val cardId = typing.fetchSemanticsNode().id
        val empty = rule.runOnIdle { host.value }
        rule.runOnIdle { host.value = empty.copy(history = HistoryUiState()) }
        start.assertDoesNotExist()
        rule.runOnIdle { host.value = empty }
        start.assertHasClickAction()
        assertEquals(cardId, typing.fetchSemanticsNode().id)
        rule.runOnIdle { firstUse() }
        back.assertDoesNotExist()
        rule.runOnIdle { card() }
        rule.onNodeWithText("当前版本尚未提供打字设置。", useUnmergedTree = true).assertExists()
        back.performClick()
        typing.performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithText("当前版本尚未提供打字设置。", useUnmergedTree = true).assertExists()
    }

    // Back from Market keeps its section; the next overview intent restores my-styles.
    private val fromMarket = ComposeHostState(
        bridge = Issue14UiState(lifecycle = LifecycleState.STARTED, route = "overview", section = "marketplace"),
        history = HistoryUiState(listPhase = HistoryListPhase.Empty),
    )
    private val sameHome = fromMarket.copy(bridge = fromMarket.bridge.copy(section = "my-styles"))
    private val foreground = mutableStateOf(fromMarket)
    private val typingCard get() = rule.onNodeWithTag(HomeRouteSemantics.shortcut(OverviewShortcutDestination.TypingPrefs))
    private val startButton get() = rule.onNodeWithText("开始使用")

    private fun focusBeforeReplacement(node: SemanticsNodeInteraction, scroll: Boolean = true): View {
        lateinit var mode: InputModeManager
        lateinit var view: View
        rule.setContent {
            mode = LocalInputModeManager.current
            view = LocalView.current
            ComposeMochiShell(foreground.value, {})
        }
        if (scroll) node.performScrollTo()
        rule.runOnIdle { assertTrue(mode.requestInputMode(InputMode.Keyboard)) }
        node.requestFocus()
        node.assertIsFocused()
        return view
    }

    private fun checkFreshEnter(node: SemanticsNodeInteraction, expected: String) {
        val view = focusBeforeReplacement(node)
        val stale = requireNotNull(node.fetchSemanticsNode().config[SemanticsActions.OnClick].action)
        fun enter(action: Int) = view.dispatchKeyEvent(KeyEvent(action, KeyEvent.KEYCODE_ENTER))
        rule.runOnIdle {
            enter(KeyEvent.ACTION_DOWN)
            foreground.value = sameHome
        }
        node.assertIsFocused()
        rule.runOnIdle { enter(KeyEvent.ACTION_UP); stale() }
        rule.onNodeWithTag(NAVIGATION_BACK).assertDoesNotExist()
        node.assertIsFocused()
        rule.runOnIdle { enter(KeyEvent.ACTION_DOWN); enter(KeyEvent.ACTION_UP) }
        rule.onNodeWithText(expected, useUnmergedTree = true).assertExists()
    }

    @Test fun slotReplacementKeepsTheFocusedNoninitialShortcut() =
        checkFreshEnter(typingCard, "当前版本尚未提供打字设置。")

    @Test fun slotReplacementKeepsTheFocusedFirstUseAction() =
        checkFreshEnter(startButton, "当前版本尚未提供添加键盘步骤。")

    @Test fun unfocusedActionsDoNotTakeFocusFromTheFab() {
        val fab = rule.onNode(hasAnyAncestor(hasTestTag(GlobalFabSemantics.ROOT)) and hasClickAction())
        focusBeforeReplacement(fab, scroll = false)
        rule.runOnIdle { foreground.value = sameHome }
        fab.assertIsFocused()
    }

    @Test fun coveredHomeLeavesFocusToThePortalAndFab() {
        focusBeforeReplacement(typingCard)
        rule.runOnIdle {
            foreground.value = sameHome.copy(primaryNavigation = sameHome.primaryNavigation.copy(fabMenuOpen = true))
        }
        typingCard.assertDoesNotExist()
        rule.onNodeWithTag(GlobalFabSemantics.route(FabRoute.CURRENT_PAGE)).assertIsFocused()
        rule.runOnIdle { foreground.value = sameHome }
        rule.onNode(hasAnyAncestor(hasTestTag(GlobalFabSemantics.ROOT)) and hasClickAction()).assertIsFocused()
    }

    @Test fun removedFirstUseCannotPassFocusToInstallationOrReclaimItLater() {
        focusBeforeReplacement(startButton)
        rule.runOnIdle { foreground.value = sameHome.copy(history = HistoryUiState()) }
        startButton.assertDoesNotExist()
        rule.onNodeWithTag(HomeRouteSemantics.shortcut(OverviewShortcutDestination.Installation)).assertIsNotFocused()
        rule.runOnIdle { foreground.value = sameHome }
        startButton.assertIsNotFocused()
    }

    @Test
    fun retainedCallbacksCannotBorrowAReopenedForegroundOrANewSlot() {
        val host = ComposeHostState(bridge = Issue14UiState(lifecycle = LifecycleState.STARTED))
        val projected = mutableStateOf(host)
        val mounted = mutableStateOf(true)
        val original = mutableStateOf<SettingsEntry?>(null)
        val owner = mutableStateOf(original)
        lateinit var click: (OverviewShortcutDestination) -> Unit
        rule.setContent {
            if (mounted.value) {
                val slot = owner.value
                val bound = rememberHomeShortcut(projected.value, slot.value == null, slot)
                SideEffect { click = bound }
            }
        }
        val voice = OverviewShortcutDestination.SpeechMethod
        val keyboard = OverviewShortcutDestination.KeyboardPrefs
        val old = rule.runOnIdle { click }
        rule.runOnIdle {
            old(voice)
            assertEquals(SettingsEntry.Voice, original.value)
            old(keyboard)
            assertEquals(SettingsEntry.Voice, original.value)
        }
        rule.runOnIdle { original.value = null }
        val returned = rule.runOnIdle {
            old(keyboard)
            assertNull(original.value)
            click
        }
        rule.runOnIdle { projected.value = host.copy(primaryNavigation = host.primaryNavigation.copy(fabMenuOpen = true)) }
        val covered = rule.runOnIdle {
            returned(voice)
            click(keyboard)
            assertNull(original.value)
            click
        }
        rule.runOnIdle { projected.value = host }
        val reopened = rule.runOnIdle {
            returned(voice)
            covered(keyboard)
            assertNull(original.value)
            click
        }
        val replacement = mutableStateOf<SettingsEntry?>(null)
        rule.runOnIdle { owner.value = replacement }
        val beforeRemoval = rule.runOnIdle {
            reopened(voice)
            assertNull(original.value)
            assertNull(replacement.value)
            click
        }
        rule.runOnIdle { mounted.value = false }
        rule.runOnIdle { mounted.value = true }
        val remounted = rule.runOnIdle {
            beforeRemoval(voice)
            assertNull(replacement.value)
            click
        }
        rule.runOnIdle { projected.value = host.copy(bridge = host.bridge.copy(lifecycle = LifecycleState.DISPOSED)) }
        rule.runOnIdle {
            remounted(voice)
            click(voice)
            assertNull(replacement.value)
            // A recoverable startup failure stops the adapter, not the foreground UI.
            projected.value = ComposeHostState(hostError = "startup")
        }
        rule.runOnIdle {
            remounted(voice)
            click(keyboard)
            assertEquals(SettingsEntry.Keyboard, replacement.value)
        }
    }

    @Test
    fun leavingFirstUseRevokesOnlyItsButtonEvenWhenZeroReturns() {
        val host = ComposeHostState(bridge = Issue14UiState(lifecycle = LifecycleState.STARTED))
        val slot = mutableStateOf<SettingsEntry?>(null)
        val firstUse = mutableStateOf(true)
        lateinit var start: () -> Unit
        lateinit var card: (OverviewShortcutDestination) -> Unit
        rule.setContent {
            val bound = rememberHomeShortcut(host, slot.value == null, slot)
            SideEffect { card = bound }
            if (firstUse.value) {
                val action = rememberFirstUseAction(bound)
                SideEffect { start = action }
            }
        }
        val stale = rule.runOnIdle { start }
        rule.runOnIdle { firstUse.value = false }
        rule.runOnIdle {
            stale()
            assertNull(slot.value)
            firstUse.value = true
        }
        rule.runOnIdle {
            stale()
            assertNull(slot.value)
            start()
            card(OverviewShortcutDestination.SpeechMethod)
            assertEquals(SettingsEntry.Installation, slot.value)
        }
        rule.runOnIdle { slot.value = null; firstUse.value = false }
        rule.runOnIdle {
            card(OverviewShortcutDestination.Installation)
            assertEquals(SettingsEntry.Installation, slot.value)
        }
    }

    @Test
    fun realHomeGridKeepsFourIndependentButtonDestinations() {
        val opened = mutableListOf<OverviewShortcutDestination>()
        rule.setContent {
            OpenLessTheme {
                HomeRoute(OverviewUiState(), onIntent = {}, onShortcut = { opened.add(it) })
            }
        }
        val targets = listOf(
            OverviewShortcutDestination.SpeechMethod,
            OverviewShortcutDestination.KeyboardPrefs,
            OverviewShortcutDestination.TypingPrefs,
            OverviewShortcutDestination.Installation,
        )
        targets.forEachIndexed { index, destination ->
            val card = rule.onNodeWithTag(HomeRouteSemantics.shortcut(destination))
                .performScrollTo()
                .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
                .assertHasClickAction()
            card.performTouchInput { down(center); cancel() }
            rule.runOnIdle { assertEquals(targets.take(index), opened) }
            if (index % 2 == 0) card.performTouchInput { click() }
            else card.performSemanticsAction(SemanticsActions.OnClick)
            rule.runOnIdle { assertEquals(targets.take(index + 1), opened) }
        }
    }
}
