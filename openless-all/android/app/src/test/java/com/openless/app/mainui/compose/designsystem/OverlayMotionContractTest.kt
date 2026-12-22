package com.openless.app.mainui.compose.designsystem

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OverlayMotionContractTest {
    private val app = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
        .first { it.resolve("app/build.gradle.kts").isFile }
        .resolve("app/src/main/java/com/openless/app")

    @Test
    fun attachedFaceObservesMotionBeforeItsOwnOverrideAndThemesTheBoundControl() {
        val source = app.resolve("ComposeOverlayBall.kt").readText().replace("\r\n", "\n")
        assertTrue(source.lines().contains("import com.openless.app.mainui.compose.designsystem.currentReducedMotion"))
        assertFalse(source.contains("ValueAnimator"))
        val ball = source.substringAfter("internal class ComposeOverlayBall(", "").substringBefore("\n}", "")
        val initializer = ball.substringAfter("override val face = ComposeView(context)", "")
            .substringAfter("\n    init {", "").substringBefore("\n    }", "")
        assertEquals(1, ball.split("face.setContent").size - 1)
        val content = initializer.substringAfter("\n        face.setContent {\n", "").substringBefore("\n        }", "")
            .trimIndent()

        // Reading below the theme would see its own true override and miss recovery from zero.
        assertTrue(content.startsWith("val reduced = currentReducedMotion()\nval binding = buttonBinding\n"))
        assertEquals(1, content.split("currentReducedMotion()").size - 1)
        assertEquals(1, content.split("OpenLessTheme(").size - 1)
        assertEquals(1, content.split("OpenLessOverlayControl(").size - 1)
        val theme = content.lines().dropWhile { !it.startsWith("val appearance =") }
        assertEquals(
            """
            val appearance = OpenLessAppearance(dark = isSystemInDarkTheme(),
                accessibility = OpenLessAccessibilityPreferences(reduceMotion = reduced))
            OpenLessTheme(OpenLessMochiAdapter.tokens(appearance, backdropAvailable = false)) {
                OpenLessOverlayControl(
            """.trimIndent(),
            theme.takeWhile { !it.startsWith("        label =") }.joinToString("\n"),
        )
        assertTrue(content.endsWith("""
                    onExpand = binding.onExpand,
                    onCollapse = binding.onCollapse,
                    onClick = binding.onClick,
                )
            }
        """.trimIndent()))
    }

    @Test
    fun overlayPanelAndButtonUseTheWindowMotionTokens() {
        val control = app.resolve("mainui/compose/designsystem/OpenLessOverlayControl.kt")
            .readText().replace("\r\n", "\n")
            .substringAfter("internal fun OpenLessOverlayControl(", "").substringBefore("\n}", "")
        assertTrue(control.contains("val tokens = OpenLessTheme.tokens"))
        assertTrue(control.contains("animateFloatAsState(target, tween(tokens.motion.panelMillis,"))
        assertTrue(control.contains("val progress = if (tokens.motion.reduced) target else animated"))
        val button = control.substringAfter("key(onClick) {", "").substringAfter("MochiIconAction(", "")
            .substringBefore("\n                ) {", "")
        assertTrue(button.contains("palette = ActionPalette("))
        assertTrue(button.contains("colors.isFlat || tokens.motion.reduced),"))
        assertTrue(button.contains("onClick = onClick,"))
    }
}
