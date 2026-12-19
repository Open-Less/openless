package com.openless.app

/** Capacity-one, display-only mailbox. Commands and editor writes must never enter it.
 * Scheduling may originate on a worker; apply always runs on the scheduler's frame thread. */
internal class ImeFrameMailbox<T : Any>(private val schedule: (() -> Unit) -> Unit, private val apply: (T) -> Unit,
    private val trace: ImeUiTrace? = null) {
    private var pending: T? = null
    private var scheduled = false
    private var generation = 0L
    var offers = 0L; private set
    var applies = 0L; private set
    var replaced = 0L; private set
    val pendingCount: Int @Synchronized get() = if (pending == null) 0 else 1
    fun offer(value: T) {
        val ticket = synchronized(this) {
            offers++; trace?.record(ImeUiTrace.Event.SNAPSHOT_OFFER)
            if (pending != null) { replaced++; trace?.record(ImeUiTrace.Event.SNAPSHOT_REPLACED) }
            pending = value
            if (scheduled) return
            scheduled = true
            generation
        }
        schedule {
            val next = synchronized(this) {
                if (ticket != generation) return@schedule
                val result = pending
                pending = null; scheduled = false
                if (result != null) { applies++; trace?.record(ImeUiTrace.Event.SNAPSHOT_APPLY) }
                result
            }
            if (next != null) apply(next)
        }
    }
    @Synchronized fun cancel() { generation++; pending = null; scheduled = false }
}

/** Content, physical presentation and backend commit authority are deliberately distinct. */
internal data class ImeCandidateIdentity(
    val contentKey: String,
    val source: String,
    val presentationId: String,
    val commitHandle: Any,
)

/** Freeze exposed slots for a real composition. A new handle may replace authority only
 * when the provider explicitly retains presentation identity. Return null from revoke
 * to remove a withdrawn slot immediately. Late sources append, never insert —
 * except when the provider itself re-presents the *same* already-exposed set in a
 * new order (a cross-page length re-sort in RimePinyinController): then the exposed
 * rows follow the provider's order instead of stranding a late long word at the
 * tail. A genuinely new row still only appends, preserving the no-insert rule. */
internal class ImeExposureLease<T : Any>(private val identity: (T) -> ImeCandidateIdentity) {
    private var composition: Any? = null
    private var exposed = emptyList<T>()
    fun offer(key: Any?, values: List<T>, revoke: (T) -> T?): List<T> {
        if (key == null || key != composition) {
            composition = key
            exposed = values
            return values
        }
        val incoming = values.associateBy { identity(it).source to identity(it).presentationId }
        val retained = exposed.mapNotNull { old -> incoming[identity(old).source to identity(old).presentationId] ?: revoke(old) }
        val known = retained.mapTo(hashSetOf()) { identity(it).source to identity(it).presentationId }
        val fresh = values.filter { (identity(it).source to identity(it).presentationId) !in known }
        // Pure re-order of the exposed set (provider re-sorted the same
        // rows, e.g. a longer word arrived on a later page): adopt the
        // incoming order for retained rows so the strip matches the
        // controller's displayedRows. Any fresh row still appends.
        val sameSet = fresh.isEmpty() && values.size == retained.size &&
            values.mapTo(hashSetOf()) { identity(it).source to identity(it).presentationId } == known
        exposed = if (sameSet) values else retained + fresh
        return exposed
    }
    fun clear() { composition = null; exposed = emptyList() }
}
