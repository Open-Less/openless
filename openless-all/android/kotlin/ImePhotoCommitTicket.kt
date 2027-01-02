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
 *   live connection is the launch connection, and nothing is composing.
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

internal class ImePhotoCommitTicket(
    val sequence: Long,
    val editor: ImePhotoEditorIdentity?,
    /** Identity token of the InputConnection captured at launch (referential). */
    connectionToken: Any?,
    /** True when a composition (pinyin / english word / live draft) was up. */
    val composingAtLaunch: Boolean,
) {
    // Do not retain a detached host or rely on collision-prone identity hashes.
    private var launchConnection = java.lang.ref.WeakReference(connectionToken)

    /**
     * Rebind only after the capture Activity returned focus to the same
     * EditorInfo target. The framework can allocate a fresh InputConnection
     * during that handoff, so retaining the launch object identity would turn
     * a valid return into a false target-change failure.
     */
    fun rebindAfterCapture(liveEditor: ImePhotoEditorIdentity?, liveConnectionToken: Any?): Boolean {
        if (liveEditor == null || liveConnectionToken == null || liveEditor != editor) return false
        launchConnection = java.lang.ref.WeakReference(liveConnectionToken)
        return true
    }

    /**
     * @param liveEditor identity of the currently bound editor (null = no
     *   session re-established yet).
     * @param liveConnectionToken token of the live host connection, or null
     *   when there is none. Matching editor metadata cannot prove a rebind.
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
        liveConnectionToken: Any?,
        liveSensitive: Boolean,
        liveComposing: Boolean,
        alreadyDispatchedUnknown: Boolean,
        liveSequence: Long,
    ): ImePhotoCommitDecision {
        if (alreadyDispatchedUnknown || sequence != liveSequence || editor == null)
            return ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD
        val launch = launchConnection.get() ?: return ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD
        if (liveEditor != null && editor != liveEditor || liveConnectionToken != null && launch !== liveConnectionToken)
            return ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD
        // No live session yet: the usual wait state right after the card
        // closes. Never treat "no editor" as "moved elsewhere".
        if (liveEditor == null || liveConnectionToken == null) return ImePhotoCommitDecision.WAIT
        if (liveSensitive) return ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD
        if (liveComposing) return ImePhotoCommitDecision.WAIT
        return ImePhotoCommitDecision.COMMIT
    }
}
