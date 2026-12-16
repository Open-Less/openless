package com.openless.app.mainui.compose.mochi

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.isRegularFile
import kotlin.io.path.readText
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MochiAdapterBoundaryContractTest {
    private val repoRoot: Path = locateAndroidRoot(Path.of(System.getProperty("user.dir")))

    private fun locateAndroidRoot(start: Path): Path {
        var current: Path? = start.toAbsolutePath().normalize()
        while (current != null) {
            val candidate = checkNotNull(current)
            if (candidate.resolve("app/build.gradle.kts").isRegularFile() &&
                candidate.resolve("docs/mochi/COMPATIBILITY.md").isRegularFile()
            ) return candidate
            current = candidate.parent
        }
        return start.toAbsolutePath().normalize()
    }

    @Test
    fun featureSourcesDoNotImportMochiOrThirdPartyUiPackages() {
        val featureRoot = repoRoot.resolve("app/src/main/java/com/openless/app/mainui/compose")
        assertTrue("feature source root missing: $featureRoot", Files.isDirectory(featureRoot))
        val adapterRoot = featureRoot.resolve("designsystem")
        val forbidden = Regex(
            "(?m)^\\s*import\\s+(ui\\.feice\\.mochi|(?:com|io)\\.github\\.feice11|"
                + "io\\.github\\.kyant0|com\\.nevodev|com\\.nevoit|com\\.materialkolor|com\\.lucide)"
                + "[\\w.]*\\s*(?:as\\s+\\w+)?\\s*$"
        )
        val violations = Files.walk(featureRoot).use { paths ->
            paths.iterator().asSequence().filter {
                it.isRegularFile() && it.toString().endsWith(".kt") &&
                    !it.startsWith(adapterRoot)
            }
                .flatMap { file ->
                    forbidden.findAll(file.readText()).map { "${file.fileName}: ${it.value.trim()}" }.asSequence()
                }
                .toList()
        }
        assertFalse("feature-level third-party UI imports: $violations", violations.isNotEmpty())
    }

    @Test
    fun compatibilityLedgerPinsTheVerifiedMochiRevisionAndBoundaries() {
        val ledger = repoRoot.resolve("docs/mochi/COMPATIBILITY.md")
        assertTrue("missing Mochi compatibility ledger: $ledger", ledger.isRegularFile())
        val text = ledger.readText()
        assertTrue(text.contains("ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3"))
        assertTrue(text.contains("OpenLess Kotlin: `2.2.10`"))
        assertTrue(text.contains("OpenLess Compose UI: `1.8.3`"))
        assertTrue(text.contains("OpenLess compile SDK: `37`"))
        assertTrue(text.contains("OpenLess minimum SDK: `26`"))
        assertTrue(text.contains("JVM target `17`"))
        assertTrue(text.contains("risks, not verified build compatibility"))
        assertTrue(text.contains("liquid.refract.im"))
        assertTrue(text.contains("GPL-3.0"))
        assertTrue(text.contains("replaceable"))
    }

    @Test
    fun forkIsAnImplementationDetailOfTheProductionAdapter() {
        fun source(path: String) = repoRoot.resolve(path).readText()
        val app = source("app/build.gradle.kts")
        assertTrue(app.contains("implementation(project(\":mochi-adapter\"))"))
        val adapter = source("mochi-adapter/build.gradle.kts")
        for (module in listOf("mochi-compose", "mochi-icons")) {
            assertFalse(app.contains(":$module"))
            assertTrue(adapter.contains("implementation(project(\":$module\"))"))
            assertFalse(adapter.contains("api(project(\":$module\"))"))
            val script = source("$module/build.gradle.kts")
            assertTrue(script.contains("setRoot(module.resolve(\"src/main\")"))
            val compiler = script.substringAfter("composeCompiler {", "").substringBefore("}")
                .filterNot { it.isWhitespace() }
            val provider = """rootProject.layout.buildDirectory.file("mochi-source/gradle/compose-stability.conf")"""
            assertTrue("$module must use the staged RegularFile provider",
                compiler.contains("stabilityConfigurationFiles.add($provider)"))
            assertFalse("$module must not pass a java.io.File",
                compiler.contains("stabilityConfigurationFiles.add(fork.resolve("))
        }
        val compose = "app/src/main/java/com/openless/app/mainui/compose"
        val design = source("$compose/designsystem/OpenLessDesignSystem.kt")
        assertTrue(design.contains("MochiRoot("))
        assertTrue(design.contains("MochiFabGlyph("))
        assertTrue(source("$compose/components/fab/GlobalNavigationFab.kt").contains("OpenLessFabIcon("))
        val impl = source("mochi-adapter/src/main/java/com/openless/app/mainui/compose/designsystem/mochi/OpenLessMochi.kt")
        assertTrue(impl.contains("import ui.feice.mochi.theme.MochiTheme"))
        assertTrue(impl.contains("MochiTheme("))
        assertTrue(impl.contains("import ui.feice.mochi.icons.MochiLucideIcon"))
        assertTrue(impl.contains("MochiLucideIcon("))
        assertTrue(impl.contains("MochiTheme.colorScheme.onPrimary"))
    }

    @Test
    fun fabGlyphUsesCurrentStateBeforeAndAfterPreload() {
        val glyph = repoRoot.resolve("mochi-adapter/src/main/java/com/openless/app/mainui/compose/designsystem/mochi/OpenLessMochi.kt")
            .readText().substringAfter("fun MochiFabGlyph(").substringBefore("\n}")
        val setup = glyph.substringBefore("if (ready) {")
        assertTrue(setup.contains("produceState(initialValue = false, key1 = context)"))
        assertTrue(setup.substringAfter("MochiLucide.preload(context)", "").contains("value = true"))
        assertTrue(setup.contains("val tint = if (enabled) MochiTheme.colorScheme.onPrimary else disabledTint"))
        assertTrue(setup.contains("val iconSize = MochiLucideDefaults.Size"))

        val branches = glyph.substringAfter("if (ready) {", "")
        val ready = branches.substringBefore("} else {")
        val waiting = branches.substringAfter("} else {", "")
        assertTrue(ready.contains("MochiLucideIcon("))
        assertTrue(ready.contains("name = if (expanded) \"x\" else \"plus\""))
        assertTrue(ready.contains("tint = tint") && ready.contains("size = iconSize"))
        assertTrue(ready.contains("contentDescription = null"))

        // Read expanded on every draw, not from a snapshot taken when preloading started.
        assertTrue(waiting.contains("Canvas(Modifier.size(iconSize))"))
        assertTrue(waiting.contains("val arm = if (expanded) Offset(6f * unit, 6f * unit) else Offset(7f * unit, 0f)"))
        assertTrue(waiting.contains("val cross = Offset(-arm.y, arm.x)"))
        assertTrue(waiting.contains("drawLine(tint, center - arm, center + arm"))
        assertTrue(waiting.contains("drawLine(tint, center - cross, center + cross"))
        assertFalse(waiting.contains("MochiLucide") || waiting.contains("contentDescription"))
        assertFalse(glyph.contains("clickable") || glyph.contains(".semantics") || glyph.contains(".pointerInput"))
    }
}
