import java.io.File
import java.io.InputStream
import java.io.ByteArrayOutputStream
import java.net.URI
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.security.MessageDigest
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10"
}

val sharedKotlin = rootProject.file("kotlin")
val stagedKotlin = layout.buildDirectory.dir("generated/sharedKotlin")
val stageSharedKotlin by tasks.registering(Sync::class) {
    from(sharedKotlin) {
        // Production modules only. Never stage kotlin/test or kotlin/androidTest.
        include("*.kt", "session/**/*.kt", "keyboard/**/*.kt")
    }
    into(stagedKotlin)
}
val verifyNativeSourceIsolation by tasks.registering {
    dependsOn(stageSharedKotlin)
    doLast {
        val forbidden = listOf("android.webkit", "nativeEnsureMainWebviewWindow", "WryActivity")
        val violations = fileTree(stagedKotlin).matching { include("**/*.kt") }.files.flatMap { file ->
            val text = file.readText()
            forbidden.filter(text::contains).map { token -> "${file.name}:$token" }
        }
        check(violations.isEmpty()) { "Standalone source contains legacy WebView symbols: ${violations.joinToString()}" }
    }
}

tasks.matching { it.name.startsWith("compile") && it.name.contains("Kotlin") }.configureEach {
    dependsOn(verifyNativeSourceIsolation)
}

val modelManifest = rootProject.file("../app/crates/openless-core/src/zipformer-zh-14m.tsv")
val modelCache = providers.environmentVariable("OPENLESS_ANDROID_ASR_MODEL_CACHE")
    .orElse("/data-win/openless-cache/agent/scratch/asr-ab/zh")
val bundledModelAssets = layout.buildDirectory.dir("generated/bundledModelAssets")
val stageBundledAsr by tasks.registering {
    inputs.file(modelManifest)
    inputs.files(modelCache.map { fileTree(it) { include("*.onnx", "tokens.txt") } })
    outputs.dir(bundledModelAssets)
    doLast {
        val output = bundledModelAssets.get().asFile.resolve("models/sherpa-onnx/zipformer-zh-14m-streaming")
        output.mkdirs()
        val lines = modelManifest.readLines()
        for (line in lines.drop(1)) {
            val (name, bytes, sha) = line.split('\t')
            val target = output.resolve(name)
            fun verified(file: File): Boolean {
                if (!file.isFile || file.length() != bytes.toLong()) return false
                val digest = MessageDigest.getInstance("SHA-256")
                file.inputStream().use { input ->
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val count = input.read(buffer)
                        if (count < 0) break
                        digest.update(buffer, 0, count)
                    }
                }
                return digest.digest().joinToString("") { "%02x".format(it) } == sha
            }
            if (verified(target)) continue
            val cache = File(modelCache.get())
            // Also accept the short names used by the Android benchmark cache.
            val shortName = if (name.endsWith(".onnx")) name.substringBefore('-') + ".onnx" else name
            val local = listOf(cache.resolve(name), cache.resolve(shortName)).firstOrNull(::verified)
            val temporary = File.createTempFile(".stage-", ".tmp", output)
            try {
                if (local != null) local.copyTo(temporary, overwrite = true)
                else URI("${lines.first()}/$name").toURL().openConnection().apply {
                    connectTimeout = 20_000
                    readTimeout = 60_000
                }.getInputStream().use { input ->
                    temporary.outputStream().use { input.copyTo(it) }
                }
                check(verified(temporary)) { "Bundled ASR checksum/size mismatch: $name" }
                Files.move(temporary.toPath(), target.toPath(), ATOMIC_MOVE, REPLACE_EXISTING)
            } finally {
                temporary.delete()
            }
        }
        modelManifest.copyTo(output.resolve("manifest.tsv"), overwrite = true)
    }
}

