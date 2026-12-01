package com.openless.app.mainui.core

/** Pure policy used by the real Application lifecycle, not a duplicate test model. */
object NativeOverlayPolicy {
    enum class Action { NONE, SHOW, HIDE }

    fun hostAllowsOverlay(distributionReady: Boolean, supportsOverlay: Boolean, localAcceptance: Boolean = false): Boolean =
        supportsOverlay && (distributionReady || localAcceptance)

    fun action(
        hostAllowsOverlay: Boolean,
        triggerMode: String?,
        mainVisible: Boolean,
        configurationHandoff: Boolean,
        migrationVisible: Boolean,
        permissionGranted: Boolean,
        servicePresent: Boolean,
    ): Action {
        if (!hostAllowsOverlay || !permissionGranted) return if (servicePresent) Action.HIDE else Action.NONE
        val mode = triggerMode ?: "background"
        val show = mode == "always" || (mode == "background" &&
            !mainVisible && !configurationHandoff && !migrationVisible)
        return if (show) {
            if (permissionGranted) Action.SHOW else Action.NONE
        } else {
            if (servicePresent) Action.HIDE else Action.NONE
        }
    }
}
