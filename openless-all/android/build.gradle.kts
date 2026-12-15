buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        // Direct artifacts match the existing cached toolchain; no generated
        // Tauri buildSrc or Gradle plugin-marker resolution is required.
        classpath("com.android.tools.build:gradle:9.3.1")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.2.10")
    }
}

apply(from = "gradle/mochi-source.gradle.kts")

// Individual build directories are bound to an external, checkout-specific root
// in settings.gradle.kts. No clean task deletes shared native/download caches.
