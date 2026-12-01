package com.openless.app.mainui.navigation

/** Only route identities are persisted; credentials and unsaved forms never enter saved state. */
data class NativeSettingsRoute(val page: Page, val channelId: String? = null) {
    enum class Page { APPEARANCE, PRIVACY, CHANNELS, INPUT, ACCOUNT, DIAGNOSTICS, ASR_EDITOR, LLM_EDITOR }

    val parent: NativeSettingsRoute? get() = when (page) {
        Page.ASR_EDITOR, Page.LLM_EDITOR -> NativeSettingsRoute(Page.CHANNELS)
        else -> null
    }
}
