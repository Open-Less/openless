package com.openless.app

import android.content.Context
import org.json.JSONObject
import java.io.File

internal object OpenLessRime {
    // Native lexicon staging must not load the legacy decoder. Keep its JNI
    // entry point and load it once, only when a legacy request is made.
    private val legacyLibrary = lazy { System.loadLibrary("openless_rime") }
    @Volatile var isReady = false
        private set
    @Volatile var lastInitError: String? = null
        private set
    private var initialized = false
    private var activeShared: File? = null
    private val dictionaryWorker = java.util.concurrent.Executors.newSingleThreadExecutor()
    private var nextDictionaryCheck = 0L
    @Volatile var sessionGeneration = 0L
        private set
    private external fun nativeRequest(operation: String, session: String, argument: String): String

    fun preloadAsync(context: Context) {
        if (isReady) return
        val appContext = context.applicationContext
        RimeTaskQueue.executor.execute {
            runCatching { initialize(appContext) }
                .onFailure { error ->
                    lastInitError = error.message ?: error.javaClass.simpleName
                    android.util.Log.e("OpenLessRime", "preload failed: ${error.message}", error)
                }
        }
    }

    /** Stage packaged native lexicons and models without starting the legacy decoder. */
    @Synchronized fun prepareNativeLexicon(context: Context) {
        val nativeAssets = File(context.filesDir, "ime-native-assets-v1")
        check(nativeAssets.mkdirs() || nativeAssets.isDirectory)
        @Suppress("DEPRECATION")
        val updated = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime
        val bundled = checkNotNull(context.assets.list("native-ime")).toSet()
        NativeImeAssets.stage(nativeAssets, "$updated:${context.applicationInfo.sourceDir}", bundled, BuildConfig.DEBUG) { name ->
            context.assets.open("native-ime/$name")
        }
        val directory = nativeAssets
        val optional = listOf("emoji_word.txt", "emoji_category.txt", "rime-emoji-LICENSE", "rime-emoji-AUTHORS")
        val packaged = context.assets.list("rime")?.toSet() ?: emptySet()
        for (name in listOf("zh.tsv", "en.tsv") + optional.filter { it in packaged }) {
            val target = File(directory, name)
            if (target.isFile && target.length() > 0) continue
            val temporary = File(directory, "$name.tmp")
            context.assets.open("rime/$name").use { input -> temporary.outputStream().use { input.copyTo(it) } }
            check(temporary.renameTo(target)) { "Failed to stage native IME asset: $name" }
        }
    }

