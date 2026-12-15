import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    alias(libs.plugins.kotlin.compose)
}

val fork = rootProject.layout.buildDirectory.dir("mochi-source").get().asFile
val module = fork.resolve(project.name)

android {
    namespace = "ui.feice.mochi"
    compileSdk = 36
    defaultConfig {
        minSdk = 23
        consumerProguardFiles(module.resolve("consumer-rules.pro"))
    }
    androidResources { noCompress += "wav" }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    sourceSets.getByName("main").setRoot(module.resolve("src/main").absolutePath)
}

kotlin {
    explicitApi()
    compilerOptions.jvmTarget.set(JvmTarget.JVM_17)
}
composeCompiler {
    stabilityConfigurationFiles.add(
        rootProject.layout.buildDirectory.file("mochi-source/gradle/compose-stability.conf")
    )
}

dependencies {
    implementation(platform(libs.mochi.bom))
    api("androidx.compose.ui:ui")
    api("androidx.compose.ui:ui-graphics")
    api("androidx.compose.foundation:foundation")
    api(libs.mochi.capsule)
    api(libs.mochi.immutable)
    implementation(libs.mochi.shapes)
    implementation(libs.mochi.backdrop)
    implementation(libs.mochi.materialkolor)
    implementation(libs.mochi.activity)
}
