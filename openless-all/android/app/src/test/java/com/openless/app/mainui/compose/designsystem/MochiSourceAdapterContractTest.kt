package com.openless.app.mainui.compose.designsystem

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MochiSourceAdapterContractTest {
    private val root = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
        .first { it.resolve("app/build.gradle.kts").isFile }
    private val compose = root.resolve("app/src/main/java/com/openless/app/mainui/compose")
    private val design = compose.resolve("designsystem")
    private val api = design.resolve("OpenLessDesignSystem.kt").readText()
    private val controls = design.resolve("mochi/MochiControls.kt").readText()
    private val text = design.resolve("mochi/MochiMeasuredText.kt").readText()

    private fun String.requireParts(vararg parts: String) {
        parts.forEach { assertTrue("Missing: $it", contains(it)) }
    }

    @Test
    fun productionControlsUseMeasuredLabelsWithoutReplacingCustomSlotsOrEditor() {
        compose.resolve("host/ComposeMochiShell.kt").readText().requireParts("SettingsRoute(", "GlobalDockAndFab(")
        compose.resolve("routes/settings/SettingsRoute.kt").readText().requireParts(
            "OpenLessSearchField(", "OpenLessSemanticButton(", "Save settings", "busy = state.feedback",
        )
        compose.resolve("components/dock/GlobalDock.kt").readText().requireParts("GlobalNavigationFab(")
        compose.resolve("components/fab/GlobalNavigationFab.kt").readText().requireParts(
            "OpenLessSemanticButton(", "content = {", "OpenLessFloatingActionButton(",
        )
        val button = api.substringAfter("fun OpenLessSemanticButton(").substringBefore("fun OpenLessSearchField(")
        button.requireParts("RowScope.()", "MochiButtonContent(label, state, content)", "tokens.spacing.touchTarget",
            "state.focused", "state.error", "state.stateDescription", ".mochiAction(state, tokens.shapes.control, onClick)")
        val label = controls.substringAfter("fun MochiButtonContent(").substringBefore("fun MochiSearchDecoration(")
        label.substringBefore("MochiMeasuredText(").requireParts("if (content != null)", "Row(content = content)", "return")
        label.requireParts("MochiMeasuredText(", "text = label", "tokens.colors.disabledContent")
        val editor = api.substringAfter("fun OpenLessSearchField(").substringBefore("fun OpenLessFloatingActionButton(")
        editor.requireParts("BasicTextField(", "value = query", "enabled = enabled", "onValueChange = onQueryChange",
            "modifier = modifier", "tokens.spacing.searchBar", "this.contentDescription = contentDescription",
            "MochiSearchDecoration(query, placeholder, field)")
        val hint = controls.substringAfter("fun MochiSearchDecoration(")
        hint.requireParts("Alignment.CenterStart", "if (query.isEmpty())", "MochiMeasuredText(", "text = placeholder",
            "clearAndSetSemantics", "field()")
        assertEquals(1, hint.split("field()").size - 1)
        text.requireParts("BasicText(", "autoSize = autoSize", "MochiScaleAutoSize(minFontSize",
            "performLayout(constraints, text, maxFontSize)", "minResult.hasAutoSizeOverflow",
            "while (low <= high)", "isLineEllipsized(line)", "TextOverflow.Ellipsis", "0.80f")
    }

    @Test
    fun actionsShareOneGuardedClickAndRespectMotionAndSemantics() {
        val actions = api.substringAfter("fun OpenLessSemanticButton(").substringBefore("fun OpenLessGlassSurface(")
        assertFalse(actions.contains(".clickable("))
        actions.substringAfter("fun OpenLessFloatingActionButton(").requireParts(
            "BoxScope.()", "content = content", "tokens.spacing.fab", ".mochiAction(state, CircleShape, onClick)",
            "this.contentDescription = contentDescription",
        )
        assertEquals(1, controls.split(".clickable(").size - 1)
        controls.requireParts("state.enabled && !state.busy", "enabled = enabled", "if (enabled) onClick()",
            "interactionSource = interactions", "interactions.collectIsPressedAsState()", "pressed.value",
            "!tokens.motion.reduced", "!tokens.colors.isFlat", "Role.Button", "selected = state.selected",
            "if (!enabled) disabled()", "ProgressBarRangeInfo.Indeterminate")
        assertFalse(controls.contains("rememberInfiniteTransition"))
    }

    @Test
    fun pinnedSubsetStaysInternalAndCarriesDistributionNotices() {
        val resources = root.resolve("app/src/main/resources/META-INF/openless-mochi")
        resources.resolve("LICENSE.txt").readText().requireParts("Apache License", "END OF TERMS AND CONDITIONS")
        val notice = resources.resolve("NOTICE.txt").readText()
        val ledger = root.resolve("docs/mochi/SOURCE_ADAPTER.md").readText()
        listOf(OpenLessMochiAdapter.PINNED_SOURCE_REVISION,
            "25ee6810336be2bab00d489fed078b41e8ddfd10  mochi-compose/src/main/java/ui/feice/mochi/basic/Text.kt",
            "b26c3566be26acdefbd373984537e714bd6406fd  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiButtonDefaults.kt",
            "53c23f39dfd3b566daac66ea495e75564477bea8  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiButton.kt",
            "74701a0cfea4dab805f97abeda0948f212c86882  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiSearchBar.kt",
            "51ac41bf754c73f231b1fc337034f72af1c691aa  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiFloatingActionButton.kt",
        ).forEach { entry ->
            notice.requireParts(entry)
            ledger.requireParts(entry)
        }
        listOf(text, controls, notice).forEach {
            it.requireParts("Copyright 2026, mochi-compose contributors", "SPDX-License-Identifier: Apache-2.0",
                "Modified by OpenLess")
        }
        for (source in listOf(text, controls)) {
            assertFalse(source.lineSequence().any { it.startsWith("fun ") || it.startsWith("public ") })
            assertFalse(source.lineSequence().filter { it.startsWith("import ") }.any {
                !it.startsWith("import androidx.compose.") && !it.startsWith("import kotlin.math.") &&
                    !it.startsWith("import com.openless.app.mainui.compose.designsystem.")
            })
        }
        compose.walkTopDown().onEnter { it != design }.filter { it.extension == "kt" }.forEach {
            assertFalse(it.path, it.readText().contains("designsystem.mochi."))
        }
    }
}
