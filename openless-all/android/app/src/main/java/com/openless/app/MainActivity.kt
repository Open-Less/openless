package com.openless.app

import android.content.Intent
import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Rect
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.widget.FrameLayout
import android.widget.LinearLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.openless.app.mainui.components.*
import com.openless.app.mainui.capture.MainRecordingCard
import com.openless.app.mainui.capture.MainRecordingPort
import com.openless.app.mainui.capture.MainRecordingOwner
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.host.ComposeActivityRestoration
import com.openless.app.mainui.compose.host.ComposeMainHost
import com.openless.app.mainui.compose.host.ComposeMochiShell
import com.openless.app.mainui.compose.host.ComposeHostHistoryEffect
import com.openless.app.mainui.compose.host.ComposeHostIntent
import com.openless.app.mainui.compose.host.HostMode
import com.openless.app.mainui.compose.host.HostModeResolver
import com.openless.app.mainui.compose.host.truncateHistoryQuery
import com.openless.app.mainui.compose.history.HistoryEffect
import com.openless.app.mainui.compose.history.HistoryRestoration
import com.openless.app.mainui.compose.routes.settings.SettingsRouteEffect
import com.openless.app.mainui.compose.routes.settings.SettingsRouteIntent
import com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure
import com.openless.app.mainui.compose.routes.settings.SettingsRouteSnapshot
import com.openless.app.mainui.compose.routes.styles.StyleRouteEffect
import com.openless.app.mainui.compose.routes.styles.StyleRouteIntent
import com.openless.app.mainui.compose.routes.styles.StyleRoutePage
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryEntry
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRestoration
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeCoreEvents
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeUiGatewayOwner
import com.openless.app.mainui.navigation.NativeEntryPoints
import com.openless.app.mainui.screens.*
import java.util.ArrayDeque
import java.util.BitSet

/**
 * Activity-state key for the settings-save fence. It has to outlive a host switch so the
 * Views fallback cannot read an interrupted Compose save as "nothing was written".
 */
private const val KEY_SETTINGS_SAVE_RECONCILIATION = "main.settingsSaveReconciliation"

/**
 * Maps a failure reported after `update_setting_fields` was dispatched. A decode error,
 * timeout, or any unrecognized outcome may arrive after Core committed; only an explicit
 * pre-commit rejection (for example, an unavailable transport or invalid request) remains
 * an ordinary Error.
 */
internal fun settingsSaveFailureFor(message: String, expectedRevision: Long): SettingsRouteSaveFailure {
    val actual = Regex("actual(?:Preferences)?Revision\\D+(\\d+)", RegexOption.IGNORE_CASE)
        .find(message)?.groupValues?.getOrNull(1)?.toLongOrNull()
    val normalized = message.lowercase()
    val rejectedBeforeCommit = listOf(
        "native transport unavailable",
        "transport unavailable",
        "edits must be an object",
        "expectedrevision is required",
        "expected revision is required",
        "preferences command gate poisoned",
        "preferences command lock poisoned",
        "command arguments must be a json object",
        "operation not performed",
    ).any(normalized::contains)
    return when {
        rejectedBeforeCommit -> SettingsRouteSaveFailure.Error(message.ifBlank { "Settings save failed." })
        normalized.contains("settings changed since") ||
            (normalized.contains("revision") && normalized.contains("expected") &&
                (normalized.contains("actual") || normalized.contains("conflict") ||
                    normalized.contains("mismatch") || normalized.contains("stale"))) ->
            SettingsRouteSaveFailure.Conflict(expectedRevision, actual)
        else -> SettingsRouteSaveFailure.Uncertain(message.ifBlank { "Settings save outcome is unknown." })
    }
}

/** Native Views entry. The Application owns Core; Activity owns only visible-screen scopes.
 * https://developer.android.com/reference/androidx/activity/ComponentActivity
 * https://developer.android.com/develop/ui/views/layout/sw-keyboard
 * https://developer.android.com/guide/navigation/navigation-custom-back
 */
