import javax.inject.Inject
import org.gradle.api.artifacts.VersionCatalogsExtension
import org.gradle.api.file.ArchiveOperations
import org.gradle.api.file.FileSystemOperations
import org.gradle.process.ExecOperations

// Export Git objects, never a mutable checkout or third-party Gradle scripts.
// Keep the bare object cache separate from the two complete Android main sets.
abstract class StageMochi : DefaultTask() {
    @get:Input abstract val revision: Property<String>
    @get:Input abstract val repository: Property<String>
    @get:Internal abstract val offline: Property<Boolean>
    @get:LocalState abstract val gitCache: DirectoryProperty
    @get:OutputDirectory abstract val destination: DirectoryProperty
    @get:Inject abstract val commands: ExecOperations
    @get:Inject abstract val archives: ArchiveOperations
    @get:Inject abstract val files: FileSystemOperations

    @TaskAction
    fun stage() {
        val pin = revision.get()
        require(pin.matches(Regex("[0-9a-f]{40}"))) { "Expected a full Mochi commit ID" }
        val cache = gitCache.get().asFile
        fun git(vararg args: String, probe: Boolean = false) = commands.exec {
            commandLine("git", "--no-replace-objects", "-C", cache.absolutePath, *args)
            environment("GIT_TERMINAL_PROMPT", "0")
            isIgnoreExitValue = probe
        }.exitValue

        if (!cache.resolve("HEAD").isFile) {
            cache.mkdirs()
            git("init", "--bare", "--quiet")
        }
        if (git("cat-file", "-e", pin, probe = true) != 0) {
            check(!offline.get()) { "Mochi $pin is not cached; rerun online" }
            git("-c", "fetch.fsckObjects=true", "fetch", "--no-tags", "--depth=1", repository.get(), pin)
        }
        val zip = temporaryDir.resolve("mochi.zip")
        git("archive", "--format=zip", "--output=${zip.absolutePath}", "$pin^{commit}", "--",
            "mochi-compose/src/main", "mochi-icons/src/main", "mochi-compose/consumer-rules.pro",
            "gradle/compose-stability.conf", "THIRD_PARTY_NOTICES.md", "mochi-icons/ASSET_NOTICES.md")
        val tree = archives.zipTree(zip)
        files.sync {
            from(tree) {
                include("mochi-compose/**", "mochi-icons/src/main/**", "gradle/compose-stability.conf")
            }
            from(tree) {
                include("THIRD_PARTY_NOTICES.md", "mochi-icons/ASSET_NOTICES.md")
                into("mochi-compose/src/main/resources/META-INF/mochi-compose")
                includeEmptyDirs = false
            }
            into(destination)
        }
        // Kotlin 2.2 requires a block body for the early returns in this pinned fork.
        val haptics = destination.file("mochi-compose/src/main/java/ui/feice/mochi/haptic/BackendRichTap.kt").get().asFile
        val source = haptics.readText()
        val start = source.indexOf("private fun updateLoopParameter(")
        val end = source.indexOf("    fun stop()", start)
        val method = source.substring(start, end)
        check(method.contains(": Boolean = try {"))
        haptics.writeText(source.replaceRange(start, end,
            method.replace(": Boolean = try {", ": Boolean { return try {").trimEnd() + "\n    }\n\n"))
        logger.lifecycle("Mochi Android modules: ${repository.get()} @ $pin")
    }
}

val sourcePin = extensions.getByType<VersionCatalogsExtension>().named("libs")
    .findVersion("mochiSourceSha").get().requiredVersion
val output = layout.buildDirectory
val offlineBuild = gradle.startParameter.isOffline
val stageMochi = tasks.register<StageMochi>("stageMochi") {
    revision.set(sourcePin)
    repository.set("https://github.com/HKLHaoBin/mochi-compose.git")
    offline.set(offlineBuild)
    gitCache.set(output.dir("mochi.git"))
    destination.set(output.dir("mochi-source"))
}

// Source sets also feed standalone resources, lint, profiles and consumer rules
// tasks. Do not rely on an app assemble task (or only Kotlin compilation) to stage them.
listOf(":mochi-compose", ":mochi-icons").forEach { path ->
    project(path) {
        version = sourcePin
        tasks.configureEach { if (name != "clean") dependsOn(stageMochi) }
    }
}