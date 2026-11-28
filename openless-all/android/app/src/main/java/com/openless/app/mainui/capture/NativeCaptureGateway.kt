package com.openless.app.mainui.capture

import android.os.Looper
import com.openless.app.mainui.core.NativeCoreEvents
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

/** Trusted process-owned registry bridge. Constructing/subscribing never loads
 * JNI, initializes Core, requests a permission or starts audio. All methods and
 * event delivery share the main queue; a snapshot cannot race observer install.
 */
class NativeCaptureGateway(private val transport: CaptureControlTransport) : CaptureGateway, NativeCoreEvents.Listener, AutoCloseable {
    private data class Replay(var bound: String? = null, var terminal: CaptureServiceEvent? = null)
    private data class Registration(val lease: CaptureServiceLease, val observer: (CaptureServiceEvent) -> Unit,
        val delivered: MutableSet<CaptureServiceEvent> = mutableSetOf())
    private val replay = LinkedHashMap<CaptureServiceLease, Replay>()
    private val registrations = LinkedHashMap<Long, Registration>()
    private var nextRegistration = 0L
    private var eventSubscription: NativeCoreEvents.Subscription? = null
    private var closed = false
    sealed class Promotion {
        data class Confirmed(val lease: CaptureServiceLease) : Promotion()
        data class Rejected(val request: CapturePromotionRequest, val failure: CapturePromotionFailure) : Promotion()
        data class Uncertain(val lease: CaptureServiceLease) : Promotion()
    }
    private val promotionObservers = LinkedHashMap<Long, Pair<CapturePromotionRequest, (Promotion) -> Unit>>()
    fun observePromotion(request: CapturePromotionRequest, observer: (Promotion) -> Unit): AutoCloseable {
        main(); require(request.isWellFormed())
        check(promotionObservers.size < MAX_REPLAY_LEASES && nextRegistration < Long.MAX_VALUE)
        val id=++nextRegistration;promotionObservers[id]=request to observer
        return AutoCloseable { check(Looper.myLooper()==Looper.getMainLooper());promotionObservers.remove(id) }
    }
    private fun promotionEvent(request: CapturePromotionRequest, event: Promotion) {
        promotionObservers.values.filter { it.first==request }.map { it.second }.forEach { it(event) }
    }
    fun permissionSnapshot(): Pair<Long, Boolean> {
        main();val reply=control("permission_snapshot",JSONObject()) as? JSONObject ?: error("Invalid permission snapshot")
        val epoch=long(reply,"epoch",false);val granted=reply.opt("granted") as? Boolean ?: error("Invalid permission state")
        return epoch to granted
    }
    fun abandon(request: CapturePromotionRequest) { main();control("abandon",requestJson(request)) }
    fun cancelAdmission(request: CapturePromotionRequest) {main();control("cancel_admission",requestJson(request))}