val nativeStagePath = providers.gradleProperty("openlessNativeStage")
val nativeStage = nativeStagePath.map { raw ->
    val path = File(raw)
    check(path.isAbsolute) { "openlessNativeStage must be absolute" }
    path
}
val nativeAbis = providers.gradleProperty("openlessAbis").orElse("arm64-v8a").map { raw ->
    raw.split(',').map(String::trim).filter(String::isNotEmpty).also { abis ->
        check(abis.isNotEmpty() && abis.distinct().size == abis.size) { "Provide unique openlessAbis" }
        check(abis.all { it in listOf("arm64-v8a", "armeabi-v7a", "x86", "x86_64") }) { "Unsupported ABI" }
    }
}
val splitApks = providers.gradleProperty("openlessSplitApks").orElse("false").map(String::toBoolean)
// Explicit local-only APK acceptance; never used by release/bundle or the production validator.
val localDebugAcknowledgement = providers.gradleProperty("openlessLocalDebugAcceptance").orElse("")
val localDebugAcceptance = localDebugAcknowledgement.get().isNotEmpty()
// Keep the checked-in revision across both Linux directory layouts. An explicit
// CI version remains authoritative, even for a platform-only source archive.
val packageRevision by lazy {
    listOf("../linux/host/package-revision", "../linux/egui/package-revision")
        .map { rootProject.file(it) }.firstOrNull { it.isFile }?.readText()?.trim()?.toInt()
        ?: error("Missing package revision; supply -PopenlessVersionCode")
}
val packageVersion = Regex("\\\"version\\\"\\s*:\\s*\\\"([^\\\"]+)\\\"")
    .find(rootProject.file("../app/package.json").readText())?.groupValues?.get(1)
    ?: error("Cannot resolve shared package version")

