package com.openless.app.mainui.compose.designsystem

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.isRegularFile
import kotlin.io.path.readText
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OpenLessDesignSystemBoundaryTest {
    @Test
    fun featureSourcesUseOnlyProductOwnedDesignSystemImports() {
        val composeRoot = locateComposeRoot()
        val designSystemRoot = composeRoot.resolve("designsystem")
        val forbidden = Regex(
            "(?m)^\\s*import\\s+(ui\\.feice\\.mochi|(?:com|io)\\.github\\.feice11|"
                + "io\\.github\\.kyant0|com\\.nevodev|com\\.nevoit|com\\.materialkolor|com\\.lucide)"
                + "[\\w.]*\\s*(?:as\\s+\\w+)?\\s*$",
        )
        val violations = Files.walk(composeRoot).use { files ->
            files.iterator().asSequence().filter { it.isRegularFile() && it.toString().endsWith(".kt") }
                .filter { !it.startsWith(designSystemRoot) }
                .flatMap { file ->
                    forbidden.findAll(file.readText()).map { "${file.fileName}: ${it.value.trim()}" }.asSequence()
                }
                .toList()
        }
        assertTrue("Feature-level third-party UI imports: $violations", violations.isEmpty())
    }

    @Test
    fun adapterSourceDoesNotExposeThirdPartyTypeNames() {
        val source = locateComposeRoot().resolve("designsystem/OpenLessDesignSystem.kt").readText()
        assertFalse(source.contains("ui.feice.mochi"))
        assertFalse(source.contains("MochiColorScheme"))
        assertFalse(source.contains("MochiGlass"))
        assertTrue(source.contains("OpenLessMochiAdapter"))
        assertTrue(source.contains("PINNED_SOURCE_REVISION"))
    }

    @Test
    fun dockUsesItsOwnSelectionFillInsteadOfThePrimaryButtonFill() {
        val source = locateComposeRoot().resolve("designsystem/OpenLessDesignSystem.kt").readText()
        val dock = source.substringAfter("fun OpenLessDock(")
        assertTrue(dock.contains("OpenLessDockEntry("))
        assertTrue(dock.contains("tokens.colors.dockSelection"))
        assertTrue(dock.contains("Color.Transparent"))
        assertFalse(dock.contains("OpenLessSemanticButton("))
    }

    private fun locateComposeRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate Compose source root from $cwd")
    }
}
