package com.openless.app

/** Thin backend injection boundary matching Android InputConnection operations. A later native
 * owner supplies a captured connection and bounded scalar/UTF-16 mapping; no service/UI lookup.
 * confirmedApplied must prove the COMPLETE replacement, never just repeat commitText's bool.
 */
interface ImeInputConnectionApi {
    fun onEditorThread(): Boolean
    fun snapshot(): ImeBackendState
    fun beginBatchEdit(): Boolean
    fun setComposingText(text: String): Boolean
    fun commitText(text: String): Boolean
    fun deleteSurroundingText(beforeUtf16: Int, afterUtf16: Int): Boolean
    fun endBatchEdit(): Boolean
    /** Native exact-text guard + select range + replace, treated as ONE attempt. If selection
     * or mutation partially happened, return Unknown; never try reverse writes. */
    fun replaceGuarded(expected: ImeBackendState, start: Long, end: Long, text: String,
        expectedInserted: String, stillAuthorized: () -> Boolean): ImeBackendResult = ImeBackendResult.NOT_APPLIED
    fun confirmedApplied(expected: ImeBackendState, text: String): Boolean
    fun recoveryReady(token: ImeBackendToken): Boolean
}
class ImeInputConnectionAdapter(private val api: ImeInputConnectionApi) : ImeInputConnectionPort {
    override fun onEditorThread() = api.onEditorThread()
    override fun inspect() = api.snapshot()
    override fun beginBatchEdit() = api.beginBatchEdit()
    override fun endBatchEdit() = api.endBatchEdit()
    override fun setComposingText(text: String) = api.setComposingText(text)
    override fun deleteSurroundingText(beforeUtf16: Int, afterUtf16: Int) = api.deleteSurroundingText(beforeUtf16, afterUtf16)
    override fun recoveryReady(token: ImeBackendToken) = api.recoveryReady(token)
    override fun undoCommit(expected: ImeBackendState, start: Long, end: Long, text: String,
        expectedInserted: String, stillAuthorized: () -> Boolean): ImeBackendResult {
        if (!api.onEditorThread() || api.snapshot() != expected || !stillAuthorized()) return ImeBackendResult.NOT_APPLIED
        return api.replaceGuarded(expected, start, end, text, expectedInserted, stillAuthorized)
    }
    override fun commitText(expected: ImeBackendState, text: String, stillAuthorized: () -> Boolean): ImeBackendResult {
        // Executed on captured editor thread; no suspension/reentrant callbacks between the
        // final identity/revision/selection/scope check and the one native mutation.
        if (!api.onEditorThread() || api.snapshot() != expected || !stillAuthorized()) return ImeBackendResult.NOT_APPLIED
        if (!api.commitText(text)) return ImeBackendResult.OUTCOME_UNKNOWN
        return if (api.confirmedApplied(expected, text)) ImeBackendResult.APPLIED else ImeBackendResult.OUTCOME_UNKNOWN
    }
}