android {
    namespace = "com.openless.app"
    compileSdk = 37
    ndkVersion = "26.1.10909125"
    defaultConfig {
        applicationId = "com.openless.app"
        minSdk = 26
        targetSdk = 37
        versionCode = providers.gradleProperty("openlessVersionCode").orNull?.toInt() ?: packageRevision
        versionName = providers.gradleProperty("openlessVersionName").orNull ?: packageVersion
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        buildConfigField("boolean", "LOCAL_NATIVE_ACCEPTANCE", "false")
        // AGP forbids combining ndk.abiFilters with ABI split filters.
        if (!splitApks.get()) ndk { abiFilters.addAll(nativeAbis.get()) }
    }
    splits {
        abi {
            isEnable = splitApks.get()
            reset()
            include(*nativeAbis.get().toTypedArray())
            isUniversalApk = false
        }
    }
    buildFeatures {
        buildConfig = true
        aidl = true
        compose = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    sourceSets {
        getByName("main") {
            java.srcDir(stagedKotlin.get().asFile)
            aidl.srcDir(rootProject.file("aidl"))
            assets.srcDir(rootProject.file("assets"))
            assets.srcDir(bundledModelAssets.get().asFile)
            assets.srcDir(nativeStage.orNull?.resolve("generatedAssets")
                ?: layout.buildDirectory.dir("emptyNativeAssets").get().asFile)
            jniLibs.srcDir(nativeStage.orNull?.resolve("jniLibs")
                ?: layout.buildDirectory.dir("emptyJniLibs").get().asFile)
        }
        getByName("test").java.srcDir(rootProject.file("kotlin/test"))
        getByName("androidTest").java.srcDir(rootProject.file("kotlin/androidTest"))
    }
    buildTypes {
        getByName("debug") {
            isDebuggable = true
            isJniDebuggable = false
            isMinifyEnabled = false
            if (localDebugAcknowledgement.get() == "I_ACCEPT_INCOMPLETE_NATIVE_DEBUG") {
                versionNameSuffix = "-local-debug-acceptance"
                buildConfigField("boolean", "LOCAL_NATIVE_ACCEPTANCE", "true")
            }
        }
        getByName("release") {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    androidResources { noCompress += "wav" } // Preserve the fork's sound asset policy in the final APK.
    packaging {
        jniLibs.useLegacyPackaging = true
        // Prefer the native stage's Sherpa runtime over the matching ORT Java AAR copy.
        jniLibs.pickFirsts += "**/libonnxruntime.so"
    }
    testOptions.unitTests.isReturnDefaultValues = true
    testOptions.unitTests.isIncludeAndroidResources = true
}

kotlin { compilerOptions.jvmTarget.set(JvmTarget.JVM_1_8) }

dependencies {
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.28.0")
    implementation(project(":mochi-adapter"))
    implementation("androidx.core:core:1.13.1")
    implementation("androidx.activity:activity:1.10.1")
    implementation("androidx.window:window:1.5.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("androidx.annotation:annotation:1.9.1")
    implementation("androidx.compose.runtime:runtime:1.8.3")
    implementation("androidx.compose.ui:ui:1.8.3")
    implementation("androidx.compose.foundation:foundation:1.8.3")
    implementation("com.google.android.gms:play-services-auth-api-phone:18.2.0")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    // Foreground photo capture (拍照输入): CameraX owns the preview/capture
    // lifecycle in its activity; ML Kit bundled models run fully offline.
    implementation("androidx.camera:camera-core:1.5.3")
    implementation("androidx.camera:camera-camera2:1.5.3")
    implementation("androidx.camera:camera-lifecycle:1.5.3")
    implementation("androidx.camera:camera-view:1.5.3")
    implementation("com.google.mlkit:text-recognition-chinese:16.0.1")
    implementation("com.google.mlkit:text-recognition:16.0.1")
    implementation("dev.rikka.shizuku:api:13.1.5")
    implementation("dev.rikka.shizuku:provider:13.1.5")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.18.1")
    testRuntimeOnly("org.json:json:20250517")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
    androidTestImplementation("androidx.compose.ui:ui-test-junit4:1.8.3")
    debugImplementation("androidx.compose.ui:ui-test-manifest:1.8.3")
}

/** Input for scripts/update-android-licenses.py; runtime only, never test/tool dependencies. */
tasks.register("exportRuntimeDependencies") {
    val destination = layout.buildDirectory.file("reports/licenses/android-runtime.tsv")
    outputs.file(destination)
    outputs.upToDateWhen { false } // Dependency resolution may change without this report's own inputs.
    doLast {
        // Local Android projects publish multiple artifact types. Filter after graph
        // resolution so their external dependencies still appear in the report.
        val artifacts = configurations.getByName("debugRuntimeClasspath").incoming.artifactView {
            componentFilter { it is org.gradle.api.artifacts.component.ModuleComponentIdentifier }
        }.artifacts.artifacts
        val output = destination.get().asFile
        output.parentFile.mkdirs()
        output.writeText(artifacts.map { it.id.componentIdentifier as org.gradle.api.artifacts.component.ModuleComponentIdentifier }
            .distinct().sortedBy { it.displayName }
            .joinToString("\n", postfix = "\n") { "${it.group}\t${it.module}\t${it.version}" })
        logger.lifecycle("Android runtime dependency report: $output")
    }
}

tasks.named("preBuild").configure { dependsOn(stageSharedKotlin, stageBundledAsr) }
tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().configureEach {
    dependsOn(stageSharedKotlin)
}

tasks.withType<org.gradle.api.tasks.testing.Test>().configureEach {
    maxHeapSize = providers.gradleProperty("openlessTestMaxHeap").orElse("1024m").get()
    maxParallelForks = 1
    systemProperty("robolectric.dependency.repo.url", "https://maven-central.storage-download.googleapis.com/maven2")
    systemProperty("maven.repo.local", File(gradle.gradleUserHomeDir, "robolectric-m2").absolutePath)
}

data class NativeHostMetadata(val schemaVersion: Int, val phase: String, val readyForDistribution: Boolean)

class NativeHostMetadataJson(private val text: String) {
    private var position = 0
    private fun whitespace() { while (position < text.length && text[position] in " \t\r\n") position++ }
    private fun expect(character: Char) {
        whitespace()
        check(position < text.length && text[position++] == character) { "Malformed native host metadata JSON" }
    }
    private fun hexUnit(): Char {
        check(position + 4 <= text.length) { "Truncated metadata unicode escape" }
        val digits = text.substring(position, position + 4)
        check(digits.all { it in "0123456789abcdefABCDEF" }) { "Malformed metadata unicode escape" }
        position += 4
        return digits.toInt(16).toChar()
    }
    private fun string(): String {
        expect('"')
        val out = StringBuilder()
        while (position < text.length) {
            val character = text[position++]
            if (character == '"') return out.toString()
            check(character >= ' ') { "Unescaped control character in metadata" }
            if (character != '\\') { out.append(character); continue }
            check(position < text.length) { "Truncated metadata string escape" }
            when (val escaped = text[position++]) {
                '"', '\\', '/' -> out.append(escaped)
                'b' -> out.append('\b')
                'f' -> out.append('\u000c')
                'n' -> out.append('\n')
                'r' -> out.append('\r')
                't' -> out.append('\t')
                'u' -> {
                    val unit = hexUnit()
                    if (unit.isHighSurrogate()) {
                        check(position + 2 <= text.length && text.substring(position, position + 2) == "\\u") {
                            "Unpaired metadata surrogate"
                        }
                        position += 2
                        val low = hexUnit()
                        check(low.isLowSurrogate()) { "Unpaired metadata surrogate" }
                        out.append(unit).append(low)
                    } else {
                        check(!unit.isLowSurrogate()) { "Unpaired metadata surrogate" }
                        out.append(unit)
                    }
                }
                else -> error("Malformed metadata string escape")
            }
        }
        error("Unterminated metadata string")
    }
    private fun token(): String {
        whitespace()
        val start = position
        while (position < text.length && text[position] !in ",} \t\r\n") position++
        check(position > start) { "Missing metadata value" }
        return text.substring(start, position)
    }
    fun parse(): NativeHostMetadata {
        expect('{')
        val seen = mutableSetOf<String>()
        var schema: Int? = null
        var phase: String? = null
        var ready: Boolean? = null
        whitespace()
        while (position < text.length && text[position] != '}') {
            val key = string()
            check(seen.add(key)) { "Duplicate native host metadata field: $key" }
            expect(':')
            when (key) {
                "schemaVersion" -> {
                    val number = token()
                    check(Regex("0|[1-9][0-9]*").matches(number)) { "schemaVersion must be an integer" }
                    schema = number.toIntOrNull() ?: error("Invalid metadata schemaVersion")
                }
                "phase" -> phase = string()
                "readyForDistribution" -> ready = when (token()) {
                    "true" -> true
                    "false" -> false
                    else -> error("readyForDistribution must be a boolean")
                }
                else -> error("Unsupported schema-1 native host metadata field: $key")
            }
            whitespace()
            if (position < text.length && text[position] == ',') {
                position++
                whitespace()
                check(position < text.length && text[position] != '}') { "Trailing metadata comma" }
            } else break
        }
        expect('}')
        whitespace()
        check(position == text.length) { "Trailing data after native host metadata JSON" }
        check(seen == setOf("schemaVersion", "phase", "readyForDistribution")) { "Missing native host metadata field" }
        check(schema == 1) { "Unsupported native host metadata schemaVersion: $schema" }
        check(!phase.isNullOrBlank()) { "Native host metadata phase must be non-empty" }
        return NativeHostMetadata(schema, phase, checkNotNull(ready))
    }
}

fun readNativeHostMetadata(input: InputStream): NativeHostMetadata {
    val prefix = "OPENLESS_ANDROID_HOST_META_V1:".toByteArray(Charsets.US_ASCII)
    val failure = IntArray(prefix.size)
    var previous = 0
    for (at in 1 until prefix.size) {
        while (previous > 0 && prefix[at] != prefix[previous]) previous = failure[previous - 1]
        if (prefix[at] == prefix[previous]) previous++
        failure[at] = previous
    }
    val chunk = ByteArray(64 * 1024)
    val metadata = ByteArrayOutputStream(256)
    val maximumMetadataBytes = 4096
    var matched = 0
    var markerCount = 0
    var capturing = false
    while (true) {
        val count = input.read(chunk)
        if (count == -1) break
        check(count > 0) { "Native library stream made no progress" }
        for (index in 0 until count) {
            val byte = chunk[index]
            if (capturing) {
                if (byte.toInt() == 0) capturing = false
                else {
                    check(byte.toInt() and 0x80 == 0) { "Native host metadata must be ASCII JSON" }
                    check(metadata.size() < maximumMetadataBytes) { "Native host metadata exceeds 4096 bytes" }
                    metadata.write(byte.toInt())
                }
            }
            while (matched > 0 && byte != prefix[matched]) matched = failure[matched - 1]
            if (byte == prefix[matched]) matched++
            if (matched == prefix.size) {
                markerCount++
                check(markerCount == 1) { "Duplicate native host metadata marker" }
                capturing = true
                matched = failure[matched - 1]
            }
        }
    }
    check(markerCount == 1) { "Missing native host metadata: old/unknown or incomplete host cannot be packaged" }
    check(!capturing) { "Native host metadata is not NUL terminated" }
    return NativeHostMetadataJson(metadata.toString("US-ASCII")).parse()
}

fun requireDistributionReadyHost(input: InputStream): NativeHostMetadata {
    val result = readNativeHostMetadata(input)
    check(result.readyForDistribution) {
        "Native host phase '${result.phase}' is not readyForDistribution; partial backend APK distribution is forbidden"
    }
    return result
}
fun requireLocalDebugHost(input: InputStream): NativeHostMetadata {
    val result = readNativeHostMetadata(input)
    check(result.phase == "repository-bootstrap" && !result.readyForDistribution) {
        "Local debug acceptance requires the unchanged non-distributable repository-bootstrap host"
    }
    return result
}

fun requireLocalDebugAcceptancePolicy(acknowledgement: String, abis: List<String>, ci: Boolean, releaseSigning: Boolean) {
    check(acknowledgement == "I_ACCEPT_INCOMPLETE_NATIVE_DEBUG") { "Explicit local debug acceptance acknowledgement is required" }
    check(abis == listOf("arm64-v8a")) { "Local debug acceptance is arm64-v8a only" }
    check(!ci) { "Local debug acceptance is forbidden in CI" }
    check(!releaseSigning) { "Local debug acceptance must not use release signing credentials" }
}
// END OPENLESS_NATIVE_HOST_METADATA_VALIDATOR

fun verifyNativePayloadContents(localDebug: Boolean) {
        check(nativeStagePath.isPresent) { "Packaging requires -PopenlessNativeStage=/absolute/stage; no stub backend APK is allowed" }
        val stage = nativeStage.get().canonicalFile
        check(stage.isDirectory) { "Native stage does not exist: $stage" }
        val failures = mutableListOf<String>()
        nativeAbis.get().forEach { abi ->
            val required = mutableListOf("libopenless_lib.so", "libopenless_rime.so", "libc++_shared.so")
            if (abi == "arm64-v8a") required += listOf("libsherpa-onnx-c-api.so", "libonnxruntime.so")
            required.forEach { library ->
                val payload = stage.resolve("jniLibs/$abi/$library")
                if (!payload.isFile || payload.length() < 64) failures += "missing/truncated $abi/$library"
                else payload.inputStream().use { input ->
                    val header = ByteArray(64)
                    val expectedClass = if (abi in listOf("arm64-v8a", "x86_64")) 2 else 1
                    val expectedMachine = when (abi) {
                        "arm64-v8a" -> 183
                        "armeabi-v7a" -> 40
                        "x86" -> 3
                        else -> 62
                    }
                    val read = input.read(header)
                    val machine = (header[18].toInt() and 0xff) or ((header[19].toInt() and 0xff) shl 8)
                    if (read != 64 || !header.copyOfRange(0, 4).contentEquals(byteArrayOf(0x7f, 0x45, 0x4c, 0x46)) ||
                        header[4].toInt() != expectedClass || header[5].toInt() != 1 || machine != expectedMachine) {
                        failures += "invalid ELF/ABI: $abi/$library"
                    }
                }
            }
            val host = stage.resolve("jniLibs/$abi/libopenless_lib.so")
            if (host.isFile) {
                try {
                    host.inputStream().buffered(64 * 1024).use {
                        if (localDebug) requireLocalDebugHost(it) else requireDistributionReadyHost(it)
                    }
                } catch (error: IllegalStateException) {
                    failures += "$abi/libopenless_lib.so: ${error.message}"
                }
            }
        }
        listOf("rime", "rime-prebuilt").forEach { name ->
            val directory = stage.resolve("generatedAssets/$name")
            if (!directory.isDirectory || directory.walkTopDown().none { it.isFile && it.length() > 0 }) {
                failures += "missing generatedAssets/$name payload"
            }
        }
        listOf("manifest.json", "base.olx", "characters.olx", "english.olx",
            "native-olx-sources.json", "native-olx-provenance.json", "native-olx-NOTICE.md",
            "native-olx-RIME-LICENSE").forEach { name ->
            val asset = stage.resolve("generatedAssets/native-ime/$name")
            if (!asset.isFile || asset.length() == 0L) failures += "missing native IME resource: $name"
        }
        listOf("manifest.json", "openless_pinyin_learning.schema.yaml", "openless_pinyin_private.schema.yaml",
            "pinyin_simp.schema.yaml", "openless-data-version.txt", "librime-LICENSE",
            "zh.tsv", "en.tsv", "wubi86.dict.yaml", "wubi98.dict.yaml",
            "wubi-GPL-3.0.txt", "wubi-LGPL-3.0.txt").forEach { name ->
            val asset = stage.resolve("generatedAssets/rime/$name")
            if (!asset.isFile || asset.length() == 0L) failures += "missing Rime resource: $name"
        }
        val forbidden = listOf(stage.resolve("generatedAssets"), rootProject.file("assets")).flatMap { directory ->
            if (!directory.isDirectory) emptyList() else directory.walkTopDown().filter { entry ->
                entry.isFile && (entry.name == "wanxiang-lts-zh-hans.gram" ||
                    entry.extension.lowercase() in setOf("html", "js", "mjs") ||
                    entry.relativeTo(directory).invariantSeparatorsPath.startsWith("web/"))
            }.map { it.path }.toList()
        }
        if (forbidden.isNotEmpty()) failures += "Web payload / optional Wanxiang model forbidden in native APK: ${forbidden.joinToString()}"
        check(failures.isEmpty()) { failures.joinToString("\n") }
}

val verifyNativePayload by tasks.registering {
    group = "verification"
    description = "Reject incomplete or WebView-bearing native stage before distribution APK/AAB packaging"
    inputs.property("abis", nativeAbis)
    inputs.property("nativeStage", nativeStagePath.orElse(""))
    doLast { verifyNativePayloadContents(false) }
}
val verifyLocalDebugPayload by tasks.registering {
    group = "verification"
    description = "Explicit local arm64 debug APK acceptance only; production readiness remains false"
    doLast {
        val ci = listOf("CI", "GITHUB_ACTIONS").any { name ->
            providers.environmentVariable(name).orNull?.lowercase()?.let { it !in listOf("", "false", "0") } == true
        }
        val releaseSigning = listOf("ANDROID_KEYSTORE_PATH", "ANDROID_KEYSTORE_PASSWORD", "ANDROID_KEY_ALIAS", "ANDROID_KEY_PASSWORD")
            .any { providers.environmentVariable(it).isPresent }
        requireLocalDebugAcceptancePolicy(localDebugAcknowledgement.get(), nativeAbis.get(), ci, releaseSigning)
        check(android.buildTypes.getByName("debug").signingConfig == android.signingConfigs.getByName("debug")) {
            "Local debug acceptance requires standard Android debug signing"
        }
        verifyNativePayloadContents(true)
        logger.warn("LOCAL DEBUG ACCEPTANCE ONLY: incomplete backend; readyForDistribution remains false. Not a production upgrade package.")
    }
}

tasks.configureEach {
    if (name.matches(Regex("(assemble|bundle|package)(Debug|Release)(Bundle)?"))) {
        if (localDebugAcceptance && name in listOf("assembleDebug", "packageDebug")) dependsOn(verifyLocalDebugPayload)
        else dependsOn(verifyNativePayload)
    }
}

val signingNames = listOf("ANDROID_KEYSTORE_PATH", "ANDROID_KEYSTORE_PASSWORD", "ANDROID_KEY_ALIAS", "ANDROID_KEY_PASSWORD")
val suppliedSigning = signingNames.map { providers.environmentVariable(it).orNull }
check(suppliedSigning.all { it == null } || suppliedSigning.all { !it.isNullOrBlank() }) {
    "Release signing requires all ANDROID_KEYSTORE_PATH/PASSWORD, ANDROID_KEY_ALIAS, ANDROID_KEY_PASSWORD variables"
}
if (suppliedSigning.all { !it.isNullOrBlank() }) {
    android {
        signingConfigs {
            create("openlessRelease") {
                storeFile = file(suppliedSigning[0]!!)
                storePassword = suppliedSigning[1]
                keyAlias = suppliedSigning[2]
                keyPassword = suppliedSigning[3]
            }
        }
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("openlessRelease")
        if (providers.environmentVariable("OPENLESS_SIGN_DEBUG").orNull == "true") {
            buildTypes.getByName("debug").signingConfig = signingConfigs.getByName("openlessRelease")
        }
    }
}
