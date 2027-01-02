package com.openless.app

/**
 * Pure expiry/validity rules for the undo-delete quick chip (M-1).
 *
 * The chip must live exactly [ttlMs] (15s). It is clickable only while all
 * of these hold: it is the current offer (same epoch), the deadline has not
 * passed, the editor is still shown, and the current field is neither a
 * field change nor a sensitive field. Any failed check revokes it, so a
 * stale click after the deadline, a focus/field switch, or entering a
 * sensitive (e.g. password) field can never restore deleted text into the
 * wrong field. Scheduling/expiry do not touch newer suggestions: a stale
 * timer is a no-op once a newer offer/epoch supersedes it.
 */
internal class ImeUndoExpiry(
    private val postDelayed: (Runnable, Long) -> Unit,
    private val remove: (Runnable) -> Unit,
    private val expire: () -> Unit,
) {
    companion object { const val TTL_MS: Long = 15_000L }

    private val expiry = Runnable(expire)

    fun schedule(ttlMs: Long = TTL_MS) {
        cancel()
        if (ttlMs <= 0L) return
        postDelayed(expiry, ttlMs)
    }

    fun cancel() {
        remove(expiry)
    }
}

/**
 * One undo-delete offer. Value equality is only (epoch, deadline,
 * sensitive-at-offer): two offers created in the same millisecond compare
 * equal, so callbacks must use reference identity ([imeUndoOfferIsCurrent]),
 * never `==`, to tell a stale offer from its replacement.
 */
internal data class ImeUndoOffer(
    val epoch: Long,
    val expiresAtMs: Long,
    val sensitiveAtOffer: Boolean,
)

internal fun imeUndoOfferClickable(
    offer: ImeUndoOffer?,
    currentEpoch: Long,
    nowMs: Long,
    fieldSensitive: Boolean,
    inputShown: Boolean,
    payloadPresent: Boolean,
): Boolean =
    offer != null && payloadPresent && offer.epoch == currentEpoch && !offer.sensitiveAtOffer &&
        !fieldSensitive && inputShown && nowMs < offer.expiresAtMs

/**
 * Reference-identity guard for undo callbacks (click, dismiss, expiry):
 * only the still-current offer instance may act. A value-equal replacement
 * from the same millisecond is a different offer, so a stale captured
 * callback must neither commit its text nor clear the newer offer.
 * `null === null` holds, so a dismiss captured with no offer still clears
 * an empty slot (and no-ops harmlessly).
 */
internal fun imeUndoOfferIsCurrent(current: ImeUndoOffer?, captured: ImeUndoOffer?): Boolean =
    current === captured

/** Expiry cleanup is due only for the undo chip itself at/past its deadline. */
internal fun imeUndoExpiryDue(offer: ImeUndoOffer?, isUndoDelete: Boolean, nowMs: Long): Boolean =
    offer != null && isUndoDelete && nowMs >= offer.expiresAtMs
