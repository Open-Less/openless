package com.openless.app.mainui.compose.designsystem

import android.view.KeyEvent
import android.view.View
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.designsystem.mochi.PosterPageControl
import com.openless.app.mainui.compose.history.HistoryDetailPhase
import com.openless.app.mainui.compose.history.HistoryIntent
import com.openless.app.mainui.compose.history.HistorySemantics
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.host.ComposeHostIntent
import com.openless.app.mainui.compose.host.ComposeHostState
import com.openless.app.mainui.compose.host.ComposeMochiShell
import com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryUiState
import org.junit.Assert.assertEquals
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
        composeTestRule.onNodeWithText("Back").assertExists()
        tester.emulateSavedInstanceStateRestore()
        composeTestRule.onNodeWithText("Back").assertExists()
        composeTestRule.runOnIdle { host = ComposeHostState() }
        tester.emulateSavedInstanceStateRestore()
        composeTestRule.onNodeWithTag("home.route").assertExists()
        composeTestRule.onNodeWithTag("home.brand").assertExists()
        composeTestRule.onNodeWithTag("home.hero").assertExists()
        composeTestRule.onNodeWithText("Back").assertDoesNotExist()
    }

    @Test fun homePosterDirectSelectionAndCancellationKeepTheNextCardStill() = homePosters(LayoutDirection.Ltr)
    @Test fun homePosterSelectionMirrorsInRtl() = homePosters(LayoutDirection.Rtl)

    private fun homePosters(direction: LayoutDirection) {
        composeTestRule.setContent {
            OpenLessTheme {
                CompositionLocalProvider(LocalLayoutDirection provides direction) {
                    com.openless.app.mainui.compose.routes.home.HomeRoute(
                        com.openless.app.mainui.compose.overview.OverviewUiState(), {},
                    )
                }
            }
        }
        fun historyY() = composeTestRule.onNodeWithTag("home.history.card").fetchSemanticsNode().positionInRoot.y
        val origin = historyY()
        val dots = composeTestRule.onNodeWithTag("home.hero.pages")
        fun physical(fraction: Float) = if (direction == LayoutDirection.Rtl) 1f - fraction else fraction
        fun assertPoster(title: String) {
            composeTestRule.onNodeWithContentDescription(title).assertIsSelected()
            composeTestRule.onNodeWithText(title, useUnmergedTree = true).assertExists()
            assertEquals(origin, historyY(), 0f)
        }
        for ((fraction, title) in listOf(0.76f to "端到端加密云同步", 0.5f to "按场景切换表达风格", 0.24f to "按住说话，松手即写")) {
            dots.performTouchInput { click(Offset(width * physical(fraction), height / 2f)) }
            assertPoster(title)
        }
        dots.performTouchInput { down(center); cancel() }
        assertPoster("按住说话，松手即写")
        composeTestRule.onNodeWithTag("home.hero.stage").performClick()
        assertPoster("按场景切换表达风格")
        dots.performTouchInput {
            down(center)
            moveTo(center + Offset(1f, 0f), delayMillis = 360L) // consumed, no index change
            moveTo(Offset(width * physical(0.76f), center.y))
            up()
        }
        assertPoster("端到端加密云同步")
    }

    @Test fun homePosterScrubCommitsOnceOnlyOnAnOwnedRelease() {
        val commits = mutableListOf<Int>()
        var intercept = false
        composeTestRule.setContent {
            OpenLessTheme {
                CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                    Box(Modifier.pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) {
                                val change = awaitPointerEvent().changes.singleOrNull() ?: continue
                                if (intercept && change.previousPressed && change.pressed) change.consume()
                            }
                        }
                    }) {
                        val tokens = OpenLessTheme.tokens
                        PosterPageControl(rememberPagerState { 3 }, Modifier.testTag("scrub"), tokens.spacing.touchTarget,
                            tokens.colors.contentPrimary, tokens.colors.contentTertiary, tokens.colors.surfaceMuted) { commits.add(it) }
                    }
                }
            }
        }
        val dots = composeTestRule.onNodeWithTag("scrub")
        dots.performTouchInput {
            down(center); moveTo(Offset(width * 0.76f, center.y)); moveTo(center); up()
            down(center); down(1, center + Offset(2f, 0f)); up(1); up()
            down(center); moveTo(Offset(width * 0.76f, center.y), delayMillis = 360L); cancel()
            down(center); moveTo(Offset(width * 0.76f, center.y), delayMillis = 360L)
            moveTo(Offset(-1f, center.y)); moveTo(center); up()
        }
        composeTestRule.runOnIdle { assertEquals(emptyList<Int>(), commits); intercept = true }
        dots.performTouchInput { down(center); moveTo(center + Offset(1f, 0f)); up() }
        composeTestRule.runOnIdle { assertEquals(emptyList<Int>(), commits); intercept = false }
        dots.performTouchInput {
            val first = Offset(width * 0.24f, center.y)
            down(first); moveTo(first + Offset(1f, 0f), delayMillis = 360L)
            moveTo(center); moveTo(Offset(width * 0.76f, center.y))
        }
        composeTestRule.runOnIdle { assertEquals(emptyList<Int>(), commits) }
        dots.performTouchInput { up() }
        composeTestRule.runOnIdle { assertEquals(listOf(2), commits) }
    }

    @Test fun bothHistoryHostsKeepOneDismissibleSheet() {
        val base = ComposeHostState(Issue14UiState(route = "history"), PrimaryNavigationState(PrimaryNavigationRoute.History()))
        val host = mutableStateOf(base)
        val intents = mutableListOf<ComposeHostIntent>()
        composeTestRule.setContent { ComposeMochiShell(host.value, { intents.add(it) }) }
        for (secondary in listOf(null, HistorySecondaryUiState())) {
            composeTestRule.runOnIdle {
                host.value = base.copy(historySecondary = secondary?.copy(detailOpen = true),
                    history = HistoryUiState(detail = HistoryDetailPhase.Loading("row")))
            }
            composeTestRule.onNodeWithTag(HistorySemantics.DETAIL_SCRIM).performTouchInput { click(Offset(width / 2f, height / 12f)) }
            composeTestRule.runOnIdle {
                assertEquals(listOf(ComposeHostIntent.History(HistoryIntent.CloseDetail)), intents.filterIsInstance<ComposeHostIntent.History>())
                intents.clear()
                host.value = base.copy(historySecondary = secondary)
            }
            composeTestRule.onNodeWithTag(HistorySemantics.DETAIL_SHEET).assertDoesNotExist()
        }
    }
}
