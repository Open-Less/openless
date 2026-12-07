package com.openless.app.mainui.navigation

/** Only route identities are persisted; credentials and unsaved forms never enter saved state. */
data class NativeSettingsRoute(
    val page: Page,
    val channelId: String? = null,
    val ancestors: List<Page> = when (page) {
        Page.ASR_EDITOR, Page.LLM_EDITOR, Page.OMNI_EDITOR -> listOf(Page.DEVELOPER)
        Page.LOCAL_MODELS, Page.AUDIO_ENHANCEMENT -> listOf(Page.CHANNELS)
        else -> emptyList()
    }
) {
    enum class Page { APPEARANCE, PRIVACY, CHANNELS, INPUT, ACCOUNT, DIAGNOSTICS, ASR_EDITOR, LLM_EDITOR, OMNI_EDITOR, LOCAL_MODELS, TRANSLATION, SHIZUKU, ABOUT, RECORDING, KEYBOARD, TYPING, INSTALLATION, AUDIO_ENHANCEMENT, DEVELOPER, HELP, RELEASE_NOTES, LICENSE, IME_SCHEMES, IME_APPEARANCE, IME_FEEDBACK, IME_SMART, IME_EXPERIMENTS, IME_FUZZY }

    init { require(ancestors.size <= 8 && page !in ancestors && ancestors.distinct().size == ancestors.size) }
    val parent: NativeSettingsRoute? get() = ancestors.lastOrNull()?.let {
        NativeSettingsRoute(it, ancestors = ancestors.dropLast(1))
    }
    fun child(next: Page, id: String? = null) = NativeSettingsRoute(next, id, ancestors + page)
}
