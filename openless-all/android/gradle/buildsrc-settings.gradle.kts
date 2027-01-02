// buildSrc is an independent build: the app's pluginManagement does not apply.
// Resolve Central artifacts before the plugin portal (which redirects to
// repo.maven.apache.org and can exhaust shared CI runner rate limits).
pluginManagement {
    repositories {
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }
        mavenCentral()
        google()
        // Kotlin DSL markers/implementation exist only on the plugin portal.
        // A Central 429 is fatal (not a miss), so do not probe Central first
        // for these groups. Keep their transitive Central dependencies above.
        exclusiveContent {
            forRepository { gradlePluginPortal() }
            filter { includeGroupByRegex("org\\.gradle\\.kotlin(\\..*)?") }
        }
    }
}
