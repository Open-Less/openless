package com.openless.app

import android.content.Intent
import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.openless.app.mainui.components.*
import com.openless.app.mainui.capture.MainRecordingPort
import com.openless.app.mainui.capture.MainRecordingOwner
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.host.ComposeActivityRestoration
import com.openless.app.mainui.compose.host.ComposeMainHost
import com.openless.app.mainui.compose.host.ComposeMochiShell
import com.openless.app.mainui.compose.host.HostMode
import com.openless.app.mainui.compose.host.HostModeResolver
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeCoreEvents
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeUiGatewayOwner
import com.openless.app.mainui.navigation.NativeEntryPoints
import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.screens.*
import java.util.ArrayDeque

/** Native Views entry; Activity owns only visible-screen scopes. */
class MainActivity : ComponentActivity(), NativeCoreEvents.Listener {
    private val gateway: NativeUiGateway by lazy {
        (application as? NativeUiGatewayOwner)?.nativeUiGateway
            ?: error("Application does not provide the native UI gateway")
    }
    private val recording: MainRecordingPort? by lazy { (application as? MainRecordingOwner)?.mainRecording }
    private val accountFlow by lazy { androidx.lifecycle.ViewModelProvider(this)[NativeAccountFlow::class.java] }
    private val marketState by lazy { androidx.lifecycle.ViewModelProvider(this)[NativeMarketState::class.java] }
    private var styleDetailId: String? = null
    private var styleDetailView: NativeStyleDetailView? = null
    private var historyDeleteScope: NativeCommandQueue.Scope? = null
    private var historyDeleting = false
    private var historyDeleteDialog: NativeSheetDialog? = null
    private val recordingVisibilityToken = Any()
    private var resumed = false
    private var accountObserver: AutoCloseable? = null
    private var microphoneRequestPending = false
    private val microphonePermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        microphoneRequestPending = false
        val allowed = granted && microphoneGranted()
        screen?.bindRecordingPermission(allowed, false, if (allowed)
            t("已允许麦克风。请再次点按开始录音。", "Microphone allowed. Tap Start recording again.")
            else t("未允许麦克风。可在系统应用设置中开启，再返回手动开始。", "Microphone was not allowed. Enable it in Android app settings, then return and start manually."))
    }
    private val copy = MainUiCopy()
    private val main = Handler(Looper.getMainLooper())
    private lateinit var root: FrameLayout
    private lateinit var body: FrameLayout
    private var edgeBack: com.openless.app.mainui.navigation.NativeEdgeBackGesture? = null

    override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean =
        edgeBack?.dispatch(event) { super.dispatchTouchEvent(it) } ?: super.dispatchTouchEvent(event)
    private lateinit var dock: FloatingMainDock
    private lateinit var dockScrim: NativeBottomChrome
    private var startupScope: NativeCommandQueue.Scope? = null
    private var subscription: NativeCoreEvents.Subscription? = null
    private var screen: NativeMainScreen? = null
    private var screenRouteKey: String? = null
    private var settingsRoute: NativeSettingsRoute? = null
    private val vocabularyState by lazy { androidx.lifecycle.ViewModelProvider(this)[NativeVocabularyState::class.java] }
    private val historyState by lazy { androidx.lifecycle.ViewModelProvider(this)[NativeHistoryState::class.java] }
    private val styleLibraryState by lazy { androidx.lifecycle.ViewModelProvider(this)[NativeStyleLibraryState::class.java] }
    private var pendingStyleImport: android.net.Uri? = null
    private val styleImport = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            pendingStyleImport = uri
            if (screen?.importStyle(uri) == true) pendingStyleImport = null
        }
    }
    private val settingsHomeState by lazy { androidx.lifecycle.ViewModelProvider(this)[NativeSettingsHomeState::class.java] }
    private var themeMode = "system"
    private val currentTheme get() = MainUiTheme.appearance(this, themeMode)
    private var historyItemsToRestore = 0
    private var sourceClearance = 0
    private var detailId: String? = null
    private var detailRecord: NativeHistoryRecord? = null
    private var detailView: NativeHistoryDetailView? = null
    private var detailScroll = 0
    private var detailReadScope: NativeCommandQueue.Scope? = null
    private var detailEpoch = 0L
    private var refreshAfterDetail = false
    private var capabilities: NativeMainCapabilities? = null
    private var destination = MainDestination.OVERVIEW
    private var section = StyleSection.MY_STYLES
    private var keyboardVisible = false
    private var bottomInset = 0
    private var modalVisible = false
    private var epoch = 0L
    private var active = false
    private var uncertainMutation = false
    private var voiceEditNotice = false
    private var noticeDialog: NativeSheetDialog? = null
    private var hostMode = HostMode.VIEWS
    private var composeHost: ComposeMainHost? = null
    private val scrollPositions = mutableMapOf<String, Int>()
    private val backStack = ArrayDeque<String>()
    private val refresh = Runnable {
        if (active && destination != MainDestination.VOCABULARY && !(destination == MainDestination.STYLE && section == StyleSection.MY_STYLES) && detailId == null && styleDetailId == null && settingsRoute == null && noticeDialog == null && screen?.hasModal != true && screen?.isBusy != true && screen?.hasLiveRecording != true && screen?.isSelectingVocabulary != true && capabilities != null && !(destination == MainDestination.SETTINGS && settingsHomeState.searchOpen)) showRoute(false)
    }
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private fun routeKey() = destination.name + ":" + section.name + (settingsRoute?.let { ":${it.page}:${it.channelId.orEmpty()}:${it.ancestors.joinToString(",") { page -> page.name }}" } ?: "")

    override fun attachBaseContext(newBase: android.content.Context) {
        val language = newBase.getSharedPreferences("openless_main_appearance", android.content.Context.MODE_PRIVATE).getString("locale", null)
        if (language == null) super.attachBaseContext(newBase) else {
            val locale = java.util.Locale.forLanguageTag(language)
            java.util.Locale.setDefault(locale)
            val config = android.content.res.Configuration(newBase.resources.configuration).apply { setLocale(locale) }
            super.attachBaseContext(newBase.createConfigurationContext(config))
        }
    }
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        accountObserver = accountFlow.observe { if (accountFlow.notice == "signed_in") screen?.refreshAccountPresentation() }
        WindowCompat.setDecorFitsSystemWindows(window, false)
        destination = savedInstanceState?.getString("main.destination")?.let { name ->
            MainDestination.values().firstOrNull { it.name == name }
                ?: MainDestination.values().firstOrNull { it.name.equals(name, ignoreCase = true) }
        } ?: MainDestination.OVERVIEW
        section = savedInstanceState?.getString("main.section")?.let { name ->
            StyleSection.values().firstOrNull { it.name == name }
                ?: StyleSection.values().firstOrNull { it.name.equals(name, ignoreCase = true) }
        } ?: StyleSection.MY_STYLES
        savedInstanceState?.getBundle("main.scrolls")?.let { values ->
            values.keySet().forEach { key -> scrollPositions[key] = values.getInt(key).coerceAtLeast(0) }
        }
        savedInstanceState?.getStringArrayList("main.stack")?.forEach { backStack.addLast(it) }
        uncertainMutation = savedInstanceState?.getBoolean("main.uncertainMutation", false) ?: false
        if (destination == MainDestination.SETTINGS) {
            settingsRoute = NativeSettingsRoute.Page.values().firstOrNull { it.name == savedInstanceState?.getString("main.settingsPage") }
                ?.let { page ->
                    val savedParents = savedInstanceState?.getStringArrayList("main.settingsAncestors")
                    runCatching { NativeSettingsRoute(page, savedInstanceState?.getString("main.channelId"),
                        savedParents?.map { NativeSettingsRoute.Page.valueOf(it) } ?: NativeSettingsRoute(page).ancestors) }.getOrNull()
                }
        }
        if (savedInstanceState != null) {
            settingsHomeState.query = savedInstanceState.getString("main.settingsQuery").orEmpty()
            settingsHomeState.searchOpen = savedInstanceState.getBoolean("main.settingsSearchOpen", false)
        }
        historyItemsToRestore = savedInstanceState?.getInt("main.historyShown", 0)?.coerceAtLeast(0) ?: 0
        detailId = savedInstanceState?.getString("main.historyDetailId")?.takeIf { it.isNotBlank() }
        detailScroll = savedInstanceState?.getInt("main.historyDetailScroll", 0)?.coerceAtLeast(0) ?: 0
        styleDetailId = savedInstanceState?.getString("main.styleDetailId")
        sourceClearance = savedInstanceState?.getInt("main.sourceClearance", 0)?.coerceAtLeast(0) ?: 0
        if (savedInstanceState != null) {
            styleLibraryState.detailId = savedInstanceState.getString("main.installedStyleId")
            styleLibraryState.contentOpen = savedInstanceState.getBoolean("main.styleContent", false)
            styleLibraryState.segment = savedInstanceState.getInt("main.styleSegment", 0).coerceIn(0, 1)
            styleLibraryState.editing = savedInstanceState.getBoolean("main.stylesEditing", false)
            styleLibraryState.rootScroll = savedInstanceState.getInt("main.styleRootScroll", 0).coerceAtLeast(0)
            pendingStyleImport = savedInstanceState.getString("main.styleImport")?.let(android.net.Uri::parse)
        }
        if (savedInstanceState == null) readEntryIntent(intent)
        hostMode = HostModeResolver.resolve(intent, BuildConfig.DEBUG)
        if (hostMode == HostMode.COMPOSE) {
            installComposeHost()
            installComposeBackHandler()
            return
        }
        val theme = currentTheme
        root = FrameLayout(this).apply { background = theme.canvasDrawable(this@MainActivity) }
        body = FrameLayout(this)
        edgeBack = com.openless.app.mainui.navigation.NativeEdgeBackGesture(body, allowed = {
            active && capabilities != null && !keyboardVisible && !modalVisible && noticeDialog == null &&
                !historyDeleting && historyDeleteDialog == null && screen?.isBusy != true && screen?.hasModal != true &&
                styleDetailView?.busy != true && (detailId != null || styleDetailId != null || screen?.hasInstalledStyleDetail == true || settingsRoute != null || !MainDockModel.isRoot(destination, section))
        }, pop = { onBackPressedDispatcher.onBackPressed() })
        root.addView(body, FrameLayout.LayoutParams(-1, -1))
        dockScrim = NativeBottomChrome(this, theme)
        root.addView(dockScrim, FrameLayout.LayoutParams(-1, dp(108), Gravity.BOTTOM))
        dock = FloatingMainDock(this, DockLabels(t("概览", "Home"), t("历史", "History"), t("词典", "Words"),
            t("设置", "Settings"), t("风格", "Style"), t("我的风格", "My styles"), t("风格市场", "Market"), t("翻译", "Translate")),
            onDestination = { next -> navigate(next) },
            onStyleSection = { next -> navigate(MainDestination.STYLE, next) }, theme = theme)
        root.addView(dock, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM).apply {
            marginStart = dp(16); marginEnd = dp(16); bottomMargin = dp(MainUiSpace.DOCK_BOTTOM_GAP)
        })
        dock.onMenuChanged = { open ->
            body.importantForAccessibility = if (open) View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS else View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
            body.animate().scaleX(if (open) 0.98f else 1f).scaleY(if (open) 0.98f else 1f).setDuration(240).start()
            if (android.os.Build.VERSION.SDK_INT >= 31) body.setRenderEffect(if (open)
                android.graphics.RenderEffect.createBlurEffect(dp(14f), dp(14f), android.graphics.Shader.TileMode.CLAMP) else null)
        }
        dock.onContextAction = { tab ->
            if (tab == MainDestination.VOCABULARY) screen?.addVocabularyFromDock()
            else styleImport.launch(arrayOf("application/zip", "application/octet-stream"))
        }
        dock.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> updateClearance() }
        setContentView(root)
        syncStatusBarAppearance()
        ViewCompat.setOnApplyWindowInsetsListener(root) { _, insets ->
            val system = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            keyboardVisible = insets.isVisible(WindowInsetsCompat.Type.ime())
            bottomInset = insets.getInsets(WindowInsetsCompat.Type.navigationBars()).bottom
            body.setPadding(system.left, system.top, system.right, if (keyboardVisible) maxOf(ime.bottom, bottomInset) else 0)
            val params = dock.layoutParams as FrameLayout.LayoutParams
            params.leftMargin = system.left + dp(16)
            params.rightMargin = system.right + dp(16)
            params.bottomMargin = bottomInset + dp(MainUiSpace.DOCK_BOTTOM_GAP)
            dock.layoutParams = params
            updateDock()
            insets
        }
        ViewCompat.requestApplyInsets(root)
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (dock.closeMenu()) return
                if (keyboardVisible) {
                    WindowCompat.getInsetsController(window, root).hide(WindowInsetsCompat.Type.ime())
                    return
                }
                if (screen?.isBusy == true || screen?.hasModal == true) return
                if (historyDeleting || historyDeleteDialog?.isShowing == true || styleDetailView?.busy == true) return
                if (screen?.closeInstalledStyleDetail() == true) return
                if (screen?.exitVocabularySelection() == true) return
                if (screen?.closeTranslationMode() == true) return
                if (screen?.closeSettingsSearch() == true) return
                if (styleDetailId != null) { if (styleDetailView?.closeContent() != true) closeStyleDetail(); return }
                if (detailId != null) { closeHistoryDetail(); return }
                if (settingsRoute != null) { openSettingsPage(settingsRoute?.parent); return }
                if (backStack.isNotEmpty()) {
                    restoreRoute(backStack.removeLast())
                    showRoute(false)
                } else if (destination != MainDestination.OVERVIEW) {
                    destination = MainDestination.OVERVIEW; showRoute(false)
                } else {
                    isEnabled = false
                    try { onBackPressedDispatcher.onBackPressed() } finally { isEnabled = true }
                }
            }
        })
    }

    override fun onStart() {
        super.onStart()
        active = true
        if (hostMode == HostMode.COMPOSE) {
            recording?.setVisible(recordingVisibilityToken, false)
            composeHost?.onStart()
            return
        }
        subscription = NativeCoreEvents.observe(this)
        beginStartup()
    }
    override fun onResume() {
        super.onResume()
        resumed = true
        if (hostMode == HostMode.COMPOSE) {
            recording?.setVisible(recordingVisibilityToken, false)
            return
        }
        capabilities?.let { accountFlow.resume(gateway, it.commands) }
        screen?.bindRecordingPermission(microphoneGranted(), microphoneRequestPending)
        (application as? OpenLessApplication)?.reconcileOverlay()
        screen?.refreshPlatformStatus()
        updateRecordingVisibility()
    }
    override fun onPause() {
        accountFlow.pause()
        detailView?.pausePlayback()
        resumed = false
        recording?.setVisible(recordingVisibilityToken, false)
        super.onPause()
    }
    override fun onStop() {
        edgeBack?.reset()
        active = false
        if (hostMode == HostMode.COMPOSE) {
            recording?.setVisible(recordingVisibilityToken, false)
            composeHost?.onStop()
            super.onStop()
            return
        }
        recording?.setVisible(recordingVisibilityToken, false)
        main.removeCallbacks(refresh)
        subscription?.close(); subscription = null
        startupScope?.close(); startupScope = null
        saveScroll()
        if (screen?.isBusy == true) uncertainMutation = true
        screen?.dispose(); screen = null
        cancelDetailRead()
        detailView?.dispose(); detailView = null
        styleDetailView?.dispose(); styleDetailView = null
        if (historyDeleting) { detailRecord = null; refreshAfterDetail = true }
        historyDeleteScope?.close(); historyDeleteScope = null; historyDeleting = false
        historyDeleteDialog?.dismiss(); historyDeleteDialog = null
        noticeDialog?.dismiss(); noticeDialog = null
        super.onStop()
    }
    override fun onDestroy() {
        accountObserver?.close(); accountObserver = null
        main.removeCallbacks(refresh)
        if (hostMode == HostMode.COMPOSE) {
            recording?.setVisible(recordingVisibilityToken, false)
            composeHost?.close()
            composeHost = null
            super.onDestroy()
            return
        }
        recording?.setVisible(recordingVisibilityToken, false)
        startupScope?.close()
        subscription?.close()
        screen?.dispose()
        cancelDetailRead()
        detailView?.dispose(); detailView = null
        styleDetailView?.dispose(); styleDetailView = null
        historyDeleteScope?.close(); historyDeleteScope = null
        historyDeleteDialog?.dismiss(); historyDeleteDialog = null
        noticeDialog?.dismiss(); noticeDialog = null
        super.onDestroy()
    }
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (hostMode == HostMode.COMPOSE) {
            if (composeHost?.state?.bridge?.mutation == com.openless.app.mainui.compose.bridge.MutationState.IN_FLIGHT) return
            setIntent(intent)
            readEntryIntent(intent)
            composeHost?.replaceRoute(composeRoute(destination), composeSection(section))
            if (voiceEditNotice) {
                composeHost?.showMigrationNotice()
                voiceEditNotice = false
            }
            return
        }
        if (historyDeleting || historyDeleteDialog != null || styleDetailView?.busy == true || screen?.isBusy == true || screen?.hasModal == true || noticeDialog != null) return
        setIntent(intent)
        cancelDetailRead()
        settingsRoute = null
        detailId = null; detailRecord = null; detailScroll = 0; refreshAfterDetail = false
        styleDetailId = null
        readEntryIntent(intent)
        if (active && capabilities != null) showRoute(false)
    }
    private fun readEntryIntent(intent: Intent?) {
        val target = intent?.getStringExtra(NativeEntryPoints.EXTRA_DESTINATION)
        destination = when (target) {
            "overview" -> MainDestination.OVERVIEW
            "history" -> MainDestination.HISTORY
            "vocabulary" -> MainDestination.VOCABULARY
            "settings" -> MainDestination.SETTINGS
            "style" -> MainDestination.STYLE
            else -> destination
        }
        if (intent?.getStringExtra(NativeEntryPoints.EXTRA_PANEL) == "voice-edit") voiceEditNotice = true
    }
    override fun onSaveInstanceState(outState: Bundle) {
        if (hostMode == HostMode.COMPOSE) {
            composeHost?.saveRestoration()?.let { restoration ->
                val mapped = ComposeActivityRestoration.from(restoration)
                outState.putBoolean("main.uncertainMutation", mapped.uncertainMutation)
                outState.putString("main.destination", mapped.route)
                outState.putString("main.section", mapped.section)
                outState.putStringArrayList("main.stack", ArrayList(mapped.backStack))
                val positions = Bundle()
                mapped.scrollPositions.forEach { (key, value) -> positions.putInt(key, value) }
                outState.putBundle("main.scrolls", positions)
            }
            super.onSaveInstanceState(outState)
            return
        }
        saveScroll()
        outState.putBoolean("main.uncertainMutation", uncertainMutation || screen?.isBusy == true)
        outState.putString("main.destination", destination.name)
        outState.putString("main.section", section.name)
        outState.putString("main.settingsPage", settingsRoute?.page?.name)
        outState.putString("main.channelId", settingsRoute?.channelId)
        settingsRoute?.let { outState.putStringArrayList("main.settingsAncestors", ArrayList(it.ancestors.map { p -> p.name })) }
        outState.putString("main.settingsQuery", settingsHomeState.query)
        outState.putBoolean("main.settingsSearchOpen", settingsHomeState.searchOpen)
        outState.putInt("main.historyShown", historyItemsToRestore)
        outState.putInt("main.sourceClearance", sourceClearance)
        // Persist identity, not potentially megabytes of transcript text in the Binder Bundle.
        outState.putString("main.styleDetailId", styleDetailId)
        outState.putString("main.installedStyleId", styleLibraryState.detailId)
        outState.putBoolean("main.styleContent", styleLibraryState.contentOpen)
        outState.putInt("main.styleSegment", styleLibraryState.segment)
        outState.putBoolean("main.stylesEditing", styleLibraryState.editing)
        outState.putInt("main.styleRootScroll", styleLibraryState.rootScroll)
        outState.putString("main.styleImport", pendingStyleImport?.toString())
        outState.putString("main.historyDetailId", detailId)
        outState.putInt("main.historyDetailScroll", detailScroll)
        outState.putStringArrayList("main.stack", ArrayList(backStack))
        val positions = Bundle()
        scrollPositions.forEach { (key, value) -> positions.putInt(key, value) }
        outState.putBundle("main.scrolls", positions)
        super.onSaveInstanceState(outState)
    }
    private fun installComposeHost() {
        val restoration = Issue14Restoration(
            route = composeRoute(destination),
            section = composeSection(section),
            scrollPositions = scrollPositions.toMap(),
            backStack = backStack.toList(),
            uncertainMutation = uncertainMutation,
        )
        composeHost = ComposeMainHost(
            context = applicationContext,
            gateway = gateway,
            initialRestoration = ComposeActivityRestoration.toCompose(restoration),
            initialMigrationNotice = if (voiceEditNotice) {
                voiceEditNotice = false
                "Voice edit is being migrated. No external text will be read, replaced, or written."
            } else null,
            onReturnToViews = { returnToViews() },
        )
        val view = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            this@apply.setContent {
                composeHost?.let { host ->
                    ComposeMochiShell(state = host.state, onIntent = host::dispatch)
                }
            }
        }
        setContentView(view)
    }

    private fun installComposeBackHandler() {
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                val insets = ViewCompat.getRootWindowInsets(window.decorView)
                if (insets?.isVisible(WindowInsetsCompat.Type.ime()) == true) {
                    WindowCompat.getInsetsController(window, window.decorView)
                        .hide(WindowInsetsCompat.Type.ime())
                    return
                }
                if (composeHost?.handleBack() == true) return
                isEnabled = false
                try { onBackPressedDispatcher.onBackPressed() } finally { isEnabled = true }
            }
        })
    }

    private fun returnToViews() {
        composeHost?.saveRestoration()?.let(::applyComposeRestoration)
        composeHost?.close()
        composeHost = null
        hostMode = HostMode.VIEWS
        setIntent(Intent(this, MainActivity::class.java).putExtra(HostModeResolver.EXTRA_FORCE_VIEWS, true))
        recreate()
    }

    private fun applyComposeRestoration(restoration: Issue14Restoration) {
        val mapped = ComposeActivityRestoration.from(restoration)
        destination = MainDestination.values().firstOrNull { it.name == mapped.route } ?: destination
        section = StyleSection.values().firstOrNull { it.name == mapped.section } ?: section
        scrollPositions.clear()
        scrollPositions.putAll(mapped.scrollPositions)
        backStack.clear()
        mapped.backStack.forEach(backStack::addLast)
        uncertainMutation = uncertainMutation || mapped.uncertainMutation
    }

    private fun composeRoute(value: MainDestination): String = when (value) {
        MainDestination.OVERVIEW -> "overview"
        MainDestination.HISTORY -> "history"
        MainDestination.VOCABULARY -> "vocabulary"
        MainDestination.SETTINGS -> "settings"
        MainDestination.STYLE -> "style"
    }

    private fun composeSection(value: StyleSection): String = when (value) {
        StyleSection.MY_STYLES -> "my-styles"
        StyleSection.MARKETPLACE -> "marketplace"
        StyleSection.TRANSLATION -> "translation"
    }
    private fun beginStartup() {
        val current = ++epoch
        startupScope?.close()
        val scope = gateway.openScope().also { startupScope = it }
        capabilities = null
        updateRecordingVisibility()
        showStatus(t("正在连接原生数据服务…", "Connecting native data service…"))
        gateway.initialize(applicationContext, scope) { startup ->
            if (!active || epoch != current) return@initialize
            startup.fold(onSuccess = { snapshot ->
                snapshot.optJSONObject("preferences")?.optString("themeMode")?.let(::setThemeMode)
                gateway.invoke(scope, "get_native_capabilities", decode = NativeScreenData::capabilities) { result ->
                    if (!active || epoch != current) return@invoke
                    result.fold(onSuccess = { caps ->
                        capabilities = caps
                        showRoute(false)
                    }, onFailure = { showStartupError() })
                }
            }, onFailure = { showStartupError() })
        }
    }
    private fun setThemeMode(mode: String) {
        if (mode !in setOf("system", "light", "dark")) return
        themeMode = mode
        val theme = currentTheme
        root.background = theme.canvasDrawable(this)
        dockScrim.updateTheme(theme)
        dock.updateTheme(theme)
        syncStatusBarAppearance()
    }
    private fun syncStatusBarAppearance() {
        // The status bar is transparent: contrast follows the effective app canvas,
        // not the device theme from which the Activity was originally inflated.
        window.statusBarColor = android.graphics.Color.TRANSPARENT
        window.navigationBarColor = android.graphics.Color.TRANSPARENT
        if (android.os.Build.VERSION.SDK_INT >= 28) window.navigationBarDividerColor = android.graphics.Color.TRANSPARENT
        if (android.os.Build.VERSION.SDK_INT >= 29) {
            window.isStatusBarContrastEnforced = false
            window.isNavigationBarContrastEnforced = false
        }
        val light = androidx.core.graphics.ColorUtils.calculateLuminance(currentTheme.canvas) > 0.5
        WindowCompat.getInsetsController(window, root).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
    }
    private fun showStartupError() {
        showStatus(t("原生数据服务尚未准备完成。未启用录音或悬浮窗。", "Native data service is not ready. Recording and overlay have not been enabled."), true)
    }
    private fun showStatus(message: String, retry: Boolean = false) {
        saveScroll()
        cancelDetailRead()
        detailView?.dispose(); detailView = null
        styleDetailView?.dispose(); styleDetailView = null
        screen?.dispose(); screen = null
        body.removeAllViews()
        val column = MainUiViews.column(this, 24)
        column.addView(MainUiViews.text(this, message, 16f))
        if (retry) column.addView(MainUiViews.action(this, t("重试连接", "Retry connection"), onClick = { beginStartup() }))
        body.addView(column)
        updateDock()
    }
    private fun saveScroll() {
        screen?.let { current ->
            screenRouteKey?.let { scrollPositions[it] = current.scrollPosition }
            sourceClearance = current.scroll.paddingBottom
            if (current.destination == MainDestination.HISTORY && current.historyItemsShown > 0)
                historyItemsToRestore = current.historyItemsShown
        }
        if (detailRecord != null) detailView?.let { detailScroll = it.scrollPosition }
    }
    private fun navigate(next: MainDestination, nextSection: StyleSection = section) {
        if (detailId != null || styleDetailId != null || noticeDialog != null || screen?.hasModal == true || screen?.isBusy == true) return
        if (destination == next && (next != MainDestination.STYLE || section == nextSection)) return
        saveScroll()
        if (MainDockModel.isRoot(next, nextSection) && MainDockModel.isRoot(destination, section)) backStack.clear()
        else backStack.addLast(routeKey())
        while (backStack.size > 32) backStack.removeFirst()
        settingsRoute = null
        destination = next; section = nextSection
        showRoute(false)
    }
    private fun animatePage(view: View, sideways: Float = 0f, expand: Boolean = false) {
        if (!android.animation.ValueAnimator.areAnimatorsEnabled()) return
        view.animate().cancel()
        view.alpha = if (expand) 0.45f else 0.72f
        view.translationX = sideways
        view.scaleX = if (expand) 0.96f else 1f
        view.scaleY = view.scaleX
        view.animate().alpha(1f).translationX(0f).scaleX(1f).scaleY(1f)
            .setDuration(if (expand) 230 else 180)
            .setInterpolator(android.view.animation.PathInterpolator(0.22f, 1f, 0.36f, 1f)).start()
    }
    private fun openSettingsPage(next: NativeSettingsRoute?) {
        if (destination != MainDestination.SETTINGS || noticeDialog != null || screen?.isBusy == true || screen?.hasModal == true) return
        saveScroll()
        settingsRoute = next
        showRoute(false)
    }
    private fun restoreRoute(key: String) {
        saveScroll()
        val parts = key.split(':')
        destination = MainDestination.values().firstOrNull { it.name == parts.firstOrNull() } ?: MainDestination.OVERVIEW
        section = StyleSection.values().firstOrNull { it.name == parts.getOrNull(1) } ?: StyleSection.MY_STYLES
        settingsRoute = if (destination == MainDestination.SETTINGS) NativeSettingsRoute.Page.values()
            .firstOrNull { it.name == parts.getOrNull(2) }?.let { page -> runCatching { NativeSettingsRoute(page, parts.getOrNull(3)?.takeIf(String::isNotBlank),
                parts.getOrNull(4)?.split(',')?.filter(String::isNotBlank)?.map { NativeSettingsRoute.Page.valueOf(it) }
                    ?: NativeSettingsRoute(page).ancestors) }.getOrNull() } else null
    }
    private fun showRoute(resetScroll: Boolean) {
        val caps = capabilities ?: return
        // Legacy persisted provider pages predate the HTML-aligned sheet. Restore only
        // their source page, never an orphan full-screen form or an unsaved secret draft.
        settingsRoute = settingsRoute?.let { route ->
            if (route.page in setOf(NativeSettingsRoute.Page.ASR_EDITOR, NativeSettingsRoute.Page.LLM_EDITOR, NativeSettingsRoute.Page.OMNI_EDITOR)) route.parent ?: NativeSettingsRoute(NativeSettingsRoute.Page.DEVELOPER)
            else route
        }
        saveScroll()
        cancelDetailRead()
        detailView?.dispose(); detailView = null
        styleDetailView?.dispose(); styleDetailView = null
        screen?.dispose(); screen = null
        com.openless.app.mainui.components.beginContentTransition(body)
        for (index in 0 until body.childCount) com.openless.app.mainui.components.setTreeEnabled(body.getChildAt(index), false)
        body.removeAllViews()
        val next = NativeMainScreen(this, gateway, destination, section, caps, uncertainMutation = uncertainMutation,
            recordingPort = recording, microphoneGranted = microphoneGranted(), onRecordingStart = { requestRecordingStart() },
            navigate = { navigate(it) }, openHistoryDetail = ::openHistoryDetail,
            restoredHistoryItems = historyItemsToRestore,
            settingsRoute = settingsRoute, openSettingsPage = ::openSettingsPage, accountFlow = accountFlow,
            settingsHomeState = settingsHomeState, vocabularyState = vocabularyState, historyState = historyState, styleLibraryState = styleLibraryState,
            onImportStyle = { runCatching { styleImport.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")) }
                .onFailure { NativeToast.show(this, t("无法打开文件选择器", "Could not open file picker"), currentTheme) } },
            openStyleMarket = { navigate(MainDestination.STYLE, StyleSection.MARKETPLACE) },
            onChromeChanged = { updateDock() },
            marketState = marketState, openStyleDetail = ::openStyleDetail,
            theme = currentTheme, onThemeChanged = { mode -> setThemeMode(mode); showRoute(false) },
            onBack = { onBackPressedDispatcher.onBackPressed() },
            modalChanged = { visible -> modalVisible = visible; updateDock() })
        uncertainMutation = false
        screen = next
        if (resumed) accountFlow.resume(gateway, caps.commands)
        screenRouteKey = routeKey()
        body.addView(next.scroll, FrameLayout.LayoutParams(-1, -1))
        body.addView(next.navigationBar, FrameLayout.LayoutParams(-1, dp(56), Gravity.TOP))
        body.addView(next.bottomBar, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM).apply {
            marginStart = dp(16); marginEnd = dp(16)
        })
        next.bottomBar.addOnLayoutChangeListener { _, _, top, _, bottom, _, oldTop, _, oldBottom ->
            if (bottom - top != oldBottom - oldTop) updateClearance()
        }
        if (detailId != null || styleDetailId != null) next.setBottomClearance(sourceClearance)
        if (detailId != null) showHistoryDetailPage()
        else if (styleDetailId != null) showStyleDetailPage()
        if (voiceEditNotice && detailId == null && styleDetailId == null) {
            voiceEditNotice = false
            modalVisible = true
            noticeDialog = NativeSheetDialog.Builder(this, currentTheme)
                .setTitle(t("选区语音编辑迁移中", "Voice edit is being migrated"))
                .setMessage(t("原生编辑端口尚未接入。不会读取、覆盖或写入外部输入框。", "The native editor port is not connected. No external text will be read, replaced or inserted."))
                .setPositiveButton(t("知道了", "OK"), null).create().also { dialog ->
                    dialog.setOnDismissListener { noticeDialog = null; modalVisible = false; updateDock() }
                    dialog.show()
                }
        }
        updateDock()
        val position = if (resetScroll) 0 else scrollPositions[routeKey()] ?: 0
        next.restoreScroll(position)
        next.bindRecordingPermission(microphoneGranted(), microphoneRequestPending)
        pendingStyleImport?.let { uri -> if (next.importStyle(uri)) pendingStyleImport = null }
        updateRecordingVisibility()
    }
    private fun openHistoryDetail(record: NativeHistoryRecord) {
        if (!active || detailId != null || noticeDialog != null || screen?.hasModal == true || screen?.isBusy == true) return
        saveScroll()
        currentFocus?.clearFocus()
        WindowCompat.getInsetsController(window, root).hide(WindowInsetsCompat.Type.ime())
        detailId = record.id
        detailRecord = record
        detailScroll = 0
        showHistoryDetailPage()
        detailView?.let { animatePage(it, expand = true) }
    }
    private fun showHistoryDetailPage() {
        screen?.navigationBar?.visibility = View.INVISIBLE
        screen?.scroll?.apply {
            visibility = View.INVISIBLE
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        val page = NativeHistoryDetailView(this, ::closeHistoryDetail, currentTheme,
            onDelete = if ("delete_native_history_entry" in capabilities?.commands.orEmpty()) ::confirmHistoryDelete else null)
        detailView = page
        body.addView(page, FrameLayout.LayoutParams(-1, -1))
        val record = detailRecord
        if (record != null) {
            page.bind(record)
            page.restoreScroll(detailScroll)
        } else restoreHistoryDetail()
        updateDock()
        updateRecordingVisibility()
    }
    private fun openStyleDetail(pack: NativeMarketPack) {
        if (!active || styleDetailId != null || screen?.isBusy == true || screen?.hasModal == true) return
        saveScroll()
        styleDetailId = pack.id
        currentFocus?.clearFocus()
        WindowCompat.getInsetsController(window, root).hide(WindowInsetsCompat.Type.ime())
        showStyleDetailPage()
        styleDetailView?.let { animatePage(it, expand = true) }
    }
    private fun showStyleDetailPage() {
        val id = styleDetailId ?: return
        screen?.navigationBar?.visibility = View.INVISIBLE
        screen?.bottomBar?.visibility = View.INVISIBLE
        screen?.scroll?.apply { visibility = View.INVISIBLE; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS }
        styleDetailView = NativeStyleDetailView(this, gateway, marketState, id, marketState.rows.firstOrNull { it.id == id },
            capabilities?.commands.orEmpty(), currentTheme, ::closeStyleDetail).also { body.addView(it, FrameLayout.LayoutParams(-1, -1)) }
        updateDock(); updateRecordingVisibility()
    }
    private fun closeStyleDetail() {
        if (!active || styleDetailView?.busy == true) return
        styleDetailView?.let { it.dispose(); body.removeView(it) }
        styleDetailView = null; styleDetailId = null
        screen?.scroll?.apply { visibility = View.VISIBLE; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO }
        screen?.navigationBar?.visibility = View.VISIBLE
        screen?.bottomBar?.visibility = View.VISIBLE
        screen?.refreshInstalledPresentation()
        updateDock(); updateRecordingVisibility()
    }
    private fun confirmHistoryDelete() {
        val id = detailId ?: return
        if (!active || historyDeleting || historyDeleteDialog?.isShowing == true) return
        val sheet = NativeSheetDialog.Builder(this, currentTheme).setTitle(t("删除这条历史及录音？", "Delete this history entry and its recordings?"))
            .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("删除", "Delete"), null).create()
        historyDeleteDialog = sheet
        sheet.setOnDismissListener { if (historyDeleteDialog === sheet) historyDeleteDialog = null }
        sheet.show()
        sheet.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            if (historyDeleting) return@setOnClickListener
            historyDeleting = true
            sheet.setCancelable(false); sheet.setCanceledOnTouchOutside(false)
            sheet.getButton(android.content.DialogInterface.BUTTON_POSITIVE).isEnabled = false
            sheet.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).isEnabled = false
            val scope = gateway.openScope().also { historyDeleteScope = it }
            gateway.invoke(scope, "delete_native_history_entry", org.json.JSONObject().put("id", id), { it as org.json.JSONObject }) { reply ->
                if (!active || detailId != id) return@invoke
                historyDeleting = false
                historyDeleteScope?.close(); historyDeleteScope = null
                reply.fold({ result ->
                    sheet.dismiss(); historyDeleteDialog = null
                    refreshAfterDetail = false
                    closeHistoryDetail()
                    screen?.removeHistoryConfirmed(id)
                    if (!result.optBoolean("recordingFilesRemoved", true)) NativeToast.show(this,
                        t("记录已删除，但部分录音文件未能清理。", "Entry deleted, but some audio files could not be removed."), currentTheme)
                }, {
                    sheet.setCancelable(true); sheet.setCanceledOnTouchOutside(true)
                    sheet.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).apply { isEnabled = true; text = t("关闭并检查", "Close and check") }
                    NativeToast.show(this, t("删除结果未确认，不会自动重试。", "Deletion was not confirmed; it will not be retried automatically."), currentTheme)
                })
            }
        }
    }
    private fun cancelDetailRead() {
        detailEpoch++
        detailReadScope?.close(); detailReadScope = null
    }
    private fun restoreHistoryDetail() {
        val id = detailId ?: return
        val page = detailView ?: return
        val caps = capabilities ?: return
        cancelDetailRead()
        val generation = detailEpoch
        val scope = gateway.openScope().also { detailReadScope = it }
        page.showLoading()
        val paged = "get_history_page" in caps.commands
        val command = if (paged) "get_history_page" else "get_history"
        if (command !in caps.commands) { page.showFailure(::restoreHistoryDetail); return }
        fun request(offset: Int) {
            val args = if (paged) org.json.JSONObject().put("offset", offset).put("limit", 100) else org.json.JSONObject()
            gateway.invoke(scope, command, args, decode = { value ->
                if (paged) {
                    val records = NativeScreenData.historyPage(value)
                    val next = offset + records.items.size
                    records.items.firstOrNull { it.id == id } to
                        if (records.items.isNotEmpty() && next < records.total) next else null
                } else NativeScreenData.historyRecord(value, id) to null
            }) { reply ->
                if (!active || detailEpoch != generation || detailId != id || detailView !== page) return@invoke
                reply.fold(onSuccess = { (record, next) ->
                    if (record != null) {
                        detailRecord = record
                        page.bind(record)
                        page.restoreScroll(detailScroll)
                    } else if (next != null) request(next)
                    else page.showUnavailable()
                }, onFailure = { page.showFailure(::restoreHistoryDetail) })
            }
        }
        request(0)
    }
    private fun closeHistoryDetail() {
        if (!active || detailId == null || historyDeleting || historyDeleteDialog?.isShowing == true) return
        cancelDetailRead()
        detailView?.let { it.dispose(); body.removeView(it) }
        detailView = null
        detailId = null; detailRecord = null; detailScroll = 0
        screen?.navigationBar?.visibility = View.VISIBLE
        screen?.scroll?.apply {
            visibility = View.VISIBLE
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
        if (refreshAfterDetail) {
            refreshAfterDetail = false
            showRoute(false)
        } else {
            updateDock()
            updateRecordingVisibility()
        }
        screen?.scroll?.let { animatePage(it) }
    }
    private fun microphoneGranted(): Boolean = ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    private fun requestRecordingStart() {
        val port = recording ?: return
        if (!active || !resumed || !(destination == MainDestination.SETTINGS && settingsRoute?.page == NativeSettingsRoute.Page.RECORDING) || capabilities?.voice != true ||
            microphoneRequestPending || detailId != null || styleDetailId != null || noticeDialog != null) return
        if (microphoneGranted()) {
            port.startFromUserGesture()
            return
        }
        if (shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)) {
            modalVisible = true
            noticeDialog = NativeSheetDialog.Builder(this, currentTheme)
                .setTitle(t("麦克风权限", "Microphone permission"))
                .setMessage(t("仅在你点按录音时采集声音。授权后不会自动录音，需要再次点按开始。", "Audio is captured only when you start recording. Allowing permission does not automatically start capture; tap Start again."))
                .setNegativeButton(t("暂不", "Not now"), null)
                .setPositiveButton(t("继续授权", "Continue")) { _, _ -> launchMicrophonePermission() }
                .create().also { dialog ->
                    dialog.setOnDismissListener { noticeDialog = null; modalVisible = false; updateDock() }
                    dialog.show()
                }
            updateDock()
        } else launchMicrophonePermission()
    }
    private fun launchMicrophonePermission() {
        if (microphoneRequestPending) return
        microphoneRequestPending = true
        screen?.bindRecordingPermission(false, true)
        try { microphonePermission.launch(Manifest.permission.RECORD_AUDIO) }
        catch (_: RuntimeException) {
            microphoneRequestPending = false
            screen?.bindRecordingPermission(false, false, t("无法打开授权界面，请在系统应用设置中检查麦克风权限。", "Could not open permission request. Check microphone permission in Android app settings."))
        }
    }
    private fun updateRecordingVisibility() {
        recording?.setVisible(recordingVisibilityToken, active && resumed && detailId == null && styleDetailId == null && destination == MainDestination.SETTINGS && settingsRoute?.page == NativeSettingsRoute.Page.RECORDING && capabilities?.voice == true && screen != null)
    }
    private fun updateDock() {
        if (!::dock.isInitialized) return
        dock.bind(destination, section, enabled = capabilities != null && !modalVisible && detailId == null && styleDetailId == null)
        val visible = capabilities != null && !keyboardVisible && !modalVisible && detailId == null && styleDetailId == null && settingsRoute == null && MainDockModel.isRoot(destination, section) && screen?.isSelectingVocabulary != true && screen?.hasInstalledStyleDetail != true && screen?.hasModal != true
        dock.setDockVisible(visible)
        dockScrim.visibility = if (visible) View.VISIBLE else View.GONE
        updateClearance()
    }
    private fun updateClearance() {
        if (!::dock.isInitialized) return
        screen?.bottomBar?.let { bar ->
            (bar.layoutParams as? FrameLayout.LayoutParams)?.let { params ->
                val bottom = if (keyboardVisible) 0 else bottomInset + dp(MainUiSpace.DOCK_BOTTOM_GAP)
                if (params.bottomMargin != bottom) { params.bottomMargin = bottom; bar.layoutParams = params }
            }
        }
        val clearance = if (screen?.hasBottomSearch == true) (if (keyboardVisible) 0 else bottomInset + dp(MainUiSpace.DOCK_BOTTOM_GAP)) + maxOf(screen?.bottomBar?.height ?: 0, dp(48)) + dp(16)
            else if (screen?.isSelectingVocabulary == true) (if (keyboardVisible) 0 else bottomInset) + maxOf(screen?.bottomBar?.height ?: 0, dp(52)) + dp(16 + MainUiSpace.DOCK_BOTTOM_GAP)
            else if (dock.visibility == View.VISIBLE) bottomInset + dock.height + dp(MainUiSpace.DOCK_BOTTOM_GAP + 16)
            else if (keyboardVisible) 0 else bottomInset
        // Keep the source card/list geometry stable while a fullscreen detail covers it.
        if (detailId == null && styleDetailId == null) screen?.setBottomClearance(clearance)
        styleDetailView?.setBottomClearance(if (keyboardVisible) 0 else bottomInset)
        detailView?.setBottomClearance(if (keyboardVisible) dp(16) else bottomInset + dp(16))
    }
    override fun onCoreEvent(kind: String, payloadJson: String) {
        if (!active || capabilities == null) return
        if (kind == "android:overlay-state" || kind == "backend:bootstrap") screen?.refreshPlatformStatus()
        if (kind == "android:overlay-state") return
        if (detailId != null) { refreshAfterDetail = true; return }
        if (styleDetailId != null) return
        if (destination == MainDestination.STYLE && section == StyleSection.MARKETPLACE) return
        if (destination == MainDestination.VOCABULARY) {
            screen?.invalidateVocabulary()
            return
        }
        if (destination == MainDestination.STYLE && section == StyleSection.MY_STYLES) {
            screen?.invalidateStyles()
            return
        }
        // Events are invalidation hints only; do not parse large JSON or assume recording ownership on main.
        main.removeCallbacks(refresh)
        main.postDelayed(refresh, 250)
    }
}
