package com.openless.app.mainui.navigation

/** Only route identities are persisted; credentials and unsaved forms never enter saved state. */
data class NativeSettingsRoute(val page: Page, val channelId: String? = null) {
    enum class Page { APPEARANCE, PRIVACY, CHANNELS, INPUT, ACCOUNT, DIAGNOSTICS, ASR_EDITOR, LLM_EDITOR, OMNI_EDITOR, LOCAL_MODELS }

    val parent: NativeSettingsRoute? get() = when (page) {
        Page.ASR_EDITOR, Page.LLM_EDITOR, Page.OMNI_EDITOR, Page.LOCAL_MODELS -> NativeSettingsRoute(Page.CHANNELS)
        else -> null
    }
}