    @Synchronized fun initialize(context: Context) {
        if (initialized) { refreshPublicDictionary(context); return }
        for (name in listOf("openless_pinyin_frequency", "openless_pinyin_learned_phrases")) context.deleteSharedPreferences(name)
        val shared = File(context.filesDir, "rime-shared-1.17.0-ice-da1fbe60-v1").apply { mkdirs() }
        val files = context.assets.list("rime") ?: error("Rime assets unavailable")
        require(files.isNotEmpty())
        val assetMarker = "openless-mobile-assets-v2"
        val upgradeAssets = assetMarker in files && !File(shared, assetMarker).exists()
        val modelStore = WanxiangModels.store(context)
        modelStore.adoptExisting(shared)
        if (upgradeAssets) {
            check(shared.deleteRecursively()) { "Failed to reset stale Rime assets" }
            check(shared.mkdirs() || shared.isDirectory) { "Failed to recreate Rime assets" }
        }
        var maxSourceMtime = 0L
        // AssetManager.list includes directories (notably en_dicts and cn_dicts).
        // Stage every leaf atomically, including into an existing partial installation.
        maxSourceMtime = ImeAssetTree.copy(context.assets, "rime", shared, assetMarker)
        val verifiedModel = modelStore.valid()
        modelStore.syncTo(shared, verifiedModel)

        var selected = runCatching { JSONObject(OpenLessNative.nativePublicDictionary(shared.absolutePath, "select")).optString("data_path", shared.absolutePath) }
            .getOrDefault(shared.absolutePath)
        val profileDir = File(context.filesDir, "rime-user").apply { mkdirs() }
        val profile = profileDir.absolutePath
        val bundledAssetsVersion = assetMarker.takeIf { it in files } ?: "rime-1.17.0-ice-da1fbe60-v1"
        var ready = false
        try {
            repeat(3) {
                if (!ready) {
                    if (selected != shared.absolutePath &&
                        (!selected.startsWith(shared.absolutePath + "/public-updates-v1/") ||
                            (assetMarker in files && !File(selected, assetMarker).isFile))) {
                        selected = shared.absolutePath
                    }
                    if (selected == shared.absolutePath) {
                        seedPrebuiltArtifacts(context, profileDir, bundledAssetsVersion, maxSourceMtime)
                    }
                    // Public Ice snapshots from older app versions lack the private table assets.
                    // Copy only bundled Wubi resources; never alter the public pinyin tables.
                    runCatching {
                        if (selected != shared.absolutePath) for (name in files.filter { it.startsWith("wubi") || it.startsWith("openless_wubi") || it.startsWith("wanxiang") }) {
                            val target = File(selected, name)
                            if (!target.exists()) {
                                val temporary = File(selected, "$name.wubi-tmp")
                                File(shared, name).copyTo(temporary, overwrite = true)
                                check(temporary.renameTo(target))
                            }
                        }
                    }.onFailure { android.util.Log.w("OpenLessRime", "Private Wubi resources unavailable") }
                    modelStore.syncTo(File(selected), verifiedModel)
                    try { request("initialize", selected, profile); activeShared = File(selected); ready = true }
                    catch (error: Exception) {
                        if (selected == shared.absolutePath) throw error
                        selected = if (it == 1) shared.absolutePath else runCatching {
                            JSONObject(OpenLessNative.nativePublicDictionary(shared.absolutePath, "reject")).optString("data_path", shared.absolutePath)
                        }.getOrDefault(shared.absolutePath)
                    }
                }
            }
            check(ready)
            try {
                applySavedFuzzy(context)
            } catch (_: Exception) {
                android.util.Log.w("OpenLessRime", "Optional fuzzy update deferred")
            }
            initialized = true
            isReady = true
            lastInitError = null
        } catch (error: Throwable) {
            lastInitError = error.message ?: error.javaClass.simpleName
            throw error
        }
        refreshPublicDictionary(context)
    }

