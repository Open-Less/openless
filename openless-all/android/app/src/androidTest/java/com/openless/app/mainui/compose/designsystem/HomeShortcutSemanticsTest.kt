package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.overview.OverviewShortcutDestination
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.routes.home.HomeRoute
import com.openless.app.mainui.compose.routes.home.HomeRouteSemantics
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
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
