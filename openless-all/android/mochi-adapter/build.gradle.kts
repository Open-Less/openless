import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "com.openless.app.mainui.compose.designsystem.mochi"
    compileSdk = libs.versions.compileSdk.get().toInt()
    defaultConfig { minSdk = libs.versions.minSdk.get().toInt() }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin { compilerOptions.jvmTarget.set(JvmTarget.JVM_17) }

dependencies {
    api("androidx.compose.ui:ui:${libs.versions.compose.get()}")
    implementation(platform(libs.mochi.bom))
    implementation(project(":mochi-compose"))
    implementation(project(":mochi-icons"))
}