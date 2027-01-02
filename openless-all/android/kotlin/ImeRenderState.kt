package com.openless.app

/** Frame commit is submission, NOT presentation. Join the corresponding app frame to
 * SurfaceFlinger's actual FrameTimeline in Perfetto for the presentation timestamp. */
internal object ImeFrameTrace {
    fun mark(name: String) {
        if (android.os.Build.VERSION.SDK_INT >= 29 && android.os.Trace.isEnabled()) {
            android.os.Trace.beginSection(name); android.os.Trace.endSection()
        }
    }
    fun bound(view: android.view.View) {
        if (android.os.Build.VERSION.SDK_INT >= 29 && android.os.Trace.isEnabled() && view.isHardwareAccelerated) {
            mark("OL.ime.bound")
            view.viewTreeObserver.registerFrameCommitCallback { mark("OL.ime.submitted") }
        }
    }
}

/** Static render generations never include pointer/scroll/popup state. */
internal data class GeometryStamp(
    val widthPx: Int, val heightPx: Int, val density: Float,
    val layout: List<List<Pair<String, Float>>>, val inset: Boolean,
)
internal data class StyleStamp(
    val palette: ImePalette, val font: String?, val fontScale: Float,
    val language: ImeTypingLanguage, val letterCase: ImeLetterCase,
    val enterLabel: String, val english: Boolean,
)
internal class Transient {
    var pressedKey: String? = null
    var candidateOffset: Int = 0
    var popupVisible: Boolean = false
}

/** Session-owned LRU. Account for UTF-16 + object/key overhead; oversized strings bypass it. */
internal class ImeNaturalWidthCache(
    private val maxEntries: Int = 512, private val maxBytes: Int = 256 * 1024,
    private val trace: ImeUiTrace? = null,
) {
    data class Key(
        val text: String, val typeface: Any?, val sizePx: Float, val scaleX: Float,
        val skewX: Float, val letterSpacing: Float, val locales: String,
        val features: String?, val flags: Int, val direction: Int,
    )
    private val widths = LinkedHashMap<Key, Float>(16, .75f, true)
    var bytes = 0; private set
    val size get() = widths.size
    var hits = 0L; private set
    var misses = 0L; private set
    private fun cost(key: Key) = 192L + 2L * (key.text.length + key.locales.length + (key.features?.length ?: 0))
    fun width(key: Key, measure: () -> Float): Float {
        widths[key]?.let { hits++; trace?.record(ImeUiTrace.Event.MEASURE_HIT); return it }
        misses++; trace?.record(ImeUiTrace.Event.MEASURE_MISS)
        val value = measure()
        val cost = cost(key)
        if (!value.isFinite() || cost > maxBytes || maxEntries <= 0) return value
        while (widths.isNotEmpty() && (widths.size >= maxEntries || bytes.toLong() + cost > maxBytes)) {
            val oldest = widths.entries.iterator()
            bytes -= cost(oldest.next().key).toInt(); oldest.remove()
        }
        widths[key] = value; bytes += cost.toInt()
        return value
    }
    fun clear() { widths.clear(); bytes = 0; trace?.record(ImeUiTrace.Event.MEASURE_INVALIDATE) }
}

/** One displayed + one latest deferred snapshot. No timer is granted commit authority. */
internal class ImeDisplayLease<T>(private val trace: ImeUiTrace? = null) {
    var active = false; private set
    var pending: T? = null
        private set
    fun begin() { active = true }
    fun offer(value: T): T? {
        if (active) {
            if (pending != null) trace?.record(ImeUiTrace.Event.SNAPSHOT_REPLACED)
            pending = value; return null
        }
        return value
    }
    fun release(): T? { active = false; val next = pending; pending = null; return next }
    fun cancel() { active = false; pending = null }
}

