package com.openless.app

/**
 * Pure decision core for the photo-OCR commit ticket (task 282).
 *
 * The capture card is editor-less: while it is focused the framework may
 * release the IME input session, so by the time the user commits the live
 * [android.view.inputmethod.EditorInfo] / InputConnection may be gone, or
 * (worse) may already belong to a *different* field the user tapped after
 * the card closed. The service captures a ticket at launch and this core
 * decides, for every later flush attempt, whether the held text may land
 * in the live editor:
 *
 * - [Decision.WAIT] — session not re-established yet (no editor / no
 *   connection), or an in-progress composition/draft must be kept. Hold
 *   the text and retry; never drop it to the clipboard on a mere wait.
 * - [Decision.COMMIT] — the live editor is still the ticket editor, the
 *   live connection is the ticket connection (or the framework rebound
 *   the *same* editor after the card, see [sameEditorButConnectionReplaced]
 *   handling in the service), and nothing is composing. Insert now.
 * - [Decision.ABANDON_TO_CLIPBOARD] — the live editor is provably a
 *   different field, or the ticket text was already dispatched once with
 *   an unknown outcome (resending could duplicate it). Never insert;
 *   the caller copies the text so it is recoverable.
 *
 * Identity is the full EditorInfo triple that the framework itself uses
 * to tell editors apart (packageName + fieldId + inputType, cf.
 * android.view.inputmethod.EditorInfo in the platform stubs), plus the
 * IME sub-options that change field behaviour. package+fieldId alone is
 * not enough: recycling empties can reuse a fieldId in the same package.
 */
internal data class ImePhotoEditorIdentity(
    val packageName: String?,
    val fieldId: Int,
    val inputType: Int,
    val imeOptions: Int,
) {
    companion object {
        fun of(info: android.view.inputmethod.EditorInfo?): ImePhotoEditorIdentity? {
            if (info == null) return null
            if (info.packageName.isNullOrBlank() && info.fieldId == 0) return null
            return ImePhotoEditorIdentity(
                packageName = info.packageName, fieldId = info.fieldId,
                inputType = info.inputType, imeOptions = info.imeOptions,
            )
        }
    }
}

/** Why a held photo commit is not landing yet (or never will). */
internal enum class ImePhotoCommitDecision { WAIT, COMMIT, ABANDON_TO_CLIPBOARD }

internal data class ImePhotoCommitTicket(
    val sequence: Long,
    val editor: ImePhotoEditorIdentity?,
    /** Identity token of the InputConnection captured at launch (referential). */
    val connectionToken: Int,
    /** True when a composition (pinyin / english word / live draft) was up. */
    val composingAtLaunch: Boolean,
) {
    /**
     * @param liveEditor identity of the currently bound editor (null = no
     *   session re-established yet).
     * @param liveConnectionToken token of the live host connection, or null
     *   when there is none. A *different* token with the *same* editor
     *   identity is the normal post-card rebind and is allowed; the same
     *   token guarantees we write into the very connection we launched
     *   from. A different editor is never allowed regardless of token.
     * @param liveSensitive true when the live field currently refuses text
     *   input (password / non-text): wait-and-retry would never succeed,
     *   but the editor identity may still match a reused fieldId; treat
     *   sensitive as abandon (caller copies to clipboard) — except when
     *   the session simply has not come back yet (liveEditor == null),
     *   which stays WAIT.
     * @param liveComposing true while pinyin/english/live composition or a
     *   draft edit is active in the live session: committing OCR text
     *   mid-composition would be interleaved into the draft. Wait.
     * @param alreadyDispatchedUnknown true once this ticket's text was
     *   sent to the host with an unconfirmable outcome; resending risks
     *   duplication, so abandon to clipboard instead.
     */
    fun decide(
        liveEditor: ImePhotoEditorIdentity?,
        liveConnectionToken: Int?,
        liveSensitive: Boolean,
        liveComposing: Boolean,
        alreadyDispatchedUnknown: Boolean,
    ): ImePhotoCommitDecision {
        if (alreadyDispatchedUnknown) return ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD
        // No live session yet: the usual wait state right after the card
        // closes. Never treat "no editor" as "moved elsewhere".
        if (liveEditor == null || liveConnectionToken == null) return ImePhotoCommitDecision.WAIT
        val target = editor
        // A known different editor means the user moved fields while the
        // card was up (or after it closed). Never cross-write.
        if (target != null && target != liveEditor) return ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD
        if (liveSensitive) return ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD
        if (liveComposing) return ImePhotoCommitDecision.WAIT
        return ImePhotoCommitDecision.COMMIT
    }
}
