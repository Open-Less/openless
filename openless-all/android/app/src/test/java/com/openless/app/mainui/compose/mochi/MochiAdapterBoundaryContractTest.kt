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
        val featureRoot = repoRoot.resolve("src/main/java/com/openless/app/mainui/compose")
        assertTrue("feature source root missing: $featureRoot", Files.isDirectory(featureRoot))
        val forbidden = Regex(
            "(?m)^\\s*import\\s+(ui\\.feice\\.mochi|com\\.github\\.feice11|io\\.github\\.feice11|"
                + "io\\.github\\.kyant0|com\\.nevodev|com\\.lucide)[\\w.]*"
        )
        val violations = Files.walk(featureRoot).use { paths ->
            paths.filter { it.isRegularFile() && it.toString().endsWith(".kt") }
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
        assertTrue(text.contains("Kotlin: `2.2.10`"))
        assertTrue(text.contains("Compose UI: `1.8.3`"))
        assertTrue(text.contains("compile SDK: `37`"))
        assertTrue(text.contains("minimum SDK: `26`"))
        assertTrue(text.contains("liquid.refract.im"))
        assertTrue(text.contains("GPL-3.0"))
        assertTrue(text.contains("replaceable"))
    }
}