    /** Copies precompiled Rime tables into rime-user/build on first install or data change. */
    private fun seedPrebuiltArtifacts(
        context: Context,
        profileDir: File,
        version: String,
        maxSourceMtime: Long,
    ) {
        val prebuilt = runCatching { context.assets.list("rime-prebuilt") }.getOrNull()
        if (prebuilt.isNullOrEmpty()) return
        val buildDir = File(profileDir, "build").apply { mkdirs() }
        val stamp = File(buildDir, ".openless-prebuilt-stamp")
        // A repaired/expanded source tree can retain the same bundle marker.
        // Its newly copied dictionaries are newer than an older prebuilt seed;
        // skipping here forces a huge on-device dictionary rebuild on startup.
        val seedIdentity = ImeAssetTree.prebuiltStamp(version,maxSourceMtime)
        if (stamp.exists() && runCatching { stamp.readText().trim() }.getOrNull() == seedIdentity) return
        val hasCustomPatch = File(profileDir, "openless_pinyin_learning.custom.yaml").exists() ||
            File(profileDir, "openless_pinyin_private.custom.yaml").exists()
        val freshMtime = maxOf(System.currentTimeMillis(), maxSourceMtime + 2000L)
        runCatching {
            for (name in prebuilt) {
                if (name.contains('/') || name.contains("..")) continue
                if (hasCustomPatch && name.endsWith(".schema.yaml")) continue
                val target = File(buildDir, name)
                val temporary = File(buildDir, "$name.tmp")
                context.assets.open("rime-prebuilt/$name").use { input ->
                    temporary.outputStream().use { input.copyTo(it) }
                }
                check(temporary.renameTo(target))
                target.setLastModified(freshMtime)
            }
            stamp.writeText(seedIdentity)
        }.onFailure { error ->
            android.util.Log.w("OpenLessRime", "prebuilt seed skipped: ${error.message}")
        }
    }
    private fun refreshPublicDictionary(context: Context) {
        if (!context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE).getBoolean("public_dictionary_updates", true)) return
        val now = System.currentTimeMillis()
        if (now < nextDictionaryCheck) return
        nextDictionaryCheck = now + java.util.concurrent.TimeUnit.DAYS.toMillis(1)
        val base = File(context.filesDir, "rime-shared-1.17.0-ice-da1fbe60-v1").absolutePath
        dictionaryWorker.execute {
            runCatching { OpenLessNative.nativePublicDictionary(base, "update") }
                .onFailure { android.util.Log.w("OpenLessRime", "public dictionary refresh unavailable; using local data") }
        }
    }
    fun request(operation: String, session: String = "", argument: String = ""): JSONObject {
        legacyLibrary.value
        val response = JSONObject(nativeRequest(operation, session, argument))
        check(response.optBoolean("ok")) { response.optString("error", "Rime request failed") }
        return response
    }

    /** Atomically creates a Rime schema session with its current generation on the maintenance queue. */
    fun createSession(schema: String): Pair<String, Long> = RimeTaskQueue.run {
        val generation = sessionGeneration
        val created = request("create", "", schema).getString("session")
        created to generation
    }

    private fun closingSessions(operation: String, argument: String): JSONObject =
        try { request(operation, "", argument) } finally { sessionGeneration++ }

    /** Writes the pinyin user dictionary snapshot to [target]; false when nothing has been learned yet. Off the main thread. */
    fun exportUserDictionary(context: Context, target: File): Boolean = RimeTaskQueue.run {
        initialize(context)
        closingSessions("user_dict_export", target.absolutePath).optBoolean("exported")
    }

    /** Validates and merges learned entries only; imported deletion markers cannot remove local words. Off the main thread. */
    fun importUserDictionary(context: Context, source: File) = RimeTaskQueue.run {
        val snapshot = RimeUserDictionaryFile.forImport(source.readText())
        val normalized = File.createTempFile("pinyin-import-", ".userdb.txt", context.cacheDir)
        try {
            normalized.writeText(snapshot)
            initialize(context)
            closingSessions("user_dict_import", normalized.absolutePath)
            Unit
        } finally { normalized.delete() }
    }

    /** Model mutation and engine reload are serialized with every IME session operation. */
    fun changeWanxiangModel(context: Context, mutation: () -> Unit) = RimeTaskQueue.run {
        initialize(context)
        val store = WanxiangModels.store(context)
        fun sync(verified: Boolean) {
            val shared = File(context.filesDir, "rime-shared-1.17.0-ice-da1fbe60-v1")
            // Remove old model links in inactive public snapshots too, including dangling symlinks.
            File(shared, "public-updates-v1").walkTopDown().filter { it.name == WanxiangModelStore.NAME }.forEach {
                check(it.delete()) { "Cannot remove stale model link" }
            }
            store.syncTo(shared, verified)
            activeShared?.takeIf { it != shared }?.let { store.syncTo(it, verified) }
        }
        try {
            mutation()
            sync(store.valid())
            closingSessions("reload_model", "")
            isReady = true
            lastInitError = null
        } catch (error: Exception) {
            // Never leave a failed install exposed to native model parsing.
            runCatching {
                store.delete()
                sync(false)
                closingSessions("reload_model", "")
                isReady = true
                lastInitError = null
            }.onFailure { initialized = false; isReady = false; lastInitError = it.message }
            throw error
        }
        Unit
    }

    private fun applySavedFuzzy(context: Context) {
        val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        RimeFuzzyPinyin.deployPending(prefs) { deployFuzzy(context, it) }
    }

    fun applyFuzzyPinyin(context: Context, groups: Set<String>? = null) = RimeTaskQueue.run {
        synchronized(this@OpenLessRime) {
            // Native typing reads the saved groups directly. Only an already
            // active legacy decoder needs a schema rebuild now.
            if (groups != null) {
                initialize(context)
                deployFuzzy(context, groups)
            } else if (initialized) applySavedFuzzy(context)
        }
    }

    private fun deployFuzzy(context: Context, groups: Set<String>) {
        val patch = RimeFuzzyPinyin.customYaml(groups)
        for (schema in listOf("openless_pinyin_learning", "openless_pinyin_private")) {
            val file = File(context.filesDir, "rime-user/$schema.custom.yaml")
            if (patch == null) check(!file.exists() || file.delete()) else file.writeText(patch)
        }
        closingSessions("redeploy", "")
        Unit
    }
}
