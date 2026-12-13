package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.KeyEvent
import android.view.ViewGroup
import android.widget.HorizontalScrollView
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/** Candidate strip with horizontal scroll, quick-paste chip, and 4-column expanded grid. */
internal class ImeCandidateStrip(
    context: Context,
    private val palette: ImePalette,
    private val englishUi: Boolean,
    private val onPreeditCursor: (Int) -> Unit = {},
    private val onExpansionChanged: (Boolean) -> Unit = {},
) : LinearLayout(context) {

    private var displayFamily:String?=null
    fun setDisplayFamily(family:String?) {
        cancelInteractions();displayFamily=family; widthCache.clear()
        fun apply(view:View){if(view is TextView)view.typeface=Typeface.create(family,view.typeface?.style?:Typeface.NORMAL);if(view is android.view.ViewGroup)for(i in 0 until view.childCount)apply(view.getChildAt(i));view.requestLayout();view.invalidate()}
        apply(this);if (expandedCreated) apply(expandedView)
        rowGeometryItems = null
        renderRow()
    }
    data class Item(
        val label: String,
        val select: () -> Unit,
        val forget: (() -> Unit)? = null,
        val identity: ImeCandidateIdentity = ImeCandidateIdentity(label,"unknown",System.identityHashCode(select).toString(),select),
        val singleChar: Boolean = label.codePointCount(0,label.length) == 1,
        val authorized: Boolean = true,
    )

    val expandedView: View

    private class Slot(var index: Int) {
        var styleWidth = -1
        var styleGear = -1
        var item: Item? = null
        var view: TextView? = null
    }

    private val semanticTokens = ImeSemanticTokens(palette)
    internal val uiTrace = ImeUiTrace()
    internal val widthCache = ImeNaturalWidthCache(trace = uiTrace)
    private data class Display(val items: List<Item>, val preedit: CharSequence?, val hint: String?, val composition: Any?)
    private val exposure = ImeExposureLease<Item> { it.identity }
    private var exposureKey: Any? = null
    private var hasSingleChars = false
    private var hasMultiChars = false
    private val displayLease = ImeDisplayLease<Display>(uiTrace)
    private var touchActive = false
    private var lastScrollX = -1
    private var lastScrollY = -1
    private var stableFrames = 0
    private val settleLease = object : Runnable {
        override fun run() {
            if (touchActive || !displayLease.active) return
            if (lastScrollX == scroll.scrollX && lastScrollY == expandedScroll.scrollY) stableFrames++ else stableFrames = 0
            lastScrollX = scroll.scrollX; lastScrollY = expandedScroll.scrollY
            if (stableFrames >= 2) {
                displayLease.release()?.let { applyDisplay(it); uiTrace.record(ImeUiTrace.Event.LEASE_APPLY) }
                loadNearEnd()
            } else postOnAnimation(this)
        }
    }
    private fun observeTouch(event: MotionEvent) {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                removeCallbacks(settleLease); touchActive = true; displayLease.begin()
                // A queued pre-DOWN frame is older than any update arriving during the lease.
                queuedDisplay?.let { displayLease.offer(it) }; queuedDisplay = null
                removeCallbacks(renderFrame); renderPending = false
                uiTrace.record(ImeUiTrace.Event.TOUCH_DOWN)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                touchActive = false; stableFrames = 0
                uiTrace.record(if (event.actionMasked == MotionEvent.ACTION_UP) ImeUiTrace.Event.TOUCH_UP else ImeUiTrace.Event.TOUCH_CANCEL)
                removeCallbacks(settleLease); postOnAnimation(settleLease)
            }
        }
    }
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        observeTouch(event)
        return super.dispatchTouchEvent(event)
    }
    fun trimRenderCaches() {
        widthCache.clear()
        // Trim must not rebind the view currently owned by a pointer or fling.
        if (displayLease.active) return
        for (slot in expandedSlots) { slot.item = null; slot.view?.cancelPendingInputEvents() }
        if (expandedCreated) {
            if (grid.childCount > 0) uiTrace.record(ImeUiTrace.Event.VIEW_REMOVE, grid.childCount.toLong())
            grid.removeAllViews()
        }
        expandedSlots.clear()
        boundIndices = null; indexedItems = null; expandedIndices = IntArray(0)
        if (isExpanded) reconcileExpanded()
        uiTrace.record(ImeUiTrace.Event.CACHE_CLEAR)
    }
    private val scroll = ImeFractionalScrollView(context)
    private val row = LinearLayout(context)
    // During a scroll the track already has exact bounds. A recycled TextView's
    // requestLayout must not restart HorizontalScrollView layout mid-fling.
    private val rowTrack = object : FrameLayout(context) {
        var recycling = false
        override fun requestLayout() { if (!recycling) super.requestLayout() }
    }
    private var rowGeometryItems: List<Item>? = null
    private var rowGeometryStyle = ""
    private val rowOffsets = mutableListOf(0)
    private var poolCapacity = 1
    internal val measuredRowCount: Int get() = rowOffsets.lastIndex
    private val candidatePrefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private val rowMeasurePaint = android.text.TextPaint(Paint.ANTI_ALIAS_FLAG)
    private val expand = ExpandChevronButton(context)
    private var dismissPrediction: (() -> Unit)? = null
    fun setPredictionDismiss(action: (() -> Unit)?) {
        dismissPrediction = action
        if (action != null && isExpanded) setExpanded(false)
        expand.contentDescription = if (action != null) "关闭联想" else expandDescription(isExpanded)
        expand.invalidate()
    }
    private var expandedCreated = false
    private val expandedContent by lazy { LinearLayout(context) }
    private val filterBar by lazy { LinearLayout(context) }
    private val filterAll by lazy { TextView(context) }
    private val filterSingle by lazy { TextView(context) }
    private val grid by lazy { CandidateGrid(context) }
    private var windowStart = 0
    private var windowEnd = 0
    private var boundIndices: IntArray? = null
    private val expandedScroll = object : ScrollView(context) {
        override fun dispatchTouchEvent(event: MotionEvent): Boolean {
            observeTouch(event)
            return super.dispatchTouchEvent(event)
        }
    }

    private val rowSlots = mutableListOf<Slot>()
    private val expandedSlots = mutableListOf<Slot>()
    private var hintView: TextView? = null
    private var chipContainer: LinearLayout? = null

    private var items: List<Item> = emptyList()
    private var preedit: CharSequence? = null
    private var emptyHintText: String? = null
    private var quickChipLabel: String? = null
    private var quickChipPaste: (() -> Unit)? = null
    private var quickChipDismiss: (() -> Unit)? = null
    private var singleCharOnly = false
    private var isBlocked = false
    private var interactionDisabled = false
    private var isExpanded = false
    private var hadItems = false
    private var loadMore: ((() -> Unit) -> Unit)? = null
    private var pageRequest: Any? = null
    private var paginationSource: Any? = null

    fun setPagination(loader: (() -> Unit)?, source: Any? = null) =
        setRetryablePagination(loader?.let { { _: () -> Unit -> it() } }, source)

    fun setRetryablePagination(loader: ((() -> Unit) -> Unit)?, source: Any?) {
        loadMore = null
        if (paginationSource != source) {
            paginationSource = source
            if (displayLease.active) interactionDisabled = true else {
                scroll.scrollTo(0, 0)
                expandedScroll.scrollTo(0, 0)
            }
            windowStart = 0
        }
        loadMore = loader
        pageRequest = null
    }

    private fun loadNearEnd() {
        // A new composition may already be in the mailbox while geometry still
        // belongs to the old (possibly empty) row. Never paginate that geometry.
        if (renderPending || displayLease.active || !isShown || isBlocked || interactionDisabled || pageRequest != null || items.isEmpty()) return
        val nearEnd = if (isExpanded) {
            expandedScroll.height > 0 && expandedContent.height - expandedScroll.scrollY - expandedScroll.height <= dp(120)
        } else {
            rowOffsets.size > items.size && scroll.width > 0 && row.width - scroll.scrollX - scroll.width <= dp(120)
        }
        if (nearEnd) loadMore?.let { load ->
            val request = Any()
            pageRequest = request
            load { post { if (pageRequest === request) pageRequest = null } }
        }
    }

    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setBackgroundColor(Color.TRANSPARENT)
        tag = "ime-candidate-strip"
        setPadding(dp(10), 0, dp(12), 0)
        layoutDirection = View.LAYOUT_DIRECTION_LTR
        minimumHeight = dp(36)
        // The chevron owns a separate fixed-width slot, not an overlay.
        // Never let candidate drawing escape the weighted viewport into it.
        clipChildren = true
        clipToPadding = true

        row.orientation = HORIZONTAL
        row.gravity = Gravity.LEFT or Gravity.CENTER_VERTICAL
        row.addView(rowTrack, LayoutParams(0, LayoutParams.MATCH_PARENT))
        row.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (!isExpanded) { reconcileRow(); loadNearEnd() } }
        scroll.apply {
            clipChildren = true
            clipToPadding = true
            isHorizontalScrollBarEnabled = false
            isFillViewport = true
            overScrollMode = View.OVER_SCROLL_NEVER
            addView(row, ViewGroup.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
            tag = "ime-candidate-horizontal-scroll"
            setOnScrollChangeListener { _, _, _, _, _ -> if (!isExpanded) { bindWindow(); loadNearEnd() } }
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (!isExpanded) { reconcileRow(); loadNearEnd() } }
        }
        addView(scroll, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))

        expand.apply {
            tag = "ime-cand-expand"
            contentDescription = expandDescription(false)
            isClickable = true
            isFocusable = true
            isEnabled = false
            alpha = 0.35f
            setOnClickListener {
                if (!isBlocked && !interactionDisabled) {
                    val dismiss = dismissPrediction
                    if (dismiss != null) dismiss() else setExpanded(!isExpanded)
                }
            }
        }
        addView(expand, LayoutParams(dp(44), LayoutParams.MATCH_PARENT))

        expandedScroll.apply {
            visibility = GONE
            isClickable = true
            isFillViewport = true
            setBackgroundColor(palette.surface)
            tag = "ime-candidate-expanded-scroll"
            setOnScrollChangeListener { _, _, _, _, _ ->
                if (isExpanded) { reconcileExpanded(); loadNearEnd() }
            }
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (isExpanded) reconcileExpanded() }
        }
        expandedView = expandedScroll
    }

    private fun ensureExpanded() {
        if (expandedCreated) return
        expandedCreated = true
        styleFilterTab(filterAll, if (englishUi) "All" else "全部", selected = true) {
            if (singleCharOnly) {
                singleCharOnly = false
                hardwareId = null; expandedScroll.scrollTo(0,0)
                windowStart = 0
                updateFilterTabs()
                reconcileExpanded()
            }
        }
        styleFilterTab(filterSingle, if (englishUi) "Single" else "单字", selected = false) {
            if (!singleCharOnly) {
                singleCharOnly = true
                hardwareId = null; expandedScroll.scrollTo(0,0)
                windowStart = 0
                updateFilterTabs()
                reconcileExpanded()
            }
        }
        filterBar.apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(4))
            addView(filterAll, LayoutParams(LayoutParams.WRAP_CONTENT, dp(30)).apply { marginEnd = dp(8) })
            addView(filterSingle, LayoutParams(LayoutParams.WRAP_CONTENT, dp(30)))

        }
        expandedContent.apply {
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (isExpanded) loadNearEnd() }
            orientation = VERTICAL
            addView(filterBar, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
            addView(View(context).apply { setBackgroundColor(palette.separator) }, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))
            addView(grid, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        }

        expandedScroll.apply {
            addView(expandedContent, ViewGroup.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (isExpanded) loadNearEnd() }
        }
        uiTrace.record(ImeUiTrace.Event.PANEL_READY)
    }

    fun submit(items: List<Item>, preedit: CharSequence? = null, emptyHint: String? = null, composition: Any? = preedit?.toString(), displayFrame: Boolean = false) {
        uiTrace.record(ImeUiTrace.Event.SNAPSHOT_OFFER)
        val next = displayLease.offer(Display(items, preedit, emptyHint, composition))
        if (next == null) { uiTrace.record(ImeUiTrace.Event.LEASE_DEFER); return }
        applyDisplay(next,displayFrame)
    }
    private var queuedDisplay: Display? = null
    private fun applyDisplay(display: Display, displayFrame: Boolean = false) {
        if (queuedDisplay != null) uiTrace.record(ImeUiTrace.Event.SNAPSHOT_REPLACED)
        queuedDisplay = display
        if (displayFrame) {
            removeCallbacks(renderFrame); renderPending=false; renderFrame.run()
        } else scheduleRender()
    }

    private var renderPending = false
    private val renderFrame = Runnable {
        renderPending = false
        val start = System.nanoTime()
        val next = queuedDisplay
        queuedDisplay = null
        if (next != null) {
            if (displayLease.active) { displayLease.offer(next); return@Runnable }
            uiTrace.record(ImeUiTrace.Event.SNAPSHOT_APPLY)
            if (exposureKey != next.composition) {
                hardwareId = null
                // A selection can replace the menu while DOWN still owns the
                // old viewport. Reset only after release, never on page append.
                scroll.scrollTo(0, 0)
                if (expandedCreated) expandedScroll.scrollTo(0, 0)
                windowStart = 0
            }
            exposureKey = next.composition
            items = exposure.offer(next.composition,next.items) { it.copy(select={},forget=null,authorized=false) }
            hasSingleChars = items.any { it.singleChar }
            hasMultiChars = items.any { !it.singleChar }
            preedit = next.preedit
            if (next.hint != null) emptyHintText = next.hint
            interactionDisabled = false
            if (!hasSingleChars) singleCharOnly = false
        }
        if (displayLease.active) return@Runnable
        renderLatest()
        uiTrace.record(ImeUiTrace.Event.FRAME_WORK, System.nanoTime() - start)
    }
    private fun scheduleRender() {
        if (renderPending) return
        renderPending = true
        if (isAttachedToWindow) postOnAnimation(renderFrame) else renderFrame.run()
    }
    override fun onDetachedFromWindow() {
        removeCallbacks(renderFrame)
        renderPending = false
        queuedDisplay = null
        val wasDisabled = interactionDisabled
        cancelInteractions(ImeUiTrace.CancelReason.DETACHED)
        widthCache.clear()
        // Detachment cancels gestures, not the owner's candidate grant. A
        // verified renderer reattachment may have no new decode to submit.
        interactionDisabled = wasDisabled
        super.onDetachedFromWindow()
    }
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        scheduleRender()
    }
    private fun renderLatest() {
        val wasEmpty = !hadItems
        renderRow()
        hadItems = items.isNotEmpty()
        if (wasEmpty && items.isNotEmpty()) scroll.scrollTo(0, 0)

        if (isExpanded) {
            if (items.isEmpty() || isBlocked) setExpanded(false) else {
                updateFilterTabs()
                reconcileExpanded()
            }
        }
        applyInteractiveStates()
        if (items.isNotEmpty()) ImeFrameTrace.bound(this)
        post { loadNearEnd() }
    }

    fun setEmptyHint(text: String) {
        emptyHintText = text
        if (items.isEmpty() && preedit.isNullOrEmpty()) updateHint()
    }

    fun setQuickChip(label: String?, onPaste: () -> Unit, onDismiss: () -> Unit) {
        quickChipLabel = label?.takeIf { it.isNotBlank() }
        quickChipPaste = if (quickChipLabel != null) onPaste else null
        quickChipDismiss = if (quickChipLabel != null) onDismiss else null
        if (items.isEmpty() && preedit.isNullOrEmpty()) updateHint()
    }

    fun setBlocked(blocked: Boolean) {
        if (isBlocked == blocked) return
        isBlocked = blocked
        if (blocked) {
            setExpanded(false)
            row.isPressed = false
            expand.isPressed = false
            cancelPendingInputEvents()
            cancelPendingOn(row)
            if (expandedCreated) cancelPendingOn(grid)
        }
        applyInteractiveStates()
    }

    fun closeExpanded() {
        setExpanded(false)
    }

    fun cancelInteractions(reason: ImeUiTrace.CancelReason = ImeUiTrace.CancelReason.EXPLICIT) {
        uiTrace.cancel(reason)
        removeCallbacks(settleLease)
        touchActive = false
        displayLease.cancel()
        setExpanded(false)
        interactionDisabled = true
        row.isPressed = false
        expand.isPressed = false
        cancelPendingInputEvents()
        cancelPendingOn(row)
        if (expandedCreated) cancelPendingOn(grid)
        applyInteractiveStates()
    }

    private fun renderRow() {
        reconcileRow()
        updateHint()
    }

    private fun reconcileRow(ensureIndex: Int = -1) {
        val gear = candidatePrefs.getInt("ime_candidate_size", 1)
        val style = "$displayFamily:$gear:${resources.displayMetrics.density}:${resources.configuration.fontScale}:${resources.configuration.locales.toLanguageTags()}"
        val styleChanged = rowGeometryStyle != style
        if (rowGeometryItems !== items || styleChanged) {
            val previous = rowGeometryItems
            var start = 0
            if (!styleChanged && previous != null) while (start < minOf(items.size, rowOffsets.lastIndex) && previous[start].label == items[start].label) start++
            rowOffsets.subList(start + 1, rowOffsets.size).clear()
            if (styleChanged) widthCache.clear()
            rowGeometryItems = items; rowGeometryStyle = style
            rowMeasurePaint.typeface = Typeface.create(displayFamily, Typeface.NORMAL)
            rowMeasurePaint.textSize = android.util.TypedValue.applyDimension(android.util.TypedValue.COMPLEX_UNIT_SP,
                semanticTokens.typography.candidateSp(gear), resources.displayMetrics)
            rowMeasurePaint.textLocales = resources.configuration.locales
        }
        val viewport = scroll.width.takeIf { it > 0 } ?: minOf(resources.displayMetrics.widthPixels, dp(720))
        // Freeze ordinary pages in full. Large imported lists retain their lazy
        // shaping budget; an unmeasured cell contributes only its minimum width.
        if (items.size <= 128) measureThrough(items.size)
        else {
            measureThrough(maxOf(16, ensureIndex + 1))
            if (scroll.width > 0) measureViewport(viewport)
        }
        val extent = trackExtent()
        if (rowTrack.layoutParams.width != extent)
            rowTrack.layoutParams = rowTrack.layoutParams.apply { width = extent }
        poolCapacity = (viewport + dp(160)) / maxOf(1, dp(42) + dp(2)) + 3
        while (rowSlots.size < minOf(poolCapacity, items.size)) {
            val slot = Slot(rowSlots.size)
            slot.view = createCandidateView(slot, expanded = false)
            rowTrack.addView(slot.view, FrameLayout.LayoutParams(0, LayoutParams.MATCH_PARENT))
            rowSlots.add(slot)
        }
        bindWindow(viewport, styleChanged, scrolling = false)
    }

    private fun trackExtent() = rowOffsets.last() + (items.size - rowOffsets.lastIndex) * (dp(42) + dp(2))

    private fun measureThrough(count: Int) {
        if (count <= rowOffsets.lastIndex) return
        val locales = resources.configuration.locales.toLanguageTags()
        for (index in rowOffsets.lastIndex until minOf(count, items.size)) {
            val item = items[index]
            val key = with(rowMeasurePaint) { ImeNaturalWidthCache.Key(item.label, typeface, textSize, textScaleX,
                textSkewX, letterSpacing, locales, fontFeatureSettings, flags, layoutDirection) }
            val measured = widthCache.width(key) { android.text.Layout.getDesiredWidth(item.label, rowMeasurePaint) }
            val natural = kotlin.math.ceil(measured.toDouble()).toInt() + dp(24)
            rowOffsets.add(rowOffsets.last() + maxOf(dp(42), natural) + dp(2))
        }
    }

    private fun measureViewport(viewport: Int) {
        val edge = scroll.scrollX + viewport + dp(120) - rowTrack.left
        while (rowOffsets.lastIndex < items.size && rowOffsets.last() < edge) measureThrough(rowOffsets.lastIndex + 16)
    }

    private fun bindWindow(viewport: Int = scroll.width, styleChanged: Boolean = false, scrolling: Boolean = true) {
        if (rowSlots.isEmpty() || rowGeometryItems !== items) return
        if (scrolling && rowOffsets.lastIndex < items.size) {
            measureViewport(viewport)
            // Only the offscreen right edge can grow. Persist it for the next
            // normal traversal without invalidating the scroll parent's layout.
            val extent = trackExtent()
            if (extent > rowTrack.width) {
                rowTrack.layoutParams.width = extent
                rowTrack.right = rowTrack.left + extent
                row.right = row.left + rowTrack.right
            }
        }
        // Fling/resize may briefly report an overscrolled offset. Keep the
        // terminal viewport bound rather than emptying the pool past the end.
        val viewportStart = (scroll.scrollX - rowTrack.left).coerceIn(0, (rowOffsets.last() - viewport).coerceAtLeast(0))
        val left = (viewportStart - dp(80)).coerceAtLeast(0)
        val right = viewportStart + viewport + dp(80)
        // Binary search the measured prefix; the rest is reached incrementally.
        fun at(pixel: Int): Int {
            var lo = 0; var hi = rowOffsets.lastIndex
            while (lo < hi) {
                val mid = (lo + hi) ushr 1
                if (rowOffsets[mid + 1] <= pixel) lo = mid + 1 else hi = mid
            }
            return lo
        }
        val start = at(left)
        val end = (at(right) + 1).coerceAtMost(rowOffsets.lastIndex)
        // A ring keeps every overlapping candidate on its original view.
        rowTrack.recycling = scrolling
        try {
            for ((poolIndex, slot) in rowSlots.withIndex()) {
                val index = start + (poolIndex - start % poolCapacity + poolCapacity) % poolCapacity
                val view = slot.view!!
                if (poolIndex >= poolCapacity || index >= end) {
                    slot.item = null
                    view.tag = null
                    view.visibility = INVISIBLE
                    continue
                }
                if (scrolling && slot.index == index && slot.item === items[index]) continue
                val changed = slot.index != index || slot.item !== items[index]
                slot.index = index; slot.item = items[index]
                view.visibility = VISIBLE
                if (changed || styleChanged || view.tag == null) updateCandidateView(slot, expanded = false)
                val width = rowOffsets[index + 1] - rowOffsets[index] - dp(2)
                val params = view.layoutParams as FrameLayout.LayoutParams
                if (params.width != width || params.leftMargin != rowOffsets[index]) {
                    params.width = width; params.leftMargin = rowOffsets[index]
                    params.topMargin = dp(4); params.bottomMargin = dp(4)
                    if (!scrolling) view.layoutParams = params
                }
                if (scrolling) {
                    val height = (rowTrack.height - 2 * params.topMargin).coerceAtLeast(0)
                    view.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
                        MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY))
                    view.layout(params.leftMargin, params.topMargin, params.leftMargin + width, params.topMargin + height)
                }
            }
        } finally { rowTrack.recycling = false }
    }

    private fun updateHint() {
        val show = items.isEmpty() && preedit.isNullOrEmpty()
        val chipLabel = quickChipLabel
        hintView?.visibility = if (show && chipLabel == null) VISIBLE else GONE
        chipContainer?.visibility = if (show && chipLabel != null) VISIBLE else GONE
        if (!show) return
        if (chipLabel != null) {
            val container = chipContainer ?: buildQuickChipView(chipLabel).also {
                chipContainer = it
                row.addView(it, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
                uiTrace.record(ImeUiTrace.Event.VIEW_CREATE, 4)
            }
            val paste = container.findViewWithTag<TextView>("ime-cand-quick-chip")
            if (paste.text.toString() != chipLabel) {
                paste.text = chipLabel; uiTrace.record(ImeUiTrace.Event.SET_TEXT)
            }
            paste.contentDescription = chipLabel
            container.visibility = VISIBLE
            return
        }
        val text = emptyHintText ?: defaultHint()
        val existing = hintView
        if (existing == null) {
            hintView = hintTextView(text).also {
                row.addView(it, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
                uiTrace.record(ImeUiTrace.Event.VIEW_CREATE)
            }
        } else if (existing.text.toString() != text) {
            existing.text = text; uiTrace.record(ImeUiTrace.Event.SET_TEXT)
        }
    }

    private fun buildQuickChipView(label: String): LinearLayout {
        val pill = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(10), 0, dp(4), 0)
            background = GradientDrawable().apply {
                cornerRadius = dp(14).toFloat()
                setColor(palette.auxiliary)
            }
        }
        val pasteBtn = TextView(context).apply {
            text = label
            textSize = 13f
            gravity = Gravity.CENTER_VERTICAL
            includeFontPadding = false
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            maxWidth = dp(220)
            setTextColor(palette.accent)
            setTypeface(Typeface.create(displayFamily,Typeface.NORMAL), Typeface.BOLD)
            tag = "ime-cand-quick-chip"
            contentDescription = label
            isClickable = true
            isFocusable = true
            setOnClickListener {
                if (!isBlocked && !interactionDisabled) quickChipPaste?.invoke()
            }
        }
        val closeBtn = TextView(context).apply {
            text = "✕"
            textSize = 11f
            gravity = Gravity.CENTER
            includeFontPadding = false
            setTextColor(palette.secondaryText)
            setPadding(dp(8), 0, dp(6), 0)
            contentDescription = if (englishUi) "Dismiss suggestion" else "关闭快捷粘贴"
            isClickable = true
            isFocusable = true
            setOnClickListener {
                if (!isBlocked && !interactionDisabled) quickChipDismiss?.invoke()
            }
        }
        pill.addView(pasteBtn, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        pill.addView(closeBtn, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        return LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(4), dp(5), dp(4), dp(5))
            addView(pill, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
    }

    private fun updateCandidateView(slot: Slot, expanded: Boolean) {
        val view = slot.view ?: return
        val item = slot.item ?: return
        if (view.text.toString() != item.label) { view.text = item.label; uiTrace.record(ImeUiTrace.Event.SET_TEXT) }
        val gear = candidatePrefs.getInt("ime_candidate_size", 1)
        val scale = resources.displayMetrics.density / 3f
        if (slot.styleGear != gear) view.setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, semanticTokens.typography.candidateSp(gear))
        view.tag = if (expanded) "ime-cand-expanded-${slot.index}" else "ime-cand-${slot.index}"
        if (view.contentDescription != item.label) view.contentDescription = item.label
        val isPrimary = slot.index == 0 && !expanded
        val color = if (isPrimary) palette.accent else palette.text
        if (view.currentTextColor != color) view.setTextColor(color)
        val styleWidth = (scale * 1080).toInt()
        if (slot.styleWidth != styleWidth || slot.styleGear != gear) {
            slot.styleWidth = styleWidth; slot.styleGear = gear
            fun chip(color: Int) = android.graphics.drawable.InsetDrawable(GradientDrawable().apply {
                cornerRadius = dp(10).toFloat()
                setColor(color)
            }, dp(3), dp(4), dp(3), dp(4))
            val softKey = android.graphics.Color.argb(110, Color.red(palette.key), Color.green(palette.key), Color.blue(palette.key))
            view.background = android.graphics.drawable.StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_pressed), chip(palette.key))
                addState(intArrayOf(), chip(softKey))
            }
        }
        if (view.paddingLeft != dp(12) || view.paddingTop != 0) view.setPadding(dp(12), 0, dp(12), 0)
        applyCandidateInteractive(view, slot, expanded)
    }

    private fun createCandidateView(slot: Slot, expanded: Boolean): TextView {
        uiTrace.record(ImeUiTrace.Event.VIEW_CREATE)
        val view = TextView(context).apply {
            typeface = Typeface.create(displayFamily, Typeface.NORMAL)
            gravity = Gravity.CENTER
            includeFontPadding = false
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setPadding(dp(12), 0, dp(12), 0)
            minWidth = dp(42)
            isClickable = true
            isFocusable = true
        }
        // The same text view may be reused for a new revision with an identical label. Freeze
        // its callback at DOWN; never retarget an in-progress click to a replacement slot item.
        var pressedItem: Item? = null
        view.setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> pressedItem = slot.item
                MotionEvent.ACTION_CANCEL -> pressedItem = null
                MotionEvent.ACTION_UP -> if (event.x < 0 || event.y < 0 || event.x >= view.width || event.y >= view.height) pressedItem = null
            }
            false
        }
        view.addOnAttachStateChangeListener(object:View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v:View) {}
            override fun onViewDetachedFromWindow(v:View) { pressedItem=null }
        })
        view.setOnClickListener {
            val selected = pressedItem ?: slot.item
            pressedItem = null
            if (!isSlotActive(slot, view, expanded)) return@setOnClickListener
            selected?.select()
        }
        view.setOnLongClickListener {
            val selected = pressedItem ?: slot.item
            pressedItem = null
            if (!isSlotActive(slot, view, expanded)) return@setOnLongClickListener true
            val forget = selected?.forget
            if (forget != null) {
                forget()
                true
            } else {
                false
            }
        }
        updateCandidateView(slot.apply { this.view = view }, expanded)
        return view
    }

    private var indexedItems: List<Item>? = null
    private var indexedFilter = false
    private var expandedIndices = IntArray(0)
    private fun filteredExpandedItems(): IntArray {
        if (indexedItems === items && indexedFilter == singleCharOnly) return expandedIndices
        indexedItems = items; indexedFilter = singleCharOnly
        val indices = IntArray(items.size)
        var count = 0
        for (i in items.indices) {
            if (!singleCharOnly || items[i].singleChar) indices[count++] = i
        }
        expandedIndices = indices.copyOf(count)
        return expandedIndices
    }

    private fun windowCapacity(): Int {
        val height = expandedScroll.height.takeIf { it > 0 } ?: dp(240)
        val rowHeight = dp(46).coerceAtLeast(1)
        // Ceil the partially visible last row, plus two overscan rows on EACH
        // side (windowStart already subtracts two). Never omit the final page.
        return (((height + rowHeight - 1) / rowHeight + 4) * 4).coerceIn(8, 128)
    }

    private fun reconcileExpanded() {
        ensureExpanded()
        val all = filteredExpandedItems()
        val oldStart = windowStart; val oldEnd = windowEnd
        // Fixed four-column rows allow random access without shaping the invisible prefix.
        // Long labels ellipsize in their cell; their full label remains accessible.
        windowStart = (((expandedScroll.scrollY - filterBar.height).coerceAtLeast(0) / dp(46).coerceAtLeast(1) - 2).coerceAtLeast(0) * 4).coerceAtMost((all.size - 1).coerceAtLeast(0) / 4 * 4)
        windowEnd = minOf(all.size, windowStart + windowCapacity())
        if (boundIndices === all && oldStart == windowStart && oldEnd == windowEnd) return
        boundIndices = all
        grid.totalItems = all.size
        // The scroll extent is the whole logical grid, not the recycled cells.
        // Change the parent's child measure spec when pages append, even if the
        // current viewport still binds exactly the same row interval.
        val logicalHeight = ((all.size + 3) / 4) * dp(46)
        if (grid.layoutParams.height != logicalHeight) {
            grid.layoutParams = grid.layoutParams.apply { height = logicalHeight }
            // A scroll callback may have requested the grid during its parent's
            // previous layout. Invalidate the scroll containers themselves too;
            // otherwise a same-spec measure can retain the old page extent.
            expandedContent.requestLayout()
            expandedScroll.requestLayout()
        }
        val visibleCount = windowEnd - windowStart
        filterBar.visibility = VISIBLE
        filterAll.visibility = if (hasSingleChars && hasMultiChars) VISIBLE else GONE
        filterSingle.visibility = filterAll.visibility

        while (expandedSlots.size > visibleCount) {
            expandedSlots.removeAt(expandedSlots.lastIndex).apply { item = null; view?.let { grid.removeView(it); uiTrace.record(ImeUiTrace.Event.VIEW_REMOVE) } }
        }
        for (pos in 0 until visibleCount) {
            val originalIndex = all[windowStart + pos]
            val item = items[originalIndex]
            val slot = expandedSlots.getOrNull(pos)
            if (slot == null) {
                val created = Slot(originalIndex)
                created.item = item
                created.view = createCandidateView(created, expanded = true)
                grid.addView(created.view)
                expandedSlots.add(created)
            } else {
                slot.index = originalIndex
                slot.item = item
                slot.view?.visibility = VISIBLE
                updateCandidateView(slot, expanded = true)
            }
        }
        uiTrace.record(ImeUiTrace.Event.REQUEST_LAYOUT)
        grid.requestLayout()
        applyInteractiveStates()
    }

    private fun styleFilterTab(tab: TextView, label: String, selected: Boolean, onClick: () -> Unit) {
        tab.apply {
            text = label
            textSize = 12f
            gravity = Gravity.CENTER
            includeFontPadding = false
            setPadding(dp(12), 0, dp(12), 0)
            isClickable = true
            isFocusable = true
            setOnClickListener { onClick() }
            setOnFocusChangeListener { _, _ -> applyFilterTabVisual(this, isSelected) }
        }
        applyFilterTabVisual(tab, selected)
    }

    private fun updateFilterTabs() {
        applyFilterTabVisual(filterAll, !singleCharOnly)
        applyFilterTabVisual(filterSingle, singleCharOnly)
    }

    private fun applyFilterTabVisual(tab: TextView, selected: Boolean) {
        tab.setTextColor(if (selected) semanticTokens.selectedLabel else semanticTokens.secondaryLabel)
        tab.setTypeface(Typeface.create(displayFamily,Typeface.NORMAL), if (selected) Typeface.BOLD else Typeface.NORMAL)
        val fill = (tab.background as? GradientDrawable) ?: GradientDrawable().apply {
            cornerRadius = dp(14).toFloat()
        }.also { tab.background = it }
        fill.setColor(if (selected) semanticTokens.selectedFill else palette.auxiliary)
        fill.setStroke(if (tab.isFocused) dp(semanticTokens.focus.strokeDp).coerceAtLeast(1) else 0,
            if (selected) semanticTokens.selectedLabel else semanticTokens.focus.color)
        tab.isSelected = selected
    }

    private fun applyInteractiveStates() {
        val enabled = !isBlocked && !interactionDisabled
        expand.isEnabled = items.isNotEmpty() && enabled
        expand.alpha = if (expand.isEnabled) 1f else 0.35f
        expand.importantForAccessibility = if (enabled) {
            IMPORTANT_FOR_ACCESSIBILITY_YES
        } else {
            IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        // Applying focusability can synchronously scroll and extend a slot pool.
        for (i in rowSlots.indices) rowSlots.getOrNull(i)?.let { slot -> slot.view?.let { applyCandidateInteractive(it, slot, false) } }
        for (i in expandedSlots.indices) expandedSlots.getOrNull(i)?.let { slot -> slot.view?.let { applyCandidateInteractive(it, slot, true) } }
    }

    private fun applyCandidateInteractive(view: TextView, slot: Slot, expanded: Boolean) {
        val enabled = !isBlocked && !interactionDisabled && slot.item?.authorized == true
        view.isSelected = enabled && slot.item?.identity?.presentationId == hardwareId
        view.isEnabled = enabled
        view.isClickable = enabled
        view.isLongClickable = enabled && slot.item?.forget != null
        view.alpha = if (enabled) 1f else 0.4f
        view.importantForAccessibility = if (enabled) {
            IMPORTANT_FOR_ACCESSIBILITY_YES
        } else {
            IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        if (!enabled) view.isPressed = false
        if (expanded) view.tag = "ime-cand-expanded-${slot.index}"
    }

    private var hardwareId: String? = null

    /** Uses the exact displayed Item callback, including its owner's frame grant. */
    fun handleHardwareKey(keyCode: Int): Boolean {
        if (!isShown || !isAttachedToWindow || isBlocked || interactionDisabled || items.isEmpty()) return false
        val digit = when (keyCode) {
            in android.view.KeyEvent.KEYCODE_1..android.view.KeyEvent.KEYCODE_9 -> keyCode - android.view.KeyEvent.KEYCODE_1
            android.view.KeyEvent.KEYCODE_0 -> 9
            else -> -1
        }
        if (digit < 0 && keyCode !in KeyEvent.KEYCODE_DPAD_UP..KeyEvent.KEYCODE_DPAD_RIGHT &&
            keyCode != KeyEvent.KEYCODE_ENTER && keyCode != KeyEvent.KEYCODE_NUMPAD_ENTER) return false
        val displayed = if (isExpanded) filteredExpandedItems() else IntArray(items.size) { it }
        val active = displayed.filter { items[it].authorized }
        if (active.isEmpty()) return keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
        if (digit >= 0) {
            items[active.getOrNull(digit) ?: return false].select()
            return true
        }
        val current = active.indexOfFirst { items[it].identity.presentationId == hardwareId }
        val step = if (isExpanded) 4 else 1
        val delta = when (keyCode) {
            KeyEvent.KEYCODE_DPAD_LEFT -> if (isExpanded) -1 else return false
            KeyEvent.KEYCODE_DPAD_RIGHT -> if (isExpanded) 1 else return false
            android.view.KeyEvent.KEYCODE_DPAD_DOWN -> step
            android.view.KeyEvent.KEYCODE_DPAD_UP -> -step
            android.view.KeyEvent.KEYCODE_ENTER, android.view.KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                if (current < 0 && hardwareId != null) { hardwareId = null; return true }
                items[active[current.coerceAtLeast(0)]].select()
                return true
            }
            else -> return false
        }
        val index = active[(current.coerceAtLeast(0) + delta).coerceIn(0, active.lastIndex)]
        hardwareId = items[index].identity.presentationId
        if (isExpanded) {
            val top = filterBar.height + displayed.indexOf(index) / 4 * dp(46)
            val y = expandedScroll.scrollY
            if (top < y || top + dp(46) > y + expandedScroll.height) expandedScroll.scrollTo(0, top)
            reconcileExpanded()
        } else {
            reconcileRow(index); scroll.scrollTo(rowTrack.left + rowOffsets[index], 0); reconcileRow()
        }
        applyInteractiveStates()
        (if (isExpanded) expandedSlots else rowSlots).firstOrNull { it.index == index }?.view?.let {
            it.requestFocus(); it.announceForAccessibility(it.contentDescription ?: (it as? TextView)?.text)
        }
        return true
    }

    private fun isSlotActive(slot: Slot, view: View, expanded: Boolean): Boolean {
        if (isBlocked || interactionDisabled) return false
        if (slot.view !== view) return false
        if (expanded) {
            if (!isExpanded || expandedScroll.visibility != View.VISIBLE) return false
            if (view.parent !== grid) return false
        } else if (view.parent !== rowTrack) {
            return false
        }
        val current = slot.item ?: return false
        return current.authorized && items.getOrNull(slot.index) === current
    }

    private fun setExpanded(show: Boolean) {
        val wanted = show && !isBlocked && !interactionDisabled && items.isNotEmpty()
        if (wanted == isExpanded) return
        isExpanded = wanted
        expandedScroll.visibility = if (wanted) View.VISIBLE else View.GONE
        expand.expanded = wanted
        expand.contentDescription = expandDescription(wanted)
        if (wanted) {
            ensureExpanded()
            windowStart = 0
            updateFilterTabs()
            reconcileExpanded()
            expandedScroll.scrollTo(0, 0)
        } else {
            if (expandedCreated) cancelPendingOn(grid)
        }
        applyInteractiveStates()
        onExpansionChanged(wanted)
    }

    private fun hintTextView(value: String): TextView = TextView(context).apply {
        text = value
        textSize = 13f
        gravity = Gravity.CENTER_VERTICAL
        includeFontPadding = false
        maxLines = 1
        setTextColor(palette.secondaryText)
        setPadding(dp(10), 0, dp(10), 0)
        tag = "ime-cand-hint"
    }

    private fun defaultHint(): String = ""

    private fun expandDescription(expanded: Boolean): String = when {
        englishUi && expanded -> "Collapse candidates"
        englishUi -> "Expand candidates"
        expanded -> "收起候选"
        else -> "展开候选"
    }

    private fun cancelPendingOn(group: ViewGroup) {
        for (index in 0 until group.childCount) {
            val child = group.getChildAt(index)
            child.isPressed = false
            child.cancelPendingInputEvents()
            if (child is ViewGroup) cancelPendingOn(child)
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()
    private fun dpf(value: Float): Float = value * resources.displayMetrics.density

    private inner class ExpandChevronButton(context: Context) : View(context) {
        var expanded: Boolean = false
            set(value) {
                if (field != value) {
                    field = value
                    invalidate()
                }
            }
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = palette.secondaryText
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }
        private val chevron = Path()

        override fun onDraw(canvas: Canvas) {
            val cx = width / 2f
            val cy = height / 2f
            val halfW = dpf(6f)
            val halfH = dpf(3.2f)
            paint.strokeWidth = dpf(2f)
            paint.color = if (isEnabled) palette.secondaryText else palette.separator
            chevron.reset()
            if (dismissPrediction != null) {
                chevron.moveTo(cx - halfW, cy - halfW)
                chevron.lineTo(cx + halfW, cy + halfW)
                chevron.moveTo(cx + halfW, cy - halfW)
                chevron.lineTo(cx - halfW, cy + halfW)
            } else if (expanded) {
                chevron.moveTo(cx - halfW, cy + halfH)
                chevron.lineTo(cx, cy - halfH)
                chevron.lineTo(cx + halfW, cy + halfH)
            } else {
                chevron.moveTo(cx - halfW, cy - halfH)
                chevron.lineTo(cx, cy + halfH)
                chevron.lineTo(cx + halfW, cy - halfH)
            }
            canvas.drawPath(chevron, paint)
        }
    }

    /** Four-column virtual rows: fixed cell geometry bounds shaping to the viewport. */
    private inner class CandidateGrid(context: Context) : ViewGroup(context) {
        private val columns = 4
        private val dividerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = palette.separator
            strokeWidth = dpf(0.6f)
        }
        var totalItems = 0
        private var rowCount = 0

        init {
            setWillNotDraw(false)
        }

        private fun rowHeightPx(): Int = dp(46)

        private fun naturalWidth(child: View): Float {
            val text = child as TextView
            val paint = text.paint
            val key = ImeNaturalWidthCache.Key(text.text.toString(), paint.typeface, paint.textSize,
                paint.textScaleX, paint.textSkewX, paint.letterSpacing, paint.textLocales.toLanguageTags(),
                paint.fontFeatureSettings, paint.flags, text.textDirection)
            return widthCache.width(key) {
                // Android Layout uses the platform shaping/fallback pipeline, not codepoint estimates.
                android.text.Layout.getDesiredWidth(text.text, paint)
            } + text.paddingLeft + text.paddingRight
        }

        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val available = MeasureSpec.getSize(widthMeasureSpec).coerceAtLeast(columns)
            val colWidth = available / columns
            val rowH = rowHeightPx()
            val rows = (totalItems + columns - 1) / columns
            for (index in 0 until childCount) {
                val child = getChildAt(index)
                if (child.visibility == GONE) continue
                val desired = naturalWidth(child).toInt().coerceIn(dp(42).coerceAtMost(colWidth), colWidth)
                child.measure(
                    MeasureSpec.makeMeasureSpec(desired, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(rowH, MeasureSpec.EXACTLY),
                )
            }
            rowCount = rows
            setMeasuredDimension(available, resolveSize(rows * rowH, heightMeasureSpec))
        }

        override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
            val colWidth = width / columns
            val rowH = rowHeightPx()
            for (index in 0 until childCount) {
                val child = getChildAt(index)
                if (child.visibility == GONE) continue
                val position = windowStart + index
                val col = position % columns
                val rowIdx = position / columns
                val x = col * colWidth + (colWidth - child.measuredWidth) / 2
                val y = rowIdx * rowH
                child.layout(x, y, x + child.measuredWidth, y + rowH)
            }
        }

        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val rowH = rowHeightPx().toFloat()
            val firstRow = windowStart / columns
            val lastRow = minOf(rowCount, (windowEnd + columns - 1) / columns)
            for (r in firstRow..lastRow) {
                val y = r * rowH
                canvas.drawLine(0f, y, width.toFloat(), y, dividerPaint)
            }
            for (index in 0 until childCount) {
                val child = getChildAt(index)
                if (child.visibility == GONE) continue
                if (child.right < width - dp(2)) {
                    val x = child.right.toFloat()
                    canvas.drawLine(x, child.top + dpf(10f), x, child.bottom - dpf(10f), dividerPaint)
                }
            }
        }
    }
}