    private fun main() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "Capture registry bridge requires the main queue" }
        check(!closed) { "Capture registry bridge is closed" }
    }

    fun setPermission(epoch: Long, granted: Boolean) {
        main(); require(epoch >= 0)
        control("set_permission", JSONObject().put("epoch", epoch).put("granted", granted))
        // Merely records real permission state; never replays a previous action.
    }

    fun setOwner(origin: CaptureOrigin, ownerGeneration: Long, targetEpoch: Long,
        active: Boolean, visibleResumed: Boolean, windowAttached: Boolean) {
        main(); require(ownerGeneration > 0 && targetEpoch >= 0)
        control("set_owner", JSONObject().put("origin", origin.name).put("ownerGeneration", ownerGeneration)
            .put("targetEpoch", targetEpoch).put("active", active)
            .put("visibleResumed", visibleResumed).put("windowAttached", windowAttached))
    }

    /** Must be called directly for a fresh explicit UI action after permission
     * state is known. This only registers admission; no start command is sent.
     */
    fun beginUserAction(origin: CaptureOrigin, requestId: Long, ownerGeneration: Long,
        targetEpoch: Long, permissionEpoch: Long, actionId: Long, ttlMs: Long): CapturePromotionRequest {
        main()
        require(requestId > 0 && ownerGeneration > 0 && targetEpoch >= 0 && permissionEpoch >= 0 && actionId > 0 && ttlMs > 0)
        val args = JSONObject().put("origin", origin.name).put("requestId", requestId)
            .put("ownerGeneration", ownerGeneration).put("targetEpoch", targetEpoch)
            .put("permissionEpoch", permissionEpoch).put("actionId", actionId).put("ttlMs", ttlMs)
        val value = control("begin", args) as? JSONObject ?: error("Invalid capture admission reply")
        val result = decodeRequest(value)
        check(result.origin == origin && result.requestId == requestId && result.ownerGeneration == ownerGeneration &&
            result.targetEpoch == targetEpoch && result.permissionEpoch == permissionEpoch) { "Capture admission reply identity mismatch" }
        return result
    }

    override fun validateLaunch(request: CapturePromotionRequest): Boolean {
        main(); if (!request.isWellFormed()) return false
        return bool("validate_launch", requestJson(request))
    }
    override fun claimService(lease: CaptureServiceLease): Boolean {
        main(); if (!valid(lease)) return false
        return bool("claim_service", leaseJson(lease))
    }
    override fun promoted(lease: CaptureServiceLease): Boolean {
        main(); if (!valid(lease)) return false
        // Transport failures remain exceptions. They must never be converted to
        // false: the native registry may have accepted the receipt before error.
        return try {
            val accepted=bool("promoted", leaseJson(lease))
            promotionEvent(lease.request, if(accepted) Promotion.Confirmed(lease) else Promotion.Rejected(lease.request,CapturePromotionFailure.ADMISSION_REJECTED))
            accepted
        } catch(error: RuntimeException) {
            promotionEvent(lease.request,Promotion.Uncertain(lease));throw error
        }
    }
    override fun launchFailed(request: CapturePromotionRequest, failure: CapturePromotionFailure) {
        main(); if (request.isWellFormed()) {
            try { abandon(request) } finally { promotionEvent(request,Promotion.Rejected(request,failure)) }
        }
    }
    override fun promotionFailed(lease: CaptureServiceLease, failure: CapturePromotionFailure) {
        main(); if (valid(lease)) {
            try { abandon(lease.request) } finally { promotionEvent(lease.request,Promotion.Rejected(lease.request,failure)) }
        }
    }
    override fun revokeService(lease: CaptureServiceLease) {
        main(); if (valid(lease)) control("revoke_service", leaseJson(lease))
    }
    override fun requestEnd(lease: CaptureServiceLease, sessionId: String, action: CaptureEndAction): Boolean {
        main(); if (!valid(lease) || canonicalSession(sessionId) == null) return false
        return bool("request_end", leaseJson(lease).put("sessionId", sessionId).put("action", action.name))
    }

    override fun observe(lease: CaptureServiceLease, observer: (CaptureServiceEvent) -> Unit): AutoCloseable {
        main(); require(valid(lease))
        check(registrations.size < MAX_REPLAY_LEASES) { "Capture observer capacity exceeded" }
        check(nextRegistration < Long.MAX_VALUE) { "Capture observer identity exhausted" }
        val id = ++nextRegistration
        val registration = Registration(lease, observer)
        // Install before the synchronous snapshot control call. Native events are
        // enqueued to this same main queue and cannot fall between these steps.
        registrations[id] = registration
        try {
            val snapshot = control("snapshot", leaseJson(lease)) as? JSONArray ?: error("Invalid capture snapshot")
            check(snapshot.length() <= 2) { "Capture snapshot exceeds bounded replay" }
            val events = (0 until snapshot.length()).map { index ->
                val value = snapshot.opt(index) as? JSONObject ?: error("Invalid capture snapshot event")
                val event = decodeEvent(value) ?: error("Invalid capture snapshot identity")
                check(event.lease == lease) { "Capture snapshot lease mismatch" }
                event
            }
            // Fold the entire snapshot before notifying: terminal quarantine must
            // not be overwritten by a delayed released record or replayed bound.
            for (event in events) fold(event)
            deliver(registration)
            trimReplay()
        } catch (error: Throwable) {
            registrations.remove(id)
            throw error
        }
        return AutoCloseable {
            check(Looper.myLooper() == Looper.getMainLooper()) { "Close capture observer on main queue" }
            registrations.remove(id)
            trimReplay()
        }
    }

    override fun onCoreEvent(kind: String, payloadJson: String) {
        check(Looper.myLooper() == Looper.getMainLooper()) { "Capture events require the main queue" }
        if (closed) return
        if (kind != "capture:event" || payloadJson.length > MAX_CONTROL_BYTES) return
        val event = runCatching { decodeEvent(JSONObject(payloadJson)) }.getOrNull() ?: return
        fold(event)
        registrations.values.filter { it.lease == event.lease }.toList().forEach(::deliver)
        trimReplay()
    }

    private fun fold(event: CaptureServiceEvent) {
        val current = replay.getOrPut(event.lease) { Replay() }
        if (current.terminal is CaptureServiceEvent.UnboundAdmissionRetired) return
        when (event) {
            is CaptureServiceEvent.SessionBound -> {
                if (current.terminal is CaptureServiceEvent.UnboundAdmissionRetired) return
                if (current.bound == null) current.bound = event.sessionId
                // A second session cannot retarget this lease, even after release.
            }
            is CaptureServiceEvent.Quarantined -> {
                if (current.bound != null && current.bound != event.sessionId) return
                current.bound = event.sessionId
                current.terminal = event // quarantine dominates any late success.
            }
            is CaptureServiceEvent.ReleaseConfirmed -> {
                if (current.terminal is CaptureServiceEvent.Quarantined || current.terminal is CaptureServiceEvent.UnboundAdmissionRetired) return
                if (current.bound != null && current.bound != event.sessionId) return
                current.bound = event.sessionId // snapshot may contain terminal only.
                current.terminal = event
            }
            is CaptureServiceEvent.UnboundAdmissionRetired -> {
                if (current.bound != null || current.terminal is CaptureServiceEvent.Quarantined) return
                current.terminal = event
            }
        }
    }
    private fun deliver(registration: Registration) {
        val current = replay[registration.lease] ?: return
        val ordered = mutableListOf<CaptureServiceEvent>()
        current.bound?.let { ordered += CaptureServiceEvent.SessionBound(registration.lease, it) }
        current.terminal?.let { ordered += it }
        for (event in ordered) {
            if (closed || registrations.values.none { it === registration }) return
            if (registration.delivered.add(event)) registration.observer(event)
        }
    }
    private fun trimReplay() {
        while (replay.size > MAX_REPLAY_LEASES) {
            val disposable = replay.keys.firstOrNull { key -> registrations.values.none { it.lease == key } } ?: break
            replay.remove(disposable)
        }
    }

    private fun control(op: String, args: JSONObject): Any? {
        val request = JSONObject(args.toString()).put("op", op).toString()
        check(request.length <= MAX_CONTROL_BYTES) { "Capture control request too large" }
        val raw = transport.control(request)
        check(raw.length <= MAX_CONTROL_BYTES) { "Capture control reply too large" }
        val reply = JSONObject(raw)
        check(reply.opt("ok") is Boolean) { "Invalid capture control envelope" }
        if (reply.getBoolean("ok") != true) error(reply.optString("error", "Capture control rejected"))
        check(reply.has("value")) { "Missing capture control value" }
        return reply.opt("value")
    }
    private fun bool(op: String, args: JSONObject): Boolean =
        control(op, args).let { it as? Boolean ?: error("Capture $op reply must be boolean") }

    private fun decodeRequest(value: JSONObject): CapturePromotionRequest = CapturePromotionRequest(
        long(value, "admissionId", true), CaptureOrigin.valueOf(value.getString("origin")),
        long(value, "requestId", true), long(value, "ownerGeneration", true),
        long(value, "targetEpoch", false), long(value, "permissionEpoch", false),
    ).also { check(it.isWellFormed()) { "Malformed capture request identity" } }
    private fun decodeEvent(value: JSONObject): CaptureServiceEvent? {
        val kind = value.opt("kind") as? String ?: return null
        if (kind !in setOf("bound", "released", "quarantined", "unbound-retired")) return null
        val lease = CaptureServiceLease(decodeRequest(value), long(value, "serviceGeneration", true))
        if (kind == "unbound-retired") {
            check(!value.has("sessionId") || value.isNull("sessionId")) { "Unbound retirement cannot carry a session" }
            return CaptureServiceEvent.UnboundAdmissionRetired(lease)
        }
        val session = canonicalSession(value.opt("sessionId") as? String ?: return null) ?: return null
        return when (kind) {
            "bound" -> CaptureServiceEvent.SessionBound(lease, session)
            "released" -> CaptureServiceEvent.ReleaseConfirmed(lease, session)
            else -> CaptureServiceEvent.Quarantined(lease, session)
        }
    }
    private fun long(value: JSONObject, field: String, positive: Boolean): Long {
        val raw = value.opt(field)
        check(raw is Long || raw is Int) { "Capture $field must be a signed-JNI integer" }
        val result = (raw as Number).toLong()
        check(if (positive) result > 0 else result >= 0) { "Capture $field is out of range" }
        return result
    }
    private fun canonicalSession(value: String): String? {
        if (value.length != 36) return null
        return runCatching { UUID.fromString(value).toString().takeIf { it == value } }.getOrNull()
    }
    private fun valid(lease: CaptureServiceLease) = lease.request.isWellFormed() && lease.serviceGeneration > 0
    private fun requestJson(request: CapturePromotionRequest) = JSONObject().put("admissionId", request.admissionId)
        .put("origin", request.origin.name).put("requestId", request.requestId)
        .put("ownerGeneration", request.ownerGeneration).put("targetEpoch", request.targetEpoch)
        .put("permissionEpoch", request.permissionEpoch)
    private fun leaseJson(lease: CaptureServiceLease) = requestJson(lease.request).put("serviceGeneration", lease.serviceGeneration)

    override fun close() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "Close capture bridge on main queue" }
        if (closed) return
        closed = true
        eventSubscription?.close(); eventSubscription = null
        registrations.clear(); replay.clear();promotionObservers.clear()
        // Registry/service ownership is not cancelled by unsubscribing the UI bridge.
    }
    companion object {
        private const val MAX_CONTROL_BYTES = 131_072
        private const val MAX_REPLAY_LEASES = 256
        fun create(): NativeCaptureGateway {
            check(Looper.myLooper() == Looper.getMainLooper()) { "Create capture bridge on main queue" }
            val gateway = NativeCaptureGateway(CaptureControlTransport(CaptureNative::nativeControl))
            gateway.eventSubscription = NativeCoreEvents.observe(gateway)
            return gateway
        }
    }
}
