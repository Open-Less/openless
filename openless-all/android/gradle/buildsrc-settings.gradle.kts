// buildSrc is an independent build: the app's pluginManagement does not apply.
// Resolve Central artifacts before the plugin portal (which redirects to
// repo.maven.apache.org and can exhaust shared CI runner rate limits).
pluginManagement {
    repositories {
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }
        mavenCentral()
        google()
        gradlePluginPortal()
    }
}
