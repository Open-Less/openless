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
        // Large Robolectric native-runtime artifacts are regularly rate-limited
        // on shared CI IPs. Google's official Central mirror serves identical coordinates.
        maven("https://maven-central.storage-download.googleapis.com/maven2") {
            content { includeGroup("org.robolectric") }
        }
        google()
        mavenCentral()
    }
}

rootProject.name = "OpenLessNativeAndroid"
include(":app", ":mochi-adapter", ":mochi-compose", ":mochi-icons")

val cacheBase = providers.environmentVariable("OPENLESS_CACHE_ROOT").orNull
    ?: if (java.io.File("/data-win/openless-cache").let { it.isDirectory && it.canWrite() }) "/data-win/openless-cache"
    else java.io.File(System.getProperty("user.home"), ".cache/openless").absolutePath
val checkoutId = java.security.MessageDigest.getInstance("SHA-256")
    .digest(settingsDir.canonicalPath.toByteArray()).take(8).joinToString("") { "%02x".format(it) }
val outputRoot = providers.gradleProperty("openlessBuildRoot").orNull
    ?: java.io.File(cacheBase, "android-native/$checkoutId").absolutePath
check(java.io.File(outputRoot).isAbsolute) { "openlessBuildRoot must be absolute" }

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