class MainActivity : ComponentActivity(), NativeCoreEvents.Listener {
    private val gateway: NativeUiGateway by lazy {
        (application as? NativeUiGatewayOwner)?.nativeUiGateway
            ?: error("Application does not provide the native UI gateway")
    }
    private val recording: MainRecordingPort? by lazy { (application as? MainRecordingOwner)?.mainRecording }
    private val recordingVisibilityToken = Any()
    private var resumed = false
    private var overviewMicrophone: OverviewMicrophone? = null
    // Keep the explicit Views rollback on its original lifecycle registration.
    private var microphoneRequestPending = false
    private val microphonePermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (!forceViews) return@registerForActivityResult
        microphoneRequestPending = false
        val allowed = granted && microphoneGranted()
        screen?.bindRecordingPermission(allowed, false, microphoneMessage(allowed))
        // Permission success is preparation only, never a replay of startFromUserGesture.
    }
    private val copy = MainUiCopy()
    private val main = Handler(Looper.getMainLooper())
    private lateinit var root: FrameLayout
    private lateinit var body: FrameLayout
    private lateinit var dock: FloatingMainDock
    private var startupScope: NativeCommandQueue.Scope? = null
    private var subscription: NativeCoreEvents.Subscription? = null
    private var screen: NativeMainScreen? = null
    private var screenRouteKey: String? = null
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
    private var hostMode = HostMode.VIEWS
    private var composeHost: ComposeMainHost? = null
    private var composeHistoryRestoration = HistoryRestoration("history", 0L, null)
    private var composeHistorySecondaryRestoration: HistorySecondaryRestoration? = null
    private var composePrimaryFabMenuOpen = false
    private var composeHistorySecondaryMenuOpen = false
    private var composeHistorySecondaryLiftedRecordId: String? = null
    private var composeHistorySecondarySelectionMode = false
    private var settingsSaveReconciliationPending = false
    private var settingsReconciliationInFlight = false
    private var settingsReconciliationRequestId = 0L
    private var settingsReconciliationOwnerId: Long? = null
    private var noticeDialog: android.app.Dialog? = null
    private var forceViews = false
    private val scrollPositions = mutableMapOf<String, Int>()
    private val backStack = ArrayDeque<String>()
    private val refresh = Runnable {
        if (active && noticeDialog == null && screen?.hasModal != true && screen?.isBusy != true && screen?.hasLiveRecording != true && capabilities != null) showRoute(false)
    }
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private fun routeKey() = destination.name + ":" + section.name

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        val composeRestoration = savedInstanceState?.let(ComposeActivityRestoration::fromBundle)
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
        restoreComposeHistoryState(savedInstanceState)
        settingsSaveReconciliationPending =
            savedInstanceState?.getBoolean(KEY_SETTINGS_SAVE_RECONCILIATION, false) ?: false
        if (savedInstanceState == null) readEntryIntent(intent)
        hostMode = HostModeResolver.resolve(intent, BuildConfig.DEBUG)
        forceViews = intent?.getBooleanExtra(HostModeResolver.EXTRA_FORCE_VIEWS, false) == true
        // Process-local opt-in only. Never retain the Activity or issue a recording command.
        ImeVoicePanel.controlFactory = if (hostMode == HostMode.COMPOSE) ::ComposeImeVoiceControls else null
        // Future service windows only. Never replace a live recording root or retain this Activity.
        OverlayBallWindow.candidate = if (hostMode == HostMode.COMPOSE) ::ComposeOverlayBall else null
        ImeSurfaceHost.candidate = if (hostMode == HostMode.COMPOSE) ComposeImeControls else null
        if (hostMode == HostMode.COMPOSE) {
            installComposeHost(composeRestoration)
            installComposeBackHandler()
            return
        }
        val theme = MainUiTheme.from(this)
        root = FrameLayout(this).apply { setBackgroundColor(theme.canvas) }
        body = FrameLayout(this)
        root.addView(body, FrameLayout.LayoutParams(-1, -1))
        dock = FloatingMainDock(this, DockLabels(t("概览", "Home"), t("历史", "History"), t("词典", "Words"),
            t("设置", "Settings"), t("风格", "Style"), t("我的风格", "My styles"), t("风格市场", "Market"), t("翻译目标", "Translate")),
            onDestination = { next -> navigate(next) },
            onStyleSection = { next -> navigate(MainDestination.STYLE, next) }, theme = theme)
        root.addView(dock, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM).apply {
            marginStart = dp(16); marginEnd = dp(16); bottomMargin = dp(8)
        })
        dock.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> updateClearance() }
        setContentView(root)
        if (!forceViews) {
            overviewMicrophone = OverviewMicrophone(savedInstanceState).also { root.viewTreeObserver.addOnPreDrawListener(it) }
        }
        ViewCompat.setOnApplyWindowInsetsListener(root) { _, insets ->
            val system = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            keyboardVisible = insets.isVisible(WindowInsetsCompat.Type.ime())
            bottomInset = system.bottom
            body.setPadding(system.left, system.top, system.right, if (keyboardVisible) ime.bottom else 0)
            val params = dock.layoutParams as FrameLayout.LayoutParams
            params.leftMargin = system.left + dp(16)
            params.rightMargin = system.right + dp(16)
            params.bottomMargin = system.bottom + dp(8)
            dock.layoutParams = params
            updateDock()
            insets
        }
        ViewCompat.requestApplyInsets(root)
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (keyboardVisible) {
                    WindowCompat.getInsetsController(window, root).hide(WindowInsetsCompat.Type.ime())
                    return
                }
                // Dialog windows handle their own Back first. Busy dialogs are explicitly non-cancellable.
                if (screen?.isBusy == true || screen?.hasModal == true) return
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
        bindMicrophonePermission()
        overviewMicrophone?.onFocus(root.hasWindowFocus())
        updateRecordingVisibility()
    }
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        overviewMicrophone?.onFocus(hasFocus)
    }
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        overviewMicrophone?.onResult(requestCode, permissions, grantResults)
    }
    override fun onPause() {
        resumed = false
        overviewMicrophone?.onPause()
        recording?.setVisible(recordingVisibilityToken, false)
        super.onPause()
    }
    override fun onStop() {
        active = false
        if (hostMode == HostMode.COMPOSE) {
            recording?.setVisible(recordingVisibilityToken, false)
            startupScope?.close(); startupScope = null
            composeHost?.onStop()
            composeHost?.reconcileStoppedSettingsSave()
            super.onStop()
            return
        }
        recording?.setVisible(recordingVisibilityToken, false)
        main.removeCallbacks(refresh)
        subscription?.close(); subscription = null
        startupScope?.close(); startupScope = null
        // The reconciliation read dies with that scope; a later route re-issues it.
        invalidateSettingsReconciliation()
        saveScroll()
        if (screen?.isBusy == true) uncertainMutation = true
        screen?.dispose(); screen = null
        noticeDialog?.dismiss(); noticeDialog = null
        modalVisible = false
        super.onStop()
    }
    override fun onDestroy() {
        main.removeCallbacks(refresh)
        overviewMicrophone?.let {
            root.viewTreeObserver.removeOnPreDrawListener(it)
            it.reset()
            overviewMicrophone = null
        }
        if (hostMode == HostMode.COMPOSE) {
            recording?.setVisible(recordingVisibilityToken, false)
            composeHost?.close()
            composeHost = null
            startupScope?.close(); startupScope = null
            super.onDestroy()
            return
        }
        recording?.setVisible(recordingVisibilityToken, false)
        startupScope?.close()
        subscription?.close()
        screen?.dispose()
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
        if (screen?.isBusy == true || screen?.hasModal == true || noticeDialog != null) return
        overviewMicrophone?.reset()
        setIntent(intent)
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
        overviewMicrophone?.saveCodes(outState)
        outState.putBoolean(KEY_SETTINGS_SAVE_RECONCILIATION, settingsSaveReconciliationPending)
        if (hostMode == HostMode.COMPOSE) {
            composeHost?.let { host ->
                val hostRestoration = host.saveHostRestoration()
                val presentation = host.savePresentationRestoration()
                ComposeActivityRestoration.writeTo(presentation, outState)
                outState.putString("compose.history.routeKey", hostRestoration.history.routeKey)
                outState.putLong("compose.history.routeInstance", hostRestoration.history.routeInstance)
                outState.putString("compose.history.selectedDetailId", hostRestoration.history.selectedDetailId)
                outState.putBoolean("compose.primary.fabMenuOpen", hostRestoration.primaryFabMenuOpen)
                outState.putBoolean("compose.history.secondary.menuOpen", hostRestoration.historySecondaryMenuOpen)
                outState.putString("compose.history.secondary.liftedRecordId", hostRestoration.historySecondaryLiftedRecordId)
                outState.putBoolean("compose.history.secondary.selectionMode", hostRestoration.historySecondarySelectionMode)
                writeComposeHistorySecondary(outState, hostRestoration.historySecondary)
            }
            super.onSaveInstanceState(outState)
            return
        }
        saveScroll()
        outState.putBoolean("main.uncertainMutation", uncertainMutation || screen?.isBusy == true)
        outState.putString("main.destination", destination.name)
        outState.putString("main.section", section.name)
        outState.putStringArrayList("main.stack", ArrayList(backStack))
        val positions = Bundle()
        scrollPositions.forEach { (key, value) -> positions.putInt(key, value) }
        outState.putBundle("main.scrolls", positions)
        super.onSaveInstanceState(outState)
    }
    private fun installComposeHost(savedComposeRestoration: ComposeActivityRestoration? = null) {
        val restoration = Issue14Restoration(
            route = composeRoute(destination),
            section = composeSection(section),
            scrollPositions = scrollPositions.toMap(),
            backStack = backStack.toList(),
            uncertainMutation = uncertainMutation,
        )
        val restored = savedComposeRestoration ?: ComposeActivityRestoration.from(restoration)
        composeHost = ComposeMainHost(
            context = applicationContext,
            gateway = gateway,
            initialRestoration = ComposeActivityRestoration.toCompose(restoration),
            initialStyleRestoration = restored,
            initialHistoryRestoration = composeHistoryRestoration,
            initialHistorySecondaryRestoration = composeHistorySecondaryRestoration,
            initialPrimaryFabMenuOpen = composePrimaryFabMenuOpen,
            initialHistorySecondaryMenuOpen = composeHistorySecondaryMenuOpen,
            initialHistorySecondaryLiftedRecordId = composeHistorySecondaryLiftedRecordId,
            initialHistorySecondarySelectionMode = composeHistorySecondarySelectionMode,
            initialMigrationNotice = if (voiceEditNotice) {
                voiceEditNotice = false
                "Voice edit is being migrated. No external text will be read, replaced, or written."
            } else null,
            onReturnToViews = { returnToViews() },
            onStyleEffect = ::dispatchComposeStyleEffect,
            onSettingsEffect = ::dispatchComposeSettingsEffect,
            onHistoryEffect = { effect -> handleComposeHistoryEffect(effect) },
        )
        val view = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            this@apply.setContent {
                composeHost?.let { host ->
                    ComposeMochiShell(state = host.state, onIntent = host::dispatch,
                        openKeyboardSettings = { destination ->
                            startActivity(NativeKeyboardSettingsActivity.intent(this@MainActivity, destination))
                        },
                        enableKeyboard = {
                            try {
                                startActivity(Intent(android.provider.Settings.ACTION_INPUT_METHOD_SETTINGS))
                            } catch (_: android.content.ActivityNotFoundException) {
                                startActivity(Intent(android.provider.Settings.ACTION_SETTINGS))
                            }
                        })
                }
            }
        }
        setContentView(view)
    }

    private fun handleComposeHistoryEffect(effect: ComposeHostHistoryEffect) {
        when (effect) {
            is ComposeHostHistoryEffect.History -> when (val value = effect.value) {
                is HistoryEffect.CopyDetailResult -> {
                    (getSystemService(CLIPBOARD_SERVICE) as? android.content.ClipboardManager)
                        ?.setPrimaryClip(android.content.ClipData.newPlainText("OpenLess", value.text))
                }
                HistoryEffect.NavigateBack -> composeHost?.handleBack()
            }
            is ComposeHostHistoryEffect.PerformSelection -> when (effect.operation) {
                com.openless.app.mainui.compose.secondary.history.HistorySelectionOperation.COPY ->
                    copyComposeHistoryText(effect.copyText)
                com.openless.app.mainui.compose.secondary.history.HistorySelectionOperation.DELETE ->
                    showComposeHistoryUnavailable("Deleting selected history records")
                com.openless.app.mainui.compose.secondary.history.HistorySelectionOperation.SHARE ->
                    showComposeHistoryUnavailable("Sharing selected history records")
            }
            is ComposeHostHistoryEffect.PerformPeel -> when (effect.operation) {
                com.openless.app.mainui.compose.secondary.history.HistoryPeelOperation.COPY ->
                    copyComposeHistoryText(effect.copyText)
                com.openless.app.mainui.compose.secondary.history.HistoryPeelOperation.DELETE ->
                    showComposeHistoryUnavailable("Deleting this history record")
                com.openless.app.mainui.compose.secondary.history.HistoryPeelOperation.SHARE ->
                    showComposeHistoryUnavailable("Sharing this history record")
            }
        }
    }

    private fun composeFeatureScope(): NativeCommandQueue.Scope =
        startupScope ?: gateway.openScope().also { startupScope = it }

    private fun dispatchComposeStyleEffect(effect: StyleRouteEffect) {
        when (effect) {
            is StyleRouteEffect.Load -> gateway.invoke(
                composeFeatureScope(), "list_style_packs", decode = NativeScreenData::styles,
            ) { result ->
                val intent = result.fold(
                    onSuccess = { page ->
                        val typed = StyleRoutePage.fromNative(page)
                        if (typed == null) StyleRouteIntent.LoadFailed(effect.generation, "Invalid style response")
                        else StyleRouteIntent.LoadSucceeded(effect.generation, typed)
                    },
                    onFailure = { StyleRouteIntent.LoadFailed(effect.generation, it.message.orEmpty()) },
                )
                composeHost?.dispatch(ComposeHostIntent.Style(intent))
            }
            // Removal has no verified native command in this slice. Report the
            // unsupported action without replacing the loaded page with a load error.
            is StyleRouteEffect.RequestRemoval -> composeHost?.dispatch(
                ComposeHostIntent.Style(StyleRouteIntent.RemovalUnavailable(effect.id)),
            )
        }
    }

    private fun dispatchComposeSettingsEffect(effect: SettingsRouteEffect) {
        when (effect) {
            is SettingsRouteEffect.Load -> gateway.invoke(
                composeFeatureScope(), "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot,
            ) { result ->
                val intent = result.fold(
                    onSuccess = { snapshot ->
                        val typed = SettingsRouteSnapshot.fromNative(snapshot)
                        if (typed == null) SettingsRouteIntent.LoadFailed(effect.generation, "Invalid settings response")
                        else SettingsRouteIntent.LoadSucceeded(effect.generation, typed)
                    },
                    onFailure = { SettingsRouteIntent.LoadFailed(effect.generation, it.message.orEmpty()) },
                )
                composeHost?.dispatch(ComposeHostIntent.Settings(intent))
            }
            is SettingsRouteEffect.Save -> {
                val edits = org.json.JSONObject().apply {
                    effect.request.edits.theme?.let { put("/themeMode", it.wireValue) }
                    effect.request.edits.retentionDays?.let { put("/historyRetentionDays", it) }
                    effect.request.edits.debugAudio?.let { put("/recordAudioForDebug", it) }
                }
                gateway.invoke(
                    composeFeatureScope(), "update_setting_fields",
                    org.json.JSONObject().put("expectedRevision", effect.request.expectedRevision).put("edits", edits),
                    NativeScreenData::settingsSnapshot,
                ) { result ->
                    val intent = result.fold(
                        onSuccess = { snapshot ->
                            val typed = SettingsRouteSnapshot.fromNative(snapshot)
                            if (typed == null) SettingsRouteIntent.SaveFailed(
                                effect.generation,
                                SettingsRouteSaveFailure.Uncertain("Invalid settings response"),
                            ) else SettingsRouteIntent.SaveSucceeded(effect.generation, typed)
                        },
                        onFailure = {
                            SettingsRouteIntent.SaveFailed(
                                effect.generation,
                                settingsSaveFailureFor(it.message.orEmpty(), effect.request.expectedRevision),
                            )
                        },
                    )
                    composeHost?.dispatch(ComposeHostIntent.Settings(intent))
                }
            }
        }
    }

    private fun copyComposeHistoryText(text: String?) {
        if (text.isNullOrEmpty()) {
            showComposeHistoryUnavailable("Copying history")
            return
        }
        val clipboard = getSystemService(CLIPBOARD_SERVICE) as? android.content.ClipboardManager
        if (clipboard == null) {
            showComposeHistoryUnavailable("Copying history")
            return
        }
        clipboard.setPrimaryClip(android.content.ClipData.newPlainText("OpenLess", text))
        android.widget.Toast.makeText(this, "History copied", android.widget.Toast.LENGTH_SHORT).show()
    }

    private fun showComposeHistoryUnavailable(operation: String) {
        android.widget.Toast.makeText(
            this,
            "$operation is unavailable in this Compose host.",
            android.widget.Toast.LENGTH_SHORT,
        ).show()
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

    /**
     * Explicit rollback to the Views host.
     *
     * A settings save that was already dispatched has no delivered outcome at this point, and
     * closing the host drops its request queue without rolling that native write back. Record
     * the boundary as uncertain before the host is destroyed, then fence the Views settings
     * route behind an authoritative read so neither host can present stale settings as
     * safely editable.
     */
    private fun returnToViews() {
        composeHost?.let { host ->
            host.reconcileStoppedSettingsSave()
            val unresolvedSettingsSave = host.hasUnresolvedSettingsSave()
            val restoration = host.saveRestoration()
            applyComposeRestoration(
                if (unresolvedSettingsSave) restoration.copy(uncertainMutation = true) else restoration,
            )
            if (unresolvedSettingsSave) settingsSaveReconciliationPending = true
            host.close()
        }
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

    private fun restoreComposeHistoryState(saved: Bundle?) {
        if (saved == null) return
        composeHistoryRestoration = HistoryRestoration(
            routeKey = saved.getString("compose.history.routeKey", "history"),
            routeInstance = saved.getLong("compose.history.routeInstance", 0L),
            selectedDetailId = saved.getString("compose.history.selectedDetailId"),
        )
        composePrimaryFabMenuOpen = saved.getBoolean("compose.primary.fabMenuOpen", false)
        composeHistorySecondaryMenuOpen = saved.getBoolean("compose.history.secondary.menuOpen", false)
        composeHistorySecondaryLiftedRecordId = saved.getString("compose.history.secondary.liftedRecordId")
            ?.takeIf(String::isNotBlank)
        composeHistorySecondarySelectionMode = saved.getBoolean("compose.history.secondary.selectionMode", false)
        if (!saved.getBoolean("compose.history.secondary.present", false)) return
        val entry = saved.getString("compose.history.secondary.entry")
            ?.let { value -> HistorySecondaryEntry.values().firstOrNull { it.name == value } }
            ?: return
        val detailId = saved.getString("compose.history.secondary.detailId")?.takeIf(String::isNotBlank)
        val route = if (detailId == null) HistorySecondaryRoute.List(entry)
        else HistorySecondaryRoute.Detail(entry, detailId)
        composeHistorySecondaryRestoration = HistorySecondaryRestoration(
            route = route,
            query = saved.getString("compose.history.secondary.query", ""),
            selectedIds = saved.getStringArrayList("compose.history.secondary.selectedIds")
                ?.filter(String::isNotBlank)?.toSet().orEmpty(),
        )
    }

    private fun writeComposeHistorySecondary(
        outState: Bundle,
        restoration: HistorySecondaryRestoration?,
    ) {
        outState.putBoolean("compose.history.secondary.present", restoration != null)
        if (restoration == null) return
        outState.putString("compose.history.secondary.entry", restoration.route.entry.name)
        outState.putString(
            "compose.history.secondary.detailId",
            (restoration.route as? HistorySecondaryRoute.Detail)?.recordId,
        )
        outState.putString("compose.history.secondary.query", restoration.query)
        outState.putStringArrayList(
            "compose.history.secondary.selectedIds",
            ArrayList(restoration.selectedIds),
        )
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
        invalidateSettingsReconciliation()
        startupScope?.close()
        val scope = gateway.openScope().also { startupScope = it }
        capabilities = null
        updateRecordingVisibility()
        showStatus(t("正在连接原生数据服务…", "Connecting native data service…"))
        gateway.initialize(applicationContext, scope) { startup ->
            if (!active || epoch != current) return@initialize
            startup.fold(onSuccess = {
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
    private fun showStartupError() {
        showStatus(t("原生数据服务尚未准备完成。未启用录音或悬浮窗。", "Native data service is not ready. Recording and overlay have not been enabled."), true)
    }
    private fun showStatus(message: String, retry: Boolean = false) {
        invalidateSettingsReconciliation()
        screen?.dispose(); screen = null
        // Keep the explicit rollback entirely Views-only, including a failed cold start.
        if (!forceViews) {
            val status = body.getChildAt(0) as? ComposeView ?: ComposeView(this).also {
                it.setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
                body.removeAllViews()
                body.addView(it, FrameLayout.LayoutParams(-1, -1))
            }
            val attempt = epoch
            val onRetry: (() -> Unit)? = if (!retry) null else fun() {
                if (active && epoch == attempt && status.parent === body) beginStartup()
            }
            status.bindStartup(message, t("重试连接", "Retry connection"), onRetry)
            updateDock()
            return
        }
        body.removeAllViews()
        val column = MainUiViews.column(this, 24)
        column.addView(MainUiViews.text(this, message, 16f))
        if (retry) column.addView(MainUiViews.action(this, t("重试连接", "Retry connection"), onClick = { beginStartup() }))
        body.addView(column)
        updateDock()
    }
    private fun saveScroll() { screen?.let { current -> screenRouteKey?.let { scrollPositions[it] = current.scroll.scrollY } } }
    private fun navigate(next: MainDestination, nextSection: StyleSection = section) {
        if (noticeDialog != null || screen?.hasModal == true || screen?.isBusy == true) return
        if (destination == next && (next != MainDestination.STYLE || section == nextSection)) return
        saveScroll()
        backStack.addLast(routeKey())
        while (backStack.size > 32) backStack.removeFirst()
        destination = next; section = nextSection
        showRoute(false)
    }
    private fun restoreRoute(key: String) {
        saveScroll()
        val parts = key.split(':')
        destination = MainDestination.values().firstOrNull { it.name == parts.firstOrNull() } ?: MainDestination.OVERVIEW
        section = StyleSection.values().firstOrNull { it.name == parts.getOrNull(1) } ?: StyleSection.MY_STYLES
    }
    private fun invalidateSettingsReconciliation() {
        settingsReconciliationRequestId += 1L
        settingsReconciliationInFlight = false
        settingsReconciliationOwnerId = null
    }

    private fun showRoute(resetScroll: Boolean) {
        if (destination != MainDestination.OVERVIEW) overviewMicrophone?.reset()
        val caps = capabilities ?: return
        if (!caps.voice) overviewMicrophone?.reset()
        if (destination != MainDestination.SETTINGS || !settingsSaveReconciliationPending) {
            invalidateSettingsReconciliation()
        }
        if (destination == MainDestination.SETTINGS && settingsSaveReconciliationPending) {
            showSettingsReconciliation(resetScroll)
            return
        }
        saveScroll()
        screen?.dispose(); screen = null
        body.removeAllViews()
        val next = NativeMainScreen(this, gateway, destination, section, caps, uncertainMutation = uncertainMutation,
            recordingPort = recording, microphoneGranted = microphoneGranted(), onRecordingStart = { requestRecordingStart() },
            navigate = { navigate(it) }, modalChanged = { visible -> modalVisible = visible; updateDock() })
        uncertainMutation = false
        screen = next
        screenRouteKey = routeKey()
        body.addView(next.scroll, FrameLayout.LayoutParams(-1, -1))
        if (voiceEditNotice) {
            voiceEditNotice = false
            modalVisible = true
            noticeDialog = android.app.AlertDialog.Builder(this)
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
        bindMicrophonePermission()
        updateRecordingVisibility()
    }

    /**
     * The Views settings route is editable, so it may not be rendered while a save dispatched
     * from the Compose host has no confirmed outcome. Read the authoritative snapshot first and
     * only then hand over an editable view of it. The read is fenced by request identity, the
     * current Settings destination, and body ownership so an abandoned completion cannot
     * replace another route or leave Settings missing its screen.
     */
    private fun showSettingsReconciliation(resetScroll: Boolean) {
        if (destination != MainDestination.SETTINGS) return
        val ownedRequest = settingsReconciliationRequestId
        if (settingsReconciliationInFlight &&
            settingsReconciliationOwnerId == ownedRequest &&
            screen == null
        ) return
        saveScroll()
        screen?.dispose(); screen = null
        screenRouteKey = null
        body.removeAllViews()
        val column = MainUiViews.column(this, 24)
        column.addView(MainUiViews.text(
            this,
            t(
                "上一次设置保存的结果尚未确认。正在重新读取已保存的设置；确认前不会显示可编辑的设置。",
                "The last settings save is unconfirmed. Re-reading the stored settings; editable settings stay hidden until it is confirmed.",
            ),
            16f,
        ))
        body.addView(column)
        updateDock()
        if (settingsReconciliationInFlight) {
            // The Settings route was reselected while its read is still active: re-attach
            // the visible placeholder to that read instead of keeping another route's screen.
            settingsReconciliationOwnerId = ownedRequest
            return
        }
        val request = ++settingsReconciliationRequestId
        settingsReconciliationOwnerId = request
        val scope = startupScope
        if (scope == null) {
            showSettingsReconciliationFailure(request)
            return
        }
        settingsReconciliationInFlight = true
        gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { result ->
            if (!active ||
                request != settingsReconciliationRequestId ||
                !settingsReconciliationInFlight ||
                settingsReconciliationOwnerId != request ||
                destination != MainDestination.SETTINGS ||
                screen != null
            ) return@invoke
            settingsReconciliationInFlight = false
            result.fold(
                onSuccess = { _ ->
                    settingsReconciliationOwnerId = null
                    settingsSaveReconciliationPending = false
                    uncertainMutation = false
                    showRoute(resetScroll)
                },
                onFailure = { showSettingsReconciliationFailure(request) },
            )
        }
    }

    private fun showSettingsReconciliationFailure(request: Long) {
        if (destination != MainDestination.SETTINGS ||
            request != settingsReconciliationRequestId ||
            settingsReconciliationOwnerId != request ||
            screen != null
        ) return
        body.removeAllViews()
        val column = MainUiViews.column(this, 24)
        column.addView(MainUiViews.text(
            this,
            t(
                "无法确认上一次设置保存的结果。请重试；确认前不会显示可编辑的设置。",
                "The last settings save could not be confirmed. Retry; editable settings stay hidden until it is confirmed.",
            ),
            16f,
        ))
        column.addView(MainUiViews.action(this, t("重新读取", "Re-read"), onClick = {
            if (destination == MainDestination.SETTINGS &&
                request == settingsReconciliationRequestId &&
                settingsReconciliationOwnerId == request &&
                screen == null
            ) showRoute(false)
        }))
        body.addView(column)
        updateDock()
    }
    private fun microphoneGranted(): Boolean = ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    private fun microphoneMessage(allowed: Boolean) = if (allowed)
        t("已允许麦克风。请再次点按开始录音。", "Microphone allowed. Tap Start recording again.")
        else t("未允许麦克风。可在系统应用设置中开启，再返回手动开始。", "Microphone was not allowed. Enable it in Android app settings, then return and start manually.")

    private fun bindMicrophonePermission() {
        if (forceViews) screen?.bindRecordingPermission(microphoneGranted(), microphoneRequestPending)
        else overviewMicrophone?.bind()
    }

    /** Only request-code reservations survive recreation, never UI ownership or feedback. */
    private inner class OverviewMicrophone(saved: Bundle?) : ViewTreeObserver.OnPreDrawListener, ViewGroup.OnHierarchyChangeListener {
        // ActivityResultRegistry 1.10.1 allocates codes >= 0x10000. Its unregister cannot
        // retire a missing reply. Use the same ActivityCompat permission path with this
        // Activity's low codes, reserving one bit per unanswered code, not a callback/key.
        private val outstanding = saved?.getLongArray("main.micCodes")?.let { BitSet.valueOf(it) } ?: BitSet()
        private var cursor = saved?.getInt("main.micCursor") ?: 0
        private var request: Int? = null
        val pending: Boolean get() = request != null
        private var granted = false
        private var result: Boolean? = null
        private var presented = false
        private var receiver: MainRecordingCard? = null
        private var content: ViewGroup? = null
        private val expire = Runnable {
            if (pending && resumed && root.hasWindowFocus()) {
                request = null
                bind() // Lost reply: re-enable a manual gesture, never infer an outcome.
            }
        }

        fun saveCodes(out: Bundle) {
            out.putInt("main.micCursor", cursor)
            out.putLongArray("main.micCodes", outstanding.toLongArray())
        }

        private fun recordingCard(column: ViewGroup) = (0 until column.childCount)
            .firstNotNullOfOrNull { column.getChildAt(it) as? MainRecordingCard }

        private fun observeContent(next: ViewGroup?) {
            if (content === next) return
            content?.setOnHierarchyChangeListener(null)
            content = next
            next?.setOnHierarchyChangeListener(this)
        }

        override fun onChildViewAdded(parent: View, child: View) {
            if (parent !== content || child !is MainRecordingCard) return
            // Same-screen Retry adds the new card before assigning NativeMainScreen.recordingCard.
            // Correct the constructor snapshot synchronously, independently of feedback delivery.
            readPermission()
            if (pending || result != null) child.reservePermissionLabel()
            child.bindPermission(granted, pending)
        }

        override fun onChildViewRemoved(parent: View, child: View) {
            if (child === receiver) receiver = null
        }

        fun reset() {
            observeContent(null)
            main.removeCallbacks(expire)
            request = null
            result = null
            presented = false
            receiver = null
        }

        fun onPause() {
            main.removeCallbacks(expire)
            observeContent(null)
            // Keep only an unseen reply across Pause/Stop. A refresh within the same visible
            // visit can replace the card without ending the presentation.
            if (presented) result = null
            presented = false
            receiver = null
        }

        fun onFocus(focused: Boolean) {
            main.removeCallbacks(expire)
            if (!focused || !resumed) return
            if (pending) main.postDelayed(expire, 60_000L)
            recheck()
        }

        private fun recheck() {
            if (granted != microphoneGranted()) bind()
            if (result != null) root.invalidate()
        }

        fun onResult(code: Int, permissions: Array<String>, grants: IntArray) {
            if (code in 1..0xffff) outstanding.clear(code)
            if (code != request) {
                // Even a revoked visit can change the platform state, but never settle a retry.
                if (resumed && Manifest.permission.RECORD_AUDIO in permissions) recheck()
                return
            }
            main.removeCallbacks(expire)
            request = null
            result = when {
                permissions.isEmpty() && grants.isEmpty() -> false
                permissions.singleOrNull() == Manifest.permission.RECORD_AUDIO ->
                    grants.singleOrNull()?.let { it == PackageManager.PERMISSION_GRANTED }
                else -> null
            }
            bind() // readPermission discards results inconsistent with the actual grant.
        }

        fun launch() {
            if (pending || !active || !resumed || destination != MainDestination.OVERVIEW ||
                capabilities?.voice != true || isFinishing || isDestroyed) return
            // Rotate past settled codes too, so an immediate duplicate cannot own the next tap.
            var code = outstanding.nextClearBit(cursor + 1)
            if (code > 0xffff) code = outstanding.nextClearBit(1)
            if (code > 0xffff) {
                screen?.bindRecordingPermission(microphoneGranted(), false, microphoneLaunchError())
                return
            }
            cursor = code
            outstanding.set(code)
            request = code
            bind()
            onFocus(root.hasWindowFocus())
            try {
                ActivityCompat.requestPermissions(this@MainActivity, arrayOf(Manifest.permission.RECORD_AUDIO), code)
            } catch (_: RuntimeException) {
                outstanding.clear(code)
                if (request != code) return
                main.removeCallbacks(expire)
                request = null
                readPermission()
                screen?.bindRecordingPermission(granted, false, microphoneLaunchError())
            }
        }

        private fun readPermission() {
            granted = microphoneGranted()
            if (result != granted) result = null
        }

        fun bind() {
            readPermission()
            receiver = null
            if (!active || !resumed || destination != MainDestination.OVERVIEW) return
            val current = screen ?: return
            // ScrollView has one content container. Observe that column, not a card index.
            observeContent(current.scroll.getChildAt(0) as? ViewGroup)
            if (pending || result != null) content?.let { recordingCard(it)?.reservePermissionLabel() }
            current.bindRecordingPermission(granted, pending)
            if (result != null) root.invalidate()
        }

        override fun onPreDraw(): Boolean {
            if (result == null || (presented && receiver?.isAttachedToWindow == true) || !active || !resumed ||
                isFinishing || isDestroyed || !root.hasWindowFocus() || modalVisible || noticeDialog != null ||
                destination != MainDestination.OVERVIEW || capabilities?.voice != true) return true
            val current = screen ?: return true
            if (current.destination != destination || current.hasModal || current.scroll.parent !== body) return true
            val column = content?.takeIf { it.parent === current.scroll } ?: return true
            val card = recordingCard(column) ?: return true
            val visible = Rect()
            if (!card.isAttachedToWindow || !card.isShown || card.alpha <= 0f || card.windowVisibility != View.VISIBLE ||
                !card.getGlobalVisibleRect(visible)) return true
            val dockBounds = Rect()
            val bottom = if (dock.isShown && dock.getGlobalVisibleRect(dockBounds)) dockBounds.top else Int.MAX_VALUE
            if (visible.top >= bottom) return true
            // Binding can change the label from GONE to VISIBLE. Until the matching text fits
            // above the dock, allow normal drawing and scrolling without rebinding it each frame.
            if (receiver === card && !card.isPermissionFeedbackVisible(microphoneMessage(granted), bottom)) return true
            readPermission()
            if (result == null) {
                current.bindRecordingPermission(granted, false)
            } else if (receiver === card) {
                presented = true
                return true
            } else {
                receiver = card
                current.bindRecordingPermission(granted, false, microphoneMessage(granted))
            }
            // A newly visible label requests layout; only a later traversal can acknowledge it.
            return true
        }
    }

    private fun requestRecordingStart() {
        val port = recording ?: return
        if (!active || !resumed || destination != MainDestination.OVERVIEW || capabilities?.voice != true ||
            microphoneRequestPending || overviewMicrophone?.pending == true || noticeDialog != null) return
        overviewMicrophone?.let { it.reset(); it.bind() }
        if (microphoneGranted()) {
            port.startFromUserGesture()
            return
        }
        if (shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)) {
            modalVisible = true
            val title = t("麦克风权限", "Microphone permission")
            val message = t("仅在你点按录音时采集声音。授权后不会自动录音，需要再次点按开始。", "Audio is captured only when you start recording. Allowing permission does not automatically start capture; tap Start again.")
            val cancel = t("暂不", "Not now")
            val confirm = t("继续授权", "Continue")
            val dialog = if (forceViews) {
                android.app.AlertDialog.Builder(this).setTitle(title).setMessage(message)
                    .setNegativeButton(cancel, null)
                    .setPositiveButton(confirm) { _, _ -> launchMicrophonePermission() }
                    .create()
            } else {
                permissionExplanation(this, title, message, cancel, confirm, ::launchMicrophonePermission)
            }
            noticeDialog = dialog
            dialog.setOnDismissListener {
                if (noticeDialog === dialog) {
                    noticeDialog = null
                    modalVisible = false
                    updateDock()
                }
            }
            dialog.show()
            updateDock()
        } else launchMicrophonePermission()
    }
    private fun microphoneLaunchError() = t("无法打开授权界面，请在系统应用设置中检查麦克风权限。", "Could not open permission request. Check microphone permission in Android app settings.")
    private fun launchMicrophonePermission() {
        if (!forceViews) {
            overviewMicrophone?.launch()
            return
        }
        if (microphoneRequestPending) return
        microphoneRequestPending = true
        screen?.bindRecordingPermission(false, true)
        try { microphonePermission.launch(Manifest.permission.RECORD_AUDIO) }
        catch (_: RuntimeException) {
            microphoneRequestPending = false
            screen?.bindRecordingPermission(false, false, microphoneLaunchError())
        }
    }
    private fun updateRecordingVisibility() {
        recording?.setVisible(recordingVisibilityToken, active && resumed && destination == MainDestination.OVERVIEW && capabilities?.voice == true && screen != null)
    }
    private fun updateDock() {
        if (!::dock.isInitialized) return
        dock.bind(destination, section, enabled = capabilities != null && !modalVisible)
        dock.setDockVisible(capabilities != null && !keyboardVisible && !modalVisible)
        updateClearance()
    }
    private fun updateClearance() {
        if (!::dock.isInitialized) return
        val clearance = if (dock.visibility == View.VISIBLE) dock.height + bottomInset + dp(16) else 0
        screen?.setBottomClearance(clearance)
    }
    override fun onCoreEvent(kind: String, payloadJson: String) {
        if (!active || capabilities == null) return
        // Events are invalidation hints only; do not parse large JSON or assume recording ownership on main.
        main.removeCallbacks(refresh)
        main.postDelayed(refresh, 250)
    }
}
