package com.openless.app.mainui.compose.mochi

import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths
import org.junit.Assert.assertTrue
import org.junit.Test

/** Guards the OpenLess-owned design-system boundary. */
class MochiDependencyContractTest {
    @Test
    fun featurePackagesCannotImportThirdPartyUiPackages() {
        val androidRoot = locateAndroidRoot()
        val composeRoot = androidRoot.resolve("app/src/main/java/com/openless/app/mainui/compose")
        assertTrue("Missing Compose source root: $composeRoot", Files.isDirectory(composeRoot))

        val forbiddenImports = listOf(
            Regex("^\\s*import\\s+ui\\.feice\\.mochi[.\\w*]*\\s*$"),
            Regex("^\\s*import\\s+(?:com|io)\\.github\\.feice11[.\\w*]*\\s*$"),
            Regex("^\\s*import\\s+io\\.github\\.kyant0[.\\w*]*\\s*$"),
            Regex("^\\s*import\\s+com\\.nevodev[.\\w*]*\\s*$"),
            Regex("^\\s*import\\s+com\\.nevoit[.\\w*]*\\s*$"),
            Regex("^\\s*import\\s+com\\.lucide[.\\w*]*\\s*$"),
            Regex("^\\s*import\\s+com\\.materialkolor[.\\w*]*\\s*$"),
        )
        val violations = mutableListOf<String>()
        Files.walk(composeRoot).use { files ->
            files.filter { Files.isRegularFile(it) && it.toString().endsWith(".kt") }
                .forEach { file ->
                    Files.readAllLines(file).forEachIndexed { index, line ->
                        if (line.contains("ui.feice.mochi.") || forbiddenImports.any { it.matches(line) }) {
                            violations += "$file:${index + 1}: $line"
                        }
                    }
                }
        }

        assertTrue(
            "Feature packages must use OpenLess-owned APIs; forbidden imports:\n" +
                violations.joinToString("\n"),
            violations.isEmpty(),
        )
    }

    @Test
    fun compatibilityAndSourcePinAreRecordedInTheVersionCatalog() {
        val catalog = Files.readString(locateAndroidRoot().resolve("gradle/libs.versions.toml"))
        assertTrue(catalog.contains("mochiSourceSha = \"ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3\""))
        val stage = Files.readString(locateAndroidRoot().resolve("gradle/mochi-source.gradle.kts"))
        assertTrue(stage.contains("https://github.com/HKLHaoBin/mochi-compose.git"))
        assertTrue(stage.contains("findVersion(\"mochiSourceSha\")"))
        assertTrue(stage.contains("mochi-compose/src/main"))
        assertTrue(stage.contains("mochi-icons/src/main"))
        assertTrue(catalog.contains("kotlin = \"2.2.10\""))
        assertTrue(catalog.contains("compose = \"1.8.3\""))
        assertTrue(catalog.contains("compileSdk = \"37\""))
        assertTrue(catalog.contains("minSdk = \"26\""))
    }

    private fun locateAndroidRoot(): Path {
        val cwd = Paths.get(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .firstOrNull {
                Files.isRegularFile(it.resolve("settings.gradle.kts")) &&
                    Files.isRegularFile(it.resolve("gradle/libs.versions.toml"))
            }
            ?: error("Cannot locate openless-all/android from $cwd")
    }
}