/** Numeric-only bounded replay/diagnostic ring; never stores text, editor data or coordinates. */
internal class ImeUiTrace(private val capacity: Int = 128) {
    init { require(capacity > 0) }
    enum class Event { PRIOR_OFFER, PRIOR_STALE, PRIOR_COVERED, SHADOW_TAP, SHADOW_DISAGREE, FRAME_TOTAL, FRAME_DROPPED, FRAME_WORK, TOUCH_DOWN, TOUCH_UP, TOUCH_CANCEL, LEASE_DEFER, LEASE_APPLY, CACHE_CLEAR, PANEL_READY, PRESSED,
        SNAPSHOT_OFFER, SNAPSHOT_APPLY, SNAPSHOT_REPLACED, VIEW_CREATE, VIEW_REMOVE,
        SET_TEXT, REQUEST_LAYOUT, MEASURE_HIT, MEASURE_MISS, MEASURE_INVALIDATE, REPEAT_PENDING, CANCEL_REASON }
    enum class CancelReason { EXPLICIT, HIDDEN, DETACHED, GEOMETRY, TRIM, MOTION, REPLACED }
    private val totals = LongArray(Event.entries.size)
    private val cancellations = LongArray(CancelReason.entries.size)
    @Synchronized fun total(event: Event): Long = totals[event.ordinal]
    @Synchronized fun cancellations(reason: CancelReason): Long = cancellations[reason.ordinal]
    @Synchronized fun cancel(reason: CancelReason) {
        cancellations[reason.ordinal]++
        record(Event.CANCEL_REASON, reason.ordinal.toLong())
    }
    data class Sample(val event: Event, val timeNs: Long, val value: Long)
    private val events = IntArray(capacity)
    private val times = LongArray(capacity)
    private val values = LongArray(capacity)
    private var next = 0
    private var count = 0
    @Synchronized fun record(event: Event, value: Long = 0, timeNs: Long = System.nanoTime()) {
        totals[event.ordinal] += if (event == Event.VIEW_CREATE || event == Event.VIEW_REMOVE) value.coerceAtLeast(1) else 1
        events[next] = event.ordinal; times[next] = timeNs; values[next] = value
        next = (next + 1) % capacity; count = minOf(count + 1, capacity)
    }
    @Synchronized fun snapshot(): List<Sample> = List(count) { offset ->
        val i = (next - count + offset + capacity) % capacity
        Sample(Event.entries[events[i]], times[i], values[i])
    }
    @Synchronized fun clear() { next = 0; count = 0; times.fill(0); values.fill(0); totals.fill(0); cancellations.fill(0) }
}

/** Semantic recipes share one resolver for every IME panel. Geometry stays outside themes. */
internal data class ImeSemanticTokens(val palette: ImePalette) {
    val keyboardSurface get() = palette.surface
    val candidateSurface get() = palette.surface
    val popupSurface get() = palette.auxiliary
    val primaryLabel get() = palette.text
    // Opaque label/focus recipes remain legible on both key and panel surfaces.
    val secondaryLabel get() = if (palette.dark) 0xFFE0E0E0.toInt() else 0xFF42464D.toInt()
    // Darken the dark-theme blue for 4.5:1 contrast with the white label.
    val selectedFill get() = if (palette.dark) 0xFF0071E3.toInt() else palette.accent
    val selectedLabel get() = android.graphics.Color.WHITE
    val pressedFill get() = palette.pressed
    data class Typography(val candidateSp: Float = 18.5f, val bodySp: Float = 16f,
        val captionSp: Float = 13f, val toolSp: Float = 11f) {
        fun candidateSp(gear: Int): Float = when (gear) { 0 -> 16f; 2 -> 22f; else -> candidateSp }
    }
    data class Focus(val color: Int, val strokeDp: Int = 2)
    data class Disabled(val alpha: Float = .4f)
    data class Motion(val reduced: Boolean, val durationMs: Long) {
        companion object { fun resolve(reduced: Boolean) = Motion(reduced, if (reduced) 0 else 180) }
    }
    val typography = Typography()
    // Focus strokes need 3:1 against the dark key and light auxiliary surface.
    val focus get() = Focus(if (palette.dark) 0xFF80BFFF.toInt() else 0xFF134ADB.toInt())
    val disabled = Disabled()
    fun motion(reduced: Boolean) = Motion.resolve(reduced)
    fun controlBackground(density: Float, radiusDp: Int = 14): android.graphics.drawable.StateListDrawable {
        fun fill(color: Int, focused: Boolean = false) = android.graphics.drawable.GradientDrawable().apply {
            cornerRadius = radiusDp * density
            setColor(color)
            if (focused) setStroke((focus.strokeDp * density).toInt().coerceAtLeast(1), focus.color)
        }
        return android.graphics.drawable.StateListDrawable().apply {
            addState(intArrayOf(-android.R.attr.state_enabled), fill(palette.auxiliary))
            addState(intArrayOf(android.R.attr.state_pressed), fill(pressedFill))
            addState(intArrayOf(android.R.attr.state_focused), fill(palette.key, true))
            addState(intArrayOf(), fill(palette.key))
        }
    }
    companion object {
        fun resolve(dark: Boolean) = ImeSemanticTokens(ImePalette.base(dark))
    }
}
