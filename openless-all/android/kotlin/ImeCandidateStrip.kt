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
        val singleChar: Boolean = label.codePointCount(0, label.length) == 1 &&
            Character.UnicodeScript.of(label.codePointAt(0)) == Character.UnicodeScript.HAN,
        val authorized: Boolean = true,
    )

    val expandedView: ImeExpandedCandidates
    var composing = false
    private val activeSurfaceShown get() = if (isExpanded) expandedScroll.isShown else isShown

    private class Slot(var index: Int) {
        var styleWidth = -1
        var styleGear = -1
        var styleExpanded = false
        var item: Item? = null
        // Candidate frozen at the current press. Kept on the slot (not in a
        // view closure) so a rebind can invalidate it together with the
        // pending input events of the view being reused.
        var pressedItem: Item? = null
        var touchActive = false
        var downX = 0f
        var downY = 0f
        var view: TextView? = null
    }

    /** Pure press/slop arithmetic for candidate cells and rail buttons.
     *  A press that travelled past touch slop is a scroll/drag, not a tap:
     *  expiry does not depend on the pointer leaving the (possibly very
     *  wide) cell, which otherwise lets the tail of a long swipe release
     *  inside the same cell and select it. */
    internal object PressSlop {
        fun beyondSlop(downX: Float, downY: Float, x: Float, y: Float, slop: Int): Boolean {
            val limit = slop.coerceAtLeast(0).toFloat()
            val dx = kotlin.math.abs(x - downX)
            val dy = kotlin.math.abs(y - downY)
            return dx > limit || dy > limit
        }
    }

    private val semanticTokens = ImeSemanticTokens(palette)
    internal val uiTrace = ImeUiTrace()
    internal val widthCache = ImeNaturalWidthCache(trace = uiTrace)
    private data class Display(val items: List<Item>, val preedit: CharSequence?, val hint: String?, val composition: Any?)
    private val exposure = ImeExposureLease<Item> { it.identity }
    private var exposureKey: Any? = null
    private val displayLease = ImeDisplayLease<Display>(uiTrace)
    private fun releaseDisplay() {
        displayLease.release()?.let {
            applyDisplay(it, displayFrame = true)
            uiTrace.record(ImeUiTrace.Event.LEASE_APPLY)
        }
    }

    private inline fun dispatchLeased(event: MotionEvent, dispatch: () -> Boolean): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            releaseDisplay()
            if (queuedDisplay != null) {
                removeCallbacks(renderFrame)
                renderFrame.run()
            }
            displayLease.begin()
            uiTrace.record(ImeUiTrace.Event.TOUCH_DOWN)
        }
        val handled = dispatch()
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL ||
            (action == MotionEvent.ACTION_DOWN && !handled)) {
            uiTrace.record(if (action == MotionEvent.ACTION_UP) ImeUiTrace.Event.TOUCH_UP else ImeUiTrace.Event.TOUCH_CANCEL)
            releaseDisplay()
            loadNearEnd()
        }
        return handled
    }
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) parent?.requestDisallowInterceptTouchEvent(true)
        return dispatchLeased(event) { super.dispatchTouchEvent(event) }
    }
    fun trimRenderCaches() {
        widthCache.clear()
        // Trim must not rebind the view currently owned by a pointer or fling.
        if (displayLease.active) return
        for (slot in expandedSlots) { expirePress(slot); slot.item = null }
        if (expandedCreated) {
            if (grid.childCount > 0) uiTrace.record(ImeUiTrace.Event.VIEW_REMOVE, grid.childCount.toLong())
            grid.removeAllViews()
        }
        expandedSlots.clear()
        boundIndices = null; indexedItems = null; expandedIndices = IntArray(0)
        if (isExpanded) reconcileExpanded()
        uiTrace.record(ImeUiTrace.Event.CACHE_CLEAR)
    }
    private val candidateControls = ImeSurfaceHost.controls(context, palette)
    private val scroll = ImeFractionalScrollView(context)
    private val overflowFade = OverflowFadeView(context)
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
        // applyCandidates allocates a fresh lambda on EVERY frame; only the
        // presence bit (prediction vs expand) affects the chevron/click.
        // Rebinding + invalidate() here repainted the right icon every
        // submit while candidates were unchanged (blink). Keep the first
        // lambda — it only forwards to a stable owner action.
        if ((dismissPrediction != null) == (action != null)) return
        dismissPrediction = action
        if (action != null && isExpanded) setExpanded(false)
        expand.contentDescription = if (action != null) "关闭联想" else expandDescription(isExpanded)
        expand.invalidate()
    }
    private var expandedCreated = false
    private val expandedContent by lazy { LinearLayout(context) }
    private val grid by lazy { CandidateGrid(context) }
    private var window = ImeExpandedWindow(0, 0, 0)
    private var boundIndices: IntArray? = null
    private var expandedRows: ImeExpandedRows? = null
    private var expandedRowsKey: Any? = null
    private val expandedScroll = object : ScrollView(context) {
        override fun dispatchTouchEvent(event: MotionEvent): Boolean {
            return dispatchLeased(event) { super.dispatchTouchEvent(event) }
        }
    }

    private val rowSlots = mutableListOf<Slot>()
    private val expandedSlots = mutableListOf<Slot>()
    private var hintView: TextView? = null
    private var inlinePreeditView: TextView? = null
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
    private var expandedPageOnly = false
    private var paginationSource: Any? = null

    fun setPagination(loader: (() -> Unit)?, source: Any? = null) =
        setRetryablePagination(loader?.let { { _: () -> Unit -> it() } }, source)

    fun setRetryablePagination(loader: ((() -> Unit) -> Unit)?, source: Any?, expandedOnly: Boolean = false) {
        val newlyAvailable = loadMore == null && loader != null && paginationSource == source
        loadMore = null
        expandedPageOnly = expandedOnly
        if (paginationSource != source) {
            paginationSource = source
            if (!displayLease.active) {
                scroll.scrollTo(0, 0)
                expandedScroll.scrollTo(0, 0)
            }
        }
        loadMore = loader
        pageRequest = null
        // A new continuation can arrive with an otherwise identical empty frame.
        if (items.isEmpty()) applyInteractiveStates()
        // An unchanged frame skips layout. Short strips and grids cannot emit a
        // scroll event. loadNearEnd still defers expensive expanded-only pages.
        else if (newlyAvailable) post {
            if (paginationSource == source && loadMore === loader) loadNearEnd()
        }
    }

    private val canContinueEmpty get() = items.isEmpty() &&
        loadMore != null && !preedit.isNullOrEmpty() && dismissPrediction == null

    private fun loadNearEnd(force: Boolean = false) {
        // A new composition may already be in the mailbox while geometry still
        // belongs to the old (possibly empty) row. Never paginate that geometry.
        if (!isExpanded && displayLease.active) return
        // Decoder-backed pages are expensive: don't request one on initial
        // layout, but a scrolled strip needs the same tail as the open grid.
        if (!isExpanded && expandedPageOnly && !force && scroll.scrollX <= 0) return
        if (renderPending || !activeSurfaceShown || isBlocked || interactionDisabled || pageRequest != null || items.isEmpty()) return
        val nearEnd = if (isExpanded) {
            expandedScroll.height > 0 && window.height - expandedScroll.scrollY - expandedScroll.height <= maxOf(dp(120), expandedScroll.height)
        } else {
            rowOffsets.size > items.size && scroll.width > 0 && row.width - scroll.scrollX - scroll.width <= dp(120)
        }
        if (force || nearEnd) requestPage()
    }

    private fun requestPage() {
        if (pageRequest != null) return
        loadMore?.let { load ->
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
        inlinePreeditView = TextView(context).apply {
            tag = "ime-cand-inline-preedit"
            setTextColor(palette.secondaryText)
            textSize = ImeKeyGeometry.PREEDIT_SP
            includeFontPadding = false
            setPadding(dp(8), 0, dp(10), 0)
            visibility = GONE
        }
        row.addView(inlinePreeditView, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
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
            setOnScrollChangeListener { _, _, _, _, _ ->
                if (!isExpanded) { bindWindow(); loadNearEnd() }
                updateOverflowFade()
            }
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (!isExpanded) { reconcileRow(); loadNearEnd(); updateOverflowFade() } }
        }
        candidateControls?.let { it.visibility = GONE; addView(it, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f)) }
        addView(scroll, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
        addView(overflowFade, LayoutParams(dp(8), LayoutParams.MATCH_PARENT))
        overflowFade.visibility = GONE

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
                    if (dismiss != null) dismiss()
                    else if (canContinueEmpty) {
                        if (!renderPending && !displayLease.active && isShown) requestPage()
                    } else setExpanded(!isExpanded)
                }
            }
        }
        addView(expand, LayoutParams(dp(44), LayoutParams.MATCH_PARENT))

        expandedScroll.apply {
            visibility = GONE
            isClickable = true
            isFillViewport = true
            isVerticalScrollBarEnabled = false
            setBackgroundColor(palette.surface)
            tag = "ime-candidate-expanded-scroll"
            setOnScrollChangeListener { _, _, _, _, _ ->
                if (isExpanded) { reconcileExpanded(); loadNearEnd() }
            }
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (isExpanded) reconcileExpanded() }
        }
        expandedView = ImeExpandedCandidates(expandedScroll, palette, englishUi,
            { isExpanded && !isBlocked && !interactionDisabled }, ::closeExpanded) {
            singleCharOnly = !singleCharOnly
            hardwareId = null
            expandedScroll.scrollTo(0, 0)
            reconcileExpanded()
            loadNearEnd()
        }
    }

    private fun ensureExpanded() {
        if (expandedCreated) return
        expandedCreated = true
        expandedView.buildActions()
        expandedContent.apply {
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (isExpanded) loadNearEnd() }
            orientation = VERTICAL
            addView(grid, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        }

        expandedScroll.apply {
            addView(expandedContent, ViewGroup.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> if (isExpanded) loadNearEnd() }
        }
        uiTrace.record(ImeUiTrace.Event.PANEL_READY)
    }

    /** True when [next] would render exactly what is already on screen:
     *  same labels in order, same full identities (commit handle included,
     *  so a rerank/revision still rebinds), same authorization/single-char
     *  flags and same forget presence. Callbacks are refreshed in place so a
     *  tap always invokes the newest grant without touching any view. */
    private fun unchangedDisplay(next: List<Item>, nextPreedit: CharSequence?, nextHint: String?): Boolean {
        if (preedit?.toString() != nextPreedit?.toString()) return false
        if (nextHint != null && emptyHintText != nextHint) return false
        val shown = items.filter { it.authorized }
        val incoming = next.filter { it.authorized }
        if (shown.size != incoming.size) return false
        for (i in shown.indices) {
            val a = shown[i]; val b = incoming[i]
            if (a.label != b.label || a.identity != b.identity ||
                a.singleChar != b.singleChar || (a.forget != null) != (b.forget != null)) return false
        }
        return true
    }

    private fun refreshItemGrants(next: List<Item>) {
        val incoming = next.filter { it.authorized }
        for (slot in rowSlots) {
            val item = slot.item ?: continue
            if (slot.index in incoming.indices && incoming[slot.index].identity == item.identity)
                slot.item = incoming[slot.index]
        }
        for (slot in expandedSlots) {
            val item = slot.item ?: continue
            if (slot.index in incoming.indices && incoming[slot.index].identity == item.identity)
                slot.item = incoming[slot.index]
        }
        items = exposedItems(incoming)
    }

    private fun exposedItems(incoming: List<Item>): List<Item> {
        val exposed = exposure.offer(exposureKey, incoming) { null }
        // The touch lease has ended. A sorted pinyin page may now move ahead
        // of earlier short rows, but only using grants retained by exposure.
        if (!composing || exposed.size != incoming.size || incoming.isEmpty() ||
            incoming.any { !it.identity.source.startsWith("actor:") }) return exposed
        val labels = incoming.map { it.identity.contentKey }.filter(ImeChineseCandidateOrder::isChineseCandidate)
        if (labels.isEmpty() || ImeChineseCandidateOrder.hanCount(labels.first()) < 3 ||
            labels.none { ImeChineseCandidateOrder.hanCount(it) < 3 }) return exposed
        val mixed = ImeChineseCandidateOrder.longSentence(exposed) { it.identity.contentKey }
        return ImeChineseCandidateOrder.diverseHead(mixed) { it.identity.contentKey }
    }

    fun submit(items: List<Item>, preedit: CharSequence? = null, emptyHint: String? = null, composition: Any? = preedit?.toString(), displayFrame: Boolean = false) {
        // Identical candidate frame (same composition, labels, identities):
        // providers re-offer on every keystroke/frame even when nothing
        // visible changed. Rebinding then repainted every chip and the
        // expand chevron (blink). Refresh grants silently and skip the
        // whole render; a real change still goes through the lease below.
        if (!displayLease.active && queuedDisplay == null && composition == exposureKey &&
            unchangedDisplay(items, preedit, emptyHint)) {
            refreshItemGrants(items)
            return
        }
        uiTrace.record(ImeUiTrace.Event.SNAPSHOT_OFFER)
        val next = displayLease.offer(Display(items, preedit, emptyHint, composition))
        if (next == null) {
            // Grow only the tail during a drag. Keep the actual pressed items and
            // callbacks until release; reranks and changed grants still wait.
            if (isExpanded && !interactionDisabled && composition != null && composition == exposureKey &&
                items.size > this.items.size && this.items.indices.all { i ->
                    val old = this.items[i]
                    old.identity == items[i].identity && old.label == items[i].label &&
                        old.authorized == items[i].authorized && old.singleChar == items[i].singleChar
                }) {
                this.items = this.items + items.drop(this.items.size)
                reconcileExpanded()
                post { loadNearEnd() }
            }
            uiTrace.record(ImeUiTrace.Event.LEASE_DEFER)
            return
        }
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
            }
            exposureKey = next.composition
            items = exposedItems(next.items.filter { it.authorized })
            preedit = next.preedit
            if (next.hint != null) emptyHintText = next.hint
            interactionDisabled = false
            if (!composing && items.isEmpty()) singleCharOnly = false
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
    // Cursor editing, paging and the expanded filter need the native leased viewport.
    private fun renderControls() {
        val slot = candidateControls ?: return
        val simple = !composing && preedit.isNullOrEmpty() && loadMore == null &&
            dismissPrediction == null && quickChipLabel == null && items.isNotEmpty() && !isExpanded
        slot.visibility = if (simple) VISIBLE else GONE
        scroll.visibility = if (simple) GONE else VISIBLE
        overflowFade.visibility = if (simple) GONE else VISIBLE
        expand.visibility = scroll.visibility
        updateOverflowFade()
        if (!simple) { slot.cancelInteractions(); return }
        fun active() = slot.visibility == VISIBLE && !interactionDisabled && !isBlocked
        val cells = items.mapIndexed { index, item ->
            val label = item.label
            val canForget = item.forget != null
            fun current() = items.getOrNull(index)?.takeIf {
                active() && it.authorized && it.identity == item.identity &&
                    it.label == label && (it.forget != null) == canForget
            }
            ImeControlContent.Cell(index, label, { current()?.select?.invoke() },
                if (canForget) ({ current()?.forget?.invoke(); Unit }) else null)
        }
        slot.render(ImeControlContent.Candidates(cells, active(), false, null, emptyHintText ?: defaultHint(),
            null, "", {}, {}, expandDescription(false)) { if (active()) setExpanded(true) })
    }

    private fun renderLatest() {
        val wasEmpty = !hadItems
        renderRow()
        renderControls()
        updateOverflowFade()
        hadItems = items.isNotEmpty()
        if (wasEmpty && items.isNotEmpty()) scroll.scrollTo(0, 0)

        if (isExpanded) {
            if ((!composing && items.isEmpty()) || isBlocked) setExpanded(false) else {
                reconcileExpanded()
            }
        }
        applyInteractiveStates()
        if (items.isNotEmpty()) ImeFrameTrace.bound(this)
        post { loadNearEnd() }
    }

    fun setEmptyHint(text: String) {
        if (emptyHintText == text) return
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
        if (blocked) candidateControls?.cancelInteractions()
        renderControls()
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

    fun setSingleCharModeAvailable(available: Boolean) {
        expandedView.setModeAvailable(available)
        if (!available && singleCharOnly) {
            singleCharOnly = false
            indexedItems = null
            indexedFilter = false
            expandedView.showMode(false)
            if (isExpanded) reconcileExpanded()
        }
    }

    fun cancelInteractions(reason: ImeUiTrace.CancelReason = ImeUiTrace.CancelReason.EXPLICIT) {
        uiTrace.cancel(reason)
        if (reason == ImeUiTrace.CancelReason.GEOMETRY) releaseDisplay() else displayLease.cancel()
        setExpanded(false)
        candidateControls?.cancelInteractions()
        if (reason != ImeUiTrace.CancelReason.GEOMETRY) interactionDisabled = true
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
        if (items.size <= 128) {
            // Candidate pages are already bounded by the input engine. Give every
            // candidate a real child so Android owns the complete scroll geometry.
            measureThrough(items.size)
        } else {
            measureThrough(maxOf(16, ensureIndex + 1))
            if (scroll.width > 0) measureViewport(viewport)
        }
        val extent = trackExtent()
        if (rowTrack.layoutParams.width != extent) {
            rowTrack.layoutParams = rowTrack.layoutParams.apply { width = extent }
            // Keep the parent WRAP_CONTENT: inline spelling can change independently
            // of the candidates and its previous layout width is no longer reliable.
        }
        val visibleCapacity = (viewport + dp(160)) / maxOf(1, dp(42) + dp(2)) + 3
        poolCapacity = if (items.size <= 128) items.size else visibleCapacity
        while (rowSlots.size < poolCapacity) {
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
                row.right = row.left + rowTrack.left + extent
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
        if (items.size <= 128) {
            for ((index, slot) in rowSlots.withIndex()) bindRowSlot(slot, index, styleChanged)
        } else {
            rowTrack.recycling = scrolling && rowTrack.height > 0
            try {
                for ((poolIndex, slot) in rowSlots.withIndex()) {
                    val index = start + (poolIndex - start % poolCapacity + poolCapacity) % poolCapacity
                    if (poolIndex >= poolCapacity || index >= end) {
                        if (slot.item != null) expirePress(slot)
                        slot.item = null
                        slot.view!!.tag = null
                        slot.view!!.visibility = INVISIBLE
                    } else bindRowSlot(slot, index, styleChanged)
                }
            } finally {
                rowTrack.recycling = false
            }
        }
    }

    private fun bindRowSlot(slot: Slot, index: Int, styleChanged: Boolean) {
        val view = slot.view!!
        if (index !in items.indices) {
            if (slot.item != null) expirePress(slot)
            slot.item = null
            view.tag = null
            view.visibility = INVISIBLE
            return
        }
        val changed = slot.index != index || slot.item !== items[index]
        if (changed && slot.item != null && !sameCandidate(slot.pressedItem, items[index])) expirePress(slot)
        slot.index = index
        slot.item = items[index]
        view.visibility = VISIBLE
        if (changed || styleChanged || view.tag == null) updateCandidateView(slot, expanded = false)
        val width = rowOffsets[index + 1] - rowOffsets[index] - dp(2)
        val params = view.layoutParams as FrameLayout.LayoutParams
        if (params.width != width || params.leftMargin != rowOffsets[index]) {
            params.width = width
            params.leftMargin = rowOffsets[index]
            params.topMargin = dp(4)
            params.bottomMargin = dp(4)
            view.layoutParams = params
        }
        // Scroll callbacks can run after parent layout. Move reused cells before this draw.
        if (rowTrack.recycling && (view.isLayoutRequested || view.left != params.leftMargin || view.width != width)) {
            val height = (rowTrack.height - params.topMargin - params.bottomMargin).coerceAtLeast(0)
            view.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY))
            view.layout(params.leftMargin, params.topMargin, params.leftMargin + width, params.topMargin + height)
        }
    }

    private fun updateOverflowFade() {
        if (overflowFade.visibility != VISIBLE || isExpanded || scroll.width <= 0) {
            overflowFade.setOverflow(false)
            return
        }
        val child = scroll.getChildAt(0) ?: run { overflowFade.setOverflow(false); return }
        val overflow = scroll.scrollX + scroll.width < child.width
        overflowFade.setOverflow(overflow)
    }

    private inner class OverflowFadeView(context: Context) : View(context) {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        private var showing = false

        fun setOverflow(value: Boolean) {
            if (showing == value) return
            showing = value
            invalidate()
        }

        override fun onDraw(canvas: Canvas) {
            if (!showing || width <= 0) return
            val fadeWidth = width.toFloat()
            paint.shader = android.graphics.LinearGradient(
                0f, 0f, fadeWidth, 0f,
                palette.surface,
                android.graphics.Color.TRANSPARENT,
                android.graphics.Shader.TileMode.CLAMP,
            )
            canvas.drawRect(0f, 0f, fadeWidth, height.toFloat(), paint)
            paint.shader = null
        }

        override fun onTouchEvent(event: MotionEvent): Boolean = false
    }

    private fun updateHint() {
        val inline = preedit?.takeIf { it.isNotEmpty() }
        inlinePreeditView?.apply {
            visibility = if (inline != null) VISIBLE else GONE
            if (inline != null) {
                if (text != inline) text = inline
                contentDescription = "拼音 $inline"
            }
        }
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
        if (slot.styleWidth != styleWidth || slot.styleGear != gear || slot.styleExpanded != expanded) {
            slot.styleWidth = styleWidth; slot.styleGear = gear; slot.styleExpanded = expanded
            // Expanded cells carry no per-word outline or fill: the grid is
            // divided by the hairlines drawn in CandidateGrid.onDraw, so each
            // cell stays borderless and only lights up on press/focus.
            fun chip(color: Int) = android.graphics.drawable.InsetDrawable(GradientDrawable().apply {
                cornerRadius = dp(10).toFloat()
                setColor(color)
            }, dp(3), dp(4), dp(3), dp(4))
            val softKey = android.graphics.Color.argb(110, Color.red(palette.key), Color.green(palette.key), Color.blue(palette.key))
            view.background = android.graphics.drawable.StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_pressed), chip(palette.pressed))
                addState(intArrayOf(android.R.attr.state_focused), chip(palette.key))
                // Expanded cells stay unfilled so only the grid's hairlines
                // separate them; press/focus still lights the cell up.
                addState(intArrayOf(), chip(if (expanded) Color.TRANSPARENT else softKey))
            }
        }
        val inset = if (expanded) dp(2) else dp(12)
        if (view.paddingLeft != inset || view.paddingTop != 0) view.setPadding(inset, 0, inset, 0)
        // Only full-row expanded candidates wrap. Their row height is computed
        // from the same text and width, while ordinary cells stay single-line.
        val position = if (expanded) window.position(expandedSlots.indexOf(slot)) else -1
        val allowWrap = expanded && (expandedRows?.lines?.getOrNull(position) ?: 1) > 1
        val maxLines = if (allowWrap) 3 else 1
        if (view.maxLines != maxLines) view.maxLines = maxLines
        if (allowWrap) {
            if (view.ellipsize != null) view.ellipsize = null
        } else if (view.ellipsize != TextUtils.TruncateAt.END) view.ellipsize = TextUtils.TruncateAt.END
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
        // The freeze lives on the slot so a rebind (scroll/layout) can expire
        // it instead of leaving a stale press pointed at a new candidate.
        view.setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    slot.touchActive = true
                    slot.pressedItem = slot.item
                    slot.downX = event.x
                    slot.downY = event.y
                }
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> slot.pressedItem = null
                MotionEvent.ACTION_CANCEL -> {
                    slot.touchActive = false
                    slot.pressedItem = null
                }
                MotionEvent.ACTION_MOVE -> if (event.pointerCount != 1 ||
                    event.x < 0 || event.y < 0 || event.x >= view.width || event.y >= view.height ||
                    PressSlop.beyondSlop(slot.downX, slot.downY, event.x, event.y,
                        android.view.ViewConfiguration.get(view.context).scaledTouchSlop)
                ) slot.pressedItem = null
                MotionEvent.ACTION_UP -> {
                    // View normally posts performClick. Finish the tap before releasing the
                    // lease so a synchronous selection frame can safely replace this row.
                    val tap = slot.pressedItem != null && event.x >= 0 && event.y >= 0 && event.x < view.width && event.y < view.height
                    val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                    try { view.onTouchEvent(cancel) } finally { cancel.recycle() }
                    if (tap) view.performClick()
                    slot.touchActive = false
                    slot.pressedItem = null
                    return@setOnTouchListener true
                }
            }
            false
        }
        view.addOnAttachStateChangeListener(object:View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v:View) {}
            override fun onViewDetachedFromWindow(v:View) {
                slot.touchActive = false
                slot.pressedItem = null
            }
        })
        view.setOnClickListener {
            val selected = slot.pressedItem ?: slot.item?.takeIf { !slot.touchActive }
            slot.pressedItem = null
            // Accessibility and keyboard activation have no touch snapshot.
            // A real touch that was expired by rebinding remains rejected.
            if (selected == null || !isSlotActive(slot, view, expanded)) return@setOnClickListener
            if (!sameCandidate(selected, slot.item)) return@setOnClickListener
            currentGrant(selected)?.select?.invoke()
        }
        view.setOnLongClickListener {
            val selected = slot.pressedItem ?: slot.item?.takeIf { !slot.touchActive }
            slot.pressedItem = null
            if (selected == null || !isSlotActive(slot, view, expanded)) return@setOnLongClickListener true
            if (!sameCandidate(selected, slot.item)) return@setOnLongClickListener true
            val forget = currentGrant(selected)?.forget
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

    // A provider may refresh a commit handle while the pointer owns the viewport.
    // Never infer authority from the slot number or the displayed label alone.
    /** Same frozen candidate still occupying the slot (identity triple,
     *  matching [currentGrant]); a replaced-but-equal-label item grants
     *  nothing, while a provider-refreshed grant for the same identity
     *  still resolves through [currentGrant]. */
    private fun sameCandidate(pressed: Item?, current: Item?): Boolean {
        if (pressed == null || current == null) return false
        return pressed.identity.source == current.identity.source &&
            pressed.identity.presentationId == current.identity.presentationId &&
            pressed.identity.contentKey == current.identity.contentKey
    }

    /** A slot whose displayed candidate changed under an active press:
     *  expire the frozen press and cancel the view's pending click /
     *  long-press so no stale callback can fire for the new occupant. */
    private fun expirePress(slot: Slot) {
        slot.touchActive = false
        slot.pressedItem = null
        slot.view?.cancelPendingInputEvents()
    }

    private fun currentGrant(pressed: Item?): Item? {
        if (pressed == null || !pressed.authorized) return null
        val pending = displayLease.pending ?: return pressed
        if (pending.composition != exposureKey) return null
        return pending.items.firstOrNull {
            it.authorized && it.identity.source == pressed.identity.source &&
                it.identity.presentationId == pressed.identity.presentationId &&
                it.identity.contentKey == pressed.identity.contentKey
        }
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

    /** Row geometry of the expanded grid; recomputed only when items or style change. */
    private fun expandedRowsFor(all: IntArray): ImeExpandedRows {
        val gear = candidatePrefs.getInt("ime_candidate_size", 1)
        val columns = 4
        val available = (grid.width.takeIf { it > 0 } ?: expandedScroll.width.takeIf { it > 0 }
            ?: resources.displayMetrics.widthPixels).coerceAtLeast(columns)
        val key = listOf(all, gear, displayFamily, available, singleCharOnly,
            resources.displayMetrics.density, resources.configuration.fontScale,
            resources.displayMetrics.scaledDensity,
            resources.configuration.locales.toLanguageTags())
        if (expandedRowsKey == key) expandedRows?.let { if (it.count == all.size) return it }
        rowMeasurePaint.typeface = Typeface.create(displayFamily, Typeface.NORMAL)
        rowMeasurePaint.textSize = android.util.TypedValue.applyDimension(android.util.TypedValue.COMPLEX_UNIT_SP,
            semanticTokens.typography.candidateSp(gear), resources.displayMetrics)
        rowMeasurePaint.textLocales = resources.configuration.locales
        // The expanded cell holds dp(2) text padding per side (see
        // updateCandidateView). Short and medium labels retain measured grid
        // packing. Labels wider than the row own a row and wrap to at most
        // three lines, with matching row and scroll geometry.
        // The measured paint uses the candidate font size (SP, so system
        // font scale and the candidate-size gear are both honoured) and the
        // display typeface — the same paint the cells render with.
        val cellPadding = dp(2) * 2
        val columnWidth = available / columns
        val fullWidth = (columnWidth * columns).coerceAtLeast(1)
        val lineHeight = dp(46)
        val rows = ImeExpandedRows.build(all.size, columns, columnWidth, fullWidth, lineHeight, measurePadding = cellPadding,
            width = { position ->
                val label = items[all[position]].label
                kotlin.math.ceil(android.text.Layout.getDesiredWidth(label, rowMeasurePaint).toDouble()).toInt()
            },
            wrappedLines = { position, textWidth ->
                val label = items[all[position]].label
                android.text.StaticLayout.Builder.obtain(label, 0, label.length, rowMeasurePaint,
                    textWidth.coerceAtLeast(1)).setMaxLines(3).setIncludePad(false).build().lineCount
            })
        expandedRowsKey = key
        return rows
    }

    private fun reconcileExpanded() {
        ensureExpanded()
        expandedView.showMode(singleCharOnly)
        val all = filteredExpandedItems()
        val previousRows = expandedRows
        val rows = expandedRowsFor(all)
        expandedRows = rows
        grid.rows = rows
        val viewport = expandedScroll.height.takeIf { it > 0 } ?: dp(240)
        // Keep a row of overscroll on each edge so a fast fling never lands on blank space.
        // An overscrolled or transiently stale offset is clamped to the real range.
        val margin = dp(46) * 2
        val scrollY = expandedScroll.scrollY.coerceIn(0, (rows.height - viewport).coerceAtLeast(0))
        val visible = rows.visible(scrollY - margin, scrollY + viewport + margin)
        val next = if (visible.isEmpty()) ImeExpandedWindow(0, 0, rows.height)
            else ImeExpandedWindow(visible.first, visible.last + 1, rows.height)
        if (boundIndices === all && window == next) {
            // Cell widths can change (labels/style/grid width) without moving
            // the visible window; rebind and repaint so every border follows
            // the new geometry instead of retaining stale dividers.
            if (previousRows !== rows) { grid.placeCells(); grid.invalidate() }
            return
        }
        val recycle = grid.width > 0 && expandedSlots.size == next.size
        // ScrollView derives its range from its child's bottom. During a pure
        // extension we can grow the already measured track in place: neither
        // the viewport nor any ancestor needs to remeasure or restore focus.
        val grow = recycle && next.height > window.height && window.height >= expandedScroll.height &&
            expandedContent.height == window.height && !expandedScroll.isLayoutRequested && !expandedScroll.isInLayout
        boundIndices = all
        window = next
        grid.totalItems = all.size
        if (grow) {
            grid.layoutParams.height = next.height
            grid.forceLayout()
            expandedContent.forceLayout()
        } else if (grid.layoutParams.height != next.height) {
            grid.layoutParams = grid.layoutParams.apply { height = next.height }
            // A child may already be marked dirty from the preceding layout.
            // Invalidate the cached viewport measure only when its extent changes.
            expandedContent.requestLayout()
            expandedScroll.requestLayout()
            uiTrace.record(ImeUiTrace.Event.REQUEST_LAYOUT)
        }
        grid.recycling = recycle
        try { bindExpanded(all, next.size) } finally { grid.recycling = false }
        if (grow) {
            expandedContent.apply {
                measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(next.height, MeasureSpec.EXACTLY))
                layout(left, top, right, top + next.height)
            }
        }
        // The ring may keep a different number of slots than the previous window, so
        // every reconcile repositions what is currently bound.
        grid.placeCells()
    }

    private fun bindExpanded(all: IntArray, visibleCount: Int) {

        while (expandedSlots.size > visibleCount) {
            expandedSlots.removeAt(expandedSlots.lastIndex).apply { expirePress(this); item = null; view?.let { grid.removeView(it); uiTrace.record(ImeUiTrace.Event.VIEW_REMOVE) } }
        }
        for (pos in 0 until visibleCount) {
            val originalIndex = all[window.position(pos)]
            val item = items[originalIndex]
            val slot = expandedSlots.getOrNull(pos)
            if (slot == null) {
                val created = Slot(originalIndex)
                created.item = item
                created.view = createCandidateView(created, expanded = true)
                grid.addView(created.view)
                expandedSlots.add(created)
                updateCandidateView(created, expanded = true)
            } else {
                if (slot.index == originalIndex && slot.item === item) continue
                if (slot.item != null && !sameCandidate(slot.pressedItem, item)) expirePress(slot)
                slot.index = originalIndex
                slot.item = item
                slot.view?.visibility = VISIBLE
                updateCandidateView(slot, expanded = true)
            }
        }
        grid.invalidate()
    }

    private fun applyInteractiveStates() {
        val enabled = !isBlocked && !interactionDisabled
        val expandEnabled = (items.isNotEmpty() || canContinueEmpty) && enabled
        if (dismissPrediction == null) expand.contentDescription = expandDescription(isExpanded)
        if (expand.isEnabled != expandEnabled) expand.isEnabled = expandEnabled
        val expandAlpha = if (expandEnabled) 1f else 0.35f
        if (expand.alpha != expandAlpha) expand.alpha = expandAlpha
        val important = if (enabled) IMPORTANT_FOR_ACCESSIBILITY_YES else IMPORTANT_FOR_ACCESSIBILITY_NO
        if (expand.importantForAccessibility != important) expand.importantForAccessibility = important
        // Applying focusability can synchronously scroll and extend a slot pool.
        for (i in rowSlots.indices) rowSlots.getOrNull(i)?.let { slot -> slot.view?.let { applyCandidateInteractive(it, slot, false) } }
        for (i in expandedSlots.indices) expandedSlots.getOrNull(i)?.let { slot -> slot.view?.let { applyCandidateInteractive(it, slot, true) } }
    }

    private fun applyCandidateInteractive(view: TextView, slot: Slot, expanded: Boolean) {
        val enabled = !isBlocked && !interactionDisabled && slot.item?.authorized == true
        // Guard every setter: applyInteractiveStates() runs on each render,
        // and unconditional isEnabled/isClickable/alpha writes churn view
        // state (and accessibility traversal) even when nothing changed.
        val selected = enabled && slot.item?.identity?.presentationId == hardwareId
        if (view.isSelected != selected) view.isSelected = selected
        if (view.isEnabled != enabled) view.isEnabled = enabled
        if (view.isClickable != enabled) view.isClickable = enabled
        val longClickable = enabled && slot.item?.forget != null
        if (view.isLongClickable != longClickable) view.isLongClickable = longClickable
        val alpha = if (enabled) 1f else 0.4f
        if (view.alpha != alpha) view.alpha = alpha
        val important = if (enabled) IMPORTANT_FOR_ACCESSIBILITY_YES else IMPORTANT_FOR_ACCESSIBILITY_NO
        if (view.importantForAccessibility != important) view.importantForAccessibility = important
        if (!enabled) view.isPressed = false
        if (expanded) view.tag = "ime-cand-expanded-${slot.index}"
    }

    private var hardwareId: String? = null

    /** Uses the exact displayed Item callback, including its owner's frame grant. */
    fun handleHardwareKey(keyCode: Int): Boolean {
        if (!activeSurfaceShown || !isAttachedToWindow || isBlocked || interactionDisabled || items.isEmpty()) return false
        val digit = when (keyCode) {
            in android.view.KeyEvent.KEYCODE_1..android.view.KeyEvent.KEYCODE_9 -> keyCode - android.view.KeyEvent.KEYCODE_1
            android.view.KeyEvent.KEYCODE_0 -> 9
            else -> -1
        }
        val page = PhysicalKeyboard.pageDelta(keyCode)
        if (page == 0 && keyCode != KeyEvent.KEYCODE_SPACE && digit < 0 && keyCode !in KeyEvent.KEYCODE_DPAD_UP..KeyEvent.KEYCODE_DPAD_RIGHT &&
            keyCode != KeyEvent.KEYCODE_ENTER && keyCode != KeyEvent.KEYCODE_NUMPAD_ENTER) return false
        val displayed = if (isExpanded) filteredExpandedItems() else IntArray(items.size) { it }
        val active = displayed.filter { items[it].authorized }
        if (active.isEmpty()) return keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
        val current = active.indexOfFirst { items[it].identity.presentationId == hardwareId }
        val selection = PhysicalKeyboard.selection(keyCode, current)
        if (selection != null || digit >= 0) {
            active.getOrNull(selection ?: digit)?.let { items[it].select() }
            return true
        }
        val step = if (isExpanded) 4 else 1
        val delta = if (page != 0) page else when (keyCode) {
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
        val base = if (page != 0) PhysicalKeyboard.pageStart(current) else current.coerceAtLeast(0)
        if (page > 0 && base + page >= active.size) {
            loadNearEnd(force = true)
            return true
        }
        val index = active[(base + delta).coerceIn(0, active.lastIndex)]
        hardwareId = items[index].identity.presentationId
        if (isExpanded) {
            val position = displayed.indexOf(index)
            val layout = expandedRows
            val row = layout?.let { if (position in 0 until it.count) it.row[position] else -1 } ?: -1
            val top = layout?.let { if (row >= 0) it.rowTop[row] else 0 } ?: (position / 4 * dp(46))
            val extent = layout?.let { if (row >= 0) it.rowHeight[row] else dp(46) } ?: dp(46)
            val y = expandedScroll.scrollY
            if (top < y || top + extent > y + expandedScroll.height) expandedScroll.scrollTo(0, top)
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

    internal fun setExpanded(show: Boolean) {
        val wanted = show && !isBlocked && !interactionDisabled && items.isNotEmpty()
        if (wanted == isExpanded) return
        isExpanded = wanted
        renderControls()
        expandedView.visibility = if (wanted) View.VISIBLE else View.GONE
        expandedScroll.visibility = expandedView.visibility
        expand.expanded = wanted
        expand.contentDescription = expandDescription(wanted)
        if (wanted) {
            ensureExpanded()
            boundIndices = null
            reconcileExpanded()
            expandedScroll.scrollTo(0, 0)
            expandedScroll.post { if (isExpanded) loadNearEnd() }
        } else {
            scroll.scrollTo(0, 0)
            singleCharOnly = false
            expandedView.resetFilter()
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
        canContinueEmpty -> if (englishUi) "Load more candidates" else "继续加载候选"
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

    /** Virtual rows with measured cell widths. A short label occupies one
     *  narrow base column, longer labels widen, and an overwide label owns a
     *  row and may wrap to three lines. Row geometry drives measurement,
     *  drawing, hit targets, accessibility bounds, and vertical scrolling. */
    private inner class CandidateGrid(context: Context) : ViewGroup(context) {
        private val columns = 4
        var totalItems = 0
        var recycling = false
        /** Row geometry bound with the current window; null until the first reconcile. */
        var rows: ImeExpandedRows? = null
        // palette.separator already adapts (10% white on dark, 10% black on
        // light); a 1dp stroke at that alpha reads as a soft rule, not a box.
        private val dividerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            color = palette.separator
        }
        // ViewGroup defaults to willNotDraw=true; without clearing it the
        // hardware-accelerated path skips onDraw and the dividers never paint.
        init { setWillNotDraw(false) }
        override fun requestLayout() { if (!recycling) super.requestLayout() }

        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val layout = rows ?: return
            if (layout.count == 0 || width <= 0) return
            val stroke = maxOf(1f, resources.displayMetrics.density)
            dividerPaint.strokeWidth = stroke
            val half = stroke / 2f
            // Keep the outer rules fully inside the view: a stroke centered at
            // x=0/width would otherwise lose half its width to clipping.
            val minX = if (width > stroke) half else width / 2f
            val maxX = if (width > stroke) width - half else width / 2f
            // Draw only measured cells. Unused columns are not tappable candidates.
            val lastRow = (layout.rowCount - 1).coerceAtLeast(0)
            for (r in 0..lastRow) {
                val top = layout.rowTop[r].toFloat()
                val bottom = top + layout.rowHeight[r]
                if (bottom <= 0 || top >= height) continue
                val first = layout.rowFirst[r]
                val last = layout.rowLast[r]
                val marks = sortedSetOf<Float>()
                fun addMark(raw: Int) { marks.add(raw.toFloat().coerceIn(minX, maxX)) }
                if (first >= last) continue
                for (i in first until last) {
                    val start = layout.left[i]
                    addMark(start)
                    addMark(start + layout.width[i])
                }
                for (x in marks) canvas.drawLine(x, top, x, bottom.toFloat(), dividerPaint)
                // Shared edges must also cover a wider row immediately below.
                val y = bottom.toFloat() - half
                val nextEnd = if (r < lastRow) layout.rowLast[r + 1] else last
                val right = maxOf(layout.left[last - 1] + layout.width[last - 1],
                    layout.left[nextEnd - 1] + layout.width[nextEnd - 1])
                canvas.drawLine(0f, y, right.toFloat(), y, dividerPaint)
            }
        }

        private fun rowHeightPx(): Int = dp(46)

        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val available = MeasureSpec.getSize(widthMeasureSpec).coerceAtLeast(columns)
            val colWidth = available / columns
            val layout = rows
            for (index in 0 until childCount) {
                val child = getChildAt(index)
                if (child.visibility == GONE) continue
                val position = if (window.size > 0) window.position(index) else -1
                val row = layout?.let { if (position in 0 until it.count) it.row[position] else -1 } ?: -1
                if (layout != null && row >= 0) child.measure(
                    MeasureSpec.makeMeasureSpec(layout.width[position], MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(layout.rowHeight[row], MeasureSpec.EXACTLY))
                else child.measure(
                    MeasureSpec.makeMeasureSpec(colWidth, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(rowHeightPx(), MeasureSpec.EXACTLY))
            }
            val measured = layout?.height ?: ((totalItems + columns - 1) / columns * rowHeightPx())
            setMeasuredDimension(available, resolveSize(measured, heightMeasureSpec))
        }

        override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
            placeCells()
        }

        fun placeCells() {
            val colWidth = (width / columns).coerceAtLeast(1)
            val fallbackRow = rowHeightPx()
            val layout = rows
            for (index in 0 until childCount) {
                val child = getChildAt(index)
                if (child.visibility == GONE) continue
                val position = if (window.size > 0) window.position(index) else -1
                val row = layout?.let { if (position in 0 until it.count) it.row[position] else -1 } ?: -1
                if (layout == null || row < 0) {
                    if (child.isLayoutRequested) child.measure(
                        MeasureSpec.makeMeasureSpec(colWidth, MeasureSpec.EXACTLY),
                        MeasureSpec.makeMeasureSpec(fallbackRow, MeasureSpec.EXACTLY))
                    val x = (colWidth - child.measuredWidth) / 2
                    child.layout(x, 0, x + child.measuredWidth, fallbackRow)
                    continue
                }
                val w = layout.width[position]
                val h = layout.rowHeight[row]
                if (child.isLayoutRequested || child.measuredWidth != w || child.measuredHeight != h) child.measure(
                    MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY))
                val x = layout.left[position]
                val y = layout.rowTop[row]
                child.layout(x, y, x + w, y + h)
            }
        }

    }
}
