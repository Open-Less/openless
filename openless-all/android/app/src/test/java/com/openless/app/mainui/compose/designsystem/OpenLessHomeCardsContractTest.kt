package com.openless.app.mainui.compose.designsystem

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * P01 lower-half visual chain: mounted HomeRoute -> OpenLess design-system component ->
 * adapter call -> pinned fork declaration. Static source proof only; build, rendering
 * and device behavior stay outside this check.
 */
class OpenLessHomeCardsContractTest {
    private val root = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
        .first { it.resolve("app/build.gradle.kts").isFile }
    private val compose = root.resolve("app/src/main/java/com/openless/app/mainui/compose")
    private val adapter = root.resolve(
        "mochi-adapter/src/main/java/com/openless/app/mainui/compose/designsystem/mochi/HomeControls.kt",
    )

    private fun String.requireParts(vararg parts: String) {
        parts.forEach { assertTrue("Missing: $it", contains(it)) }
    }

    @Test
    fun overviewStatisticsAndShortcutCardsUseOpenLessComponentsThroughTheAdapter() {
        val cards = compose.resolve("designsystem/OpenLessHomeCards.kt").readText()
        cards.requireParts(
            "fun OpenLessStatisticsCard(",
            "fun OpenLessHomeShortcutCard(",
            "fun OpenLessEmptyState(",
            "fun OpenLessGlyph(",
            "HomeListCard(",
            "HomeCounterText(",
            "HomeEmptyState(",
            "HomeGlyph(",
            "statistic.value",
            "format = ::formatOpenLessStatistic",
        )
        assertFalse(cards.contains("ui.feice.mochi"))
        assertFalse(cards.contains("MochiListCard("))

        val route = compose.resolve("routes/home/HomeRoute.kt").readText()
        route.requireParts(
            "OpenLessStatisticsCard(",
            "OpenLessHomeShortcutCard(",
            "OpenLessEmptyState(",
            "OpenLessGlyph(",
        )
        assertFalse(route.contains("ui.feice.mochi"))
        assertFalse(route.contains("designsystem.mochi."))

        val fork = adapter.readText()
        fork.requireParts(
            "import ui.feice.mochi.list.MochiListCard",
            "MochiListCard(",
            "import ui.feice.mochi.effect.content.MochiCounterText",
            "MochiCounterText(",
            "import ui.feice.mochi.basic.MochiEmptyState",
            "MochiEmptyState(",
            "import ui.feice.mochi.icons.MochiLucideIcon",
            "MochiLucideIcon(",
        )
    }

    @Test
    fun statisticsCardKeepsCounterAndEmptyGlyphChannelsSeparate() {
        val cards = compose.resolve("designsystem/OpenLessHomeCards.kt").readText()
        val stats = cards.substringAfter("fun OpenLessStatisticsCard(").substringBefore("private fun StatisticColumn(")
        assertTrue(stats.contains("statistics.forEach"))
        assertTrue(stats.contains("Modifier.weight(1f)"))
        assertTrue(stats.contains("HomeListCard("))
        val column = cards.substringAfter("private fun StatisticColumn(").substringBefore("fun OpenLessHomeShortcutCard(")
        column.requireParts(
            "statistic.loading",
            "value != null -> HomeCounterText(",
            "\"—\"",
            "contentDescription = \"暂无数据\"",
            "BasicText(statistic.unit",
        )
    }

    @Test
    fun statisticsUseLocalWireframeStylesAndNeverBorrowTheCommaBaseline() {
        val cards = compose.resolve("designsystem/OpenLessHomeCards.kt").readText()
        val styles = cards.substringAfter("private fun statisticValueStyle(")
            .substringBefore("fun OpenLessStatisticsCard(")
        styles.requireParts(
            "fontSize = 24.sp", "fontWeight = FontWeight.Bold", "lineHeight = 1.1.em",
            "letterSpacing = (-0.025).em", "fontFeatureSettings = \"tnum\"", "textMotion = TextMotion.Animated",
            "fontSize = 12.5.sp", "fontWeight = FontWeight.Medium", "tokens.colors.contentSecondary",
        )
        val column = cards.substringAfter("private fun StatisticColumn(").substringBefore("private object ShortcutBounce")
        column.requireParts(
            "rememberTextMeasurer().measure(\"0\", valueStyle, maxLines = 1)",
            "digit.firstBaseline.roundToInt()", "digit.size.height", "unit[FirstBaseline]",
            "value[FirstBaseline]", "style = valueStyle.copy(color = tokens.colors.contentTertiary)",
            "style = caption", "maxLines = 1, softWrap = false", "3.dp.roundToPx()",
        )
        assertFalse(column.contains("Alignment.Bottom"))
        assertFalse(column.contains(".clickable("))
        assertFalse(column.contains("pointerInput("))
    }
}
