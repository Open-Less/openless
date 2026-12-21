package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextMotion
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.routes.home.HomeRoute
import com.openless.app.mainui.compose.routes.home.HomeRouteSemantics
import kotlin.math.abs
import kotlin.math.roundToInt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class HomeStatisticsTypographyTest {
    @get:Rule
    val rule = createComposeRule()

    private val count = mutableStateOf<Long?>(null)
    private val compact = mutableStateOf(false)
    private lateinit var reference: Map<Char, TextLayoutResult>
    private var gap = 0

    private fun mount(direction: LayoutDirection? = null, animate: Boolean = false) {
        rule.setContent {
            BoxWithConstraints {
                val narrow = compact.value
                val density = Density(minOf(2.625f, constraints.maxWidth / 393f), if (narrow) 1.5f else 1f)
                CompositionLocalProvider(
                    LocalDensity provides density,
                    LocalLayoutDirection provides (direction ?: if (narrow) LayoutDirection.Rtl else LayoutDirection.Ltr),
                ) {
                    val appearance = OpenLessAppearance(narrow, OpenLessAccessibilityPreferences(reduceMotion = narrow && !animate))
                    OpenLessTheme(OpenLessTokens.from(appearance)) {
                        // Independent layout oracle, not an alignment line published by the card.
                        val measurer = rememberTextMeasurer(cacheSize = 16)
                        val style = TextStyle(
                            fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Bold, fontSize = 24.sp,
                            lineHeight = 1.1.em, letterSpacing = (-0.025).em,
                            fontFeatureSettings = "tnum", textMotion = TextMotion.Animated,
                        )
                        val glyphs = "0123456789,…—".associateWith { measurer.measure(it.toString(), style, maxLines = 1) }
                        SideEffect {
                            reference = glyphs
                            gap = with(density) { 3.dp.roundToPx() }
                        }
                        val loading = count.value == null
                        OpenLessStatisticsCard(
                            listOf(
                                OpenLessStatistic("输入总字数", unit = "字", loading = loading),
                                OpenLessStatistic("累计记录", count.value, "条", loading),
                                OpenLessStatistic("节省时间", unit = "分钟", loading = loading),
                            ),
                            onClick = {},
                            // P01 and a narrow viewport, less the host's two 16dp margins.
                            modifier = Modifier.width(if (narrow) 288.dp else 361.dp),
                        )
                    }
                }
            }
        }
    }

    private fun text(label: String) = rule.onNodeWithText(label, useUnmergedTree = true)

    private fun caption(label: String, unit: Boolean = false): TextLayoutResult {
        val results = mutableListOf<TextLayoutResult>()
        text(label).performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(results) }
        return results.single().also {
            assertEquals(12.5.sp, it.layoutInput.style.fontSize)
            assertEquals(FontWeight.Medium, it.layoutInput.style.fontWeight)
            assertFalse(it.hasVisualOverflow)
            if (unit) assertEquals(1, it.lineCount)
        }
    }

    private fun unitBaseline(label: String): Float {
        val layout = caption(label, unit = true)
        return text(label).fetchSemanticsNode().boundsInRoot.top + layout.firstBaseline
    }

    private fun checkPair(value: Rect, unit: String, glyph: Char, grouped: Boolean = false) {
        val unitBox = text(unit).fetchSemanticsNode().boundsInRoot
        val metric = reference.getValue(glyph)
        val slotHeight = if (glyph.isDigit()) reference.getValue('0').size.height else metric.size.height
        val rowHeight = if (grouped) maxOf(slotHeight, reference.getValue(',').size.height) else slotHeight
        assertEquals(rowHeight.toFloat(), value.height, 1f)
        val glyphTop = value.top + ((rowHeight - slotHeight) / 2f).roundToInt()
        assertEquals(glyphTop + metric.firstBaseline, unitBaseline(unit), 1f)
        val distance = if (compact.value) value.left - unitBox.right else unitBox.left - value.right
        assertEquals(gap.toFloat(), distance, 1f)
    }

    @Test
    fun loadingThenPureDigitsAndMissingValuesShareActualUnitBaselines() {
        mount()
        val loading = rule.onAllNodesWithContentDescription("正在加载", useUnmergedTree = true)
            .fetchSemanticsNodes().sortedBy { it.boundsInRoot.left }
        assertEquals(3, loading.size)
        listOf("字", "条", "分钟").forEachIndexed { i, unit -> checkPair(loading[i].boundsInRoot, unit, '…') }
        rule.runOnIdle { count.value = 7L }
        val missing = rule.onAllNodesWithContentDescription("暂无数据", useUnmergedTree = true)
            .fetchSemanticsNodes().sortedBy { it.boundsInRoot.left }
        assertEquals(2, missing.size)
        checkPair(missing.first().boundsInRoot, "字", '—')
        checkPair(missing.last().boundsInRoot, "分钟", '—')
        for (narrow in listOf(false, true)) {
            rule.runOnIdle { compact.value = narrow }
            val lines = caption("输入总字数").lineCount
            if (narrow) assertTrue(lines > 1)
            caption("累计记录")
            caption("节省时间")
            val digit = text("7").fetchSemanticsNode().boundsInRoot
            val digits = ('0'..'9').map { reference.getValue(it) }
            assertEquals(1, digits.map { it.firstBaseline.roundToInt() }.distinct().size)
            assertEquals(digits.maxOf { it.size.width }.toFloat(), digit.width, 1f)
            checkPair(digit, "条", '7')
            assertEquals(unitBaseline("条"), unitBaseline("字"), 1f)
            assertEquals(unitBaseline("条"), unitBaseline("分钟"), 1f)
        }
    }

    @Test
    fun groupingAndRetirementKeepTheSameWheelAndStableUnitLine() {
        count.value = 999L
        mount()
        val initial = text("999").fetchSemanticsNode()
        val slot = ('0'..'9').maxOf { reference.getValue(it).size.width }

        // StatisticGroups owns the full text. Its unmerged children are the fork's counter Rows.
        // In this single-line LTR fixture only the low triad reaches the unit-side edge;
        // the entering/retiring prefix lies to its left and unused groups have zero width.
        fun lowTriadHostId(number: SemanticsNode): Int = rule.runOnIdle {
            val right = number.boundsInRoot.right
            val hosts = number.children.filter { child ->
                val box = child.boundsInRoot
                child.size.width > 0 && box.width > 0f && box.height > 0f && abs(box.right - right) < 0.01f
            }
            assertEquals("Expected one unit-side counter Row", 1, hosts.size)
            val host = hosts.single()
            assertEquals("Three persistent digit slots", 3 * slot, host.size.width)
            host.id
        }

        val initialHostId = lowTriadHostId(initial)
        val baseline = unitBaseline("条")
        checkPair(initial.boundsInRoot, "条", '9')
        rule.mainClock.autoAdvance = false
        for ((next, formatted) in listOf(1000L to "1,000", 999L to "999")) {
            rule.runOnIdle { count.value = next }
            rule.mainClock.advanceTimeBy(80L)
            val changing = text(formatted).fetchSemanticsNode()
            assertEquals(initial.id, changing.id)
            assertEquals("Low triad during transition to $formatted", initialHostId, lowTriadHostId(changing))
            assertEquals(baseline, unitBaseline("条"), 1f)
            assertEquals(gap.toFloat(), text("条").fetchSemanticsNode().boundsInRoot.left - changing.boundsInRoot.right, 1f)
            rule.mainClock.advanceTimeBy(2000L)
            val settledNumber = text(formatted).fetchSemanticsNode()
            assertEquals(initial.id, settledNumber.id)
            assertEquals("Low triad after settling at $formatted", initialHostId, lowTriadHostId(settledNumber))
            val settled = settledNumber.boundsInRoot
            val width = formatted.sumOf { if (it == ',') reference.getValue(it).size.width else slot }
            assertEquals(width.toFloat(), settled.width, 1f)
            checkPair(settled, "条", formatted.first(), grouped = ',' in formatted)
        }
    }

    @Test
    fun narrowLargeRtlGroupingReservesTheUnitBetweenItsNeighbors() {
        compact.value = true
        count.value = 999L
        mount()
        val baseline = unitBaseline("条")
        rule.runOnIdle { count.value = 1000L }
        val counter = text("1,000").fetchSemanticsNode().boundsInRoot
        val unit = text("条").fetchSemanticsNode().boundsInRoot
        assertEquals(gap.toFloat(), counter.left - unit.right, 1f)
        assertEquals(baseline, unitBaseline("条"), 1f)
        assertTrue(counter.right < text("字").fetchSemanticsNode().boundsInRoot.left)
        val leftDash = rule.onAllNodesWithContentDescription("暂无数据", useUnmergedTree = true)
            .fetchSemanticsNodes().minBy { it.boundsInRoot.left }.boundsInRoot
        assertTrue(leftDash.right < unit.left)
        unitBaseline("分钟")
    }

    @Test
    fun narrowMaximumAndRetiringGroupsStayInsideLtrColumns() = checkColumnWidths(LayoutDirection.Ltr)

    @Test
    fun narrowMaximumAndRetiringGroupsStayInsideRtlColumns() = checkColumnWidths(LayoutDirection.Rtl)

    private fun checkColumnWidths(direction: LayoutDirection) {
        compact.value = true
        count.value = 999L
        mount(direction, animate = true)
        rule.mainClock.autoAdvance = false
        val maximum = 1_000_000_000L to "1,000,000,000"
        val thousand = 1000L to "1,000"
        for ((next, target) in listOf(thousand, maximum, 999_999_999L to "999,999,999", maximum, thousand, 999L to "999")) {
            rule.runOnIdle { count.value = next }
            for (elapsed in listOf(32L, 80L, 2000L)) {
                rule.mainClock.advanceTimeBy(elapsed)
                // Each label is measured at the exact allocated column width, including Row rounding.
                fun bounds(label: String) = text(label).fetchSemanticsNode().boundsInRoot
                fun inside(column: Rect, box: Rect) {
                    assertTrue("$target $direction: $box outside $column", box.width > 0 && box.height > 0 &&
                        box.left >= column.left - 0.01f && box.right <= column.right + 0.01f)
                }
                val middle = bounds("累计记录")
                val counter = text(target).fetchSemanticsNode()
                val unit = bounds("条")
                inside(middle, counter.boundsInRoot)
                inside(middle, unit)
                // Check the unscaled container too: clipping a too-wide row is not a fit.
                assertEquals(counter.size.width.toFloat(), counter.boundsInRoot.width, 0.01f)
                assertEquals(text("条").fetchSemanticsNode().size.width.toFloat(), unit.width, 0.01f)
                val wheels = counter.children.filter { it.size.width > 0 }
                assertTrue(wheels.isNotEmpty())
                wheels.forEach { inside(counter.boundsInRoot, it.boundsInRoot) }
                val distance = if (direction == LayoutDirection.Ltr) unit.left - counter.boundsInRoot.right
                    else counter.boundsInRoot.left - unit.right
                assertEquals(gap.toFloat(), distance, 1f)
                val neighbors = listOf(bounds("输入总字数"), bounds("节省时间")).sortedBy { it.left }
                val dashes = rule.onAllNodesWithContentDescription("暂无数据", useUnmergedTree = true)
                    .fetchSemanticsNodes().map { it.boundsInRoot }.sortedBy { it.left }
                assertEquals(2, dashes.size)
                neighbors.forEachIndexed { i, column -> inside(column, dashes[i]) }
                inside(bounds("输入总字数"), bounds("字"))
                inside(bounds("节省时间"), bounds("分钟"))
                if (elapsed == 2000L) {
                    val slot = ('0'..'9').maxOf { reference.getValue(it).size.width }
                    val natural = target.sumOf { if (it == ',') reference.getValue(it).size.width else slot }
                    assertEquals(natural, wheels.sumOf { it.size.width })
                    assertTrue(wheels.sumOf { it.boundsInRoot.width.toDouble() } >= natural * 0.5)
                    if (next == maximum.first) assertTrue(counter.boundsInRoot.height > reference.getValue('0').size.height)
                    unitBaseline("条")
                }
            }
        }
    }

    @Test
    fun routeDispatchesOnceAfterCancellationAndReplacesStatisticsOnFirstUse() {
        val history = mutableStateOf<OverviewHistoryState>(OverviewHistoryState.Loading)
        val intents = mutableListOf<OverviewIntent>()
        rule.setContent {
            OpenLessTheme { HomeRoute(OverviewUiState(history = history.value), onIntent = { intents.add(it) }) }
        }
        val card = rule.onNodeWithTag(HomeRouteSemantics.STATISTICS_CARD).performScrollTo().assertHasClickAction()
        text("分钟").performTouchInput { down(center); cancel() }
        rule.runOnIdle { assertTrue(intents.isEmpty()) }
        text("分钟").performTouchInput { click() }
        rule.runOnIdle {
            assertEquals(listOf(OverviewIntent.OpenHistory), intents)
            history.value = OverviewHistoryState.Loaded(7)
        }
        text("7").performTouchInput { click() }
        rule.runOnIdle {
            assertEquals(List(2) { OverviewIntent.OpenHistory }, intents)
            history.value = OverviewHistoryState.Loaded(0)
        }
        card.assertDoesNotExist()
        rule.onNodeWithTag(HomeRouteSemantics.STATISTICS_EMPTY).assertExists()
    }
}
