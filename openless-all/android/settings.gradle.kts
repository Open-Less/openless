pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "OpenLessNativeAndroid"
include(":app", ":mochi-adapter", ":mochi-compose", ":mochi-icons")

// Keep project metadata off the checkout as well as ordinary build outputs.
val cacheBase = providers.environmentVariable("OPENLESS_CACHE_ROOT").orNull
    ?: if (java.io.File("/data-win/openless-cache").let { it.isDirectory && it.canWrite() }) "/data-win/openless-cache"
    else java.io.File(System.getProperty("user.home"), ".cache/openless").absolutePath
val checkoutId = java.security.MessageDigest.getInstance("SHA-256")
    .digest(settingsDir.canonicalPath.toByteArray()).take(8).joinToString("") { "%02x".format(it) }
val outputRoot = providers.gradleProperty("openlessBuildRoot").orNull
    ?: java.io.File(cacheBase, "android-native/$checkoutId").absolutePath
check(java.io.File(outputRoot).isAbsolute) { "openlessBuildRoot must be absolute" }
// Gradle's --project-cache-dir is selected by the wrapper's narrow cache prelude.

gradle.beforeProject {
    project.layout.buildDirectory.set(java.io.File(outputRoot, if (project.path == ":") "root" else project.path.drop(1).replace(':', '/')))
}

val cacheHome = providers.environmentVariable("GRADLE_USER_HOME").orNull
check(cacheHome != null) {
    "Set GRADLE_USER_HOME to a cache directory, or launch via the provided gradlew wrapper"
}
check(!java.io.File(cacheHome).canonicalFile.toPath().startsWith(settingsDir.canonicalFile.toPath())) {
    "GRADLE_USER_HOME must not be inside the source checkout"
}
check(!java.io.File(outputRoot).canonicalFile.toPath().startsWith(settingsDir.canonicalFile.toPath())) {
    "openlessBuildRoot must not be inside the source checkout"
}

// No Tauri buildSrc, generated settings, WebView module, or frontend build step.
