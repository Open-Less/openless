package com.openless.app.mainui.compose.designsystem

import android.view.KeyEvent
import android.view.View
import androidx.activity.OnBackPressedCallback
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.assembly.ChildPage
import com.openless.app.mainui.compose.assembly.ShellLevel
import com.openless.app.mainui.compose.assembly.ShellStage
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.components.fab.GlobalFabSemantics
import com.openless.app.mainui.compose.history.HistoryDetailPhase
import com.openless.app.mainui.compose.history.HistoryIntent
import com.openless.app.mainui.compose.history.HistorySemantics
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.host.ComposeHostIntent
import com.openless.app.mainui.compose.host.ComposeHostState
import com.openless.app.mainui.compose.host.ComposeMochiShell
import com.openless.app.mainui.compose.host.bridgeIntentForPrimaryRoute
import com.openless.app.mainui.compose.host.primaryRouteBackSection
import com.openless.app.mainui.compose.host.secondaryBackIntent
import com.openless.app.mainui.compose.navigation.FabRoute
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState
import com.openless.app.mainui.compose.navigation.reducePrimaryNavigation
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewShortcutDestination
import com.openless.app.mainui.compose.routes.home.HomeRouteSemantics
import com.openless.app.mainui.compose.routes.settings.SettingsRouteLoad
import com.openless.app.mainui.compose.routes.settings.SettingsRouteSemantics
import com.openless.app.mainui.compose.routes.settings.SettingsRouteSnapshot
import com.openless.app.mainui.compose.routes.settings.SettingsRouteState
import com.openless.app.mainui.compose.routes.settings.SettingsRouteTheme
import com.openless.app.mainui.compose.routes.styles.StyleRouteSemantics
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteSemantics
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRouteContract
import com.openless.app.mainui.compose.secondary.history.HistorySecondarySemantics
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryUiState
import com.openless.app.mainui.compose.secondary.history.reduceHistorySecondary
import com.openless.app.mainui.compose.secondary.market.StyleMarketSemantics
import com.openless.app.mainui.compose.secondary.settings.SettingsSecondarySemantics
import com.openless.app.mainui.compose.secondary.translation.TranslationSemantics
import com.openless.app.mainui.screens.MainUiCopy
import com.openless.app.mainui.screens.NativeVocabulary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class OpenLessDesignSystemSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    @Test
    fun semanticButtonExposesLabelAndEmitsIntent() {
        var clicks = 0
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton(
                    label = "Continue",
                    state = OpenLessComponentState(contentDescription = "Continue action"),
                    onClick = { clicks++ },
                )
            }
        }

        composeTestRule.onNodeWithText("Continue")
            .assertHasClickAction()
            .assertIsEnabled()
            .performClick()
        assertEquals(1, clicks)
    }

    @Test
    fun disabledAndBusyStatesCannotBeActivated() {
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton(
                    label = "Unavailable",
                    state = OpenLessComponentState(enabled = false),
                    onClick = {},
                )
            }
        }
        composeTestRule.onNodeWithText("Unavailable")
            .assertHasClickAction()
            .assertIsNotEnabled()
    }

    @Test
    fun slotKeepsItsNameAndSelectionWithOneTouchOwner() {
        var clicks = 0
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton(
                    label = "Choose language",
                    state = OpenLessComponentState(selected = true, stateDescription = "Current"),
                    onClick = { clicks++ },
                    content = { BasicText("English") },
                )
            }
        }
        composeTestRule.onNodeWithText("English").assertIsSelected().assertHasClickAction()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Current"))
        composeTestRule.onNodeWithContentDescription("Choose language").performTouchInput { click() }
        composeTestRule.runOnIdle { assertEquals(1, clicks) }
    }

    @Test
    fun busyActionKeepsProgressAndRejectsTouch() {
        var clicks = 0
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton("Saving", state = OpenLessComponentState(busy = true), onClick = { clicks++ })
            }
        }
        composeTestRule.onNodeWithText("Saving").assertIsNotEnabled().assertHasClickAction()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ProgressBarRangeInfo, ProgressBarRangeInfo.Indeterminate))
            .performTouchInput { click() }
        composeTestRule.runOnIdle { assertEquals(0, clicks) }
    }

    @Test fun cancelScrollAndSemanticsHaveOneOwnerPerButton() {
        val hits = IntArray(2)
        val state = mutableStateOf(OpenLessComponentState())
        composeTestRule.setContent {
            OpenLessTheme {
                Column(Modifier.height(150.dp).verticalScroll(rememberScrollState())) {
                    OpenLessSemanticButton("Text", state.value, onClick = { hits[0]++ })
                    OpenLessIconButton("Icon", { hits[1]++ }, state = state.value) { BasicText("+") }
                    BasicText("", Modifier.height(400.dp))
                }
            }
        }
        val nodes = listOf(composeTestRule.onNodeWithText("Text"), composeTestRule.onNodeWithContentDescription("Icon"))
        nodes.forEachIndexed { i, node ->
            node.performTouchInput { down(center); cancel() }
            composeTestRule.runOnIdle { assertEquals(0, hits[i]) }
            node.performSemanticsAction(SemanticsActions.OnClick)
            composeTestRule.runOnIdle { assertEquals(1, hits[i]) }
            node.performTouchInput { click(); down(center); moveTo(center + Offset(0f, 180f)); up() }
            composeTestRule.runOnIdle { assertEquals(2, hits[i]) }
        }
        for (blocked in listOf(OpenLessComponentState(enabled = false), OpenLessComponentState(busy = true))) {
            composeTestRule.runOnIdle { state.value = blocked }
            nodes.forEachIndexed { i, node ->
                node.assertIsNotEnabled().performTouchInput { click() }.performSemanticsAction(SemanticsActions.OnClick)
                composeTestRule.runOnIdle { assertEquals(2, hits[i]) }
            }
        }
    }

    @Test fun canceledKeyUpDisarmsBeforeAnotherRelease() {
        lateinit var view: View
        var clicks = 0
        composeTestRule.setContent {
            view = LocalView.current
            OpenLessTheme { OpenLessSemanticButton("Key", onClick = { clicks++ }) }
        }
        composeTestRule.onNodeWithText("Key").requestFocus()
        composeTestRule.runOnIdle {
            for (code in listOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_DPAD_CENTER)) {
                val before = clicks
                val up = KeyEvent(KeyEvent.ACTION_UP, code)
                view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, code))
                view.dispatchKeyEvent(KeyEvent.changeFlags(up, KeyEvent.FLAG_CANCELED))
                view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, code))
                assertEquals(before, clicks)
                view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, code))
                view.dispatchKeyEvent(up)
                view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, code))
                assertEquals(before + 1, clicks)
            }
        }
    }

    @Test fun restoredSettingsCannotCoverHome() {
        val tester = StateRestorationTester(composeTestRule)
        // Intentionally not snapshot state: change the owner only for the new composition.
        var host = ComposeHostState(Issue14UiState(route = "settings"), PrimaryNavigationState(PrimaryNavigationRoute.Settings))
        tester.setContent { ComposeMochiShell(host, {}) }
        composeTestRule.onNodeWithText("Voice").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).assertHasClickAction()
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.ContentDescription))
        tester.emulateSavedInstanceStateRestore()
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).assertHasClickAction()
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.ContentDescription))
        composeTestRule.runOnIdle { host = ComposeHostState() }
        tester.emulateSavedInstanceStateRestore()
        assertRestoredHome()
    }

    @Test fun homeRestorationKeepsRequiredRootSemantics() {
        val tester = StateRestorationTester(composeTestRule)
        tester.setContent { ComposeMochiShell(ComposeHostState(), {}) }
        tester.emulateSavedInstanceStateRestore()
        assertRestoredHome()
    }

    private fun assertRestoredHome() {
        composeTestRule.onNodeWithTag(HomeRouteSemantics.ROOT).assertExists()
        composeTestRule.onNodeWithTag(HomeRouteSemantics.BRAND).assertExists()
        composeTestRule.onNodeWithTag(HomeRouteSemantics.HERO).assertExists()
        composeTestRule.onNodeWithTag(HomeRouteSemantics.shortcut(OverviewShortcutDestination.SpeechMethod))
            .assertHasClickAction()
        composeTestRule.onNodeWithTag(NAVIGATION_BACK, useUnmergedTree = true).assertDoesNotExist()
    }

    private fun startEdgeReturn() {
        composeTestRule.onRoot().performTouchInput {
            down(Offset(1f, height * .6f))
            moveTo(Offset(width * .55f, height * .6f), delayMillis = 350L)
        }
    }

    private fun checkReturnTracking(page: SemanticsNodeInteraction, sourceTag: String, sourceId: Int) {
        val origin = page.fetchSemanticsNode().positionInRoot.x
        val root = composeTestRule.onRoot()
        val width = root.fetchSemanticsNode().size.width
        val animated = android.animation.ValueAnimator.areAnimatorsEnabled()
        fun checkPosition(fraction: Float) {
            val dx = if (animated) width * fraction - 1f else 0f
            assertEquals(origin + dx, page.fetchSemanticsNode().positionInRoot.x, 1f)
            composeTestRule.onNodeWithTag(sourceTag).assertDoesNotExist()
            if (animated) {
                val source = composeTestRule.onNodeWithTag(sourceTag, useUnmergedTree = true)
                assertEquals(sourceId, source.assertIsDisplayed().fetchSemanticsNode().id)
            }
        }
        startEdgeReturn()
        checkPosition(.55f)
        root.performTouchInput { moveTo(Offset(width * .32f, height * .6f), delayMillis = 200L) }
        checkPosition(.32f)
        root.performTouchInput { cancel() }
        assertEquals(origin, page.fetchSemanticsNode().positionInRoot.x, .5f)
        composeTestRule.onNodeWithTag(sourceTag).assertDoesNotExist()
    }

    @Test fun popTargetWithoutASlideRejectsBlindDragButKeepsButtonBack() {
        var pops = 0
        composeTestRule.setContent {
            ShellStage { ChildPage(onBack = { pops++ }, popsPage = true) {} }
        }
        startEdgeReturn()
        composeTestRule.onRoot().performTouchInput { up() }
        composeTestRule.runOnIdle { assertEquals(0, pops) }
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).performClick()
        composeTestRule.runOnIdle { assertEquals(1, pops) }
    }

    @Test fun edgeOverButtonSeparatesTapFromYieldedAndChildOwnedDrags() {
        val actions = mutableListOf<String>()
        var childDistance = 0f
        composeTestRule.setContent {
            OpenLessTheme {
                ShellStage {
                    ShellLevel(open = true, push = false, returnOnly = true, source = {}) {
                        ChildPage(onBack = { actions.add("pop") }, popsPage = true) {
                            // Use different callbacks: the vocabulary page normally closes on either action.
                            OpenLessSemanticButton("Return to list", modifier = Modifier.fillMaxWidth(),
                                onClick = { actions.add("tap") })
                            Box(Modifier.fillMaxWidth().pointerInput(Unit) {
                                detectHorizontalDragGestures(
                                    onDragEnd = { actions.add("child") },
                                    onHorizontalDrag = { _, dx -> childDistance += dx },
                                )
                            }) {
                                OpenLessSemanticButton("Draggable row", modifier = Modifier.fillMaxWidth(),
                                    onClick = { actions.add("row tap") })
                            }
                        }
                    }
                }
            }
        }
        val button = composeTestRule.onNodeWithText("Return to list").assertHasClickAction()
        val row = composeTestRule.onNodeWithText("Draggable row").assertHasClickAction()
        fun dragFromEdge(node: SemanticsNodeInteraction) {
            node.performTouchInput {
                down(Offset(1f, center.y))
                moveTo(Offset(width * .35f, center.y), delayMillis = 250L)
                moveTo(Offset(width * .55f, center.y), delayMillis = 200L)
            }
        }
        val root = composeTestRule.onRoot()
        dragFromEdge(row)
        root.performTouchInput { up() }
        composeTestRule.runOnIdle {
            assertTrue(childDistance > 0f)
            assertEquals(listOf("child"), actions)
        }

        val back = composeTestRule.onNodeWithTag(NAVIGATION_BACK)
        val origin = back.fetchSemanticsNode().positionInRoot.x
        dragFromEdge(button)
        if (android.animation.ValueAnimator.areAnimatorsEnabled()) {
            val dx = root.fetchSemanticsNode().size.width * .55f - 1f
            assertEquals(origin + dx, back.fetchSemanticsNode().positionInRoot.x, 1f)
        }
        root.performTouchInput { cancel() }
        assertEquals(origin, back.fetchSemanticsNode().positionInRoot.x, .5f)
        composeTestRule.runOnIdle { assertEquals(listOf("child"), actions) }

        button.performTouchInput { click(Offset(1f, center.y)) }
        composeTestRule.runOnIdle { assertEquals(listOf("child", "tap"), actions) }
        dragFromEdge(button)
        root.performTouchInput { up() }
        composeTestRule.runOnIdle { assertEquals(listOf("child", "tap", "pop"), actions) }
    }

    @Test fun unavailableVocabularyCancelThenEdgeButtonAndSystemEachCloseOnce() {
        // The list is populated but has no admitted list_vocab command for the editor.
        val rows = List(60) { NativeVocabulary(it.toString(), "Word $it", "", true) }
        val host = ComposeHostState(
            Issue14UiState(route = "vocabulary", connection = ConnectionState.READY, vocabulary = rows, vocabularyTotal = rows.size),
            PrimaryNavigationState(PrimaryNavigationRoute.Vocabulary),
        )
        lateinit var dispatcher: OnBackPressedDispatcher
        lateinit var inputMode: InputModeManager
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent {
            dispatcher = checkNotNull(LocalView.current.findViewTreeOnBackPressedDispatcherOwner()).onBackPressedDispatcher
            inputMode = LocalInputModeManager.current
            ComposeMochiShell(host, { intents.add(it) })
        }
        val refresh = ComposeHostIntent.Vocabulary(VocabularyRouteIntent.Refresh)
        val source = composeTestRule.onNodeWithTag(VocabularyRouteSemantics.ROOT)
        val sourceId = source.fetchSemanticsNode().id
        val add = composeTestRule.onNodeWithTag(VocabularyRouteSemantics.ADD)
        composeTestRule.onNodeWithTag(VocabularyRouteSemantics.LIST).performScrollToIndex(10)
            .performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, 13f) }
        val anchor = composeTestRule.onNodeWithTag(VocabularyRouteSemantics.row("9"))
        val y = anchor.fetchSemanticsNode().positionInRoot.y
        for (attempt in 1..3) {
            composeTestRule.runOnIdle { inputMode.requestInputMode(InputMode.Keyboard) }
            add.requestFocus()
            add.assertIsFocused().performSemanticsAction(SemanticsActions.OnClick)
            composeTestRule.onNodeWithText("Return to list").assertHasClickAction()
            checkReturnTracking(composeTestRule.onNodeWithTag(NAVIGATION_BACK), VocabularyRouteSemantics.ROOT, sourceId)
            composeTestRule.onNodeWithText("Return to list").assertExists()
            composeTestRule.runOnIdle { assertEquals(attempt - 1, intents.count { it == refresh }) }
            when (attempt) {
                1 -> {
                    startEdgeReturn()
                    composeTestRule.onRoot().performTouchInput { up() }
                }
                2 -> composeTestRule.onNodeWithTag(NAVIGATION_BACK).performClick()
                else -> composeTestRule.runOnIdle {
                    inputMode.requestInputMode(InputMode.Keyboard)
                    dispatcher.onBackPressed()
                }
            }
            composeTestRule.onNodeWithTag(NAVIGATION_BACK).assertDoesNotExist()
            assertEquals(sourceId, source.fetchSemanticsNode().id)
            assertEquals(y, anchor.fetchSemanticsNode().positionInRoot.y, .5f)
            add.assertHasClickAction()
            if (attempt == 3) add.assertIsFocused()
            composeTestRule.runOnIdle { assertEquals(attempt, intents.count { it == refresh }) }
        }
    }

    @Test fun marketPushAndCanceledReturnKeepTheVocabularyList() {
        val rows = List(60) { NativeVocabulary(it.toString(), "Word $it", "", true) }
        exerciseStylePage(
            ComposeHostState(
                Issue14UiState(route = "vocabulary", connection = ConnectionState.READY, vocabulary = rows, vocabularyTotal = rows.size),
                PrimaryNavigationState(PrimaryNavigationRoute.Vocabulary, backStack = listOf(PrimaryNavigationRoute.Home)),
            ), FabRoute.MARKET, VocabularyRouteSemantics.ROOT, StyleMarketSemantics.ROOT,
        )
    }

    @Test fun translationReturnsToHomeEvenWhenBackCarriesTheTranslationSection() {
        exerciseStylePage(ComposeHostState(), FabRoute.TRANSLATION, HomeRouteSemantics.ROOT, TranslationSemantics.ROOT)
    }

    @Test fun marketKeepsStylesWhenOnlyTheBridgeSectionChanges() {
        exerciseStylePage(
            ComposeHostState(Issue14UiState(route = "style"), PrimaryNavigationState(PrimaryNavigationRoute.Styles())),
            FabRoute.MARKET, StyleRouteSemantics.ROOT, StyleMarketSemantics.ROOT,
        )
    }

    @Test fun translationKeepsSettingsAsItsSource() {
        exerciseStylePage(
            ComposeHostState(Issue14UiState(route = "settings"), PrimaryNavigationState(PrimaryNavigationRoute.Settings)),
            FabRoute.TRANSLATION, SettingsRouteSemantics.ROOT, TranslationSemantics.ROOT,
        )
    }

    private fun exerciseStylePage(initial: ComposeHostState, page: FabRoute, sourceTag: String, pageTag: String) {
        val host = mutableStateOf(initial)
        var pops = 0
        lateinit var inputMode: InputModeManager
        fun navigate(action: PrimaryNavigationIntent) {
            val current = host.value
            val next = reducePrimaryNavigation(current.primaryNavigation, action).state
            val target = bridgeIntentForPrimaryRoute(next.route) as Issue14UiIntent.Navigate
            val section = if (action == PrimaryNavigationIntent.Back) {
                primaryRouteBackSection(next.route, current.bridge.section)
            } else target.section
            host.value = current.copy(primaryNavigation = next, bridge = current.bridge.copy(route = target.route, section = section))
        }
        composeTestRule.setContent {
            inputMode = LocalInputModeManager.current
            val owner = checkNotNull(LocalView.current.findViewTreeOnBackPressedDispatcherOwner())
            DisposableEffect(owner) {
                val callback = object : OnBackPressedCallback(true) {
                    override fun handleOnBackPressed() {
                        pops++
                        navigate(PrimaryNavigationIntent.Back)
                    }
                }
                owner.onBackPressedDispatcher.addCallback(owner, callback)
                onDispose { callback.remove() }
            }
            ComposeMochiShell(host.value, { if (it is ComposeHostIntent.PrimaryNavigation) navigate(it.value) })
        }
        val source = composeTestRule.onNodeWithTag(sourceTag, useUnmergedTree = true)
        val sourceId = source.fetchSemanticsNode().id
        val destination = composeTestRule.onNodeWithTag(pageTag)
        val anchor = composeTestRule.onNodeWithTag(VocabularyRouteSemantics.row("9"))
        val add = composeTestRule.onNodeWithTag(VocabularyRouteSemantics.ADD)
        val y = if (initial.primaryNavigation.route == PrimaryNavigationRoute.Vocabulary) {
            composeTestRule.onNodeWithTag(VocabularyRouteSemantics.LIST).performScrollToIndex(10)
                .performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, 13f) }
            composeTestRule.runOnIdle { inputMode.requestInputMode(InputMode.Keyboard) }
            add.requestFocus()
            add.assertIsFocused()
            anchor.fetchSemanticsNode().positionInRoot.y
        } else null
        composeTestRule.onNode(hasAnyAncestor(hasTestTag(GlobalFabSemantics.ROOT)) and hasClickAction())
            .performSemanticsAction(SemanticsActions.OnClick)
        val menuItem = composeTestRule.onNodeWithTag(GlobalFabSemantics.route(page)).assertHasClickAction()
        val clock = composeTestRule.mainClock
        clock.autoAdvance = false
        val enteringX = try {
            menuItem.performSemanticsAction(SemanticsActions.OnClick)
            clock.advanceTimeBy(96L)
            destination.fetchSemanticsNode().positionInRoot.x
        } finally {
            clock.autoAdvance = true
        }
        val rest = destination.fetchSemanticsNode().positionInRoot.x
        startEdgeReturn()
        if (android.animation.ValueAnimator.areAnimatorsEnabled()) {
            assertTrue(enteringX > rest)
            assertTrue(destination.fetchSemanticsNode().positionInRoot.x > rest)
            assertEquals(sourceId, source.fetchSemanticsNode().id)
            composeTestRule.onNodeWithTag(sourceTag).assertDoesNotExist()
        }
        composeTestRule.onRoot().performTouchInput { cancel() }
        assertEquals(rest, destination.fetchSemanticsNode().positionInRoot.x, .5f)
        composeTestRule.runOnIdle { assertEquals(0, pops) }
        startEdgeReturn()
        composeTestRule.onRoot().performTouchInput { up() }
        destination.assertDoesNotExist()
        assertEquals(sourceId, source.fetchSemanticsNode().id)
        if (y != null) {
            assertEquals(y, anchor.fetchSemanticsNode().positionInRoot.y, .5f)
            add.assertIsFocused()
        }
        composeTestRule.runOnIdle {
            assertEquals(initial.primaryNavigation, host.value.primaryNavigation)
            assertEquals(1, pops)
        }
    }

    private fun checkStatisticHistoryEntry(expectPush: Boolean, open: () -> Unit) {
        val history = composeTestRule.onNodeWithTag(HistorySecondarySemantics.ROOT)
        fun x() = history.fetchSemanticsNode().positionInRoot.x
        val clock = composeTestRule.mainClock
        val previous = clock.autoAdvance
        clock.autoAdvance = false
        try {
            open()
            clock.advanceTimeByFrame()
            val first = x()
            clock.advanceTimeBy(80L)
            val early = x()
            clock.advanceTimeBy(96L)
            val middle = x()
            clock.advanceTimeBy(320L)
            val rest = x()
            clock.advanceTimeByFrame()
            assertEquals(rest, x(), .5f)
            if (expectPush) {
                // The easing is nonlinear; compare offsets to the actual inset-aware endpoint.
                val width = composeTestRule.onRoot().fetchSemanticsNode().size.width
                val earlyFraction = (early - rest) / width
                val middleFraction = (middle - rest) / width
                assertTrue(first > early && earlyFraction <= 1f)
                assertTrue(earlyFraction > middleFraction && middleFraction > 0f)
            } else {
                assertEquals(rest, first, .5f)
                assertEquals(rest, early, .5f)
                assertEquals(rest, middle, .5f)
            }
        } finally {
            clock.autoAdvance = previous
        }
    }

    @Test fun statisticHistoryAlreadyOpenDoesNotPushOnMountOrRestore() {
        val host = ComposeHostState(historySecondary = HistorySecondaryUiState(
            route = HistorySecondaryRouteContract.fromStatisticCard(),
        ))
        val mounted = mutableStateOf(false)
        composeTestRule.setContent {
            val holder = rememberSaveableStateHolder()
            if (mounted.value) holder.SaveableStateProvider("shell") { ComposeMochiShell(host, {}) }
        }
        checkStatisticHistoryEntry(expectPush = false) { composeTestRule.runOnIdle { mounted.value = true } }
        composeTestRule.runOnIdle { mounted.value = false }
        composeTestRule.onNodeWithTag(HistorySecondarySemantics.ROOT).assertDoesNotExist()
        checkStatisticHistoryEntry(expectPush = false) { composeTestRule.runOnIdle { mounted.value = true } }
    }

    @Test fun reducedMotionStatisticHistoryOpensAtRestOnTheFirstFrame() {
        val host = mutableStateOf(ComposeHostState())
        val tokens = OpenLessMochiAdapter.tokens(OpenLessAppearance(
            accessibility = OpenLessAccessibilityPreferences(reduceMotion = true),
        ))
        composeTestRule.setContent {
            OpenLessTheme(tokens) {
                ComposeMochiShell(host.value, {
                    if (it == ComposeHostIntent.Overview(OverviewIntent.OpenHistory)) {
                        host.value = host.value.copy(historySecondary = HistorySecondaryUiState(
                            route = HistorySecondaryRouteContract.fromStatisticCard(),
                        ))
                    }
                })
            }
        }
        val card = composeTestRule.onNodeWithTag(HomeRouteSemantics.STATISTICS_CARD).performScrollTo()
        checkStatisticHistoryEntry(expectPush = false) { card.performSemanticsAction(SemanticsActions.OnClick) }
    }

    @Test fun homeStatisticHistoryTracksCancelAndReturnsOnceByEdgeButtonOrSystem() {
        val host = mutableStateOf(ComposeHostState())
        var pops = 0
        var opens = 0
        lateinit var dispatcher: OnBackPressedDispatcher
        lateinit var inputMode: InputModeManager
        composeTestRule.setContent {
            val owner = checkNotNull(LocalView.current.findViewTreeOnBackPressedDispatcherOwner())
            dispatcher = owner.onBackPressedDispatcher
            inputMode = LocalInputModeManager.current
            DisposableEffect(owner) {
                val callback = object : OnBackPressedCallback(true) {
                    override fun handleOnBackPressed() {
                        pops++
                        host.value = host.value.copy(historySecondary = null)
                    }
                }
                owner.onBackPressedDispatcher.addCallback(owner, callback)
                onDispose { callback.remove() }
            }
            ComposeMochiShell(host.value, {
                if (it == ComposeHostIntent.Overview(OverviewIntent.OpenHistory)) {
                    opens++
                    host.value = host.value.copy(historySecondary = HistorySecondaryUiState(
                        route = HistorySecondaryRouteContract.fromStatisticCard(),
                    ))
                }
            })
        }
        val home = composeTestRule.onNodeWithTag(HomeRouteSemantics.ROOT)
        val sourceId = home.fetchSemanticsNode().id
        val card = composeTestRule.onNodeWithTag(HomeRouteSemantics.STATISTICS_CARD)
        val history = composeTestRule.onNodeWithTag(HistorySecondarySemantics.ROOT)
        for (attempt in 1..3) {
            composeTestRule.runOnIdle { inputMode.requestInputMode(InputMode.Keyboard) }
            card.performScrollTo().requestFocus()
            card.assertIsFocused()
            val y = card.fetchSemanticsNode().positionInRoot.y
            checkStatisticHistoryEntry(expectPush = android.animation.ValueAnimator.areAnimatorsEnabled()) {
                card.performSemanticsAction(SemanticsActions.OnClick)
            }
            checkReturnTracking(history, HomeRouteSemantics.ROOT, sourceId)
            composeTestRule.runOnIdle { assertEquals(attempt - 1, pops) }
            when (attempt) {
                1 -> {
                    startEdgeReturn()
                    composeTestRule.onRoot().performTouchInput { up() }
                }
                2 -> composeTestRule.onNodeWithTag(NAVIGATION_BACK).performClick()
                else -> composeTestRule.runOnIdle {
                    inputMode.requestInputMode(InputMode.Keyboard)
                    dispatcher.onBackPressed()
                }
            }
            history.assertDoesNotExist()
            assertEquals(sourceId, home.fetchSemanticsNode().id)
            assertEquals(y, card.fetchSemanticsNode().positionInRoot.y, .5f)
            if (attempt == 3) card.assertIsFocused()
            composeTestRule.runOnIdle {
                assertEquals(attempt, opens)
                assertEquals(attempt, pops)
            }
        }
    }

    @Test fun retainedNavigationRowUsesCurrentCallbackAfterUncovering() {
        val covered = mutableStateOf(true)
        val activations = mutableListOf<Boolean>()
        composeTestRule.setContent {
            val behindPage = covered.value
            OpenLessNavigationRow("Voice", "Voice settings", Modifier.fillMaxWidth(), null) {
                activations.add(behindPage)
            }
        }
        composeTestRule.runOnIdle { covered.value = false }
        composeTestRule.onNodeWithContentDescription("Voice settings").performTouchInput { click() }
        composeTestRule.runOnIdle { assertEquals(listOf(false), activations) }
    }

    @Test fun shortSettingsViewportScrollsToVersionAndOpensLastRowByTouch() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 1L)
        val host = ComposeHostState(Issue14UiState(route = "settings", connection = ConnectionState.READY),
            PrimaryNavigationState(PrimaryNavigationRoute.Settings),
            settings = SettingsRouteState(load = SettingsRouteLoad.Ready(snapshot)))
        composeTestRule.setContent {
            Box(Modifier.height(520.dp)) { ComposeMochiShell(host, {}) }
        }
        val version = composeTestRule.onNodeWithTag(SettingsRouteSemantics.VERSION)
        val last = composeTestRule.onNodeWithTag(SettingsRouteSemantics.row("license"))
        val initial = last.fetchSemanticsNode().positionInRoot.y
        version.performScrollTo().assertIsDisplayed()
        val y = last.assertIsDisplayed().fetchSemanticsNode().positionInRoot.y
        assertTrue(y < initial)
        last.performTouchInput { click() }
        composeTestRule.onNodeWithText("Not available in this version.", useUnmergedTree = true).assertExists()
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).performClick()
        assertEquals(y, last.assertIsDisplayed().fetchSemanticsNode().positionInRoot.y, .5f)
    }

    @Test fun readySettingsRowsNavigateIndependentlyOfShortcutLinksAndPreserveSearch() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 1L)
        val state = mutableStateOf(SettingsRouteState(load = SettingsRouteLoad.Ready(snapshot)))
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent {
            ComposeMochiShell(ComposeHostState(Issue14UiState(route = "settings", connection = ConnectionState.READY),
                PrimaryNavigationState(PrimaryNavigationRoute.Settings), settings = state.value), { intents.add(it) })
        }
        val back = composeTestRule.onNodeWithTag(NAVIGATION_BACK)
        fun row(id: String) = composeTestRule.onNodeWithTag(SettingsRouteSemantics.row(id)).assertHasClickAction()
        row("voice").performScrollTo().performTouchInput { down(center); cancel() }
        back.assertDoesNotExist()
        row("voice").performTouchInput { click() }
        composeTestRule.onNodeWithTag(SettingsSecondarySemantics.VOICE_SECTION, useUnmergedTree = true).assertExists()
        back.performClick()
        row("keyboard").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithText("当前版本尚未提供添加键盘步骤。", useUnmergedTree = true).assertExists()
        back.performClick()
        composeTestRule.runOnIdle { state.value = state.value.copy(query = "typing") }
        row("typing").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithText("当前版本尚未提供打字设置。", useUnmergedTree = true).assertExists()
        back.performClick()
        row("typing").assertExists()
        composeTestRule.onNodeWithTag(SettingsRouteSemantics.row("voice")).assertDoesNotExist()
        composeTestRule.runOnIdle { state.value = state.value.copy(query = "") }
        for ((id, title) in listOf("help" to "Help center", "release-notes" to "Release notes",
            "privacy" to "Privacy & data", "license" to "Open source licenses")) {
            row(id).performSemanticsAction(SemanticsActions.OnClick)
            composeTestRule.onNodeWithText(title).assertExists()
            composeTestRule.onNodeWithText("Not available in this version.", useUnmergedTree = true).assertExists()
            back.performClick()
            row(id).assertExists()
        }
        composeTestRule.runOnIdle { assertTrue(intents.isEmpty()) }
    }

    @Test fun fabHistoryKeepsVocabularyInstanceOffsetAndFocus() {
        val rows = List(60) { NativeVocabulary(it.toString(), "Word $it", "", true) }
        exerciseFabHistory(
            Issue14UiState(route = "vocabulary", connection = ConnectionState.READY, vocabulary = rows, vocabularyTotal = rows.size),
            PrimaryNavigationRoute.Vocabulary, VocabularyRouteSemantics.ROOT,
        )
    }

    @Test fun fabHistoryKeepsStylesInstanceAndReturnsToFab() {
        exerciseFabHistory(Issue14UiState(route = "style", connection = ConnectionState.READY),
            PrimaryNavigationRoute.Styles(), StyleRouteSemantics.ROOT)
    }

    private fun exerciseFabHistory(bridge: Issue14UiState, route: PrimaryNavigationRoute, rootTag: String) {
        val navigation = PrimaryNavigationState(route, backStack = listOf(PrimaryNavigationRoute.Home))
        val host = mutableStateOf(ComposeHostState(bridge, navigation))
        val opens = mutableListOf<FabRoute>()
        val unexpected = mutableListOf<ComposeHostIntent>()
        var pops = 0
        var localBacks = 0
        lateinit var dispatcher: OnBackPressedDispatcher
        lateinit var inputMode: InputModeManager
        composeTestRule.setContent {
            val owner = checkNotNull(LocalView.current.findViewTreeOnBackPressedDispatcherOwner())
            dispatcher = owner.onBackPressedDispatcher
            inputMode = LocalInputModeManager.current
            // Stand in for the Activity below ShellStage, not a callback above its decision.
            DisposableEffect(owner) {
                val callback = object : OnBackPressedCallback(true) {
                    override fun handleOnBackPressed() {
                        val current = host.value
                        val secondary = checkNotNull(current.historySecondary)
                        secondaryBackIntent(secondary)?.let { action ->
                            localBacks++
                            host.value = current.copy(historySecondary = reduceHistorySecondary(secondary, action, current.history.items).state)
                            return
                        }
                        pops++
                        host.value = current.copy(historySecondary = null)
                    }
                }
                dispatcher.addCallback(owner, callback)
                onDispose { callback.remove() }
            }
            ComposeMochiShell(host.value, { intent ->
                val current = host.value
                if (intent is ComposeHostIntent.PrimaryNavigation) {
                    val action = intent.value
                    if (action is PrimaryNavigationIntent.OpenFabRoute && action.route == FabRoute.HISTORY) {
                        opens.add(action.route)
                        host.value = current.copy(primaryNavigation = current.primaryNavigation.copy(fabMenuOpen = false),
                            historySecondary = HistorySecondaryUiState())
                    } else {
                        host.value = current.copy(primaryNavigation = reducePrimaryNavigation(current.primaryNavigation, action).state)
                    }
                } else if (intent is ComposeHostIntent.HistorySecondary) {
                    val secondary = checkNotNull(current.historySecondary)
                    host.value = current.copy(historySecondary = reduceHistorySecondary(secondary, intent.value, current.history.items).state)
                } else if (intent == ComposeHostIntent.HistoryQueryChanged("")) {
                    host.value = current.copy(historySecondary = checkNotNull(current.historySecondary).copy(query = ""))
                } else unexpected.add(intent)
            })
        }
        val source = composeTestRule.onNodeWithTag(rootTag, useUnmergedTree = true)
        val sourceId = source.fetchSemanticsNode().id
        val fab = composeTestRule.onNode(hasAnyAncestor(hasTestTag(GlobalFabSemantics.ROOT)) and hasClickAction())
        val history = composeTestRule.onNodeWithTag(HistorySecondarySemantics.ROOT)
        val vocabulary = route == PrimaryNavigationRoute.Vocabulary
        val focus = if (vocabulary) composeTestRule.onNodeWithTag(VocabularyRouteSemantics.ADD) else fab
        val anchor = composeTestRule.onNodeWithTag(VocabularyRouteSemantics.row("9"))
        val offset = if (vocabulary) {
            composeTestRule.onNodeWithTag(VocabularyRouteSemantics.LIST).performScrollToIndex(10)
                .performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, 13f) }
            composeTestRule.onNodeWithTag(VocabularyRouteSemantics.COMPACT_TITLE).assertExists()
            anchor.fetchSemanticsNode().positionInRoot.y
        } else null
        composeTestRule.runOnIdle {
            inputMode.requestInputMode(InputMode.Keyboard)
            unexpected.clear()
        }
        focus.requestFocus()
        focus.assertIsFocused()
        fun openHistory() {
            fab.performSemanticsAction(SemanticsActions.OnClick)
            composeTestRule.onNodeWithTag(GlobalFabSemantics.route(FabRoute.HISTORY)).performSemanticsAction(SemanticsActions.OnClick)
            history.assertExists()
            composeTestRule.onNodeWithTag(rootTag).assertDoesNotExist()
            composeTestRule.onNodeWithTag(GlobalFabSemantics.ROOT).assertDoesNotExist()
        }
        openHistory()
        val origin = history.fetchSemanticsNode().positionInRoot.x
        startEdgeReturn()
        if (android.animation.ValueAnimator.areAnimatorsEnabled()) {
            assertTrue(history.fetchSemanticsNode().positionInRoot.x > origin)
            assertEquals(sourceId, source.fetchSemanticsNode().id)
            composeTestRule.onNodeWithTag(rootTag).assertDoesNotExist()
            if (vocabulary) {
                // Even a direct action on the retained, masked node cannot open an editor.
                composeTestRule.onNodeWithTag(VocabularyRouteSemantics.ADD, useUnmergedTree = true)
                    .performSemanticsAction(SemanticsActions.OnClick)
                history.assertExists()
            }
        }
        composeTestRule.onRoot().performTouchInput { cancel() }
        assertEquals(origin, history.fetchSemanticsNode().positionInRoot.x, .5f)
        composeTestRule.runOnIdle { assertEquals(0, pops) }
        if (vocabulary) {
            startEdgeReturn()
            composeTestRule.onRoot().performTouchInput { up() }
        } else composeTestRule.runOnIdle {
            inputMode.requestInputMode(InputMode.Keyboard)
            dispatcher.onBackPressed()
        }
        history.assertDoesNotExist()
        assertEquals(sourceId, source.fetchSemanticsNode().id)
        if (offset != null) assertEquals(offset, anchor.fetchSemanticsNode().positionInRoot.y, .5f)
        focus.assertIsFocused()
        composeTestRule.runOnIdle {
            assertEquals(1, pops)
            assertEquals(navigation, host.value.primaryNavigation)
        }
        openHistory()
        composeTestRule.onNodeWithTag(HistorySecondarySemantics.MENU).performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithTag(HistorySecondarySemantics.MENU_PANEL).assertExists()
        startEdgeReturn()
        composeTestRule.onRoot().performTouchInput { up() }
        composeTestRule.runOnIdle {
            assertEquals(0, localBacks)
            dispatcher.onBackPressed()
        }
        composeTestRule.onNodeWithTag(HistorySecondarySemantics.MENU_PANEL).assertDoesNotExist()
        history.assertExists()
        composeTestRule.runOnIdle {
            assertEquals(1, localBacks)
            assertEquals(1, pops)
            host.value = host.value.copy(historySecondary = HistorySecondaryUiState(query = "filter"))
        }
        startEdgeReturn()
        composeTestRule.onRoot().performTouchInput { up() }
        composeTestRule.runOnIdle {
            assertEquals("filter", host.value.historySecondary?.query)
            dispatcher.onBackPressed()
        }
        history.assertExists()
        composeTestRule.runOnIdle {
            assertEquals("", host.value.historySecondary?.query)
            assertEquals(1, pops)
        }
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).performClick()
        history.assertDoesNotExist()
        composeTestRule.runOnIdle {
            assertEquals(2, pops)
            assertEquals(listOf(FabRoute.HISTORY, FabRoute.HISTORY), opens)
            assertEquals(navigation, host.value.primaryNavigation)
            assertTrue(unexpected.isEmpty())
        }
    }

    private val copy = MainUiCopy()
    private val fallback = copy.text("返回原界面", "Return to original interface")
    private val retry = copy.text("重试连接", "Retry connection")
    private val dismiss = copy.text("知道了", "OK")

    private fun assertRecoveryAbsent() {
        composeTestRule.onNodeWithTag("host.recovery", useUnmergedTree = true).assertDoesNotExist()
        composeTestRule.onNodeWithText(fallback, useUnmergedTree = true).assertDoesNotExist()
        composeTestRule.onNodeWithText("Return to Views", useUnmergedTree = true).assertDoesNotExist()
    }

    @Test fun readyRootsHaveNoRecoveryButStaleHistoryDoesNotHideAnActualFailure() {
        val host = mutableStateOf(ComposeHostState())
        composeTestRule.setContent { ComposeMochiShell(host.value, {}) }
        for ((route, destination) in listOf(
            "overview" to PrimaryNavigationRoute.Home,
            "vocabulary" to PrimaryNavigationRoute.Vocabulary,
            "style" to PrimaryNavigationRoute.Styles(),
            "settings" to PrimaryNavigationRoute.Settings,
            "history" to PrimaryNavigationRoute.History(),
        )) {
            val ready = ComposeHostState(
                Issue14UiState(route = route, connection = ConnectionState.READY),
                PrimaryNavigationState(destination),
            )
            composeTestRule.runOnIdle { host.value = ready }
            assertRecoveryAbsent()
            val failed = ready.copy(hostError = "start", history = if (route == "history") ready.history
                else HistoryUiState(detail = HistoryDetailPhase.Loading("old")))
            composeTestRule.runOnIdle { host.value = failed }
            composeTestRule.onNodeWithText(retry).assertHasClickAction()
            composeTestRule.onNodeWithText(fallback).assertHasClickAction().assertIsEnabled()
        }
    }

    @Test fun connectingAndMigrationOnlyKeepTheirOwnActionsAndYieldToTheFab() {
        val connecting = ComposeHostState(Issue14UiState(connection = ConnectionState.CONNECTING))
        val host = mutableStateOf(connecting)
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent { ComposeMochiShell(host.value, { intents.add(it) }) }
        composeTestRule.onNodeWithText(copy.text("正在连接数据服务…", "Connecting to data service…"))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ProgressBarRangeInfo, ProgressBarRangeInfo.Indeterminate))
        composeTestRule.onNodeWithText(fallback).assertIsEnabled()
        composeTestRule.onNodeWithText(retry).assertDoesNotExist()
        val notice = ComposeHostState(migrationNotice = "Migration notice")
        composeTestRule.runOnIdle { host.value = notice.copy(primaryNavigation = notice.primaryNavigation.copy(fabMenuOpen = true)) }
        assertRecoveryAbsent()
        composeTestRule.onNodeWithText("Migration notice", useUnmergedTree = true).assertDoesNotExist()
        composeTestRule.runOnIdle { host.value = notice }
        composeTestRule.onNodeWithText("Migration notice").assertExists()
        composeTestRule.onNodeWithText(fallback).assertIsEnabled()
        composeTestRule.onNodeWithText(dismiss).performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.runOnIdle {
            assertEquals(1, intents.count { it == ComposeHostIntent.DismissMigrationNotice })
            host.value = notice.copy(migrationNotice = null)
        }
        assertRecoveryAbsent()
    }

    @Test fun terminalHostIgnoresRestoredForegroundAndOnlyOffersRollback() {
        val host = ComposeHostState(
            bridge = Issue14UiState(route = "history", connection = ConnectionState.FAILED),
            primaryNavigation = PrimaryNavigationState(PrimaryNavigationRoute.History(), fabMenuOpen = true),
            historySecondary = HistorySecondaryUiState(detailOpen = true),
            history = HistoryUiState(detail = HistoryDetailPhase.Loading("row")),
            hostError = "cleanup", migrationNotice = "Migration notice", recoveryClosed = true,
        )
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent { ComposeMochiShell(host, { intents.add(it) }) }
        composeTestRule.onNodeWithTag(HistorySemantics.DETAIL_SHEET, useUnmergedTree = true).assertDoesNotExist()
        composeTestRule.onNodeWithText(copy.text("无法继续，请返回原界面。", "Can't continue here. Return to the original interface.")).assertExists()
        composeTestRule.onNodeWithText(retry).assertDoesNotExist()
        composeTestRule.onNodeWithText(dismiss).assertDoesNotExist()
        composeTestRule.onNodeWithText(fallback).assertIsEnabled().performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.runOnIdle { assertEquals(listOf(ComposeHostIntent.ReturnToViews), intents) }
    }

    @Test fun explicitDeveloperRollbackStillDispatchesWithoutARecoveryNotice() {
        val host = ComposeHostState(Issue14UiState(route = "settings"), PrimaryNavigationState(PrimaryNavigationRoute.Settings))
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent { ComposeMochiShell(host, { intents.add(it) }) }
        assertRecoveryAbsent()
        composeTestRule.onNodeWithText("Developer").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithText("Debug renderer").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithText("Return to Views").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.runOnIdle { assertEquals(1, intents.count { it == ComposeHostIntent.ReturnToViews }) }
    }

    @Test fun backButtonRejectsCanceledOutsideAndMultiTouchThenAcceptsOneRelease() {
        var backs = 0
        composeTestRule.setContent {
            OpenLessTheme { OpenLessBackButton { backs++ } }
        }
        val back = composeTestRule.onNodeWithTag(NAVIGATION_BACK).assertHasClickAction()
        back.performTouchInput {
            down(center)
            moveTo(center + Offset(1f, 0f))
            cancel()
        }
        composeTestRule.runOnIdle { assertEquals(0, backs) }
        back.performTouchInput { click() }
        composeTestRule.runOnIdle { assertEquals(1, backs) }
        back.performTouchInput {
            down(center)
            moveTo(center + Offset(0f, height * 3f))
            up()
        }
        composeTestRule.runOnIdle { assertEquals(1, backs) }
        // No shell to consume the drag: returning inside must not re-arm Back.
        for (direction in listOf(Offset(1f, 0f), Offset(0f, 1f))) {
            back.performTouchInput {
                down(center)
                moveTo(center + direction * (width * .4f))
                moveTo(center, delayMillis = 400L)
                up()
            }
            composeTestRule.runOnIdle { assertEquals(1, backs) }
        }
        back.performTouchInput {
            down(0, center)
            down(1, center + Offset(2f, 0f))
            up(1)
            up(0)
        }
        composeTestRule.runOnIdle { assertEquals(1, backs) }
        back.performTouchInput {
            down(center)
            moveTo(center + Offset(1f, 0f))
            up()
        }
        composeTestRule.runOnIdle { assertEquals(2, backs) }
        back.performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.runOnIdle { assertEquals(3, backs) }
    }

    @Test fun nestedBackEdgeReversesThenAcceptsOneTapOrOneDrag() {
        val host = ComposeHostState(Issue14UiState(route = "settings"), PrimaryNavigationState(PrimaryNavigationRoute.Settings))
        lateinit var dispatcher: OnBackPressedDispatcher
        var touchSlop = 0f
        composeTestRule.setContent {
            touchSlop = LocalViewConfiguration.current.touchSlop
            dispatcher = checkNotNull(LocalView.current.findViewTreeOnBackPressedDispatcherOwner()).onBackPressedDispatcher
            ComposeMochiShell(host, {})
        }
        composeTestRule.onNodeWithText("Developer").performSemanticsAction(SemanticsActions.OnClick)
        val developer = composeTestRule.onNodeWithText("Debug renderer")
        val renderer = composeTestRule.onNodeWithText("Return to Views")
        developer.performClick()
        renderer.assertIsDisplayed()
        val back = composeTestRule.onNodeWithTag(NAVIGATION_BACK).assertHasClickAction()
        val root = composeTestRule.onRoot()
        val bounds = back.fetchSemanticsNode().boundsInRoot
        val start = Offset(bounds.left + bounds.width * .25f, bounds.center.y)
        assertTrue(start.x in 0f..with(composeTestRule.density) { 28.dp.toPx() })
        val dx = root.fetchSemanticsNode().size.width * .45f
        var dispatches = 0
        // Count dispatcher entries, not just visible pops: busy could mask a second click.
        val counter = object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                dispatches++
                isEnabled = false
                try { dispatcher.onBackPressed() } finally { isEnabled = true }
            }
        }
        composeTestRule.runOnIdle { dispatcher.addCallback(counter) }
        fun drag() {
            // The button translates. Keep all samples in the fixed stage coordinates.
            assertTrue(back.fetchSemanticsNode().boundsInRoot.contains(start))
            root.performTouchInput {
                down(start)
                moveTo(start + Offset(1f, 0f))
                moveTo(start + Offset(dx, 0f), delayMillis = 350L)
            }
            if (android.animation.ValueAnimator.areAnimatorsEnabled()) {
                assertEquals(bounds.left + dx, back.fetchSemanticsNode().positionInRoot.x, 1f)
            }
        }
        fun assertDeveloper(expected: Int) {
            renderer.assertDoesNotExist()
            developer.assertIsDisplayed()
            back.assertHasClickAction()
            composeTestRule.runOnIdle { assertEquals(expected, dispatches) }
        }
        try {
            drag()
            root.performTouchInput {
                moveTo(start + Offset(dx * .25f, 0f), delayMillis = 400L)
                moveTo(start, delayMillis = 400L)
                up()
            }
            renderer.assertIsDisplayed()
            assertEquals(bounds.left, back.fetchSemanticsNode().positionInRoot.x, .5f)
            composeTestRule.runOnIdle { assertEquals(0, dispatches) }

            // Only the stage sees both fingers: the second hits blank space on
            // the renderer page, well beyond the button's expanded touch target.
            val jitter = start - Offset(1f, 0f)
            val outside = start + Offset(dx, 0f)
            assertTrue(bounds.contains(jitter) && (jitter - start).getDistance() < touchSlop)
            assertTrue(root.fetchSemanticsNode().boundsInRoot.contains(outside))
            assertTrue(outside.x > bounds.right + bounds.width)
            root.performTouchInput {
                down(0, start)
                moveTo(jitter)
                down(1, outside)
                up(1)
                up(0)
            }
            renderer.assertIsDisplayed()
            assertEquals(bounds.left, back.fetchSemanticsNode().positionInRoot.x, .5f)
            composeTestRule.runOnIdle { assertEquals(0, dispatches) }
            root.performTouchInput { down(start); moveTo(jitter); up() }
            assertDeveloper(1)
            developer.performClick()
            renderer.assertIsDisplayed()
            drag()
            root.performTouchInput { up() }
            assertDeveloper(2)
        } finally {
            composeTestRule.runOnIdle { counter.remove() }
        }
    }

    @Test fun slightMovementOnBackPopsOnlyTheNestedRenderer() {
        val host = ComposeHostState(Issue14UiState(route = "settings"), PrimaryNavigationState(PrimaryNavigationRoute.Settings))
        composeTestRule.setContent { ComposeMochiShell(host, {}) }
        composeTestRule.onNodeWithText("Developer").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithText("Debug renderer").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithText("Return to Views").assertExists()
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).performTouchInput {
            down(center)
            moveTo(center + Offset(1f, 0f))
            up()
        }
        composeTestRule.onNodeWithText("Return to Views").assertDoesNotExist()
        composeTestRule.onNodeWithText("Debug renderer").assertHasClickAction()
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).assertHasClickAction()
    }

    @Test fun canceledEdgeAndCanceledKeyKeepNestedRendererThenBackPopsOnlyOneLevel() {
        lateinit var view: View
        val host = ComposeHostState(Issue14UiState(route = "settings"), PrimaryNavigationState(PrimaryNavigationRoute.Settings))
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent {
            view = LocalView.current
            ComposeMochiShell(host, { intents.add(it) })
        }
        composeTestRule.onNodeWithText("Return to Views").assertDoesNotExist()
        composeTestRule.onNodeWithText("Developer").performSemanticsAction(SemanticsActions.OnClick)
        composeTestRule.onNodeWithText("Debug renderer").performClick()
        composeTestRule.onNodeWithText("Return to Views").assertHasClickAction()
        composeTestRule.onRoot().performTouchInput {
            down(Offset(1f, height * .6f))
            moveTo(Offset(width * .7f, height * .6f), delayMillis = 300L)
            cancel()
        }
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).requestFocus()
        composeTestRule.runOnIdle {
            val up = KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER)
            view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
            view.dispatchKeyEvent(KeyEvent.changeFlags(up, KeyEvent.FLAG_CANCELED))
            view.dispatchKeyEvent(up)
        }
        composeTestRule.onNodeWithText("Return to Views").assertExists()
        composeTestRule.onRoot().performTouchInput {
            down(Offset(1f, height * .6f))
            moveTo(Offset(width * .65f, height * .6f), delayMillis = 350L)
            up()
        }
        composeTestRule.onNodeWithText("Debug renderer").assertExists()
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).performClick()
        composeTestRule.onNodeWithText("Developer").assertExists()
        composeTestRule.onNodeWithTag(NAVIGATION_BACK).assertDoesNotExist()
        composeTestRule.runOnIdle { assertEquals(false, ComposeHostIntent.ReturnToViews in intents) }
    }

    @Test fun secondaryHistoryModesRemoveRecoveryUntilDismissed() {
        val secondary = HistorySecondaryUiState()
        val base = ComposeHostState(historySecondary = secondary, hostError = "start")
        val host = mutableStateOf(base)
        composeTestRule.setContent { ComposeMochiShell(host.value, {}) }
        for (covered in listOf(
            secondary.copy(menuOpen = true),
            secondary.copy(liftedRecordId = "row"),
            secondary.copy(selection = secondary.selection.copy(isSelecting = true)),
            secondary.copy(detailOpen = true),
        )) {
            composeTestRule.onNodeWithText(fallback).assertIsEnabled()
            composeTestRule.runOnIdle { host.value = base.copy(historySecondary = covered) }
            assertRecoveryAbsent()
            composeTestRule.onNodeWithText(retry, useUnmergedTree = true).assertDoesNotExist()
            composeTestRule.runOnIdle { host.value = base }
        }
        composeTestRule.onNodeWithText(retry).assertIsEnabled()
    }

    @Test fun bothHistoryHostsKeepOneDismissibleSheet() {
        val base = ComposeHostState(
            Issue14UiState(route = "history", connection = ConnectionState.FAILED, lifecycle = LifecycleState.STARTED),
            PrimaryNavigationState(PrimaryNavigationRoute.History()), migrationNotice = "Migration notice",
        )
        val host = mutableStateOf(base)
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent { ComposeMochiShell(host.value, { intents.add(it) }) }
        for (secondary in listOf(null, HistorySecondaryUiState())) {
            composeTestRule.runOnIdle { host.value = base.copy(historySecondary = secondary) }
            composeTestRule.onNodeWithText(fallback).requestFocus()
            composeTestRule.runOnIdle {
                host.value = base.copy(historySecondary = secondary?.copy(detailOpen = true),
                    history = HistoryUiState(detail = HistoryDetailPhase.Loading("row")))
            }
            assertRecoveryAbsent()
            for (text in listOf(retry, dismiss, "Migration notice", copy.text("数据服务暂时不可用。", "Data service unavailable."))) {
                composeTestRule.onNodeWithText(text, useUnmergedTree = true).assertDoesNotExist()
            }
            composeTestRule.onNodeWithTag(HistorySemantics.DETAIL_SCRIM).performTouchInput { click(Offset(width / 2f, height / 12f)) }
            composeTestRule.runOnIdle {
                assertEquals(listOf(ComposeHostIntent.History(HistoryIntent.CloseDetail)), intents.filterIsInstance<ComposeHostIntent.History>())
                intents.clear()
                host.value = base.copy(historySecondary = secondary)
            }
            composeTestRule.onNodeWithTag(HistorySemantics.DETAIL_SHEET).assertDoesNotExist()
            composeTestRule.onNodeWithText("Migration notice").assertExists()
            composeTestRule.onNodeWithText(retry).performSemanticsAction(SemanticsActions.OnClick)
            composeTestRule.onNodeWithText(dismiss).performSemanticsAction(SemanticsActions.OnClick)
            composeTestRule.onNodeWithText(fallback).performSemanticsAction(SemanticsActions.OnClick)
            composeTestRule.runOnIdle {
                assertEquals(listOf(ComposeHostIntent.Retry, ComposeHostIntent.DismissMigrationNotice, ComposeHostIntent.ReturnToViews),
                    intents.filter { it == ComposeHostIntent.Retry || it == ComposeHostIntent.DismissMigrationNotice || it == ComposeHostIntent.ReturnToViews })
                intents.clear()
            }
        }
    }
}
