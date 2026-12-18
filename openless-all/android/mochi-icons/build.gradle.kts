import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    alias(libs.plugins.kotlin.compose)
}

val fork = rootProject.layout.buildDirectory.dir("mochi-source").get().asFile
val module = fork.resolve(project.name)

android {
    namespace = "ui.feice.mochi.icons"
    compileSdk = 36
    defaultConfig { minSdk = 23 }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    (this as com.android.build.gradle.BaseExtension).sourceSets.getByName("main").setRoot(module.resolve("src/main").absolutePath)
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
    api(project(":mochi-compose"))
    implementation(platform(libs.mochi.bom))
}
