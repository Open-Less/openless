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
    fun versionCatalogPinsOnlyTheIsolatedAdapterCoordinates() {
        val catalog = repoRoot.resolve("gradle/libs.versions.toml")
        assertTrue("missing version catalog: $catalog", catalog.isRegularFile())
        val text = catalog.readText()
        assertTrue(text.contains("mochiSourceSha = \"ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3\""))
        assertTrue(text.contains("group = \"com.github.HKLHaoBin.mochi-compose\", name = \"mochi-compose\""))
        assertTrue(text.contains("group = \"com.github.HKLHaoBin.mochi-compose\", name = \"mochi-icons\""))
        assertTrue(text.contains("Reserved for the isolated OpenLess-owned adapter"))

        val appBuild = repoRoot.resolve("app/build.gradle.kts").readText()
        assertFalse("M1 must not add a hard Mochi implementation dependency", appBuild.contains("implementation(libs.mochi"))
    }
}
