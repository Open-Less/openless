package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.abs

/**
 * Five equal columns by four equal rows with a merged cell supported through
 * [rowSpan]. Used by the T9 and stroke key surfaces so the bottom row, side
 * rails and the merged Enter stay pixel-aligned.
 */
internal class ImeFiveColumnBoard(
    context: Context,
    // Optional per-column weights (relative widths); null/short/non-positive
    // entries fall back to equal columns so existing boards are unchanged.
    private val columnWeights: FloatArray? = null,
    // Thumb-split row insets by row: row 1 (second grid row) outer half-key
    // inset, mirrored from the 26-key split (isSplitInsetRow). Null keeps
    // every slot flush, so normal T9 and stroke boards are unchanged.
    private val splitInsetRows: BooleanArray? = null
) : ViewGroup(context) {
    private data class Slot(val view: View, val col: Int, val row: Int, val rowSpan: Int = 1)
    private val slots = mutableListOf<Slot>()

    private fun columnWeight(col: Int): Float {
        val w = columnWeights?.getOrNull(col) ?: return 1f
        return if (w > 0f && w.isFinite()) w else 1f
    }

    private fun columnLeft(col: Int, totalWidth: Float): Float {
        val total = (0 until 5).sumOf { columnWeight(it).toDouble() }.toFloat()
        if (total <= 0f) return col * totalWidth / 5f
        var left = 0f
        for (i in 0 until col) left += totalWidth * columnWeight(i) / total
        return left
    }

    private fun columnWidth(col: Int, totalWidth: Float): Float {
        val total = (0 until 5).sumOf { columnWeight(it).toDouble() }.toFloat()
        if (total <= 0f) return totalWidth / 5f
        return totalWidth * columnWeight(col) / total
    }

    init { tag = "ime-five-column-board" }

    fun addSlot(view: View, col: Int, row: Int, rowSpan: Int = 1) {
        slots.add(Slot(view, col, row, rowSpan))
        addView(view, ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
    }

    override fun generateDefaultLayoutParams(): ViewGroup.LayoutParams =
        ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)

    private fun gapPx(): Float = maxOf(3f * resources.displayMetrics.density, width / 150f)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        val h = MeasureSpec.getSize(heightMeasureSpec)
        val gap = maxOf(3f * resources.displayMetrics.density, w / 150f)
        val unitH = h / 4f
        slots.forEach { slot ->
            val insetW = slotInsetWidth(slot, w.toFloat())
            val cw = (columnWidth(slot.col, w.toFloat()) - insetW - gap).toInt().coerceAtLeast(1)
            val ch = (unitH * slot.rowSpan - gap).toInt().coerceAtLeast(1)
            slot.view.measure(
                MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(ch, MeasureSpec.EXACTLY),
            )
        }
        setMeasuredDimension(w, h)
    }

    /** Outer half-key inset shrinks a slot on the outer edge only. */
    private fun slotInsetWidth(slot: Slot, totalWidth: Float): Float {
        if (splitInsetRows?.getOrElse(slot.row) { false } != true) return 0f
        val colW = columnWidth(slot.col, totalWidth)
        // Row-1 (second row) keys in cols 0/4 are side rails; cols 1/3 are
        // the outer keys of each thumb half in split T9 (cols 2 is the
        // seam column and stays flush, mirroring the 26-key split seam).
        return if (slot.col == 0 || slot.col == 4 || slot.col == 1 || slot.col == 3) colW * 0.25f else 0f
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val gap = gapPx()
        val unitH = height / 4f
        slots.forEach { slot ->
            val colLeft = columnLeft(slot.col, width.toFloat())
            val colRight = colLeft + columnWidth(slot.col, width.toFloat())
            val insetW = slotInsetWidth(slot, width.toFloat())
            val left = (colLeft + gap / 2f + if (slot.col == 0 || slot.col == 1) insetW else 0f).toInt()
            val right = (colRight - gap / 2f - if (slot.col == 4 || slot.col == 3) insetW else 0f).toInt().coerceAtLeast(left + 1)
            val top = (slot.row * unitH + gap / 2f).toInt()
            val bottom = ((slot.row + slot.rowSpan) * unitH - gap / 2f).toInt().coerceAtLeast(top + 1)
            slot.view.layout(left, top, right, bottom)
        }
    }
}

// Leave time for native microphone startup without recording on ordinary taps.
// Respect explicit keyboard preferences and extended system accessibility timeouts.
internal fun spaceVoiceHoldMs(prefs: android.content.SharedPreferences): Long {
    val system = ViewConfiguration.getLongPressTimeout()
    val fallback = if (system > 500) system else 250
    return prefs.getInt("ime_hold_delay", fallback).coerceIn(200, 1000).toLong()
}

internal class ImeTypingPanel(
    context: Context,
    private val palette: ImePalette,
    header: View,
    private val onAction: (ImeKeyAction) -> Unit,
    private val onFeedback: () -> Unit,
    private val onVoiceStart: () -> Boolean,
    private val onVoiceEnd: (cancelled: Boolean) -> Unit,
    private val onVoiceRelease: ((ImeVoiceSlide.Target) -> Unit)? = null,
    interfaceEnglish: Boolean = false,
    interactionPolicy: ImeInteractionPolicy = ImeInteractionPolicy.DEFAULT,
    private val onClearPreedit: () -> Unit = {},
    private val acquireClearField: () -> (() -> Unit) = { {} },
    private val onCommitRawPreedit: () -> Unit = {},
    private val onCursorMove: (Int) -> Unit = {},
    private val onDeleteWord: () -> Unit = {},
    private val onDeleteGesture: (Int, Boolean, Boolean) -> Boolean = { _, _, _ -> false },
    private val onLetterTouch: (String, Float, Float, List<Pair<Float, Float>>) -> Boolean = { _, _, _, _ -> false },
    private val collectLetterTrace: () -> Boolean = { false },
    private val allowPinyinShadow: () -> Boolean = { false },
    private val preferGlide: () -> Boolean = { false },
    private val onSystemInputMethod: () -> Unit = {},
    private val onToolbarVoice: () -> Unit = {},
    private val onToolbarSettings: () -> Unit = {},
    private val onHideKeyboard: () -> Unit = {},
    private val onLiteral: (String) -> Boolean = { false },
    private val onDirectKey: (String) -> Unit = { onAction(ImeKeyAction.Text(it)) },
    private val onPreeditCursor: (Int) -> Boolean = { false },
    private val onClipboard: () -> Unit = {},
    private val onCameraOcr: () -> Unit = {},
    private val onKeyboardChoice: (String) -> Unit = {},
    private val onRequestFeature: (String) -> ImeLiveSession? = { null },
    internal var featureUnavailableReason: () -> String = { "请在普通文本框中确认草稿后重试" },
    private val onExitFeature: () -> Unit = {},
    private val onDimensionsChanged: () -> Unit = {},
    private val selectedKeyboard: () -> String = { "pinyin26" },
    private val onToolbarRoute: ((String)->Unit)? = null,
    private val onExtensionHeightChanged: (Int) -> Unit = {},
    private val onSemanticFeedback: (ImeFeedbackIntent) -> Unit = { onFeedback() },
    private val onLegacyBoundary: ((String, String?) -> Unit)? = null,
    private val onRepeatDelete: (() -> Boolean, () -> Unit) -> Unit = { valid, done ->
        try { if(valid()) onAction(ImeKeyAction.Backspace) } finally { done() }
    },

) : LinearLayout(context) {
    internal data class Candidate(
        val label: String,
        val select: () -> Unit,
        val forget: (() -> Unit)? = null,
        val identity: ImeCandidateIdentity = ImeCandidateIdentity(label,"unknown",System.identityHashCode(select).toString(),select),
    )

    private val semanticTokens = ImeSemanticTokens(palette)
    internal val uiTrace = ImeUiTrace()
    internal val transientState = Transient()
    internal var styleStamp: StyleStamp? = null; private set
    internal var geometryStamp: GeometryStamp? = null; private set
    override fun requestLayout() {
        // View constructors may dispatch here before Kotlin fields are initialized.
        uiTrace?.record(ImeUiTrace.Event.REQUEST_LAYOUT)
        super.requestLayout()
    }
    override fun dispatchDraw(canvas: Canvas) {
        val start = System.nanoTime()
        super.dispatchDraw(canvas)
        uiTrace.record(ImeUiTrace.Event.FRAME_WORK, System.nanoTime() - start)
    }
    /** Release only reconstructible UI resources, never the model/input transaction. */
    fun trimRenderCaches(severe: Boolean) {
        candidateStrip.trimRenderCaches()
        if (severe) { grid.cancelTouch(ImeUiTrace.CancelReason.TRIM); inkPointer = false }
        if (!inkPointer) letterInk.release()
        if (severe) {
            if (localMode != "handwriting") {
                studioCanvas?.reset()
                if (!featureOpen) { studioInkFrame.removeAllViews(); studioCanvas = null }
            }
            if (localPanel?.visibility != VISIBLE) {
                localPanel?.let { (it.parent as? ViewGroup)?.removeView(it) }; localPanel = null
            }
        }
        uiTrace.record(ImeUiTrace.Event.CACHE_CLEAR, if (severe) 1 else 0)
    }
    private var keyboardForm=ImeKeyboardForm.Normal
    // T9 thumb split: which half carries the Chinese 9-key pad (false) or
    // the plain digit pad (true); the centre key swaps them (Harmony
    // ImeT9Keyboard swapSides). Volatile UI only, reset on form change.
    private var t9SwapSides=false
    private var localFont=ImeLocalFont.System
    private var floatingOffset=0.5f
    private var floatingTop=0
    private var shellManaged = false
    fun useFlexShell() { shellManaged=true; if (!isFloatingForm) background = keyboardBackgroundCached(); handControls.visibility=GONE; setPadding(0,0,0,paddingBottom); requestLayout() }
    var onPresentationChanged:(()->Unit)?=null
    val isFloatingForm:Boolean get()=keyboardForm==ImeKeyboardForm.Floating
    fun floatingBounds():android.graphics.Rect=android.graphics.Rect(paddingLeft,if(!shellManaged && preeditBar.visibility==VISIBLE) preeditBar.bottom+dp(4) else paddingTop,width-paddingRight,height-paddingBottom)
    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        if (!isFloatingForm) return
        val radius = if (shellManaged) 0f else dpf(12f)
        canvas.drawRoundRect(RectF(floatingBounds()), radius, radius, Paint().apply { color = palette.surface })
    }
    fun setLiveSuggestionChips(chips:List<Candidate>) {
        liveSuggestionStrip.removeAllViews()
        liveSuggestionStrip.visibility=if(chips.isEmpty() || quickChipVisible)GONE else VISIBLE
        if(chips.isEmpty())return
        val row=LinearLayout(context).apply{orientation=HORIZONTAL;gravity=Gravity.CENTER_VERTICAL}
        chips.forEachIndexed { index,item ->
            val chip=label(item.label,13f).apply{
                tag="ime-live-suggestion-$index";setTextColor(palette.accent);setPadding(dp(12),0,dp(12),0)
                // The strip scrolls horizontally, so a chip takes its full
                // measured width. A maxWidth cap would ellipsize a long
                // suggestion inside a fixed chip; with no cap the row
                // simply scrolls and every character stays readable.
                maxLines=1;ellipsize=android.text.TextUtils.TruncateAt.END
                setHorizontallyScrolling(true)
                isClickable=true;isFocusable=true
                setOnClickListener{if(isAttachedToWindow&&!listening&&!processing)item.select()}
            }
            row.addView(chip,LayoutParams(LayoutParams.WRAP_CONTENT,LayoutParams.MATCH_PARENT))
        }
        liveSuggestionStrip.addView(row,ViewGroup.LayoutParams(LayoutParams.WRAP_CONTENT,LayoutParams.MATCH_PARENT))
    }
    private var compactHeader: ImeKeyboardHeader? = null
    private var toolsExpanded = false
    private var localPanel: View? = null
    internal val positionEditor get() = localPanel as? ImeDockedPositionEditor
    // LinearLayout owns normal keyboard sizing; the adjustment sheet is a
    // zero-flow child laid over the entire keyboard, including its toolbar.
    // The transparent strip above the visible keyboard is passed to the
    // editor as its visible-top inset, so its controls sit on the visible
    // surface at their real size (no scaling).
    private fun measurePill(widthMeasureSpec: Int) {
        val pillParams = preeditBar.layoutParams as FrameLayout.LayoutParams
        val pillContentWidth = preeditLabel.paint.measureText(preeditLabel.text.toString()).toInt() +
            preeditLabel.paddingLeft + preeditLabel.paddingRight
        val availableWidth = (View.MeasureSpec.getSize(widthMeasureSpec) - paddingLeft - paddingRight - dp(4)).coerceAtLeast(0)
        val maxWidth = if (preeditExpanded) availableWidth else (availableWidth * .72f).toInt()
        pillParams.width = if (preeditExpanded) maxWidth else minOf(pillContentWidth, maxWidth)
        // Keep the overhang within its fixed 52dp host even at large font scales.
        val baseHeight = dp(if (preeditExpanded) 42 else 36)
        val baseSp = if (preeditExpanded) ImeKeyGeometry.EXPANDED_SP else ImeKeyGeometry.PREEDIT_SP
        val extra = (preeditLabel.textSize - baseSp * resources.displayMetrics.density).coerceAtLeast(0f)
        pillParams.height = (baseHeight + extra).toInt().coerceAtMost(dp(48))
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        // Header logo ends at 158/1080. Keep overlaid rows outside its hit area,
        // except the symbol page which hides the top-left chevron.
        val contentWidth = (MeasureSpec.getSize(widthMeasureSpec) - paddingLeft - paddingRight).coerceAtLeast(0)
        val backInset = contentWidth / 6
        val symbolHeader = currentLayer == ImeKeyboardLayer.SYMBOLS && symbolQuickRow.visibility == VISIBLE
        (symbolQuickRow.layoutParams as FrameLayout.LayoutParams).leftMargin = if (symbolHeader) 0 else backInset
        (candidateStrip.layoutParams as FrameLayout.LayoutParams).leftMargin = if (hasReplacingPanel() || currentLayer != ImeKeyboardLayer.LETTERS) backInset else 0
        (liveSuggestionStrip.layoutParams as FrameLayout.LayoutParams).marginStart = backInset
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        // The editor keeps the panel's full measured extent; only its
        // internal layout is confined to the visible rect (see onLayout).
        (localPanel as? ImeDockedPositionEditor)?.measure(
            View.MeasureSpec.makeMeasureSpec(measuredWidth, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(measuredHeight, View.MeasureSpec.EXACTLY))
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        super.onLayout(changed, l, t, r, b)
        // Lay the editor out over the whole panel (its bounds/size contract
        // with the shell). Its own syncFrame places every control inside
        // the visible rect below the transparent top strip, at real size.
        (localPanel as? ImeDockedPositionEditor)?.apply {
            visibleTopInsetPx = preeditHeadroomPx
            layout(0, 0, width, height)
        }
    }
    private fun hasSubPanel() = toolsPanel.visibility == VISIBLE || localPanel != null ||
        body.findViewWithTag<View>("ime-kaomoji-panel") != null || aiPanelFrame.visibility == VISIBLE ||
        computerPanelFrame.visibility == VISIBLE ||
        (studioInkFrame.visibility == VISIBLE && localMode != "handwriting") ||
        studioControls.visibility == VISIBLE || experimentHistory.visibility == VISIBLE
    /**
     * Only panels that replace the key surface may collapse the header into its
     * chevron. The polish/translation extension is an upper strip, so the toolbar
     * row (and the hide button) must stay visible and clickable while it is open.
     */
    private fun hasReplacingPanel() =
        hasSubPanel() && !(aiPanelFrame.visibility == VISIBLE && toolEditor != null) &&
            computerPanelFrame.visibility != VISIBLE
    private fun coversCandidates() = currentLayer != ImeKeyboardLayer.LETTERS || toolsPanel.visibility == VISIBLE || localPanel != null ||
        body.findViewWithTag<View>("ime-kaomoji-panel") != null || experimentHistory.visibility == VISIBLE
    internal data class Presentation(val tools:Boolean, val feature:Boolean, val ai:Boolean, val ink:Boolean, val position:Boolean, val scroll:Int, val editor:String?=null, val computer:Boolean=false, val session:ImeComputerStrip.Session?=null)
    fun presentation() = Presentation(toolsExpanded,featureOpen,aiPanelFrame.visibility==VISIBLE,studioInkFrame.visibility==VISIBLE,
        localPanel?.tag=="ime-position-editor",(localPanel as? ViewGroup)?.getChildAt(0)?.scrollY ?: 0, toolEditor?.tag as? String, computerPanelFrame.visibility==VISIBLE, computerStrip?.session)
    /** Retire a renderer without ending the model's tool ownership. */
    private var rendererDetached=false
    fun detachRenderer() { rendererDetached=true;featureOpen=false;clearPreservedToolSource();cancelInteractions() }
    fun restorePresentation(state:Presentation) {
        toolsExpanded=state.tools;featureOpen=state.feature
        if (state.feature && state.editor != null) studioOwner?.let { showToolEditor(it,state.editor=="ime-polish-extension") }
        studioControls.visibility=if(state.tools && state.editor==null)VISIBLE else GONE
        aiPanelFrame.visibility=if(state.ai)VISIBLE else GONE
        if (state.computer) {
            buildComputerPanel(state.session)
            computerPanelFrame.visibility = VISIBLE
        } else computerPanelFrame.visibility = GONE
        studioInkFrame.visibility=if(localMode == "handwriting" || (localMode == null && state.ink && studioCanvas != null))VISIBLE else GONE
        val aiHeight = if(state.ai)dp(if(toolEditor!=null) ImeToolEditor.HEIGHT_DP else 214) else 0
        onExtensionHeightChanged(aiHeight + computerExtensionHeightPx)
        if(state.position) {
            showPositionEditor()
            localPanel?.let { panel ->
                panel.addOnLayoutChangeListener(object:View.OnLayoutChangeListener {
                    override fun onLayoutChange(v:View,l:Int,t:Int,r:Int,b:Int,oldL:Int,oldT:Int,oldR:Int,oldB:Int) {
                        v.removeOnLayoutChangeListener(this)
                        if(localPanel===v)(v as? ViewGroup)?.getChildAt(0)?.scrollTo(0,state.scroll)
                    }
                })
            }
        }
        updateGridAccessibility()
    }
    private fun closePanels() {
        cancelInteractions()
        dismissToolPopups()
        // Normal remote-bar expand/collapse only switches panels; do not exit a
        // live polish/translation session there -- leaveTool exports/clears its
        // draft. Snapshot the editor text panel-locally instead. Explicit cancel
        // (tool x) and editor switch (clearExperiment/stopLiveIme, which remove
        // the editor and run outside this flag they clear) keep cleanup.
        if (computerSwitchPreserve) {
            // Snapshot only; reuse the editor's own CharSequence text without
            // a toString() copy round-trip beyond the single snapshot, and
            // bind it to the current owner+tool so no other session/tool can
            // ever replay it.
            toolEditor?.let {
                preservedToolSource = it.source.text.toString()
                preservedToolOwner = studioOwner
                preservedToolPolish = !it.isTranslation
            }
            toolEditor?.let { (it.parent as? ViewGroup)?.removeView(it) }
        } else {
            clearPreservedToolSource()
            if (featureOpen) { featureOpen=false; onExitFeature() }
            toolEditor?.let { (it.parent as? ViewGroup)?.removeView(it) }
        }
        grid.cancelTouch(); toolsPanel.visibility=GONE; candidateStrip.closeExpanded()
        dismissKeyboardModePopup()
        val wasSizing = localPanel is ImeDockedPositionEditor
        localPanel?.let { (it.parent as? ViewGroup)?.removeView(it) }; localPanel=null
        if (wasSizing) { applyKeyInset(); onDimensionsChanged() }
        body.findViewWithTag<View>("ime-kaomoji-panel")?.let { body.removeView(it) }
        toolEditor=null; toolAiBusy=false
        aiPanelFrame.visibility=GONE; computerPanelFrame.visibility=GONE; computerPanelFrame.removeAllViews(); onExtensionHeightChanged(0); studioInkFrame.visibility=if (localMode == "handwriting") VISIBLE else GONE; studioControls.visibility=GONE
        experimentHistory.visibility=GONE; experimentActions.visibility=GONE; toolsExpanded=false
        topSlot.visibility=VISIBLE
        syncCandidateVisibility()
        updateGridAccessibility()
    }
    private var featureOpen = false

    private val point = IntArray(2)
    private val origin = IntArray(2)
    private val voiceSlide = ImeVoiceSlide()
    private var voiceTargets: ImeVoiceTargetRow? = null
    private fun beginVoiceSlide(y: Float): Boolean {
        if (holdingVoice || listening || processing) return false
        voiceSlide.start(y)
        holdingVoice = true
        val accepted = onVoiceStart()
        if (accepted) showVoiceTargets() else {
            holdingVoice = false
            voiceSlide.finish(true)
        }
        refreshHeldVoice()
        return accepted
    }

    // The replacement keyboards are siblings of KeyGrid, not recipients of its arbiter.
    private var cancelSpace: (() -> Unit)? = null
    private fun bindSpace(key: View, onSwipeUp: (() -> Unit)? = null) {
        key.contentDescription = if (english) "Space, hold to speak" else "空格，按住说话"
        var pointer = -1
        var attempted = false
        var speaking = false
        var swipeArmed = false
        var downX = 0f
        var downY = 0f
        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        fun qualifiesSwipe(dx: Float, dy: Float): Boolean {
            val threshold = maxOf(dpf(8f), slop * .5f)
            return dy < -threshold && -dy >= abs(dx) * .45f
        }
        val hold = Runnable {
            if (pointer >= 0 && key.isShown && key.isAttachedToWindow) {
                attempted = true
                speaking = beginVoiceSlide(key.y)
                if (speaking && pointer < 0) finishVoiceSlide(true)
            }
        }
        fun finish(cancel: Boolean) {
            if (pointer < 0) return
            pointer = -1
            key.removeCallbacks(hold)
            key.isPressed = false
            key.parent?.requestDisallowInterceptTouchEvent(false)
            cancelSpace = null
            val swipe = swipeArmed && !cancel && !attempted && !listening && !processing
            swipeArmed = false
            post { val refresh = pendingT9; pendingT9 = null; refresh?.invoke() }
            if (speaking) finishVoiceSlide(cancel)
            else if (swipe && onSwipeUp != null) onSwipeUp()
            else if (!cancel && !attempted && !listening && !processing) key.performClick()
        }
        key.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) = finish(true)
        })
        key.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> if (!listening && !processing && !holdingVoice) {
                    cancelSpace?.invoke()
                    pointer = e.getPointerId(0)
                    attempted = false
                    speaking = false
                    swipeArmed = false
                    downX = e.x; downY = e.y
                    cancelSpace = { finish(true) }
                    key.isPressed = true
                    key.parent?.requestDisallowInterceptTouchEvent(true)
                    key.postDelayed(hold, spaceVoiceHoldMs(uxPrefs))
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> finish(true)
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> if (pointer >= 0) {
                    if (e.getPointerId(0) != pointer) finish(true)
                    else {
                        if (onSwipeUp != null && !speaking && !attempted) {
                            val dx = e.x - downX
                            val dy = e.y - downY
                            if (!swipeArmed && qualifiesSwipe(dx, dy)) {
                                swipeArmed = true
                                key.removeCallbacks(hold)
                                key.isPressed = false
                            }
                        }
                        if (speaking) updateVoiceSlide(e.rawX, e.rawY)
                        else if (!swipeArmed && (e.x !in -dpf(8f)..key.width+dpf(8f) || e.y !in -dpf(8f)..key.height+dpf(8f))) finish(true)
                        if (e.actionMasked == MotionEvent.ACTION_UP) finish(false)
                    }
                }
            }
            true
        }
    }
    private fun holdDelay() = uxPrefs.getInt("ime_hold_delay", ViewConfiguration.getLongPressTimeout()).coerceIn(200, 1000).toLong()

    /** Short tap toggles the language via the view's own click; hold or swipe up opens the mode popup. */
    private fun bindLanguageModeKey(view: View) {
        val handler = Handler(Looper.getMainLooper())
        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        var pointer = -1
        var downX = 0f
        var downY = 0f
        var opened = false
        var moved = false
        fun qualifies(dx: Float, dy: Float): Boolean {
            val threshold = maxOf(dpf(10f), slop * .5f)
            return dy < -threshold && -dy >= abs(dx) * .45f
        }
        val holdRunnable = Runnable {
            if (pointer >= 0 && view.isAttachedToWindow && view.isShown && !listening && !processing) {
                opened = true
                view.isPressed = false
                showKeyboardModePopup(view)
            }
        }
        fun reset() {
            handler.removeCallbacks(holdRunnable)
            pointer = -1
            opened = false
            view.isPressed = false
            view.parent?.requestDisallowInterceptTouchEvent(false)
        }
        languageModeCancels[view] = { reset() }
        view.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) {
                reset()
                languageModeCancels.remove(v)
            }
        })
        view.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    reset()
                    if (listening || processing) return@setOnTouchListener true
                    pointer = e.getPointerId(0)
                    downX = e.x; downY = e.y
                    moved = false
                    view.isPressed = true
                    view.parent?.requestDisallowInterceptTouchEvent(true)
                    handler.postDelayed(holdRunnable, holdDelay())
                }
                MotionEvent.ACTION_MOVE -> if (pointer >= 0) {
                    if (e.getPointerId(e.actionIndex) != pointer) { reset(); return@setOnTouchListener true }
                    val dx = e.x - downX
                    val dy = e.y - downY
                    if (abs(dx) > slop || abs(dy) > slop) moved = true
                    if (!opened && qualifies(dx, dy)) {
                        opened = true
                        handler.removeCallbacks(holdRunnable)
                        view.isPressed = false
                        showKeyboardModePopup(view)
                    }
                    // The same finger keeps sliding: move the popup highlight.
                    if (opened) modePopup?.slideHighlight(e.rawX, e.rawY)
                }
                MotionEvent.ACTION_UP -> {
                    if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) {
                        val dx = e.x - downX
                        val dy = e.y - downY
                        val wasOpened = opened
                        val swipe = !wasOpened && qualifies(dx, dy)
                        val inside = e.x >= 0 && e.y >= 0 && e.x < view.width && e.y < view.height
                        val wasMoved = moved
                        // Release commits a slid highlight; with no movement the
                        // popup stays up for a tap (and the key never toggles).
                        val committed = if (wasOpened || swipe) {
                            modePopup?.slideHighlight(e.rawX, e.rawY) == true &&
                                modePopup?.commitSlideHighlight() == true
                        } else false
                        if (wasOpened || swipe) {
                            if (!committed && !wasOpened && swipe) showKeyboardModePopup(view)
                        } else if (inside && !wasMoved && !listening && !processing) view.performClick()
                        reset()
                    } else reset()
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> reset()
                MotionEvent.ACTION_POINTER_UP -> if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) reset()
            }
            true
        }
    }

    /** T9 digit key: tap = pinyin digit, hold/swipe up = literal digit with a generous up-swipe corridor. */
    private fun bindT9KeyGesture(view: View, spec: ImeKeySpec) {
        val digit = spec.secondary?.takeIf { it.length == 1 && it[0].isDigit() } ?: return
        val handler = Handler(Looper.getMainLooper())
        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        var pointer = -1
        var downX = 0f
        var downY = 0f
        var moved = false
        var swiped = false
        var held = false
        fun threshold(): Float = maxOf(dpf(8f), slop * .5f)
        fun qualifies(dx: Float, dy: Float): Boolean = dy < -threshold() && -dy >= abs(dx) * .45f
        val holdRunnable = Runnable {
            if (pointer >= 0 && view.isAttachedToWindow && view.isShown && !held && !swiped) {
                held = true
                view.isPressed = false
                onAction(ImeKeyAction.Text(digit, literalDecimal = true))
            }
        }
        fun reset() {
            handler.removeCallbacks(holdRunnable)
            pointer = -1
            moved = false
            swiped = false
            held = false
            view.isPressed = false
            view.parent?.requestDisallowInterceptTouchEvent(false)
        }
        view.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    reset()
                    if (listening || processing) return@setOnTouchListener true
                    pointer = e.getPointerId(0)
                    downX = e.x; downY = e.y
                    view.isPressed = true
                    view.parent?.requestDisallowInterceptTouchEvent(true)
                    handler.postDelayed(holdRunnable, holdDelay())
                }
                MotionEvent.ACTION_MOVE -> if (pointer >= 0) {
                    if (e.getPointerId(e.actionIndex) != pointer) { reset(); return@setOnTouchListener true }
                    val dx = e.x - downX
                    val dy = e.y - downY
                    if (abs(dx) > slop || abs(dy) > slop) moved = true
                    if (!swiped && !held && qualifies(dx, dy)) {
                        swiped = true
                        handler.removeCallbacks(holdRunnable)
                        view.isPressed = false
                    }
                }
                MotionEvent.ACTION_UP -> {
                    if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) {
                        val dx = e.x - downX
                        val dy = e.y - downY
                        val wasHeld = held
                        val swipe = swiped || qualifies(dx, dy)
                        val inside = e.x >= 0 && e.y >= 0 && e.x < view.width && e.y < view.height
                        reset()
                        when {
                            wasHeld -> Unit
                            swipe -> onAction(ImeKeyAction.Text(digit, literalDecimal = true))
                            inside && !moved && !listening && !processing -> view.performClick()
                            else -> Unit
                        }
                    } else reset()
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> reset()
                MotionEvent.ACTION_POINTER_UP -> if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) reset()
            }
            true
        }
    }

    private fun showVoiceTargets() {
        val row = ImeVoiceTargetRow(context, palette, english, compact = false)
        voiceTargets = row
        voiceSheet.addView(row, 0, LayoutParams(-1, dp(66)))
    }
    private fun updateVoiceSlide(rawX: Float, rawY: Float) {
        if (!voiceSlide.active) return
        val previous = voiceSlide.target
        val targets = voiceTargets ?: return
        val target = voiceSlide.moveInVisibleTargets(rawX, rawY, targets.visibleTargetRects())
        voiceCancelled = target == ImeVoiceSlide.Target.CANCEL
        if (target != previous) {
            if (android.animation.ValueAnimator.areAnimatorsEnabled()) onSemanticFeedback(when (target) {
                ImeVoiceSlide.Target.CANCEL -> ImeFeedbackIntent.DANGER
                ImeVoiceSlide.Target.TRANSLATE -> ImeFeedbackIntent.SELECTION
                ImeVoiceSlide.Target.POLISH -> ImeFeedbackIntent.LOCK
                ImeVoiceSlide.Target.HOLD -> ImeFeedbackIntent.LOCK
                else -> ImeFeedbackIntent.TAP
            })
            targets.select(target)
        }
        refreshHeldVoice()
    }
    private fun finishVoiceSlide(cancelled: Boolean) {
        val target = voiceSlide.finish(cancelled) ?: return
        val processingGrant = if (!cancelled && processing && !listening) voiceCancelModel?.enabled else null
        if (holdingVoice) revokeVoiceCancel()
        voiceTargets?.let { (it.parent as? ViewGroup)?.removeView(it) }
        voiceTargets = null
        preeditHeadroom.elevation = 0f
        holdingVoice = false
        voiceCancelled = false
        if (processingGrant != null) renderVoiceCancel(processingGrant)
        if (onVoiceRelease != null) onVoiceRelease.invoke(target) else onVoiceEnd(target == ImeVoiceSlide.Target.CANCEL)
        refreshHeldVoice()
    }
    private fun showLocal(content: View) {
        closePanels()
        if (content is android.widget.ScrollView) {
            content.isFillViewport = true
            content.overScrollMode = View.OVER_SCROLL_NEVER
            content.setBackgroundColor(palette.surface)
        }
        // The stationary, opaque viewport must outlive the scrolling child.
        // Painting only the list leaves empty/overscrolled portions transparent.
        val viewport = FrameLayout(context).apply {
            tag = content.tag
            isClickable = true
            setBackgroundColor(palette.surface)
            clipChildren = true; clipToPadding = true
            addView(content, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        }
        localPanel=viewport
        body.addView(viewport,FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT,LayoutParams.MATCH_PARENT))
        candidateStrip.visibility=GONE; compactHeader?.visibility=VISIBLE; updateGridAccessibility()
    }
    fun openTool(id: String) {
        if (id == "voice") { onToolbarVoice(); return }
        if(listening || processing)return
        if (id == "dictation" && (choosingText || quickChipVisible || holdingVoice)) return
        // Capture toggle state BEFORE closePanels() clears panels: a second
        // tap on 输入到电脑 must close its raised strip, not reopen it.
        val computerWasShowing = id == "computer" && computerPanelFrame.visibility == VISIBLE
        // Expand/collapse of the ordinary remote bar must not exit a live
        // polish/translation tool (computerWasShowing included: collapsing
        // the strip returns focus to that tool). Other tools keep exit.
        computerSwitchPreserve = id == "computer" && featureOpen && toolEditor != null
        try {
        closePanels()
        if (computerWasShowing) return
        when(id) {
            "system" -> onSystemInputMethod()
            "settings" -> onToolbarSettings()
            "resize" -> showPositionEditor()
            "numbers" -> when(currentLayer) {
                ImeKeyboardLayer.LETTERS -> onAction(ImeKeyAction.ToggleNumbers)
                ImeKeyboardLayer.SYMBOLS -> onAction(ImeKeyAction.ToggleSymbols)
                ImeKeyboardLayer.NUMBERS -> Unit
            }
            "symbols" -> if(currentLayer != ImeKeyboardLayer.SYMBOLS) onAction(ImeKeyAction.ToggleSymbols)
            "language" -> onAction(ImeKeyAction.Language)
            "kaomoji" -> openEmojiPanel()
            "clipboard" -> onClipboard()
            "camera" -> onCameraOcr()
            "dictation" -> showDictationStandby()
            "computer" -> showComputerInputPanel()
            "customize" -> showToolbarEditor()
            "modes" -> showLocal(ImeKeyboardPicker(context, palette, selectedKeyboard()) { choice ->
                if (!listening && !processing) { closePanels(); onFeedback(); onKeyboardChoice(choice) }
            })
            "floating" -> saveForm(if(isFloatingForm)ImeKeyboardForm.Normal else ImeKeyboardForm.Floating)
            "onehand" -> saveForm(ImeKeyboardForm.Right)
            "polish", "translation", "handwriting" -> {
                val owner=onRequestFeature(id)
                if (owner == null) {
                    val name = when (id) { "translation" -> "翻译"; "polish" -> "润色"; else -> "手写" }
                    showChoices(listOf(featureUnavailableReason() to { closePanels() },
                        "重新打开$name" to { openTool(id) }, "返回键盘" to { closePanels() }, "键盘设置" to onToolbarSettings))
                    return
                }
                featureOpen=true
                setStudioOwner(owner)
                toolsExpanded=true; studioControls.visibility=if(id=="handwriting")VISIBLE else GONE
                if(id=="polish" || id=="translation") showToolEditor(owner, id=="polish")
                if(id=="handwriting") studioInkFrame.visibility=VISIBLE
                compactHeader?.visibility=VISIBLE; updateGridAccessibility()
            }
        }
        } finally { computerSwitchPreserve = false }
    }
    // Occupy the key area only. Opening this tool must never start capture or
    // request microphone access; only an explicit tap on this live page can.
    private fun showDictationStandby() {
        val page = LinearLayout(context).apply {
            tag = "ime-dictation-standby"
            orientation = VERTICAL
            gravity = Gravity.CENTER
        }
        fun active() = page.parent === localPanel && page.isAttachedToWindow && page.isShown &&
            !listening && !processing && !holdingVoice
        page.addView(label(if (english) "Start dictation" else "开始语音输入", 17f).apply {
            tag = "ime-dictation-start"
            isFocusable = true
            gravity = Gravity.CENTER
            setTextColor(palette.accent)
            background = semanticTokens.controlBackground(resources.displayMetrics.density)
            setOnClickListener {
                if (active()) {
                    closePanels()
                    onToolbarVoice()
                }
            }
        }, LayoutParams(dp(176), dp(52)))
        page.addView(label(if (english) "Back to keyboard" else "返回键盘", 14f).apply {
            tag = "ime-dictation-back"
            isFocusable = true
            gravity = Gravity.CENTER
            setOnClickListener { if (active()) closePanels() }
        }, LayoutParams(dp(176), dp(48)))
        showLocal(page)
    }

    private var toolEditor: ImeToolEditor? = null
    private var toolAiBusy = false
    /** Dismiss chooser overlays without touching the raised strip itself. */
    private fun dismissToolPopups() {
        toolEditor?.dismissStyleMenu()
        ImeTranslationTargets.dismiss()
    }
    /** Compact raised strip height for 输入到电脑 (same raised-strip pattern as polish/translation). */
    internal companion object { const val COMPUTER_EXTENSION_HEIGHT_DP = 84 }
    internal val computerExtensionHeightPx: Int
        get() = if (computerPanelFrame.visibility == VISIBLE) dp(COMPUTER_EXTENSION_HEIGHT_DP) else 0
    internal val toolExtensionHeightPx: Int get() =
        (if (aiPanelFrame.visibility == VISIBLE) aiPanelFrame.layoutParams.height.coerceAtLeast(0) else 0) +
            computerExtensionHeightPx
    /** Tool draft kept across a computer-strip switch (see closePanels).
     *  Guarded by [preservedToolOwner]/[preservedToolPolish]: it may only be
     *  replayed into that same live session showing that same tool, and is
     *  cleared on explicit close, model rebuild/switch, tool switch, editor
     *  switch (clearExperiment) and renderer detach (sensitive-field path
     *  reaches the panel only via those retire/clear paths). */
    private var preservedToolSource: String? = null
    private var preservedToolOwner: ImeLiveSession? = null
    private var preservedToolPolish: Boolean? = null
    private fun clearPreservedToolSource() {
        preservedToolSource = null; preservedToolOwner = null; preservedToolPolish = null
    }
    /** True only during an openTool("computer") switch: closePanels() calls in that window preserve the tool draft instead of exiting it. */
    private var computerSwitchPreserve = false

    private fun showToolEditor(model: ImeLiveSession, polish: Boolean) {
        dismissToolPopups()
        // Restore only under a strict match: same live session object, same
        // tool (polish vs translation), unclosed/unblocked, and the model
        // has lost the text (e.g. a pending edit had not drained). Reuse the
        // preserved String instance as-is; drop it in every mismatch case.
        val preserved = preservedToolSource
        val restorable = preserved != null && preserved.isNotEmpty() &&
            preservedToolOwner === model && preservedToolPolish == polish &&
            model.acceptsPreservedToolSource() && preserved !== model.toolDraftText &&
            preserved != model.toolDraftText
        clearPreservedToolSource()
        if (restorable) model.editToolSource(preserved!!)
        lateinit var editor: ImeToolEditor
        fun valid() = featureOpen && toolEditor === editor && studioOwner === model && !model.blocked && !listening && !processing && editor.isAttachedToWindow
        editor = ImeToolEditor(context, palette, polish,
            sourceChanged = { if(valid()) model.editToolSource(it) },
            generate = {
                if(valid()) {
                    if(polish) model.sendToolPolish() else model.previewToolTranslation()
                }
            },
            send = { if(valid()) { if(polish) model.cancelAi() else model.sendToolTranslation() } },
            close = { if (featureOpen && toolEditor === editor && studioOwner === model) closePanels() },
            styles = { if (valid()) toolEditor?.let { editor ->
                ImeStylePicker.show(editor, { valid() && toolEditor === editor }) { model.cancelAi() }
            } },
            language = { if(valid()) ImeTranslationTargets.show(this@ImeTypingPanel, ::valid) { model.selectTranslationTarget(it) } },
            sourceCursor = { if(valid()) model.setDraftCursor(it) })
        toolEditor=editor
        aiPanelFrame.removeAllViews()
        aiPanelFrame.addView(editor, FrameLayout.LayoutParams(-1, -1).apply { setMargins(dp(8), dp(6), dp(8), dp(6)) })
        if (!polish) {
            // Translation initialization must start after attachment, since its
            // asynchronous callback uses the same editor/session identity guard.
            fun initializeTranslation() {
                if (valid()) ImeTranslationTargets.initialize(editor, ::valid) {
                    model.selectTranslationTarget(it, initial = true)
                }
            }
            if (editor.isAttachedToWindow) editor.post { initializeTranslation() }
            else editor.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(v: View) {
                    v.removeOnAttachStateChangeListener(this)
                    v.post { initializeTranslation() }
                }
                override fun onViewDetachedFromWindow(v: View) = Unit
            })
        }
        aiPanelFrame.layoutParams.height = dp(ImeToolEditor.HEIGHT_DP)
        aiPanelFrame.visibility=VISIBLE
        onExtensionHeightChanged(toolExtensionHeightPx)
        model.repaint()
    }
    private fun saveForm(form: ImeKeyboardForm) {
        uxPrefs.edit().putString("ime_keyboard_form",form.name).apply(); setKeyboardForm(form)
    }
    private var modePopup: ImeKeyboardModePopup? = null
    /** Compact popup anchored directly above the current 中/英 key (edge-clamped). */
    internal fun showKeyboardModePopup(anchor: View? = null) {
        if (listening || processing) return
        if (modePopup != null) { dismissKeyboardModePopup(); return }
        closePanels()
        val popup = ImeKeyboardModePopup(context, palette, selectedKeyboard(), keyboardForm,
            onMode = { choice ->
                if (!listening && !processing) { closePanels(); onFeedback(); onKeyboardChoice(choice) }
            },
            onForm = { form ->
                if (!listening && !processing) { closePanels(); onFeedback(); saveForm(form) }
            },
            onDismiss = { dismissKeyboardModePopup() },
            onSystemInputMethod = { if (!listening && !processing) { closePanels(); onFeedback(); onSystemInputMethod() } })
        modePopup = popup
        // Compact card (was 264dp); the transparent scrim fills the host so a
        // tap on blank space outside the card dismisses it. The card, mode
        // list and form row all measure WRAP_CONTENT height, so both rows
        // stay fully visible and never clip.
        val fallbackLift = if (grid.height > 0) grid.height / 4 else dp(56)
        val anchorKey = anchor ?: currentLanguageKeyView()
        val params = FrameLayout.LayoutParams(dp(156), LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL)
        params.bottomMargin = fallbackLift
        popup.attachTo(body, params, anchorKey, fallbackLift)
    }

    /** The visible 中/英 key currently driving the keyboard (grid, T9 or handwriting). */
    private fun currentLanguageKeyView(): View? {
        val tags = listOf("ime-key-language", "ime-t9-language", "ime-handwriting-language")
        var fallback: View? = null
        for (tag in tags) {
            val view = body.findViewWithTag<View>(tag) ?: continue
            if (view.width <= 0 || view.height <= 0) continue
            if (fallback == null) fallback = view
            var visible = true
            var current: View? = view
            while (current != null && current !== this) {
                if (current.visibility != VISIBLE) { visible = false; break }
                current = current.parent as? View
            }
            if (visible) return view
        }
        return fallback
    }
    internal fun dismissKeyboardModePopup() {
        val popup = modePopup ?: return
        modePopup = null
        val wrap = popup.parent as? ViewGroup ?: return
        (wrap.parent as? ViewGroup)?.removeView(wrap) ?: body.removeView(wrap)
    }
    /** True while the mode/form popup is showing. */
    internal val keyboardModePopupShowing: Boolean get() = modePopup != null
    private fun showChoices(items: List<Pair<String, () -> Unit>>) {
        val list=LinearLayout(context).apply { orientation=VERTICAL; setBackgroundColor(palette.surface) }
        val scroll = android.widget.ScrollView(context).apply { addView(list) }
        items.forEach { (title, action) ->
            list.addView(label(title, 16f).apply {
                setOnClickListener {
                    if (scroll.isShown && scroll.parent === localPanel) action()
                }
            }, LayoutParams(LayoutParams.MATCH_PARENT, dp(44)))
        }
        showLocal(scroll)
    }
    /**
     * 输入到电脑 as a compact RAISED strip above the keyboard — the same
     * raised-extension pattern as 翻译/润色 (aiPanelFrame + toolEditor):
     * [RaisedKeyboardHost] grows by [computerExtensionHeightPx] via
     * onExtensionHeightChanged, the strip sits between the toolbar and the
     * keys, and the key grid underneath stays visible and tappable.
     * Previously this used showLocal(), which replaced the whole key
     * surface (and collapsed the toolbar) like modes/clipboard pages did.
     */
    private fun showComputerInputPanel() {
        if (computerPanelFrame.visibility == VISIBLE) { closePanels(); return }
        // R80: expanding the remote/computer strip only *switches* panels;
        // openTool("computer") already armed computerSwitchPreserve, so the
        // closePanels() here preserves any polish/translation draft too.
        closePanels()
        if (ImeComputerConnection.isConnected()) {
            val owner = onRequestFeature("computer")
            if (owner == null) {
                android.widget.Toast.makeText(context, "请在普通输入框中确认当前候选后重试", android.widget.Toast.LENGTH_SHORT).show()
                return
            }
            featureOpen = true
            setStudioOwner(owner)
        }
        buildComputerPanel()
        onExtensionHeightChanged(toolExtensionHeightPx)
        compactHeader?.visibility = VISIBLE
        updateGridAccessibility()
    }

    /** Builds and shows the raised strip without touching other panels. */
    private fun buildComputerPanel(saved: ImeComputerStrip.Session? = null) {
        val strip = ImeComputerStrip(context, palette, english,
            session = saved ?: ImeComputerStrip.Session(if (featureOpen) ImeComputerConnection.target.value else null),
            idle = { studioOwner?.imageInsertionReady("") != false },
            settings = {
                val intent = NativeKeyboardSettingsActivity.intent(context, NativeKeyboardSettingsActivity.Destination.Computer)
                    .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
                try {
                    context.startActivity(intent)
                    closePanels()
                } catch (_: android.content.ActivityNotFoundException) {
                    android.widget.Toast.makeText(context, if (english) "Connection settings unavailable" else "无法打开连接设置", android.widget.Toast.LENGTH_SHORT).show()
                }
            }, close = { closePanels() })
        computerPanelFrame.removeAllViews()
        computerPanelFrame.addView(strip, FrameLayout.LayoutParams(-1, -1).apply { setMargins(dp(8), dp(4), dp(8), dp(4)) })
        computerPanelFrame.visibility = VISIBLE
    }

    internal val computerStrip: ImeComputerStrip?
        get() = (computerPanelFrame.getChildAt(0) as? ImeComputerStrip)?.takeIf { featureOpen && computerPanelShowing }

    /** True while the raised 输入到电脑 strip is showing. */
    internal val computerPanelShowing: Boolean get() = computerPanelFrame.visibility == VISIBLE
    private fun showToolbarEditor() {
        showLocal(ImeToolbarEditor(context, palette, uxPrefs, onClose = { closePanels() }) {
            compactHeader?.refreshToolbar()
        })
        // The selected-slot row replaces, rather than duplicates, the toolbar.
        topSlot.visibility = GONE
    }
    private fun showPositionEditor() {
        closePanels()
        if (isFloatingForm) {
            android.widget.Toast.makeText(context, "拖动悬浮键盘四角调整大小", android.widget.Toast.LENGTH_SHORT).show()
            return
        }
        val editor = ImeDockedPositionEditor(context, uxPrefs, {
            applyKeyInset()
            onDimensionsChanged()
        }, { closePanels() }, palette = palette, visibleTopInsetPx = preeditHeadroomPx)
        localPanel = editor
        addView(editor, LayoutParams(0, 0))
        candidateStrip.visibility = GONE
        updateGridAccessibility()
        onDimensionsChanged()
    }
    internal fun bottomBackgroundColor(): Int = if (isFloatingForm || candidateExpanded || toolsPanel.visibility == VISIBLE || (localPanel != null && localPanel !is ImeDockedPositionEditor) ||
        body.findViewWithTag<View>("ime-kaomoji-panel") != null || modePopup != null || studioInkFrame.visibility == VISIBLE ||
        experimentHistory.visibility == VISIBLE || t9Panel.visibility == VISIBLE || (voiceSheetLazy.isInitialized() && voiceSheet.visibility == VISIBLE)
    ) palette.surface else palette.gradientEnd
    private fun keyboardBackground() = object : android.graphics.drawable.InsetDrawable(
        GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(palette.surface, palette.gradientEnd)),
        0, preeditHeadroomPx, 0, 0) {
        // Drawable insets paint only; default InsetDrawable padding would shrink
        // the weighted key body again when the background is refreshed.
        override fun getPadding(padding: Rect): Boolean { padding.set(0, 0, 0, 0); return false }
    }
    private var cachedBackgroundKey: Triple<Boolean, Boolean, ImePalette>? = null
    private var cachedBackground: android.graphics.drawable.Drawable? = null
    private fun keyboardBackgroundCached(): android.graphics.drawable.Drawable {
        val key = Triple(shellManaged, isFloatingForm, palette)
        val existing = cachedBackground
        if (existing != null && cachedBackgroundKey == key) return existing
        val created = if (isFloatingForm) android.graphics.drawable.ColorDrawable(Color.TRANSPARENT) else keyboardBackground()
        cachedBackgroundKey = key
        cachedBackground = created
        return created
    }
    private val studioControls=LinearLayout(context).apply{orientation=VERTICAL;visibility=GONE}
    private val aiPanelFrame=FrameLayout(context).apply{visibility=GONE;isClickable=true;setBackgroundColor(palette.surface)}
    /** Raised 输入到电脑 strip: shown above the keys via onExtensionHeightChanged, keys stay tappable below. */
    private val computerPanelFrame=FrameLayout(context).apply{visibility=GONE;isClickable=true;setBackgroundColor(palette.surface);tag="ime-computer-panel"}
    private val aiText=label("",13f).apply{maxLines=Int.MAX_VALUE;gravity=Gravity.START;setPadding(dp(8),0,dp(8),0)}
    private var aiInsert:android.widget.Button?=null
    private var aiReplace:android.widget.Button?=null
    private val aiGenerate=mutableListOf<android.widget.Button>()
    private val studioText=label("",12f).apply{maxLines=4;setPadding(dp(8),0,dp(8),0)}
    private val studioInkFrame=FrameLayout(context).apply{visibility=GONE;setBackgroundColor(palette.surface)}
    private var studioCanvas:ImeHandwritingView?=null
    private var studioOwner:ImeLiveSession?=null
    fun setStudioOwner(model:ImeLiveSession){
        // A different model must never inherit a draft preserved for another.
        if (studioOwner !== model && preservedToolOwner !== model) clearPreservedToolSource()
        studioCanvas?.isEnabled=!model.blocked
        if(studioOwner===model){if(model.blocked){aiInsert?.isEnabled=false;aiReplace?.isEnabled=false;aiGenerate.forEach{it.isEnabled=false}};return};grid.cancelTouch();inkPointer=false;letterInk.reset();studioOwner=model;
        if(ImeLetterGestureMode.read(uxPrefs)==ImeLetterGestureMode.OverlayHandwriting) model.allowHandwriting()
        // Presentation preferences never bypass the experimental editor/privacy gate.
        floatingOffset=uxPrefs.getInt("ime_floating_x",50)/100f
        floatingTop=dp(uxPrefs.getInt("ime_floating_y",0))
        setKeyboardForm(ImeKeyboardForm.entries.firstOrNull { it.name == uxPrefs.getString("ime_keyboard_form", null) } ?: ImeKeyboardForm.Normal)
        setLocalFont(ImeLocalFont.entries.firstOrNull { it.name == uxPrefs.getString("ime_local_font", null) } ?: ImeLocalFont.System)
        refreshSymbolLayouts(model)
        // The computer strip belongs to the panel, not to the decoder owner.
        studioCanvas?.reset();studioCanvas=null;studioControls.removeAllViews();studioInkFrame.removeAllViews();studioInkFrame.visibility=GONE;aiPanelFrame.removeAllViews();aiPanelFrame.visibility=GONE
        studioControls.visibility=if(toolsExpanded && (model.aiEnabled||model.translationEnabled||model.handwritingEnabled))VISIBLE else GONE
        aiGenerate.clear();aiInsert=null;aiReplace=null
        if(model.aiEnabled){
            (aiText.parent as? android.view.ViewGroup)?.removeView(aiText)
            val aiPanel=LinearLayout(context).apply{orientation=VERTICAL}
            studioControls.addView(android.widget.Button(context).apply{text="润色预览";setOnClickListener{if(studioOwner===model&&!model.blocked&&!listening&&!processing){grid.cancelTouch();inkPointer=false;letterInk.reset();aiPanelFrame.visibility=if(aiPanelFrame.visibility==VISIBLE)GONE else VISIBLE;onExtensionHeightChanged(if(aiPanelFrame.visibility==VISIBLE)dp(214)else 0)}}},LayoutParams(LayoutParams.MATCH_PARENT,dp(34)))
            val operations=LinearLayout(context)
            for((operation,title) in listOf("ask" to "Ask","polish" to "轻润色","expand" to "扩写","outline" to "要点整理")){
                val button=android.widget.Button(context).apply{text=title;textSize=12f;maxLines=1;setPadding(0,0,0,0);setOnClickListener{
                    if(model.blocked||!isAttachedToWindow||listening||processing)return@setOnClickListener
                    val dialog=android.app.AlertDialog.Builder(context).setTitle("发送至已配置 AI provider？").setMessage("仅发送当前选区或键盘草稿（最多1024字），不发送字段全文。生成只预览，须另行点击插入或替换。空选区时请先输入草稿；拼音可先采用首选词。").setNegativeButton("取消",null).setPositiveButton("生成预览"){_,_->if(studioOwner===model)model.generateAi(operation)}.create()
                    dialog.window?.setType(android.view.WindowManager.LayoutParams.TYPE_APPLICATION_ATTACHED_DIALOG);dialog.window?.attributes=dialog.window?.attributes?.apply{token=this@ImeTypingPanel.windowToken};dialog.show()
                }}
                aiGenerate.add(button);operations.addView(button,LayoutParams(0,dp(48),1f))
            }
            aiPanel.addView(operations)
            aiPanel.addView(android.widget.ScrollView(context).apply{addView(aiText)},LayoutParams(LayoutParams.MATCH_PARENT,0,1f))
            val actions=LinearLayout(context)
            for(title in listOf("采用首选词","插入","替换选区","取消AI")){
                val button=android.widget.Button(context).apply{text=title;textSize=12f;maxLines=1;setPadding(0,0,0,0);setOnClickListener{if(studioOwner===model&&!model.blocked&&!listening&&!processing)when(title){"采用首选词"->model.adoptTranslationSource();"插入"->model.applyAi(false);"替换选区"->model.applyAi(true);else->model.cancelAi()}}}
                if(title=="插入"){aiInsert=button;button.isEnabled=false};if(title=="替换选区"){aiReplace=button;button.isEnabled=false};actions.addView(button,LayoutParams(0,dp(48),1f))
            }
            aiPanel.addView(actions);aiPanelFrame.addView(aiPanel,FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT,LayoutParams.MATCH_PARENT))
        }
        if(model.translationEnabled){studioControls.addView(studioText,LayoutParams(LayoutParams.MATCH_PARENT,LayoutParams.WRAP_CONTENT));val row=LinearLayout(context)
            listOf(Candidate("源语言",{model.cycleTranslationLanguage(true)}),Candidate("目标语言",{model.cycleTranslationLanguage(false)}),Candidate("采用首选词",{model.adoptTranslationSource()}),Candidate("取消",{model.cancelTranslation()}),Candidate("译文上屏",{model.commitTranslation()})).forEach{item->row.addView(label(item.label,11f).apply{gravity=Gravity.CENTER;setOnClickListener{if(isAttachedToWindow&&!listening&&!processing)item.select()}},LayoutParams(0,dp(34),1f))};studioControls.addView(row)
        }
        if(model.handwritingEnabled){val row=LinearLayout(context);listOf(Candidate("手写 / 键盘",{studioInkFrame.visibility=if(studioInkFrame.visibility==VISIBLE)GONE else VISIBLE}),Candidate("清空笔画",{studioCanvas?.clear()}),Candidate("退笔 / 退格",{if(studioCanvas?.backstroke()!=true)model.backspace()})).forEach{item->row.addView(label(item.label,12f).apply{gravity=Gravity.CENTER;setOnClickListener{if(isAttachedToWindow&&!listening&&!processing)item.select()}},LayoutParams(0,dp(32),1f))};studioControls.addView(row)
            studioCanvas=ImeHandwritingView(context){value->model.recognizeInk(value)};studioInkFrame.addView(studioCanvas,FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT,LayoutParams.MATCH_PARENT))
        }
    }
    private var localMode: String? = null
    fun scheduleLocalInkCommit(action: () -> Unit) { studioCanvas?.scheduleCommit(action) }
    fun resetLocalInk() { if (localMode == "handwriting") studioCanvas?.reset() }
    fun acceptsLocalInk(ink: List<List<Pair<Float, Float>>>) =
        localMode == "handwriting" && studioCanvas?.acceptsCandidatesFor(ink) == true
    fun showLocalChinese(mode: String, ink: List<List<Pair<Float, Float>>>, start: () -> Unit = {}, changed: (List<List<Pair<Float, Float>>>) -> Unit) {
        if (localMode != mode) {
            localMode = mode
            // Local sessions can switch without a service layout pass. Never let a
            // late session paint roots over a different picker selection.
            hintMode = mode.takeIf { (it == "double" || it == "wubi") && uxPrefs.getString("ime_keyboard_choice", null) == it }
            grid.refreshKeyVisuals()
            setExperimentalT9(mode == "pinyin9", emptyList())
            studioInkFrame.removeAllViews()
            studioInkFrame.visibility = GONE
            if (mode == "handwriting") {
                studioCanvas = ImeHandwritingView(context, changed = changed).also { it.recognitionDelayMs = 240L; studioInkFrame.addView(it) }
                showHandwritingKeyboard(true)
            }
        }
        if (mode == "handwriting") studioCanvas?.apply { onStrokeStart = start; setInk(ink) }
    }
    fun showHandwritingKeyboard(enabled: Boolean) {
        // A false keyboard-choice flag must not close a temporary handwriting tool.
        // Mode retirement/closePanels owns leaving that surface.
        if (!enabled || (localMode != "handwriting" && studioOwner?.handwritingEnabled != true)) return
        // A keyboard choice replaces transient tools; their stale visibility must not
        // prevent the selected handwriting surface from ever being shown.
        toolsPanel.visibility = GONE
        studioControls.visibility = GONE
        studioInkFrame.visibility = VISIBLE
        if (studioInkFrame.findViewWithTag<View>("ime-handwriting-language") == null) {
            studioCanvas?.freeWriting = true
            (studioCanvas?.layoutParams as? FrameLayout.LayoutParams)?.let { it.setMargins(dp(4), 0, dp(56), dp(48)); studioCanvas?.layoutParams = it }
            studioInkFrame.addView(label("自由手写", 12f).apply {
                setTextColor(0xff545962.toInt())
                setPadding(dp(9), dp(3), dp(9), dp(3))
                background = android.graphics.drawable.GradientDrawable().apply { cornerRadius = dpf(7f); setColor(Color.WHITE) }
            }, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.LEFT).apply { setMargins(dp(12), dp(8), 0, 0) })
            val side = LinearLayout(context).apply { orientation = VERTICAL; tag = "ime-handwriting-side" }
            studioInkFrame.addView(side, FrameLayout.LayoutParams(dp(56), -1, Gravity.RIGHT).apply { bottomMargin = dp(48) })
            val row = LinearLayout(context).apply { tag = "ime-handwriting-controls" }
            fun control(title: String, weight: Float = 1f, action: () -> Unit): TextView {
                val key = label(title, 15f).apply {
                    setAutoSizeTextTypeUniformWithConfiguration(10, if (title == "⌫") 20 else 15, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
                    setOnClickListener { if (!listening && !processing) action() }
                    background = android.graphics.drawable.GradientDrawable().apply {
                        cornerRadius = dpf(8f)
                        setColor(if (title == "空格") palette.key else palette.auxiliary)
                    }
                }
                row.addView(key, LayoutParams(0, LayoutParams.MATCH_PARENT, weight).apply {
                    setMargins(dp(2), dp(3), dp(2), dp(3))
                })
                return key
            }
            fun send(action: ImeKeyAction) { studioCanvas?.flushRecognition(); onAction(action) }
            control("符号") { send(ImeKeyAction.ToggleSymbols) }
            var fullWidth = true
            val marks = listOf("，", "。", "？", "！")
            val ascii = listOf(",", ".", "?", "!")
            (listOf("⌫") + marks).forEachIndexed { index, title ->
                side.addView(label(title, 21f).apply {
                    setOnClickListener {
                        if (listening || processing) return@setOnClickListener
                        if (index != 0) send(ImeKeyAction.Text(text.toString()))
                        else if (studioCanvas?.backstroke() != true) onAction(ImeKeyAction.Backspace)
                    }
                }, LayoutParams(-1, 0, 1f))
            }
            control("中/英", 1.1f) { onAction(ImeKeyAction.Language) }.apply {
                tag = "ime-handwriting-language"
                bindLanguageModeKey(this)
            }
            control("空格", 2f) { send(ImeKeyAction.Space) }.apply {
                val mic = context.getDrawable(android.R.drawable.ic_btn_speak_now)?.mutate()?.apply {
                    setTint(palette.secondaryText)
                    setBounds(0, 0, dp(18), dp(18))
                }
                setCompoundDrawables(mic, null, null, null)
                setPadding(dp(6), 0, dp(6), 0)
                tag = "ime-handwriting-space"
                bindSpace(this)
            }
            control("半/全") {
                fullWidth = !fullWidth
                (if (fullWidth) marks else ascii).forEachIndexed { i, mark -> (side.getChildAt(i + 1) as TextView).text = mark }
            }
            control("123") { send(ImeKeyAction.ToggleNumbers) }
            control(if (lastEnterLabel == "前往") "开始" else "回车", 1.15f) { send(ImeKeyAction.Enter) }.apply {
                setTextColor(Color.WHITE)
                (background as android.graphics.drawable.GradientDrawable).setColor(palette.accent)
            }
            studioInkFrame.addView(row, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(48), Gravity.BOTTOM))
        }
        updateGridAccessibility()
    }
    fun renderStudio(state:ImeStudioState){toolAiBusy=state.aiBusy;toolEditor?.render(state, studioOwner?.blocked != false, listening || processing);aiText.text="AI 源文：${state.aiSource}\n结果预览：${state.aiPreview}\n${state.aiStatus}";aiInsert?.isEnabled=state.aiPreview.isNotEmpty()&&!state.aiBusy&&studioOwner?.blocked!=true;aiReplace?.isEnabled=state.aiPreview.isNotEmpty()&&state.aiSelection&&!state.aiBusy&&studioOwner?.blocked!=true;aiGenerate.forEach{it.isEnabled=!state.aiBusy&&studioOwner?.blocked!=true};studioText.text="${state.source} → ${state.target} · 源文：${ImeGraphemeText.preview(state.raw,100)}\n译文：${state.preview?.let{ImeGraphemeText.preview(it,100)}?:"—"}  ${state.status}";studioCanvas?.setInk(state.ink);letterInk.setInk(state.ink)}
    private fun displayTypeface(bold:Boolean=false):Typeface = Typeface.create(localFont.family,if(bold)Typeface.BOLD else Typeface.NORMAL)
    internal fun setKeyboardForm(form:ImeKeyboardForm) {
        grid.cancelTouch();inkPointer=false;letterInk.reset();studioCanvas?.reset()
        keyboardForm=form
        val (left,right)=if(shellManaged)0 to 0 else form.insets(width,floatingOffset)
        setPadding(left,0,right,paddingBottom)
        handControls.visibility=if(!shellManaged && (form==ImeKeyboardForm.Left || form==ImeKeyboardForm.Right))VISIBLE else GONE
        handControls.post { positionHandControls() }
        background = keyboardBackgroundCached()
        // Split/thumb form changes the key geometry itself (duplicated G/V and split Space).
        if (grid.childCount > 0) {
            val base = if (currentLayer == ImeKeyboardLayer.SYMBOLS) ImeKeyboardLayouts.symbolPage(symbolCategory)
                else ImeKeyboardLayouts.rows(currentLayer, currentLanguage, currentLetterCase, lastEnterLabel, !candidatePreedit.isNullOrEmpty())
            val formed = if (currentLayer == ImeKeyboardLayer.LETTERS && keyboardForm == ImeKeyboardForm.Split) splitLayout(base) else base
            val layout = if (currentLayer == ImeKeyboardLayer.LETTERS && uxPrefs.getBoolean("ime_number_row", false))
                listOf("1234567890".mapIndexed { i, c -> ImeKeySpec("top_number_$i", c.toString(), ImeKeyAction.Text(c.toString())) }) + formed
                else formed
            lastLayout = layout
            grid.setKeys(layout, currentLayer == ImeKeyboardLayer.LETTERS)
        }
        // T9 thumb split hangs off the same form pref: rebuild the T9
        // surface so Split<->Normal takes effect without a mode re-entry.
        // Keep the syllable strip the service just handed us (it arrives
        // with this same render frame); dropping it here made the strip
        // vanish on every form toggle. Soundform is volatile UI state:
        // a form change resets which half carries the Chinese pad.
        t9SwapSides = false
        if (t9Panel.visibility == VISIBLE) setExperimentalT9(true, t9Syllables)
        grid.requestLayout();requestLayout();invalidate();onPresentationChanged?.invoke()
    }

    /** Split/thumb layout: duplicate G and V at the centre seam and split Space left/right. */
    private fun splitLayout(rows: List<List<ImeKeySpec>>): List<List<ImeKeySpec>> = rows.map { row ->
        val gIndex = row.indexOfFirst { it.id == "letters_r2_c5" }
        val vIndex = row.indexOfFirst { it.id == "letters_r3_c4" }
        val spaceIndex = row.indexOfFirst { it.id == "space" && it.action == ImeKeyAction.Space }
        when {
            gIndex >= 0 -> row.take(gIndex + 1) + row[gIndex].copy(id = "letters_r2_g_right") + row.drop(gIndex + 1)
            vIndex >= 0 -> {
                val shiftIndex = row.indexOfFirst { it.id == "shift" || it.id == "syllable_separator" }
                val adjusted = row.mapIndexed { index, spec ->
                    when {
                        index == shiftIndex -> spec.copy(weight = 1f)
                        spec.action == ImeKeyAction.Backspace -> spec.copy(weight = 1f)
                        else -> spec
                    }
                }
                adjusted.take(vIndex + 1) + adjusted[vIndex].copy(id = "letters_r3_v_right") + adjusted.drop(vIndex + 1)
            }
            spaceIndex >= 0 -> row.take(spaceIndex + 1) + row[spaceIndex].copy(id = "space_right") + row.drop(spaceIndex + 1)
            else -> row
        }
    }
    internal fun setLocalFont(font:ImeLocalFont) {
        grid.cancelTouch();localFont=font
        fun apply(view:View) { if(view is TextView)view.typeface=displayTypeface();if(view is ViewGroup)for(i in 0 until view.childCount)apply(view.getChildAt(i)) }
        apply(this);candidateStrip.setDisplayFamily(font.family);grid.refreshKeyVisuals();requestLayout();invalidate()
    }
    override fun onSizeChanged(w:Int,h:Int,oldw:Int,oldh:Int) {
        super.onSizeChanged(w,h,oldw,oldh)
        if(w!=oldw||h!=oldh){compactHeader?.cancelInteractions();cancelSpace?.invoke();cancelT9Delete?.invoke();grid.cancelTouch();inkPointer=false;letterInk.reset();val (left,right)=if(shellManaged)0 to 0 else keyboardForm.insets(w,floatingOffset);setPadding(left,0,right,paddingBottom);positionHandControls();grid.requestLayout()}
    }
    var onLocalCard:((ImeLiveSession)->Unit)?=null
    private val experimentActions=LinearLayout(context).apply{visibility=GONE}
    private val experimentHistory=android.widget.ScrollView(context).apply{visibility=GONE;setBackgroundColor(palette.surface)}
    fun setExperimentalHistory(items:List<Candidate>) {
        if (items.isEmpty() && experimentHistory.childCount == 0 && experimentHistory.visibility == GONE) return
        experimentHistory.removeAllViews();experimentHistory.visibility=if(items.isEmpty())GONE else VISIBLE
        updateGridAccessibility()
        if(items.isEmpty())return
        val list=LinearLayout(context).apply{orientation=VERTICAL}
        items.forEach{item->list.addView(label(item.label,16f).apply{setPadding(dp(12),dp(8),dp(12),dp(8));setOnClickListener{if(isAttachedToWindow&&!listening&&!processing)item.select()}},LayoutParams(LayoutParams.MATCH_PARENT,LayoutParams.WRAP_CONTENT))}
        experimentHistory.addView(list)
    }
    fun clearExperiment(preservePresentation:Boolean=false, preserveTouch:Boolean=false) {
        // Editor switch / sensitive-field retirement (stopLiveIme) lands here:
        // a preserved draft must never replay into the next editor/session.
        clearPreservedToolSource()
        localMode = null
        if (hintMode != null) {
            hintMode = null
            grid.refreshKeyVisuals()
        }
        cancelT9Delete?.invoke();featureOpen=false; if(!preservePresentation){setKeyboardForm(ImeKeyboardForm.Normal);setLocalFont(ImeLocalFont.System)};if(!preserveTouch)grid.cancelTouch();inkPointer=false;symbolHeld=false;pendingT9=null;dismissToolPopups();studioOwner=null;toolEditor=null;toolAiBusy=false;pageSymbols=defaultPageSymbols;symbolQuickRow.removeAllViews();symbolQuickRow.visibility=GONE;t9Panel.removeAllViews();letterInk.reset();studioControls.visibility=GONE;studioInkFrame.visibility=GONE;studioCanvas?.reset();studioCanvas=null;aiText.text="";aiInsert=null;aiReplace=null;aiGenerate.clear();aiPanelFrame.visibility=GONE;computerPanelFrame.visibility=GONE;computerPanelFrame.removeAllViews();onExtensionHeightChanged(0);aiPanelFrame.removeAllViews();studioText.text="";studioInkFrame.removeAllViews();studioControls.removeAllViews();experimentActions.visibility=GONE;t9Panel.visibility=GONE;experimentHistory.visibility=GONE }
    fun submitExperimentActions(model:ImeLiveSession, empty:Boolean, history:()->Unit, systemCode:(()->Unit)?=null) {
        // Legacy experimental actions are not an extension toolbar. Their visibility
        // must never depend on opening translation/polish (or alter the key height).
        experimentActions.removeAllViews()
        experimentActions.visibility = GONE
    }
    private val defaultPageSymbols=listOf("，","。","？","！","、","；","：","…")
    private val numericRailIds=listOf("numeric_symbol_+","numeric_symbol_-","numeric_symbol_*","numeric_symbol_/")
    private var pageSymbols=defaultPageSymbols
    private val symbolQuickRow=LinearLayout(context).apply{tag="ime-symbol-shortcuts";orientation=HORIZONTAL;visibility=GONE}
    private var symbolsVisible=false
    private var symbolHeld=false
    private var pendingT9:(()->Unit)?=null
    // Last syllable strip handed to setExperimentalT9, kept so a
    // setKeyboardForm rebuild (Split<->Normal) restores it instead of
    // silently dropping the t9 syllables the service just submitted.
    private var t9Syllables: List<Candidate> = emptyList()
    private fun symbolTouch(view:View,event:MotionEvent):Boolean {when(event.actionMasked){MotionEvent.ACTION_DOWN->symbolHeld=true;MotionEvent.ACTION_UP,MotionEvent.ACTION_CANCEL->{symbolHeld=false;view.post{val pending=pendingT9;pendingT9=null;pending?.invoke();paintPageSymbols()}}};return false}
    fun refreshSymbolLayouts(owner:ImeLiveSession){owner.symbolLayout("sidebar"){updateSymbols("sidebar",it,owner)};owner.symbolLayout("page"){updateSymbols("page",it,owner)}}
    private fun sendSymbol(channel:String,symbol:String){val owner=studioOwner?:return;owner.symbolInput(channel,symbol){updateSymbols(channel,it,owner)}}
    private fun updateSymbols(channel:String,values:List<String>,owner:ImeLiveSession) {
        if (channel != "page") return // The four rail positions never follow usage ranking.
        post { if (studioOwner === owner) { pageSymbols = values; paintPageSymbols() } }
    }
    private fun paintPageSymbols(){
        if(!symbolsVisible){symbolQuickRow.visibility=GONE;compactHeader?.setTopLeftHidden(false);return}
        if(grid.pointerIsActive()||symbolHeld)return
        symbolQuickRow.removeAllViews();symbolQuickRow.visibility=if(hasSubPanel() || compactHeader?.equationVisible == true || mathRows())GONE else VISIBLE
        val values = if (studioOwner == null) listOf("?", "'", "×", ":", ".", "-", "/") else pageSymbols
        values.take(8).forEach { symbol ->
            symbolQuickRow.addView(label(symbol,19f).apply {
                gravity=Gravity.CENTER; setOnTouchListener{v,e->symbolTouch(v,e)}
                setOnClickListener { if(!listening&&!processing) {
                    if(studioOwner == null) onAction(ImeKeyAction.Text(symbol)) else sendSymbol("page",symbol)
                } }
            }, LayoutParams(0,LayoutParams.MATCH_PARENT,1f))
        }
        symbolQuickRow.addView(label("返回", 14f).apply {
            tag="ime-symbols-close"; contentDescription="返回字母键盘"
            gravity = Gravity.CENTER
            setTextColor(palette.accent)
            setOnClickListener { if(!listening&&!processing) onAction(ImeKeyAction.ToggleNumbers) }
        }, LayoutParams(dp(48),LayoutParams.MATCH_PARENT))
        compactHeader?.setTopLeftHidden(symbolQuickRow.visibility == VISIBLE)
    }
    private val t9Panel = LinearLayout(context).apply { orientation=VERTICAL; visibility=GONE; setBackgroundColor(palette.surface) }
    fun setExperimentalT9(enabled:Boolean, syllables:List<Candidate>) {
        t9Syllables = syllables
        if(symbolHeld || t9DeleteActive || keyboardSwipe.tracking || cancelSpace != null){pendingT9={setExperimentalT9(enabled,syllables)};return}
        if (!enabled && t9Panel.childCount == 0 && t9Panel.visibility == GONE) return
        t9Panel.removeAllViews();t9Panel.visibility=if(enabled)VISIBLE else GONE
        if(!enabled)return
        // Unified punctuation rail: one rounded white bar, no dividers between the marks.
        val left=LinearLayout(context).apply{
            orientation=VERTICAL; gravity=Gravity.CENTER
            setPadding(dp(2), dp(2), dp(2), dp(2))
            background=GradientDrawable().apply{cornerRadius=dpf(10f);setColor(palette.key)}
        }
        left.tag = "ime-t9-punctuation"
        listOf("，", "。", "？", "！").forEach { symbol ->
            left.addView(label(symbol,18f).apply {
                gravity=Gravity.CENTER
                setOnTouchListener { v,e -> symbolTouch(v,e) }
                setOnClickListener { if(!listening&&!processing) { if (localMode == "pinyin9") onAction(ImeKeyAction.Text(symbol)) else sendSymbol("sidebar",symbol) } }
            },LayoutParams(LayoutParams.MATCH_PARENT,0,1f).apply{setMargins(dp(1),dp(1),dp(1),dp(1))})
        }
        val block = listOf("分词") + ImeChineseCodes.groups.mapIndexed { i, group -> "${i + 2} $group" }
        fun keyFor(value: String): KeyCapView {
            val action = when (value) {
                "⌫" -> ImeKeyAction.Backspace
                "空格" -> ImeKeyAction.Space
                "中/EN", "键盘" -> ImeKeyAction.Language
                "分词" -> ImeKeyAction.Text("'")
                "符号" -> ImeKeyAction.ToggleSymbols
                "表情" -> ImeKeyAction.ToggleSymbols
                "123" -> ImeKeyAction.ToggleNumbers
                "回车", "换行" -> ImeKeyAction.Enter
                "重输", "清空" -> ImeKeyAction.Text("")
                else -> ImeKeyAction.Text(value.take(1))
            }
            val label = when {
                value == "中/EN" -> if (english) "中/EN" else "中/英"
                value.contains(' ') -> value.substringAfter(' ')
                else -> value
            }
            val secondary = when {
                value == "分词" -> "1"
                value == "空格" -> "0"
                value.firstOrNull()?.isDigit() == true -> value.first().toString()
                else -> null
            }
            val spec = ImeKeySpec("t9-${value.lowercase()}", label, action, secondary = secondary,
                auxiliary = value in listOf("⌫", "重输", "清空", "换行", "表情", "符号", "123", "中/EN", "键盘"))
            val key = KeyCapView(context, spec).apply {
                setOnClickListener { if (isAttachedToWindow && !listening && !processing) {
                    when (value) {
                        "重输", "清空" -> onClearPreedit()
                        "表情" -> openEmojiPanel()
                        else -> onAction(action)
                    }
                } }
            }
            when {
                value == "⌫" -> bindT9Delete(key)
                action == ImeKeyAction.Space -> {
                    key.tag = "ime-t9-space"
                    bindSpace(key) { onAction(ImeKeyAction.Text("0", literalDecimal = true)) }
                    key.contentDescription = if (english) "Space 0, swipe up for 0, hold to speak" else "空格 0，上滑输入0，按住说话"
                }
                value == "中/EN" || value == "键盘" -> {
                    // Split-left 键盘 anchors the same mode/form popup
                    // (Harmony opens its resize panel from there).
                    key.tag = if (value == "键盘") "ime-t9-keyboard" else "ime-t9-language"
                    // Unified with the 26-key, handwriting and stroke surfaces:
                    // a short tap toggles 中/英; hold or swipe up opens the
                    // compact mode/form popup anchored above this key.
                    bindLanguageModeKey(key)
                }
                value == "123" -> {
                    key.contentDescription = if (english) "123 numeric nine-key" else "123 数字九键"
                }
                secondary?.firstOrNull()?.isDigit() == true -> bindT9KeyGesture(key, spec)
            }
            return key
        }
        // Optional syllable strip stays available without disturbing the 5-column board.
        if (syllables.isNotEmpty()) {
            val syllableRow = LinearLayout(context).apply { orientation = HORIZONTAL }
            syllables.forEach { item ->
                syllableRow.addView(label(item.label, 17f).apply {
                    gravity = Gravity.CENTER
                    setPadding(dp(10), 0, dp(10), 0)
                    setOnClickListener { if (isAttachedToWindow && !listening && !processing) item.select() }
                }, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
            }
            t9Panel.addView(
                HorizontalScrollView(context).apply {
                    isHorizontalScrollBarEnabled = false
                    isFillViewport = false
                    isSmoothScrollingEnabled = true
                    descendantFocusability = ViewGroup.FOCUS_AFTER_DESCENDANTS
                    tag = "ime-t9-syllables"
                    addView(syllableRow)
                },
                LayoutParams(LayoutParams.MATCH_PARENT, dp(34)),
            )
        }
        // Nine-key widths (normal): side tool rails narrow moderately to
        // 21% each (was 24% after the widen pass) and the middle pad grows
        // back to 58% (each middle key +~2%); row heights unchanged (4 row
        // units, left rail rows 1-3 + 符号 row 4, Enter spans rows 3-4).
        // Weights over 5 columns (total 5.0): [1.05, 0.9667, 0.9667, 0.9667, 1.05].
        // Thumb split (form == Split): two half pads around a 10% centre
        // swap key (45/10/45, Harmony ImeT9Keyboard). Left bottom keeps
        // 符号/中英/逗号; right bottom keeps 123/重输/空格/句号/⌫/回车 —
        // Space shrinks on the left half so the symbol+language keys fit.
        val split = keyboardForm == ImeKeyboardForm.Split
        if (!split) {
            val board = ImeFiveColumnBoard(context, floatArrayOf(1.05f, 0.9667f, 0.9667f, 0.9667f, 1.05f))
            board.addSlot(left, col = 0, row = 0, rowSpan = 3)
            board.addSlot(keyFor("符号"), col = 0, row = 3)
            board.addSlot(keyFor(block[0]), col = 1, row = 0) // 分词 (1)
            board.addSlot(keyFor(block[3]), col = 1, row = 1) // 4 GHI
            board.addSlot(keyFor(block[6]), col = 1, row = 2) // 7 PQRS
            board.addSlot(keyFor("中/EN"), col = 1, row = 3)
            board.addSlot(keyFor(block[1]), col = 2, row = 0) // 2 ABC
            board.addSlot(keyFor(block[4]), col = 2, row = 1) // 5 JKL
            board.addSlot(keyFor(block[7]), col = 2, row = 2) // 8 TUV
            board.addSlot(keyFor("空格"), col = 2, row = 3)
            board.addSlot(keyFor(block[2]), col = 3, row = 0) // 3 DEF
            board.addSlot(keyFor(block[5]), col = 3, row = 1) // 6 MNO
            board.addSlot(keyFor(block[8]), col = 3, row = 2) // 9 WXYZ
            board.addSlot(keyFor("123"), col = 3, row = 3)
            board.addSlot(keyFor("⌫"), col = 4, row = 0)
            board.addSlot(keyFor("重输"), col = 4, row = 1)
            board.addSlot(keyFor("回车"), col = 4, row = 2, rowSpan = 2)
            t9Panel.addView(board, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        } else {
            // Thumb (Split) nine-key surface, aligned with the Xiaoyi
            // reference: left punctuation rail (，。？！) + 1-9/0 numeric
            // pad, a blank centre carrying the left/right swap key, the
            // right nine-key pinyin pad (分词/ABC..WXYZ + 0空格 / . / 表情),
            // and the far-right action rail (退格 / 清空 / 换行 spanning two rows).
            fun digitKey(n: Int): KeyCapView {
                val spec = ImeKeySpec("t9-digit-$n", n.toString(), ImeKeyAction.Text(n.toString(), literalDecimal = true), secondary = n.toString())
                return KeyCapView(context, spec).apply {
                    setOnClickListener { if (!listening && !processing) onAction(ImeKeyAction.Text(n.toString(), literalDecimal = true)) }
                }
            }
            fun punctKey(mark: String): KeyCapView {
                val spec = ImeKeySpec("t9-split-punct-$mark", mark, ImeKeyAction.Text(mark))
                return KeyCapView(context, spec).apply {
                    setOnClickListener { if (!listening && !processing) onAction(ImeKeyAction.Text(mark)) }
                }
            }
            fun systemKey(): KeyCapView {
                val spec = ImeKeySpec("t9-system", "🌐", ImeKeyAction.ShowKeyboardModes, auxiliary = true)
                return KeyCapView(context, spec).apply {
                    tag = "ime-t9-system"
                    contentDescription = if (english) "Switch input method" else "切换输入法"
                    setOnClickListener { if (isAttachedToWindow && !listening && !processing) onSystemInputMethod() }
                }
            }
            fun weightedRow(pairs: List<Pair<View, Float>>): LinearLayout {
                val row = LinearLayout(context).apply { orientation = HORIZONTAL }
                pairs.forEach { (view, weight) ->
                    row.addView(view, LayoutParams(0, LayoutParams.MATCH_PARENT, weight).apply { setMargins(dp(1), dp(1), dp(1), dp(1)) })
                }
                return row
            }
            fun stack(rows: List<Pair<View, Float>>): LinearLayout =
                LinearLayout(context).apply {
                    orientation = VERTICAL
                    rows.forEach { (view, weight) -> addView(view, LayoutParams(LayoutParams.MATCH_PARENT, 0, weight)) }
                }
            // Swap moves only the two 3x3 pads and the bottom-row 0/空格 cells;
            // 中/EN + 🌐 stay on the left and 。 + 表情 stay on the right.
            val digitRows = (0..2).map { r ->
                weightedRow((0..2).map { c -> digitKey(r * 3 + c + 1) to 1f }) to 1f
            }
            val pinyinRows = (0..2).map { r ->
                weightedRow((0..2).map { c -> keyFor(block[r * 3 + c]) to 1f }) to 1f
            }
            fun leftBottom(space: Boolean) = weightedRow(listOf(
                keyFor("中/EN") to 1f,
                systemKey() to 1f,
                (if (space) keyFor("空格") else digitKey(0)) to 1f,
            ))
            fun rightBottom(space: Boolean) = weightedRow(listOf(
                (if (space) keyFor("空格") else digitKey(0)) to 1f,
                punctKey(if (english) "." else "。") to 1f,
                keyFor("表情").apply { tag = "ime-t9-emoji" } to 1f,
            ))
            // Left column carries digits 1-9 (or pinyin groups after swap) over
            // the fixed left bottom rail; right column carries the other pad.
            val leftPad = stack((if (!t9SwapSides) digitRows else pinyinRows) + listOf(leftBottom(t9SwapSides) to 1f)).apply {
                tag = if (!t9SwapSides) "ime-t9-digits" else "ime-t9-pinyin"
            }
            val rightPad = stack((if (!t9SwapSides) pinyinRows else digitRows) + listOf(rightBottom(!t9SwapSides) to 1f)).apply {
                tag = if (!t9SwapSides) "ime-t9-pinyin" else "ime-t9-digits"
            }
            // Left rail: four punctuation marks above the 符号 key on row 4.
            val punctuationColumn = stack(listOf(
                left.apply { tag = null } to 3f,
                keyFor("符号").apply { tag = "ime-t9-symbols" } to 1f,
            )).apply { tag = "ime-t9-punctuation" }
            // Far-right action rail: 退格, 清空, 换行 (two rows tall).
            val actions = LinearLayout(context).apply { orientation = VERTICAL; tag = "ime-t9-actions" }
            listOf(
                keyFor("⌫") to 1f,
                keyFor("清空").apply { tag = "ime-t9-clear" } to 1f,
                keyFor("换行").apply { tag = "ime-t9-enter" } to 2f,
            ).forEach { (view, weight) ->
                actions.addView(view, LayoutParams(LayoutParams.MATCH_PARENT, 0, weight).apply { setMargins(dp(1), dp(1), dp(1), dp(1)) })
            }
            // Centre blank gap with the left/right swap button.
            val swapKey = label("⇄\n互换", 13f).apply {
                tag = "ime-t9-swap"; gravity = Gravity.CENTER; maxLines = 2
                setTextColor(palette.secondaryText)
                setOnClickListener { if (!listening && !processing) { t9SwapSides = !t9SwapSides; setExperimentalT9(true, t9Syllables) } }
            }
            val swapGap = FrameLayout(context).apply { tag = "ime-t9-swap-gap" }
            swapGap.addView(swapKey, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT, Gravity.CENTER).apply { setMargins(dp(2), 0, dp(2), 0) })
            val splitRow = LinearLayout(context).apply { orientation = HORIZONTAL; tag = "ime-t9-split" }
            fun addSplit(view: View, weight: Float) { splitRow.addView(view, LayoutParams(0, LayoutParams.MATCH_PARENT, weight)) }
            addSplit(punctuationColumn, 0.85f)
            addSplit(leftPad, 2.4f)
            addSplit(swapGap, 0.95f)
            addSplit(rightPad, 2.4f)
            addSplit(actions, 1.0f)
            t9Panel.addView(splitRow, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        }
    }
    private var t9DeleteActive=false
    private var cancelT9Delete: (() -> Unit)? = null
    private fun bindT9Delete(view:View){
        cancelT9Delete?.invoke()
        view.tag="ime-t9-delete"
        val handler=Handler(Looper.getMainLooper())
        var activePointerId=MotionEvent.INVALID_POINTER_ID
        var timerOffset=0L
        var repeatPermit=java.util.concurrent.atomic.AtomicBoolean(false)
        var clearLease: (() -> Unit)? = null
        lateinit var arbiter: ImeTouchArbiter
        arbiter=ImeTouchArbiter(false) { effect ->
            when(effect.action) {
                ImeTouchArbiter.Action.TAP -> view.performClick()
                ImeTouchArbiter.Action.DELETE_ONE -> {
                    // A held delete while composing removes the whole spelling in
                    // one operation. A tap still reaches the ordinary one-delete
                    // path on release.
                    if (!candidatePreedit.isNullOrEmpty()) {
                        repeatPermit.set(false)
                        onClearPreedit()
                        arbiter.cancel()
                    } else {
                        if (effect.value == 1) showClearHint(false)
                        echoBackspace()
                        val permit=repeatPermit
                        uiTrace.record(ImeUiTrace.Event.REPEAT_PENDING, 1)
                        onRepeatDelete({permit.get()}) {
                            uiTrace.record(ImeUiTrace.Event.REPEAT_PENDING, 0)
                            handler.post { arbiter.acknowledgeRepeat(effect.pointer,effect.token,effect.value) }
                        }
                    }
                }
                ImeTouchArbiter.Action.DELETE_PREVIEW -> { showDeleteCount(effect.value); onDeleteGesture(effect.value,false,false) }
                ImeTouchArbiter.Action.DELETE_FINISH -> { hideDeleteCount(); onDeleteGesture(effect.value,true,false) }
                ImeTouchArbiter.Action.DELETE_CANCEL -> { hideDeleteCount(); onDeleteGesture(0,true,true) }
                ImeTouchArbiter.Action.CLEAR_PREVIEW -> {
                    repeatPermit.set(false)
                    clearLease = acquireClearField()
                    showClearPreview()
                }
                ImeTouchArbiter.Action.CLEAR -> clearLease?.invoke()
                ImeTouchArbiter.Action.FEEDBACK -> onFeedback()
                ImeTouchArbiter.Action.RELEASE -> { repeatPermit.set(false); clearLease=null; hideClearPreview() }
                else -> Unit
            }
        }
        val pulse=object:Runnable {override fun run(){
            if(!view.isAttachedToWindow || !view.isShown || listening || processing) { arbiter.cancel();t9DeleteActive=false;return }
            arbiter.tick(android.os.SystemClock.uptimeMillis()-timerOffset)
            if(arbiter.active)handler.postDelayed(this,16)
        }}
        fun finish(){repeatPermit.set(false);handler.removeCallbacks(pulse);t9DeleteActive=false;activePointerId=MotionEvent.INVALID_POINTER_ID
            view.parent?.requestDisallowInterceptTouchEvent(false);post{val pending=pendingT9;pendingT9=null;pending?.invoke()}}
        fun cancelGesture(){arbiter.cancel();finish()}
        cancelT9Delete=::cancelGesture
        view.setOnTouchListener{_,event->
            when(event.actionMasked){
                MotionEvent.ACTION_DOWN->{
                    cancelGesture();if(listening||processing||physicalPointerCount>1)return@setOnTouchListener true
                    activePointerId=event.getPointerId(0);t9DeleteActive=true
                    repeatPermit=java.util.concurrent.atomic.AtomicBoolean(true)
                    timerOffset=android.os.SystemClock.uptimeMillis()-event.eventTime
                    arbiter.down(activePointerId,ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.DELETE),
                        ImeTouchArbiter.Policy(ViewConfiguration.get(context).scaledTouchSlop.toFloat(),dpf(26f),dpf(18f),dpf(20f),dpf(30f),dpf(20f),
                            uxPrefs.getInt("ime_hold_delay",500).coerceIn(200,1000).toLong(),policy.repeatIntervalMs),event.x,event.y,event.eventTime)
                    handler.postDelayed(pulse,16);view.parent?.requestDisallowInterceptTouchEvent(true)
                }
                MotionEvent.ACTION_POINTER_DOWN,MotionEvent.ACTION_CANCEL->cancelGesture()
                MotionEvent.ACTION_POINTER_UP->{if(event.getPointerId(event.actionIndex)==activePointerId)cancelGesture()}
                MotionEvent.ACTION_MOVE,MotionEvent.ACTION_UP->{
                    if(!t9DeleteActive)return@setOnTouchListener true
                    val index=event.findPointerIndex(activePointerId)
                    if(index<0 || event.pointerCount>1){cancelGesture();return@setOnTouchListener true}
                    view.getLocationInWindow(point); body.getLocationInWindow(origin)
                    fun inside(x: Float,y: Float) = x+point[0]-origin[0] >= 0 &&
                        x+point[0]-origin[0] < body.width && y+point[1]-origin[1] >= -dp(96) &&
                        y+point[1]-origin[1] < body.height
                    fun move(x: Float, y: Float, time: Long) = arbiter.move(activePointerId, x, y, time,
                        inside(x, y), clearHit = clearHit(view, x, y))
                    for (h in 0 until event.historySize) move(event.getHistoricalX(index,h),
                        event.getHistoricalY(index,h),event.getHistoricalEventTime(h))
                    move(event.getX(index),event.getY(index),event.eventTime)
                    if (event.actionMasked == MotionEvent.ACTION_UP) {
                        val x = event.getX(index); val y = event.getY(index)
                        arbiter.up(activePointerId, inside(x, y), clearHit(view, x, y))
                        finish()
                    }
                }
            };true
        }
    }
    private var policy = interactionPolicy
    private val inputStatus = TextView(context).apply { tag="ime-input-status"; visibility=GONE; setTextColor(palette.error); accessibilityLiveRegion=View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE }
    private val topSlot = FrameLayout(context)
    private val liveSuggestionStrip = HorizontalScrollView(context).apply { visibility=GONE; isHorizontalScrollBarEnabled=false; setBackgroundColor(palette.surface) }
    private val preeditBar = LinearLayout(context)
    private val preeditControls = ImeSurfaceHost.controls(context, palette)
    private val preeditScroll = HorizontalScrollView(context)
    private var caretOffset = 0
    private val preeditLabel = object : TextView(context) {
        private val caretPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = palette.accent
            strokeWidth = dpf(1.5f)
        }
        init { maxLines = 1 }
        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            if (!preeditExpanded || text.isEmpty()) return
            val line = layout ?: return
            val x = totalPaddingLeft + line.getPrimaryHorizontal(caretOffset.coerceIn(0, line.text.length))
            canvas.drawLine(x, baseline + paint.ascent(), x, baseline + paint.descent(), caretPaint)
        }
    }
    private val preeditClear = label("✕", 18f)
    private var spelling = ImePinyinDisplay.from("", null)
    private val preview = PreviewBubble(context)
    private val body = FrameLayout(context).apply { tag="ime-keyboard-body" }
    private val clearHintBar = label("清空全部文字", 11f).apply {
        tag = "ime-clear-hint-bar"; visibility = GONE; elevation = dpf(8f)
        setPadding(dp(6), 0, dp(6), 0); maxLines = 1
        background = GradientDrawable().apply { cornerRadius = dp(4).toFloat(); setColor(palette.accent) }
        setTextColor(Color.WHITE)
    }
    private val deleteCountBadge = label("", 11f).apply {
        tag = "ime-delete-count"; visibility = GONE; elevation = dpf(8f)
        setPadding(dp(6), 0, dp(6), 0); maxLines = 1
        background = GradientDrawable().apply { cornerRadius = dp(4).toFloat(); setColor(palette.accent) }
        setTextColor(Color.WHITE)
    }
    // In-flight T9/handwriting 中/英 hold/swipe gestures reset together with the panel.
    private val languageModeCancels = java.util.IdentityHashMap<View, () -> Unit>()
    private val keyboardSwipe by lazy { ImeKeyboardSwipePicker(body, palette,
        { !listening && !processing && isShown }, { onAction(ImeKeyAction.Language) },
        { choice -> closePanels(); onKeyboardChoice(choice) }, onFeedback) }
    private val handControls = LinearLayout(context).apply {
        orientation=VERTICAL; gravity=Gravity.CENTER; visibility=GONE; tag="ime-onehand-controls"
        addView(label("⇄\n切换手位",12f).apply { gravity=Gravity.CENTER; maxLines=2; contentDescription="切换左手或右手"; setOnClickListener { saveForm(if(keyboardForm==ImeKeyboardForm.Right)ImeKeyboardForm.Left else ImeKeyboardForm.Right) } }, LayoutParams(-1,dp(64)))
        addView(label("↔\n退出单手",12f).apply { gravity=Gravity.CENTER; maxLines=2; contentDescription="退出单手模式"; setOnClickListener { saveForm(ImeKeyboardForm.Normal) } }, LayoutParams(-1,dp(64)))
    }
    private var physicalPointerCount = 0
    private var motionStreamBlocked = false
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) motionStreamBlocked = ImeMotionGate.blocked(this)
        if (motionStreamBlocked || ImeMotionGate.blocked(this)) {
            if (!motionStreamBlocked) {
                val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                try { super.dispatchTouchEvent(cancel) } finally { cancel.recycle() }
                sideGesture.cancel()
            }
            motionStreamBlocked = event.actionMasked != MotionEvent.ACTION_UP && event.actionMasked != MotionEvent.ACTION_CANCEL
            return true
        }
        physicalPointerCount = event.pointerCount
        if (event.actionMasked == MotionEvent.ACTION_DOWN && modePopup != null) {
            val popup = modePopup
            val inside = popup != null && run {
                val popupLoc = IntArray(2)
                val rootLoc = IntArray(2)
                popup.getLocationInWindow(popupLoc)
                getLocationInWindow(rootLoc)
                val x = event.x + rootLoc[0] - popupLoc[0]
                val y = event.y + rootLoc[1] - popupLoc[1]
                x >= 0 && y >= 0 && x < popup.width && y < popup.height
            }
            if (!inside) { dismissKeyboardModePopup(); return true }
        }
        if (event.actionMasked == MotionEvent.ACTION_POINTER_DOWN) cancelT9Delete?.invoke()
        if(event.actionMasked==MotionEvent.ACTION_DOWN) {
            sideGesture.cancel()
            if(handControls.visibility==VISIBLE && (event.x < paddingLeft || event.x > width-paddingRight) && event.y >= body.top) {
                sideGesture.down(event.getPointerId(0),event.x,event.y,sideButton(event.y))
            }
        }
        if(sideGesture.active) {
            val clicked=sideGesture.event(event.actionMasked,event.getPointerId(event.actionIndex),event.x,event.y,sideButton(event.y))
            if(clicked!=null && !listening && !processing) handControls.getChildAt(clicked).performClick()
            return true
        }
        return super.dispatchTouchEvent(event)
    }
    private val sideGesture=ImeSideGesture(ViewConfiguration.get(context).scaledTouchSlop.toFloat())
    private fun sideButton(y:Float):Int {
        val localY=y-body.top-(body.height-dp(128))/2f
        return if(localY>=0 && localY<dp(128)) { if(localY<dp(64))0 else 1 } else -1
    }
    private fun positionHandControls() {
        handControls.translationX=if(keyboardForm==ImeKeyboardForm.Right)-paddingLeft.toFloat() else (width-paddingLeft-paddingRight).toFloat()
        val space=if(keyboardForm==ImeKeyboardForm.Right)paddingLeft else paddingRight
        if(space>0)handControls.layoutParams?.let { it.width=space; handControls.layoutParams=it }
    }
    private val toolsPanel = FrameLayout(context).apply { visibility = GONE; isClickable = true; setBackgroundColor(palette.surface); tag = "ime-tools-panel" }
    private val grid = KeyGrid(context)
    private fun applyKeyInset() {
        val inset = dp((localPanel as? ImeDockedPositionEditor)?.insetDp
            ?: uxPrefs.getInt("keyboard_side_inset_dp", 0).coerceIn(0, 64))
        // The body paints the entire surface. Menus and their hit cells must
        // not inherit keyboard margins or a second layer of edge padding.
        for (child in listOf(grid, letterInk, t9Panel, studioInkFrame)) {
            val lp = child.layoutParams as? FrameLayout.LayoutParams ?: continue
            if (lp.leftMargin == inset && lp.rightMargin == inset) continue
            lp.leftMargin = inset; lp.rightMargin = inset
            child.layoutParams = lp
        }
    }
    private val letterInk=ImeLazyInkOverlay(context){points->studioOwner?.recognizeInk(points)}
    private var inkPointer=false
    private val modeListener=android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if(key=="keyboard_side_inset_dp") applyKeyInset()
        if(key=="ime_toolbar_order" || key=="ime_toolbar_hidden") compactHeader?.refreshToolbar()
        if(key=="ime_keyboard_form")setKeyboardForm(ImeKeyboardForm.entries.firstOrNull { it.name==uxPrefs.getString(key,"Normal") } ?: ImeKeyboardForm.Normal)
        if(key=="ime_letter_gesture_mode"||key=="ime_actor_glide") {
            grid.cancelTouch();inkPointer=false;letterInk.reset();studioCanvas?.reset();studioInkFrame.visibility=GONE
            if(ImeLetterGestureMode.read(uxPrefs)==ImeLetterGestureMode.OverlayHandwriting) studioOwner?.allowHandwriting()
        }
        if(key in setOf("ime_letter_cursor", "ime_swipe_symbols", "ime_long_press_symbols", "ime_dynamic_hit_mode")) grid.cancelTouch()
        if(key=="ime_key_font_size") { grid.refreshKeyVisuals(); for (i in 0 until grid.childCount) (grid.getChildAt(i) as? KeyCapView)?.let { grid.animateFontChange(it) } }
        if(key=="ime_preedit_candidates") applyCandidates(candidates, candidatePreedit, null, candidatePreedit, null)
    }
    override fun onAttachedToWindow(){super.onAttachedToWindow();uxPrefs.registerOnSharedPreferenceChangeListener(modeListener);compactHeader?.refreshToolbar()}
    override fun onDetachedFromWindow(){candidateMailbox.cancel();if(rendererDetached)cancelInteractions(ImeUiTrace.CancelReason.DETACHED)else closeTransientUi();uxPrefs.unregisterOnSharedPreferenceChangeListener(modeListener);letterInk.reset();super.onDetachedFromWindow()}
    private var candidateExpanded = false
    private val candidateStrip = ImeCandidateStrip(context, palette, interfaceEnglish, onPreeditCursor={ if(!onPreeditCursor(it))onCommitRawPreedit() }) { expanded ->
        candidateExpanded = expanded
        topSlot.visibility = if (expanded) GONE else VISIBLE
        updateGridAccessibility()
    }
    private val voiceSheetLazy = lazy { createVoiceSheet() }
    private val voiceSheet by voiceSheetLazy
    private val voiceCancelControls = ImeSurfaceHost.controls(context, palette)
    private val voiceCancel = if (voiceCancelControls == null) label("取消 / Cancel", 15f) else null
    private var voiceCancelModel: ImeControlContent.VoiceCancel? = null
    private var voiceCancelSent = false
    private var lastVoiceMessage = ""
    private var voiceErrorActive = false
    private val voiceErrors = ImeVoiceErrors(context)
    private var candidates = emptyList<Candidate>()
    private var candidatePreedit: String? = null
    /** Raw letters echoed on key DOWN, awaiting the decoder's formatted reply. */
    private var pendingPinyinEcho: String? = null
    private val uxPrefs = context.getSharedPreferences("openless_ime_ui",Context.MODE_PRIVATE)
    // The shell measures this layer independently of the keyboard body.
    internal val preeditHeadroomPx get() = if (shellManaged) 0 else dp(52)
    // The old five-row grid was 90 + 628 design units. Grow only its number
    // row to 156, keeping the existing toolbar, letter and function-key sizes.
    internal fun numberRowExtraPx(panelHeight: Int): Int {
        if (localMode == "pinyin9" || localMode == "handwriting" ||
            !uxPrefs.getBoolean("ime_number_row", false)) return 0
        return ((panelHeight - dp(54)).coerceAtLeast(0) * 66f / 718f + .5f).toInt()
    }
    internal val preeditHeadroom: FrameLayout = object : FrameLayout(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            if (preeditBar.visibility == VISIBLE) measurePill(widthMeasureSpec)
            super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        }
    }.apply {
        tag = "ime-preedit-headroom"
        background = null
        isClickable = false
        isFocusable = false
        clipChildren = false
        clipToPadding = false
    }
    private var preeditExpanded = false
    private fun featureAllowsPreedit(): Boolean {
        if (!featureOpen || computerPanelFrame.visibility == VISIBLE) return true
        if (toolEditor?.isTranslation != true || currentLanguage != ImeTypingLanguage.PINYIN) return false
        // Tool drafts also publish the adopted Chinese source. Don't repeat it in the spelling pill.
        val draft = candidatePreedit.orEmpty()
        return ImePinyinSpace.spelling(draft) || (studioOwner?.t9Enabled == true &&
            draft.all { it in '0'..'9' || it == '\'' } && draft.any { it in '0'..'9' })
    }
    private fun inlinePreeditEnabled() = uxPrefs.getBoolean("ime_preedit_candidates", false) &&
        !candidatePreedit.isNullOrEmpty() && currentLanguage == ImeTypingLanguage.PINYIN &&
        (!shellManaged || currentLanguage == ImeTypingLanguage.PINYIN) && !coversCandidates() &&
        !listening && !processing && !holdingVoice && featureAllowsPreedit() && studioInkFrame.visibility != VISIBLE
    private fun showPreedit() = !uxPrefs.getBoolean("ime_preedit_candidates", false) &&
        !candidatePreedit.isNullOrEmpty() && (!shellManaged || currentLanguage == ImeTypingLanguage.PINYIN) &&
        !coversCandidates() && !listening && !processing && !holdingVoice && featureAllowsPreedit() && studioInkFrame.visibility != VISIBLE
    private fun updatePreeditVisibility() {
        preeditControls?.let { slot ->
            // The editable pinyin pill owns its caret, split boundaries and scrolling.
            val text = candidatePreedit.orEmpty()
            val simple = showPreedit() && currentLanguage != ImeTypingLanguage.PINYIN && !preeditExpanded
            slot.visibility = if (simple) VISIBLE else GONE
            preeditScroll.visibility = if (simple) GONE else VISIBLE
            fun active() = slot.visibility == VISIBLE && text == candidatePreedit && !listening && !processing
            if (simple) slot.render(ImeControlContent.Preedit(text, if (english) "Clear" else "清除编码", active(),
                { if (active()) { onFeedback(); onCommitRawPreedit() } },
                { if (active()) { onFeedback(); onClearPreedit() } }))
        }
        val visibility = if (showPreedit()) VISIBLE else INVISIBLE
        if (preeditBar.visibility == visibility) return
        preeditBar.visibility = visibility
        // INVISIBLE retains geometry, so explicitly refresh pill measurement and window touch insets.
        preeditHeadroom.requestLayout()
    }
    private fun expandPreedit() {
        preeditExpanded = true
        updatePreeditEditing()
    }
    private fun updatePreeditEditing() {
        // Hide trailing close button in both collapsed and expanded states.
        preeditClear.visibility = GONE
        preeditLabel.textSize = if (preeditExpanded) ImeKeyGeometry.EXPANDED_SP else ImeKeyGeometry.PREEDIT_SP
        compactHeader?.visibility = if (preeditExpanded) INVISIBLE else VISIBLE
        paintDraft()
        preeditBar.requestLayout()
    }
    private var draftCursor = -1
    fun setDraftCursor(position: Int, resubmit: Boolean = true) {
        draftCursor = position
        if (resubmit) paintDraft()
    }
    private fun paintDraft() {
        val raw=candidatePreedit.orEmpty()
        val pos=if(draftCursor<0)raw.codePointCount(0,raw.length)else draftCursor.coerceIn(0,raw.codePointCount(0,raw.length))
        caretOffset = spelling.caret(pos)
        val rendered = spelling.text
        if (preeditLabel.text.toString() != rendered) preeditLabel.text = rendered
        preeditLabel.invalidate()
        preeditLabel.contentDescription = if (english) "Edit pinyin, cursor $pos: $raw" else "编辑拼音，光标 $pos：$raw"
    }
    private var english = interfaceEnglish
    private var symbolCategory = "常用"
    private var lastEnterLabel = "Enter"
    private var currentLayer = ImeKeyboardLayer.LETTERS
    private var currentLanguage = ImeTypingLanguage.ENGLISH
    private var currentLetterCase = ImeLetterCase.LOWER
    private var listening = false
    private var processing = false
    private var holdingVoice = false
    private var voiceCancelled = false
    private var lastLayout: List<List<ImeKeySpec>>? = null

    init {
        orientation = VERTICAL
        // One stream belongs to the first region. Candidate and key children can
        // never independently claim a split copy of the same pointer lifecycle.
        isMotionEventSplittingEnabled = false
        body.isMotionEventSplittingEnabled = false
        background = keyboardBackgroundCached()
        clipChildren = false
        clipToPadding = false

        topSlot.addView(header, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        preeditLabel.apply {
            gravity = Gravity.CENTER_VERTICAL or Gravity.START
            setTextColor(palette.text)
            setTypeface(Typeface.DEFAULT, Typeface.NORMAL)
            textSize = ImeKeyGeometry.PREEDIT_SP
            includeFontPadding = false
            minimumHeight = 0
            setLineSpacing(0f, 1f)
            setPadding(dp(12), dp(5), dp(12), dp(5))
            tag = "ime-cand-preedit"
            isClickable = true
            isFocusable = true
            var pointer = MotionEvent.INVALID_POINTER_ID
            var anchor = 0f
            var target = 0
            var length = 0
            var step = 1f
            var dragging = false
            var source: String? = null
            val slop = android.view.ViewConfiguration.get(context).scaledTouchSlop
            fun release() {
                pointer = MotionEvent.INVALID_POINTER_ID
                source = null
                parent?.requestDisallowInterceptTouchEvent(false)
            }
            setOnTouchListener { _, event ->
                val down = event.actionMasked == MotionEvent.ACTION_DOWN
                val raw = candidatePreedit
                if (listening || processing || raw.isNullOrEmpty() || event.pointerCount != 1 ||
                    event.actionMasked == MotionEvent.ACTION_CANCEL || (!down && (source != raw || pointer != event.getPointerId(0)))) {
                    release()
                    return@setOnTouchListener true
                }
                if (down) {
                    pointer = event.getPointerId(0)
                    source = raw
                    anchor = event.rawX
                    dragging = false
                    length = raw.codePointCount(0, raw.length)
                    target = if (draftCursor < 0) length else draftCursor.coerceAtMost(length)
                    step = maxOf(paint.measureText("n"), dp(8).toFloat())
                    if (preeditExpanded) parent?.requestDisallowInterceptTouchEvent(true)
                    return@setOnTouchListener true
                }
                if (preeditExpanded) {
                    // Screen coordinates stay stable while the scroll view follows the caret.
                    val dx = event.rawX - anchor
                    if (dragging || kotlin.math.abs(dx) > slop) {
                        dragging = true
                        val steps = (dx / step).toInt()
                        if (steps != 0) {
                            anchor += steps * step
                            val next = (target + steps).coerceIn(0, length)
                            if (next != target && onPreeditCursor(next)) {
                                target = next
                                setDraftCursor(next)
                            }
                        }
                    }
                }
                if (event.actionMasked == MotionEvent.ACTION_UP) {
                    release()
                    if (dragging) return@setOnTouchListener true
                    // Resolve against the displayed compact geometry before changing font/width.
                    val index=getOffsetForPosition(event.x,event.y).coerceIn(0,text.length)
                    val right = layout?.getLineRight(0)?.plus(totalPaddingLeft)
                    val selectedCursor = if (right != null && event.x >= right) length else spelling.hit(index)
                    expandPreedit()
                    onPreeditCursor(selectedCursor)
                }
                true
            }
            setOnClickListener { if(!listening&&!processing) { expandPreedit(); onPreeditCursor(if(draftCursor<0)0 else (draftCursor+1).coerceAtMost(candidatePreedit.orEmpty().codePointCount(0,candidatePreedit.orEmpty().length))) } }
            setOnLongClickListener { if(!listening&&!processing) { expandPreedit(); onSemanticFeedback(ImeFeedbackIntent.LOCK) };true }
        }
        preeditScroll.apply {
            isFillViewport = true // let the label own taps past the last glyph
            isHorizontalScrollBarEnabled = false
            overScrollMode = View.OVER_SCROLL_NEVER
            addView(preeditLabel, ViewGroup.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
        preeditClear.apply {
            visibility = GONE
            setTextColor(palette.secondaryText)
            tag = "ime-preedit-clear"
            contentDescription = if (english) "Clear pinyin" else "清除编码"
            isClickable = true
            isFocusable = true
            setOnClickListener {
                if (!listening && !processing) {
                    onFeedback()
                    onClearPreedit()
                }
            }
        }
        preeditBar.apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            tag = "ime-preedit-pill"
            minimumHeight = 0
            setPadding(0, 0, 0, 0)
            background = GradientDrawable().apply { cornerRadius = dp(6).toFloat(); setColor(palette.key) }
            elevation = dp(2).toFloat()
            isClickable = true
            visibility = INVISIBLE
            preeditControls?.let { it.visibility = GONE; addView(it, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f)) }
            addView(preeditScroll, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
            addView(preeditClear, LayoutParams(dp(28), LayoutParams.MATCH_PARENT))
        }
        // Independent upper-left extension: never shares candidate-strip width.
        preeditBar.setOnClickListener { if (!listening && !processing) expandPreedit() }
        preeditHeadroom.addView(preeditBar, FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, dp(36), Gravity.BOTTOM or Gravity.START).apply {
            marginStart = dp(2); bottomMargin = 0
        })
        addView(preeditHeadroom, LayoutParams(LayoutParams.MATCH_PARENT, preeditHeadroomPx))
        // Insets exclude everything through the transparent headroom. Keep the
        // editor below that boundary so the card is touchable and flush with the toolbar.
        addView(aiPanelFrame, LayoutParams(LayoutParams.MATCH_PARENT, dp(180)))
        addView(computerPanelFrame, LayoutParams(LayoutParams.MATCH_PARENT, dp(COMPUTER_EXTENSION_HEIGHT_DP)))
        topSlot.addView(liveSuggestionStrip, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT).apply {marginStart=dp(54)})
        topSlot.addView(symbolQuickRow, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        symbolQuickRow.setPadding(dp(12), 0, dp(12), 0)
        symbolQuickRow.setBackgroundColor(palette.surface)
        addView(topSlot, LayoutParams(LayoutParams.MATCH_PARENT, dp(54)))

        compactHeader = header as? ImeKeyboardHeader
        compactHeader?.onAi = { openTool("polish") }
        compactHeader?.onTranslation = { openTool("translation") }
        compactHeader?.onToolbarAction = onToolbarRoute ?: ::openTool
        compactHeader?.onTools = {
            if (!listening && !processing) {
                if (hasSubPanel() || candidateExpanded || currentLayer == ImeKeyboardLayer.SYMBOLS) {
                    closePanels()
                    if (currentLayer == ImeKeyboardLayer.SYMBOLS) onAction(ImeKeyAction.ToggleNumbers)
                } else {
                    compactHeader?.cancelInteractions();cancelT9Delete?.invoke();grid.cancelTouch(); candidateStrip.closeExpanded(); ensureTools(); (toolsPanel.getChildAt(0) as ImeToolPager).openDefaultPage(); toolsPanel.visibility = VISIBLE
                    updateGridAccessibility()
                }
            }
        }
        candidateStrip.visibility = GONE
        topSlot.addView(candidateStrip, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        addView(experimentActions, LayoutParams(LayoutParams.MATCH_PARENT, dp(32)))
        addView(studioControls, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        body.addView(grid, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        body.addView(letterInk, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        body.addView(t9Panel, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        body.addView(experimentHistory, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        candidateStrip.expandedView.delete = { onFeedback(); onAction(ImeKeyAction.Backspace) }
        candidateStrip.expandedView.filter = { source, prefix ->
            val owner = studioOwner
            if (owner != null) owner.filterBoundary(source, prefix) else onLegacyBoundary?.invoke(source, prefix)
        }
        body.addView(studioInkFrame, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        applyKeyInset()
        body.addView(candidateStrip.expandedView, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        body.addView(handControls, FrameLayout.LayoutParams(dp(60), LayoutParams.MATCH_PARENT))
        body.addView(toolsPanel, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        body.clipChildren = false
        body.clipToPadding = false
        preview.visibility = INVISIBLE
        body.addView(preview, FrameLayout.LayoutParams(dp(54), dp(64)))
        body.addView(clearHintBar, FrameLayout.LayoutParams(dp(96), dp(26)).apply { gravity = Gravity.TOP or Gravity.START })
        body.addView(deleteCountBadge, FrameLayout.LayoutParams(dp(96), dp(26)).apply { gravity = Gravity.TOP or Gravity.START })
        addView(body, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        floatingOffset=uxPrefs.getInt("ime_floating_x",50)/100f
        floatingTop=dp(uxPrefs.getInt("ime_floating_y",0))
        setKeyboardForm(ImeKeyboardForm.entries.firstOrNull {it.name==uxPrefs.getString("ime_keyboard_form","Normal")} ?: ImeKeyboardForm.Normal)
    }

    private fun ensureTools() {
        if (toolsPanel.childCount != 0) return
        val tools = ImeToolbarConfig.tools.entries.toList()
        toolsPanel.addView(ImeToolPager(context, palette, tools.size, { index ->
            val (id, title) = tools[index]
            val action = { (onToolbarRoute ?: ::openTool)(id) }
            LinearLayout(context).apply {
                orientation = VERTICAL; gravity = Gravity.CENTER
                elevation = dpf(2f)
                tag = "ime-toolbar-$id"; contentDescription = title; isFocusable = true
                background = semanticTokens.controlBackground(resources.displayMetrics.density)
                val icon = object : View(context) {
                    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
                    override fun onDraw(canvas: Canvas) {
                        paint.color = palette.text
                        val size = minOf(dpf(24f), width.toFloat(), height.toFloat())
                        ImeIcons.tool(canvas, paint, id, width/2f, height/2f, size)
                    }
                }
                addView(icon, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
                addView(label(when (id) { "resize" -> "大小与位置"; "customize" -> "工具栏"; "language" -> title; else -> title.substringBefore(" /") }, semanticTokens.typography.toolSp).apply {
                    setTextColor(semanticTokens.secondaryLabel)
                    if (id == "floating") {
                        setPadding(0,0,0,0)
                        setAutoSizeTextTypeUniformWithConfiguration(6, 12, 1, android.util.TypedValue.COMPLEX_UNIT_DIP)
                    } else ellipsize = android.text.TextUtils.TruncateAt.END
                }, LayoutParams(LayoutParams.MATCH_PARENT, dp(24)))
                setOnClickListener { if (!listening && !processing) { action() } }
            }
        }, uiTrace).also { pager ->
            if (compactHeader != null) pager.attachTabs(topSlot)
        }, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    private fun createVoiceSheet() = ImeVoiceOverlay(context, palette).also {
        uiTrace.record(ImeUiTrace.Event.VIEW_CREATE, 5)
        val cancel = voiceCancelControls ?: checkNotNull(voiceCancel).apply {
            setTextColor(palette.error)
            background = GradientDrawable().apply {
                cornerRadius = dp(18).toFloat()
                setColor(palette.auxiliary)
            }
            setOnClickListener { cancelFallbackVoice() }
        }
        it.addView(cancel, LayoutParams(dp(132), dp(38)).apply { topMargin = dp(4) })
        it.setOnClickListener { if (listening && !holdingVoice) onToolbarVoice() }
        body.addView(it, FrameLayout.LayoutParams(-1, -1))
    }


    private fun emojiBackspace() {
        if (!listening && !processing) onAction(ImeKeyAction.Backspace)
    }

    private fun allowEmojiHistory(): Boolean {
        val ime = context as? OpenLessImeService ?: return false
        return ime.personalizedLearningAllowed() && !ime.isSensitiveField(ime.currentInputEditorInfo)
    }

    internal fun openEmojiPanel() {
        if (listening || processing) return
        grid.cancelTouch(); candidateStrip.closeExpanded()
        body.findViewWithTag<View>("ime-kaomoji-panel")?.let { body.removeView(it) }
        val panel = ImeKaomojiPanel(context, palette, { value -> if (!listening && !processing) onLiteral(value) else false }, close = {
            body.findViewWithTag<View>("ime-kaomoji-panel")?.let { body.removeView(it) }
            topSlot.visibility = VISIBLE
            syncCandidateVisibility()
            updateGridAccessibility()
        }, onBackspace = ::emojiBackspace, allowHistory = ::allowEmojiHistory).apply { tag = "ime-kaomoji-panel" }
        candidateStrip.visibility = GONE
        compactHeader?.visibility = VISIBLE
        body.addView(panel, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        updateGridAccessibility()
    }

    fun applyInteractionPolicy(policy: ImeInteractionPolicy) {
        if (policy == this.policy) return
        grid.cancelTouch()
        this.policy = policy
    }

    // A reused 26-key layout has identical specs across full pinyin, Flypy and Wubi.
    // Use the active selection, not the last local session, for legends.
    private var hintMode: String? = null

    fun renderKeyboard(
        layer: ImeKeyboardLayer,
        language: ImeTypingLanguage,
        letterCase: ImeLetterCase,
        enterLabel: String,
        englishUi: Boolean,
        keyboardChoice: String? = null,
    ) {
        if(layer != currentLayer || language != currentLanguage) cancelInteractions()
        val nextStyle = StyleStamp(palette, localFont.family, resources.configuration.fontScale,
            language, letterCase, enterLabel, englishUi)
        val nextHintMode = keyboardChoice?.takeIf { language == ImeTypingLanguage.PINYIN && (it == "double" || it == "wubi") }
        val styleChanged = styleStamp != nextStyle || hintMode != nextHintMode
        hintMode = nextHintMode
        styleStamp = nextStyle
        english = englishUi
        // A candidate repaint is not a form reset. An explicit saved choice still wins.
        val savedForm = uxPrefs.getString("ime_keyboard_form", null)
        val desiredForm = ImeKeyboardForm.entries.firstOrNull { it.name == savedForm }
        if (desiredForm != null && desiredForm != keyboardForm && !grid.pointerIsActive()) setKeyboardForm(desiredForm)
        val pageVisible=layer==ImeKeyboardLayer.SYMBOLS
        if(pageVisible!=symbolsVisible){symbolsVisible=pageVisible;if(pageVisible){val owner=studioOwner;owner?.symbolLayout("page"){rows->post{if(studioOwner===owner){pageSymbols=rows;paintPageSymbols()}}}};paintPageSymbols()}
        currentLanguage = language
        hardwareBar.setLanguage(language == ImeTypingLanguage.PINYIN)
        currentLetterCase = letterCase
        preeditClear.contentDescription = if (english) "Clear pinyin" else "清除编码"
        currentLayer = layer
        if (localMode == "pinyin9") t9Panel.visibility = if (layer == ImeKeyboardLayer.LETTERS) VISIBLE else GONE
        if (localMode == "handwriting") studioInkFrame.visibility = if (layer == ImeKeyboardLayer.LETTERS) VISIBLE else GONE
        lastEnterLabel = enterLabel
        val baseLayout = if (layer == ImeKeyboardLayer.SYMBOLS) ImeKeyboardLayouts.symbolPage(symbolCategory) else ImeKeyboardLayouts.rows(layer, language, letterCase, enterLabel, !candidatePreedit.isNullOrEmpty())
        val formedLayout = if (layer == ImeKeyboardLayer.LETTERS && keyboardForm == ImeKeyboardForm.Split) splitLayout(baseLayout) else baseLayout
        val layout = if(layer==ImeKeyboardLayer.LETTERS && uxPrefs.getBoolean("ime_number_row",false)) listOf("1234567890".mapIndexed { i,c -> ImeKeySpec("top_number_$i",c.toString(),ImeKeyAction.Text(c.toString())) })+formedLayout else formedLayout
        if (layout != lastLayout) {
            lastLayout = layout
            grid.setKeys(layout, layer == ImeKeyboardLayer.LETTERS)
        } else if (styleChanged) {
            grid.refreshKeyVisuals()
        }
        if (layer != ImeKeyboardLayer.LETTERS) candidateStrip.closeExpanded()
        updateGridAccessibility()
        if (candidates.isEmpty() && candidatePreedit.isNullOrEmpty()) {
            candidateStrip.setEmptyHint("")
        }
    }

    internal val hardwareBar by lazy { HardwareCandidateBar(context) }
    fun setCandidatePagination(loadMore: (() -> Unit)?, source: Any? = null) {
        hardwareBar.loadMore = loadMore?.let { load -> { _ -> load() } }
        candidateStrip.setPagination(loadMore, source)
    }
    fun setRetryableCandidatePagination(loadMore: ((() -> Unit) -> Unit)?, source: Any) {
        hardwareBar.loadMore = loadMore
        candidateStrip.setRetryablePagination(loadMore, source, expandedOnly = studioOwner?.expandedPageOnly == true)
    }

    fun showHardwareEmoji() {
        val popup = ImeKaomojiPanel(context, palette, { value ->
            (!listening && !processing && onLiteral(value)).also { if (it) hardwareBar.dismissAccessory() }
        }, hardwareBar::dismissAccessory, onBackspace = ::emojiBackspace,
            allowHistory = ::allowEmojiHistory).apply { tag = "ime-hardware-emoji" }
        hardwareBar.showAccessory(popup, 240)
    }

    fun restoreHardwareTyping() {
        if (hasSubPanel() || candidateExpanded) closePanels()
        if (preeditExpanded) { preeditExpanded = false; updatePreeditEditing() }
        grid.dismissChoices()
    }

    fun canCollapseKeys() = !hasSubPanel() && !candidateExpanded && !preeditExpanded &&
        currentLayer == ImeKeyboardLayer.LETTERS && !listening && !processing

    fun handleHardwareCandidateKey(keyCode: Int): Boolean =
        !listening && !processing && !coversCandidates() && if (hardwareBar.isShown) hardwareBar.handleKey(keyCode) else candidateStrip.handleHardwareKey(keyCode)

    fun moveHardwarePreedit(delta: Int): Boolean {
        val text = candidatePreedit ?: return false
        val length = text.codePointCount(0, text.length)
        return onPreeditCursor(((if (draftCursor < 0) length else draftCursor) + delta).coerceIn(0, length))
    }

    fun dismissHardwareLayer(): Boolean {
        if (grid.dismissChoices()) return true
        if (candidateExpanded) { candidateStrip.closeExpanded(); return true }
        if (preeditExpanded) { preeditExpanded=false; updatePreeditEditing(); return true }
        if (hasSubPanel()) { closePanels(); return true }
        return false
    }

    /** Priors are valid for exactly one acknowledged composition and layout. */
    internal fun touchFieldIdentity(): Pair<Long,Long> = grid.fieldIdentity()
    internal fun publishTouchPrior(layout: Long, composition: Long, probabilities: Map<String,Float>): Boolean =
        grid.publishPrior(layout,composition,probabilities)
    internal fun touchShadowCounts(): Pair<Long,Long> = grid.shadowCounts()

    private data class CandidateOffer(val items: List<Candidate>, val preedit: String?, val hint: String?, val composition: Any?, val formatted: String?)
    private val candidateMailbox = ImeFrameMailbox<CandidateOffer>(
        { frame -> if (isAttachedToWindow) postOnAnimation { frame() } else frame() },
        { applyCandidates(it.items,it.preedit,it.hint,it.composition,it.formatted) }, uiTrace)
    internal val candidateOfferCount get() = candidateMailbox.offers
    internal val candidateApplyCount get() = candidateMailbox.applies
    private var offeredPreedit: String? = null
    fun submitCandidates(items: List<Candidate>, preedit: String?, statusHint: String? = null, composition: Any? = preedit, displayFrame: Boolean = false, formatted: String? = null) {
        // Revoke old hit priors immediately, even while the display offer waits for VSync.
        if (offeredPreedit != preedit) { offeredPreedit=preedit; grid.acknowledgeComposition() }
        if (displayFrame) {
            // The Service already owns a capacity-one frame; avoid cascading extra VSync delays.
            candidateMailbox.cancel();applyCandidates(items,preedit,statusHint,composition,formatted)
        } else candidateMailbox.offer(CandidateOffer(items,preedit,statusHint,composition,formatted))
    }
    private fun applyCandidates(items: List<Candidate>, preedit: String?, statusHint: String?, composition: Any?, formatted: String?) {
        if (localPanel?.tag == "ime-dictation-standby" && (items.isNotEmpty() || !preedit.isNullOrEmpty())) {
            closePanels()
        }
        if(inputStatus.parent==null) preeditHeadroom.addView(inputStatus,FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT,LayoutParams.WRAP_CONTENT))
        val problem=statusHint?.takeIf{hint->listOf("未知","未完成","不可用","未确认","不再支持","繁忙","失败","未识别","未接收").any{it in hint}}
        // Status is not a candidate. Keep recovery feedback separate from the toolbar.
        clearPreviewActive=false
        inputStatus.text=problem.orEmpty()
        inputStatus.contentDescription=problem
        inputStatus.visibility=if(problem!=null)VISIBLE else GONE
        candidates = items
        // An async reply for an older draft must not erase letters already
        // echoed on DOWN for newer keystrokes. Once the reply catches up
        // (its preedit reaches or passes the echo), the echo is consumed.
        val echo = pendingPinyinEcho
        val reply = preedit.orEmpty()
        // Fresh only while the echo is strictly AHEAD of this reply and
        // extends it (e.g. echo "nihao" vs a stale reply "ni"). A reply
        // that already covers or equals the echo is the decoder catching
        // up; a reply that diverges from the echo is newer truth (e.g.
        // after a backspace the echo must not resurrect deleted letters).
        val echoFresh = echo != null && reply.isNotEmpty() && echo.length > reply.length &&
            echo.startsWith(reply)
        if (!echoFresh) pendingPinyinEcho = null
        candidatePreedit = if (echoFresh) echo else preedit
        spelling = ImePinyinDisplay.from(candidatePreedit.orEmpty(), if (echoFresh) null else formatted)
        hardwareBar.submit(if (preedit.isNullOrEmpty()) "" else spelling.text.ifEmpty { preedit }, items, composition)
        if (allowPinyinShadow() && !preedit.isNullOrEmpty()) grid.publishPinyin(preedit)
        val hasPreedit = !candidatePreedit.isNullOrEmpty()
        if (!hasPreedit) { preeditExpanded = false; updatePreeditEditing() }
        updatePreeditVisibility()
        if (hasPreedit) {
            paintDraft()
            preeditLabel.contentDescription = if (english) "Edit pinyin: ${spelling.text}" else "编辑拼音：${spelling.text}"
            preeditScroll.post {
                if(draftCursor<0)preeditScroll.fullScroll(View.FOCUS_RIGHT)
                else preeditScroll.smoothScrollTo((preeditLabel.paint.measureText(spelling.text.take(spelling.caret(draftCursor)))-preeditScroll.width/2).toInt().coerceAtLeast(0),0)
            }
        }
        val prediction = !hasPreedit && items.isNotEmpty() && items.all {
            it.identity?.source in setOf("actor:prediction", "rime-prediction")
        }
        candidateStrip.composing = hasPreedit
        val canSplit = studioOwner?.supportsBoundaries ?: (currentLanguage == ImeTypingLanguage.PINYIN && onLegacyBoundary != null && statusHint == null)
        candidateStrip.setSingleCharModeAvailable(hasPreedit && canSplit && currentLanguage == ImeTypingLanguage.PINYIN)
        val railDraft = if (canSplit) preedit.orEmpty() else ""
        candidateStrip.expandedView.bind(railDraft, studioOwner?.boundarySpelling(railDraft) ?: railDraft)
        candidateStrip.setPredictionDismiss(if (prediction) ({ onClearPreedit() }) else null)
        candidateStrip.submit(
            items.map { ImeCandidateStrip.Item(it.label, it.select, it.forget,it.identity,
                singleChar = it.identity.contentKey.codePointCount(0, it.identity.contentKey.length) == 1 &&
                    Character.UnicodeScript.of(it.identity.contentKey.codePointAt(0)) == Character.UnicodeScript.HAN) },
            preedit = if (inlinePreeditEnabled()) spelling.text else null,
            emptyHint = "",
            composition = composition,
            displayFrame = true,
        )
        if ((hasPreedit || (localMode == "handwriting" && items.isNotEmpty())) && quickChipVisible) setClipboardSuggestion(null, {}, {})
        syncCandidateVisibility()
        renderKeyboard(currentLayer, currentLanguage, currentLetterCase, lastEnterLabel, english, hintMode)
        candidateStrip.setBlocked(listening || processing)
    }

    private var clearPreviewActive = false
    private val visibleHint = android.graphics.Rect()
    private val sourcePosition = IntArray(2)
    private val hintPosition = IntArray(2)
    private fun clearHit(source: View, x: Float, y: Float): ImeTouchArbiter.ClearHit {
        if (clearHintBar.visibility != VISIBLE || !clearHintBar.isShown || clearHintBar.alpha <= 0f ||
            !clearHintBar.getLocalVisibleRect(visibleHint)) return ImeTouchArbiter.ClearHit.OUTSIDE
        source.getLocationInWindow(sourcePosition)
        clearHintBar.getLocationInWindow(hintPosition)
        val localX = x + sourcePosition[0] - hintPosition[0]
        val localY = y + sourcePosition[1] - hintPosition[1]
        return when {
            !localX.isFinite() || !localY.isFinite() || localX < visibleHint.left || localX >= visibleHint.right ||
                localY < visibleHint.top -> ImeTouchArbiter.ClearHit.OUTSIDE
            localY >= visibleHint.bottom -> ImeTouchArbiter.ClearHit.BELOW
            else -> ImeTouchArbiter.ClearHit.INSIDE
        }
    }
    private fun findDeleteKey(view: View): View? {
        if (view.visibility != VISIBLE) return null
        if (view is KeyCapView && view.spec.action == ImeKeyAction.Backspace) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                val found = findDeleteKey(view.getChildAt(i))
                if (found != null) return found
            }
        }
        return null
    }
    private fun offsetInBody(v: View): Pair<Float, Float> {
        var x = 0f; var y = 0f; var cur: View? = v
        while (cur != null && cur !== body) { x += cur.x; y += cur.y; cur = cur.parent as? View }
        return x to y
    }
    /** Small horizontal bar anchored just above the current backspace key. */
    private fun placeAboveDelete(view: View) {
        if (body.width <= 0 || body.height <= 0) return
        val w = view.layoutParams?.width?.takeIf { it > 0 } ?: dp(96)
        val h = view.layoutParams?.height?.takeIf { it > 0 } ?: dp(26)
        // T9 sits above the still-mounted QWERTY grid. Anchor to the view
        // that owns this stream rather than the first backspace in tree order.
        val key = if (t9DeleteActive) t9Panel.findViewWithTag<View>("ime-t9-delete") else findDeleteKey(body)
        val (kx, ky) = if (key != null) offsetInBody(key) else
            (body.width - w - dp(8)).toFloat() to dp(8).toFloat()
        val kw = key?.width ?: w
        val x = (kx + (kw - w) / 2f).coerceIn(0f, (body.width - w).coerceAtLeast(0).toFloat())
        val y = (ky - h - dp(4)).coerceIn(-body.top.toFloat(), (body.height - h).coerceAtLeast(-body.top).toFloat())
        val lp = view.layoutParams as? FrameLayout.LayoutParams ?: FrameLayout.LayoutParams(w, h)
        lp.width = w; lp.height = h; lp.gravity = Gravity.TOP or Gravity.START
        lp.leftMargin = x.toInt(); lp.topMargin = y.toInt()
        view.layoutParams = lp
        view.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        view.layout(x.toInt(), y.toInt(), x.toInt() + w, y.toInt() + h)
    }
    private fun showClearHint(armed: Boolean) {
        if (armed) onSemanticFeedback(ImeFeedbackIntent.DANGER)
        clearPreviewActive = armed
        val text = if (armed && !candidatePreedit.isNullOrEmpty()) "清除编码" else "清空全部文字"
        clearHintBar.text = text
        clearHintBar.contentDescription = text
        clearHintBar.background = GradientDrawable().apply {
            cornerRadius = dp(4).toFloat(); setColor(if (armed) palette.error else palette.accent)
        }
        clearHintBar.setTextColor(Color.WHITE)
        deleteCountBadge.visibility = GONE
        clearHintBar.visibility = VISIBLE
        placeAboveDelete(clearHintBar)
    }
    private fun showClearPreview() { showClearHint(true) }
    private fun showDeleteCount(steps: Int) {
        clearPreviewActive = false
        clearHintBar.visibility = GONE
        val text = if (english) "Delete $steps" else "删除 $steps 字"
        deleteCountBadge.text = text
        deleteCountBadge.contentDescription = text
        deleteCountBadge.visibility = VISIBLE
        placeAboveDelete(deleteCountBadge)
    }
    private fun hideDeleteCount() { deleteCountBadge.visibility = GONE }
    private fun hideClearPreview() {
        clearPreviewActive = false
        clearHintBar.visibility = GONE
        deleteCountBadge.visibility = GONE
    }

    private var quickChipVisible=false
    private var chipRevision = 0L
    // The full-width strip sits above the header. A header chip must own the row
    // even if a late prediction or audio frame causes a repaint.
    private fun mathRows() = candidates.firstOrNull()?.identity?.source == "actor:math"
    internal val choosingText: Boolean get() = !candidatePreedit.isNullOrEmpty() ||
        (candidateStrip.visibility == VISIBLE && candidates.isNotEmpty() && !quickChipVisible)

    private fun syncCandidateVisibility() {
        val math = mathRows()
        val strip = if (quickChipVisible) compactHeader == null else candidates.isNotEmpty() || !candidatePreedit.isNullOrEmpty()
        val showMath = math && !hasSubPanel() && currentLayer != ImeKeyboardLayer.LETTERS
        symbolQuickRow.visibility = if (symbolsVisible && !hasSubPanel() && compactHeader?.equationVisible != true && compactHeader?.urgentVisible != true && !math) VISIBLE else GONE
        // The symbol page owns the whole top strip; the emoji panel keeps the
        // shared logo as a second exit route alongside its own back button.
        compactHeader?.setTopLeftHidden(symbolQuickRow.visibility == VISIBLE)
        liveSuggestionStrip.visibility = if (liveSuggestionStrip.childCount > 0 && !quickChipVisible && !math) VISIBLE else GONE
        candidateStrip.visibility = if ((!coversCandidates() || showMath) && strip) VISIBLE else GONE
        compactHeader?.setPanelExpanded(hasReplacingPanel() || candidateExpanded || currentLayer == ImeKeyboardLayer.SYMBOLS,
            allowChip = !hasReplacingPanel() && !candidateExpanded)
        compactHeader?.setCandidatesActive(candidates.isNotEmpty() || !candidatePreedit.isNullOrEmpty())
    }
    fun setClipboardSuggestion(label: String?, onPaste: () -> Unit, onDismiss: () -> Unit, equation: String? = null, urgent: Boolean = false) {
        val revision = ++chipRevision
        val visible = label?.takeIf { it.isNotBlank() && candidatePreedit.isNullOrEmpty() &&
            !(localMode == "handwriting" && candidates.isNotEmpty()) }
        quickChipVisible = visible != null
        if (compactHeader != null) compactHeader?.setClipboardCapsule(visible, equation, urgent) {
            if (revision != chipRevision) return@setClipboardCapsule
            setClipboardSuggestion(null, {}, {})
            onPaste()
        }
        else candidateStrip.setQuickChip(visible, onPaste, onDismiss)
        syncCandidateVisibility()
    }

    private data class VoiceRenderState(val message: String, val recording: Boolean, val busy: Boolean,
        val cancellable: Boolean, val error: Boolean, val holding: Boolean, val cancelled: Boolean, val english: Boolean,
        val target: ImeVoiceSlide.Target)
    private var voiceRenderState: VoiceRenderState? = null
    fun renderVoice(message: String, recording: Boolean, busy: Boolean, level: Float? = null, cancellable: Boolean = recording || busy, error: Boolean = voiceErrorActive) {
        val previous = voiceRenderState
        // Check scalars before allocating a structural snapshot on volume frames.
        if (previous != null && previous.message == message && previous.recording == recording &&
            previous.busy == busy && previous.cancellable == cancellable && previous.error == error &&
            previous.holding == holdingVoice && previous.cancelled == voiceCancelled && previous.english == english && previous.target == voiceSlide.target) {
            if (level != null && recording) voiceSheet.waveform.push(if (level.isFinite()) level.coerceIn(0f, 1f) else 0f)
            return
        }
        voiceRenderState = VoiceRenderState(message, recording, busy, cancellable, error, holdingVoice, voiceCancelled, english, voiceSlide.target)
        val wasBlocked = listening || processing
        if (listening != recording || processing != busy) revokeVoiceCancel()
        listening = recording
        processing = busy
        if (wasBlocked != (recording || busy)) {
            preeditControls?.cancelInteractions()
            updatePreeditVisibility()
            // Keep the tool send button consistent with the click guard: a
            // voice-busy transition must repaint its disabled state/reason.
            // Only busy/blocked flags cross over; no draft text is read.
            toolEditor?.renderBusyState(studioOwner?.blocked != false, listening || processing, toolAiBusy)
            computerStrip?.refreshState()
        }
        lastVoiceMessage = message
        val showVoice = holdingVoice || recording || busy
        voiceErrorActive = error
        voiceErrors.update(message.takeIf { error && !showVoice })
        if (recording || busy) toolsPanel.visibility = GONE
        if (showVoice || voiceSheetLazy.isInitialized()) {
            if (showVoice && voiceSheet.visibility != VISIBLE) voiceSheet.bringToFront()
            voiceSheet.render(if (error) "" else message, recording, busy, level, english, voiceSlide.target.takeIf { holdingVoice })
        }
        if (!recording && !busy) voiceCancelSent = false
        renderVoiceCancel(cancellable)
        candidateStrip.setBlocked(recording || busy)
        updateGridAccessibility()
    }



    private fun renderVoiceCancel(cancellable: Boolean) {
        val title = if (english) "Cancel" else "取消"
        val enabled = (listening || processing) && cancellable && !voiceCancelSent
        voiceCancel?.apply {
            isEnabled = enabled
            alpha = if (enabled) 1f else 0.4f
            text = title
            setOnClickListener { cancelFallbackVoice() }
        }
        val slot = voiceCancelControls ?: return
        // Audio frames must not interrupt an in-progress press. A replacement,
        // however, must disarm both the pending gesture and the old callback.
        val current = voiceCancelModel
        if (current != null && current.label == title && current.enabled == enabled) return
        revokeVoiceCancel()
        val model = ImeControlContent.VoiceCancel(title, enabled, ::cancelTypingVoice)
        voiceCancelModel = model
        slot.render(model)
    }

    private fun revokeVoiceCancel() {
        if (voiceCancelModel == null) return
        voiceCancelModel = null
        voiceCancelControls?.cancelInteractions()
    }

    private fun cancelTypingVoice(model: ImeControlContent.VoiceCancel) {
        if (model !== voiceCancelModel || voiceSheet.visibility != VISIBLE) return
        voiceCancelSent = true
        renderVoiceCancel(false)
        val held = holdingVoice
        grid.cancelTouch()
        if (!held) onVoiceEnd(true)
    }

    private fun cancelFallbackVoice() {
        if (voiceSheet.visibility != VISIBLE || voiceCancel?.isEnabled != true) return
        voiceCancelSent = true
        renderVoiceCancel(false)
        val held = holdingVoice
        grid.cancelTouch()
        if (!held) onVoiceEnd(true)
    }

    private fun refreshHeldVoice() {
        // A local hint refresh cannot create a new host-owned cancel grant.
        val allowed = if (voiceCancelControls == null) listening || processing else voiceCancelModel?.enabled == true
        renderVoice(lastVoiceMessage, listening, processing, cancellable = allowed)
    }

    fun cancelInteractions(reason: ImeUiTrace.CancelReason = ImeUiTrace.CancelReason.EXPLICIT) {
        studioOwner?.invalidateTouchLayout()
        sideGesture.cancel()
        compactHeader?.cancelInteractions()
        cancelSpace?.invoke()
        finishVoiceSlide(true)
        cancelT9Delete?.invoke()
        languageModeCancels.values.forEach { it() }
        dismissKeyboardModePopup()
        grid.cancelTouch(reason)
        voiceRenderState = null
        revokeVoiceCancel()
        grid.invalidateActions()
        preeditControls?.cancelInteractions()
        candidateStrip.cancelInteractions(reason)
    }

    fun closeTransientUi() {
        closePanels()
        voiceRenderState = null
        revokeVoiceCancel()
        candidateStrip.cancelInteractions()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        // Can be called from View's constructor before the grid is initialized.
        if (visibility != VISIBLE && childCount > 0) cancelInteractions(ImeUiTrace.CancelReason.HIDDEN)
    }
    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        if (visibility != VISIBLE) { cancelSpace?.invoke(); sideGesture.cancel();compactHeader?.cancelInteractions(); cancelT9Delete?.invoke(); languageModeCancels.values.forEach { it() }; grid.cancelTouch() }
    }

    private fun updateGridAccessibility() {
        // A nested panel replaces the symbol shortcuts, but keeps the shared back arrow.
        val nested = hasReplacingPanel() || candidateExpanded
        topSlot.findViewWithTag<View>("ime-tools-tabs")?.visibility = toolsPanel.visibility
        compactHeader?.setPanelExpanded(nested || currentLayer == ImeKeyboardLayer.SYMBOLS, allowChip = !nested)
        updatePreeditVisibility()
        compactHeader?.visibility = if (preeditExpanded && preeditBar.visibility == VISIBLE) INVISIBLE else VISIBLE
        if (!isFloatingForm) { val bg = keyboardBackgroundCached(); if (background !== bg) background = bg }
        syncCandidateVisibility()
        val coversKeys = toolsPanel.visibility==VISIBLE || (localPanel!=null && localPanel !is ImeDockedPositionEditor) || body.findViewWithTag<View>("ime-kaomoji-panel")!=null || studioInkFrame.visibility==VISIBLE || experimentHistory.visibility==VISIBLE
        // Never leave key pixels behind a scrollable replacement page. INVISIBLE
        // preserves geometry, unlike GONE, and the body supplies an opaque fallback.
        val hidden = candidateExpanded || coversKeys || localPanel is ImeDockedPositionEditor || holdingVoice || listening || processing
        val replacement = candidateExpanded || coversKeys
        body.setBackgroundColor(if (replacement || t9Panel.visibility == VISIBLE) palette.surface else Color.TRANSPARENT)
        // Voice hold still owns its original pointer stream; its opaque voice
        // sheet covers keys without cancelling that stream via visibility.
        grid.visibility = if (replacement || t9Panel.visibility == VISIBLE) INVISIBLE else VISIBLE
        t9Panel.alpha = if (replacement) 0f else 1f
        t9Panel.importantForAccessibility = if (hidden) IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS else IMPORTANT_FOR_ACCESSIBILITY_AUTO
        letterInk.visibility = if (replacement) INVISIBLE else VISIBLE
        if (hidden) preview.visibility=INVISIBLE
        grid.updateBlocked(hidden)
        grid.importantForAccessibility = if (hidden) {
            IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        } else IMPORTANT_FOR_ACCESSIBILITY_AUTO
    }

    private fun label(value: String, size: Float): TextView = object : TextView(context) {
        override fun onDraw(canvas: Canvas) {
            if (!ImeKeyGeometry.drawPunctuation(this, canvas)) super.onDraw(canvas)
        }
    }.apply {
        text = value
        textSize = size
        typeface=displayTypeface()
        gravity = Gravity.CENTER
        setTextColor(palette.text)
        includeFontPadding = false
        maxLines = 1
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private fun dpf(value: Float) = value * resources.displayMetrics.density

    /** Backspace trims the echo tail synchronously, mirroring the actor. */
    internal fun echoBackspace() {
        val echo = pendingPinyinEcho ?: return
        val base = candidatePreedit.orEmpty()
        if (!echo.startsWith(base) || base.isEmpty()) { pendingPinyinEcho = null; return }
        val trimmed = base.dropLast(1)
        pendingPinyinEcho = trimmed.ifEmpty { null }
        candidatePreedit = trimmed.ifEmpty { null }
        spelling = ImePinyinDisplay.from(trimmed, null)
        paintDraft()
        updatePreeditVisibility()
    }

    private inner class PreviewBubble(context: Context) : View(context) {
        private var glyph: String = ""
        private var accentHighlight: Boolean = false
        private val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG)
        private val borderPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
        }
        private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textAlign = Paint.Align.CENTER
            typeface = Typeface.DEFAULT_BOLD
        }
        private val rect = RectF()
        private val outline = Path()

        init {
            isClickable = false
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            elevation = 20f
        }

        fun show(value: String, accented: Boolean) {
            glyph = value
            accentHighlight = accented
            invalidate()
        }

        override fun onDraw(canvas: Canvas) {
            val scale = (this@ImeTypingPanel.width / 1080f).coerceAtLeast(0.1f)
            val pad = 0.5f
            val radius: Float
            if (accentHighlight) {
                // Swipe-up preview: clean horizontal rectangle matching long-press choiceBubble style (single item).
                val boxHeight = minOf(92f * scale, height - 2f * pad).coerceAtLeast(1f)
                val bottom = (height - 40f * scale).coerceAtMost(height - pad).coerceAtLeast(pad + boxHeight)
                rect.set(pad, bottom - boxHeight, width - pad, bottom)
                radius = dpf(11f)
            } else {
                // Key-press preview: white, slightly tall near-square box with the display glyph.
                val boxWidth = minOf(128f * scale, width - 2f * pad).coerceAtLeast(1f)
                val boxHeight = minOf(140f * scale, height - 2f * pad).coerceAtLeast(1f)
                val cx = width / 2f
                rect.set(cx - boxWidth / 2f, pad, cx + boxWidth / 2f, pad + boxHeight)
                radius = kotlin.math.round(18f * scale)
            }
            outline.reset()
            outline.addRoundRect(rect, radius, radius, Path.Direction.CW)
            bgPaint.color = if (accentHighlight) palette.accent else Color.WHITE
            canvas.drawPath(outline, bgPaint)
            borderPaint.color = if (accentHighlight) palette.separator else 0x1F000000
            borderPaint.strokeWidth = 1f
            if (!accentHighlight) canvas.drawPath(outline, borderPaint)

            textPaint.typeface=displayTypeface()
            textPaint.color = if (accentHighlight) palette.surface else 0xFF111111.toInt()
            textPaint.textSize = when {
                glyph.length > 1 -> 44f
                glyph.firstOrNull()?.isLowerCase() == true -> 82f
                glyph.firstOrNull()?.isDigit() == true -> 70f
                else -> 78f
            } * scale
            val fm = textPaint.fontMetrics
            val baseline = rect.centerY() - (fm.ascent + fm.descent) / 2f
            canvas.drawText(glyph, rect.centerX(), baseline, textPaint)
        }
    }

    /** Canvas-drawn keycap extending TextView for accessibility and exact glyph centering. */
    private inner class KeyCapView(context: Context, var spec: ImeKeySpec) : TextView(context) {
        var cursorSlideActive = false
            set(value) {
                if (field != value) {
                    field = value
                    invalidate()
                }
            }
        var activeOverride: String? = null
            set(value) {
                if (field != value) {
                    field = value
                    invalidate()
                }
            }

        private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
        private val shadowPaint = Paint(Paint.ANTI_ALIAS_FLAG)
        private val borderPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = 1f }
        private val primaryPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textAlign = Paint.Align.CENTER
        }
        private val secondaryPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textAlign = Paint.Align.RIGHT
        }
        private val iconPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }
        private val rect = RectF()
        var letter = '\u0000'
        var zeroX = 0f; var zeroY = 0f; var unitX = 0f; var unitY = 0f
        fun normalizeFor(ch: Char?) {
            val i = if (ch == null) -1 else "qwertyuiopasdfghjklzxcvbnm".indexOf(ch)
            if (i < 0 || width <= 0 || height <= 0) { letter = '\u0000'; return }
            letter = ch!!
            unitX = .1f / width; unitY = .33f / height
            zeroX = (if (i < 10) .05f + i*.1f else if (i < 19) .10f + (i-10)*.1f else .20f + (i-19)*.1f) - (left+width/2f)*unitX
            zeroY = (if (i < 10) .17f else if (i < 19) .50f else .83f) - (top+height/2f)*unitY
        }
        private val path = Path()
        private val metrics = Paint.FontMetrics()
        private var visualRevision = 0L
        private var fittedRevision = -1L
        private var fittedWidth = -1
        private var fittedHeight = -1
        private var fittedText = ""
        private var fittedSecondary: String? = null
        private val glyphBounds = android.graphics.Rect()
        private var primaryXOffset = 0f
        private var primaryBaseline = 0f
        private var secondaryBaseline = 0f
        private var badgeMainWidth = 0f
        private var badgeTotalWidth = 0f
        private fun needsFit(text: String, secondary: String? = null): Boolean {
            val miss = fittedRevision != visualRevision || fittedWidth != width || fittedHeight != height ||
                fittedText != text || fittedSecondary != secondary
            uiTrace.record(if (miss) ImeUiTrace.Event.MEASURE_MISS else ImeUiTrace.Event.MEASURE_HIT)
            return miss
        }
        private fun markFit(text: String, secondary: String? = null) {
            fittedRevision = visualRevision; fittedWidth = width; fittedHeight = height
            fittedText = text; fittedSecondary = secondary
        }

        init {
            uiTrace.record(ImeUiTrace.Event.VIEW_CREATE)
            setWillNotDraw(false)
            isFocusable = true
            isClickable = true
            gravity = Gravity.CENTER
            includeFontPadding = false
            maxLines = 1
            syncMetadata()
        }

        fun updateSpec(next: ImeKeySpec) {
            if (spec == next) return
            spec = next
            activeOverride = null
            syncMetadata()
            invalidate()
        }

        private fun codeHint(): String? {
            if (spec.id.startsWith("t9-")) return spec.secondary
            return ImeKeyLabels.codeHint(spec, currentLanguage, currentLayer, hintMode)
        }

        fun syncMetadata() {
            uiTrace.record(ImeUiTrace.Event.MEASURE_INVALIDATE)
            visualRevision++
            tag = "ime-key-${spec.id}"
            text = when {
                spec.action == ImeKeyAction.Space && !english -> "空格"
                else -> spec.label
            }
            contentDescription = codeHint()?.let { "${spec.label} $it" } ?: accessibilityLabel(spec)
            isLongClickable = spec.action is ImeKeyAction.Text && spec.secondary != null
        }

        override fun onInitializeAccessibilityNodeInfo(info: android.view.accessibility.AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(info)
            if (isLongClickable && isShown && !listening && !processing) {
                info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction(
                    android.view.accessibility.AccessibilityNodeInfo.ACTION_LONG_CLICK,
                    if (spec.id.startsWith("t9-")) "输入 ${spec.secondary}"
                    else if (english) "Show alternate characters" else "显示副字符备选"))
            }
        }

        override fun performLongClick(): Boolean {
            if (!spec.id.startsWith("t9-")) return grid.openAccessibleChoices(this)
            val digit = spec.secondary ?: return false
            if (isAttachedToWindow && isShown && !listening && !processing && physicalPointerCount <= 1) {
                onAction(ImeKeyAction.Text(digit, literalDecimal = true))
            }
            return true // View consumes the following up without a phonetic click.
        }

        override fun setPressed(pressed: Boolean) {
            val changed = isPressed != pressed
            super.setPressed(pressed)
            if (changed) {
                transientState.pressedKey = if (pressed) spec.id else null
                uiTrace.record(ImeUiTrace.Event.PRESSED, if (pressed) 1 else 0)
                invalidate()
            }
        }

        override fun onDraw(canvas: Canvas) {
            val w = width.toFloat()
            val h = height.toFloat()
            if (w <= 0f || h <= 0f) return

            val categoryIndex = spec.id.removePrefix("symbol_category_").toIntOrNull()
            if (spec.id.startsWith("symbol_category_") && categoryIndex != null) {
                val active = ImeKeyboardLayouts.symbolCategories.getOrNull(categoryIndex) == symbolCategory
                if (active) {
                    fillPaint.color = (palette.accent and 0x00ffffff) or 0x22000000
                    canvas.drawCircle(w/2f, h/2f, minOf(w,h)*.46f, fillPaint)
                }
                primaryPaint.color = if (active) palette.accent else palette.secondaryText
                primaryPaint.textAlign = Paint.Align.CENTER
                if (needsFit(spec.label)) {
                    primaryPaint.typeface = displayTypeface()
                    primaryPaint.textSize = minOf(w*.48f, h*.48f)
                    primaryPaint.getFontMetrics(metrics)
                    primaryBaseline = h/2f - (metrics.ascent + metrics.descent)/2f
                    markFit(spec.label)
                }
                canvas.drawText(spec.label, w/2f, primaryBaseline, primaryPaint)
                return
            }
            val isReturnToLetters = spec.id == "mode_numbers" && currentLayer != ImeKeyboardLayer.LETTERS
            val isEnter = isReturnToLetters || (spec.action == ImeKeyAction.Enter && spec.label.lowercase() !in setOf("换行", "回车", "return", "enter", "↵"))
            val isFunction = spec.auxiliary || spec.action == ImeKeyAction.Enter
            val isShiftActive = spec.action == ImeKeyAction.Shift && spec.shiftCase != ImeLetterCase.LOWER
            val designScale = minOf(grid.width / 1080f, grid.height / 628f).coerceAtLeast(0.1f)
            val numeric = currentLayer == ImeKeyboardLayer.NUMBERS
            // The four numeric rail operators share one merged frame painted by KeyGrid.
            val mergedRail = numeric && spec.id in numericRailIds
            val radius = if (numeric) dpf(5.5f) else palette.keyRadius(grid.width.toFloat(), grid.height.toFloat())
            val shadowHeight = if (numeric) dpf(1f) else 3f
            // Inset only the paint, not the hit boxes or accessibility focus targets.
            val insetX = if (numeric) minOf(dpf(2f), w * .08f) else 0f
            val insetY = if (numeric) minOf(dpf(1.5f), h * .08f) else 0f

            if (mergedRail) {
                rect.set(0f, 0f, w, h)
            } else {
                shadowPaint.color = palette.shadow(isFunction, isEnter && !numeric)
                rect.set(insetX, insetY + shadowHeight, w - insetX, h - insetY)
                canvas.drawRoundRect(rect, radius, radius, shadowPaint)

                val normalColor = when {
                    numeric -> when {
                        isEnter -> if (palette.dark) 0xff54565a.toInt() else 0xffc4c8cf.toInt()
                        isFunction || spec.action == ImeKeyAction.Space -> palette.auxiliary
                        else -> palette.key
                    }
                    isEnter -> palette.accent
                    isShiftActive -> palette.key
                    isFunction -> palette.auxiliary
                    else -> palette.key
                }
                fillPaint.color = when {
                    isPressed && (isEnter || isFunction) -> palette.key
                    isPressed -> palette.pressed
                    else -> normalColor
                }
                rect.set(insetX, insetY, w - insetX, (h - insetY - shadowHeight).coerceAtLeast(insetY + 1f))
                canvas.drawRoundRect(rect, radius, radius, fillPaint)
                borderPaint.color = palette.border(isFunction && !isEnter)
                rect.inset(0.5f, 0.5f)
                canvas.drawRoundRect(rect, radius, radius, borderPaint)
            }

            val cx = w / 2f
            val cy = rect.centerY()

            if (spec.id == "t9-system") {
                iconPaint.color = palette.text
                iconPaint.style = Paint.Style.STROKE
                iconPaint.strokeWidth = dpf(1.5f)
                val r = minOf(w, h) * .18f
                canvas.drawCircle(cx, cy, r, iconPaint)
                rect.set(cx - r * .45f, cy - r * .92f, cx + r * .45f, cy + r * .92f)
                canvas.drawOval(rect, iconPaint)
                canvas.drawLine(cx - r * .92f, cy, cx + r * .92f, cy, iconPaint)
                return
            }
            if (spec.id == "numeric_emoji") {
                iconPaint.color = palette.text
                ImeIcons.smile(canvas, iconPaint, cx, cy, minOf(w,h)*.55f)
                return
            }
            when (spec.action) {
                ImeKeyAction.Backspace -> {
                    drawBackspaceIcon(canvas, cx, cy, minOf(w, h) * if (numeric) .82f else 1f)
                    return
                }
                ImeKeyAction.Shift -> {
                    drawShiftIcon(canvas, cx, cy, minOf(w, h))
                    return
                }
                ImeKeyAction.Language -> {
                    drawLanguageBadge(canvas, cx, cy, w, h)
                    return
                }
                ImeKeyAction.Space -> if (!spec.id.startsWith("t9-") && currentLayer != ImeKeyboardLayer.NUMBERS && !cursorSlideActive && activeOverride == null) {
                    iconPaint.color = palette.secondaryText
                    ImeIcons.microphone(canvas, iconPaint, cx, cy, minOf(w * .16f, h * .34f))
                    return
                }
                else -> Unit
            }

            // Number-mode keys show the unified "123" label (spec.label), not
            // the numbers glyph — same identifier on every surface.
            val functionIcon = when (spec.id) {
                "language" -> "language"
                else -> null
            }
            if (functionIcon != null && spec.auxiliary && !numeric) {
                iconPaint.color = palette.text
                ImeIcons.tool(canvas, iconPaint, functionIcon, cx, cy, minOf(w, h) * .52f)
                return
            }
            val displayText = when {
                cursorSlideActive && spec.action == ImeKeyAction.Space -> if (english) "◀ Cursor ▶" else "◀ 移动光标 ▶"
                activeOverride != null -> activeOverride!!
                spec.action == ImeKeyAction.Space -> if (currentLayer == ImeKeyboardLayer.NUMBERS || spec.id.startsWith("t9-")) "空格" else "♩"
                else -> spec.label
            }

            // The T9 分词 key keeps its digit-1 semantic for long-press/swipe
            // only; no '1' corner badge is painted on its face. Digits 2-9 and
            // 0 remain visible on their own keys as the T9 digit reference.
            val secondary = if (spec.id.startsWith("t9-") && spec.secondary == "1") null else codeHint() ?: if (activeOverride == null && uxPrefs.getBoolean("ime_secondary_preview", OpenLessAndroidPreferences.DEFAULT_SECONDARY_KEY_LABELS))
                ImeKeyLabels.secondary(spec, uxPrefs.getBoolean("ime_number_row", false)) else null
            if (secondary != null && h >= dpf(28f)) {
                secondaryPaint.color = palette.secondaryLabel
                secondaryPaint.textSize = 28f * designScale
                if (secondary.length > 2) {
                    val available = (w - dpf(6f)).coerceAtLeast(1f)
                    val measured = secondaryPaint.measureText(secondary)
                    if (measured > available) secondaryPaint.textSize *= available / measured
                }
                if (fittedRevision != visualRevision || fittedWidth != width || fittedHeight != height ||
                    fittedText != displayText || fittedSecondary != secondary) {
                    secondaryPaint.typeface = displayTypeface()
                    secondaryPaint.getFontMetrics(metrics)
                    secondaryBaseline = dpf(2.8f) - metrics.ascent
                }
                canvas.drawText(secondary, w - dpf(4.5f), secondaryBaseline, secondaryPaint)
            }

            primaryPaint.color = when {
                isEnter && !numeric && !isPressed -> if (palette.dark) Color.BLACK else Color.WHITE
                spec.action == ImeKeyAction.Space -> if (cursorSlideActive) palette.accent else palette.secondaryText
                else -> palette.text
            }
            if (needsFit(displayText, secondary)) {
            primaryPaint.typeface = displayTypeface()
            secondaryPaint.typeface = displayTypeface()
            val isSingleChar = displayText.length == 1 && !spec.auxiliary && spec.action !is ImeKeyAction.Space
            // Font task: user key-font-size (ime_key_font_size 20/22/24/26,
            // default 22 = 1.0) scales the primary glyph only; the secondary
            // badge above keeps its designScale sizing (角标定位不动). Small-
            // cap guard: cap at 52% of cap height; the width fit below remains.
            val fontScale = ImeKeyGeometry.keyFontScale(uxPrefs.getInt("ime_key_font_size", 22))
            val baseSize = when {
                numeric -> minOf(dpf(if (isSingleChar) 17f else 13f), h * .40f)
                isSingleChar -> 56f * designScale
                else -> 44f * designScale
            }.let { (if (numeric) it else it * fontScale).coerceAtMost(h * .52f) }.coerceAtLeast(dpf(10.5f))
            primaryPaint.textSize = baseSize

            // Fit-to-width with no hard floor above fit size, so multi-char
            // labels (e.g. "123") shrink instead of being clipped at the cap edge.
            val maxTextWidth = (w - 2 * insetX - dpf(8f)).coerceAtLeast(dpf(10f))
            val measured = primaryPaint.measureText(displayText)
            if (measured > maxTextWidth && measured > 0f) {
                primaryPaint.textSize = baseSize * (maxTextWidth / measured)
            }

            primaryPaint.getFontMetrics(metrics)
            primaryPaint.textAlign = Paint.Align.CENTER
            val opticalShift = if (secondary != null) dpf(2.2f) else 0f
            primaryBaseline = cy + opticalShift - (metrics.ascent + metrics.descent) / 2f
            primaryXOffset = 0f
            if (displayText == "，" || displayText == "。") {
                // CJK punctuation is drawn in one corner of its full-width advance.
                // Align the visible ink, not the advance or the common font baseline.
                primaryPaint.textAlign = Paint.Align.LEFT
                primaryPaint.getTextBounds(displayText, 0, displayText.length, glyphBounds)
                if (!glyphBounds.isEmpty) {
                    primaryXOffset = ImeKeyGeometry.inkOrigin(width, glyphBounds.left, glyphBounds.right) - cx
                    primaryBaseline = ImeKeyGeometry.punctuationBaseline(height, glyphBounds.top, glyphBounds.bottom, dpf(1f))
                } else primaryPaint.textAlign = Paint.Align.CENTER
            }
            markFit(displayText, secondary)
            }
            canvas.drawText(displayText, cx + primaryXOffset, primaryBaseline, primaryPaint)
        }

        private fun drawBackspaceIcon(canvas: Canvas, cx: Float, cy: Float, side: Float) {
            val scale = (side * 0.22f).coerceIn(dpf(7f), dpf(11.5f))
            iconPaint.color = palette.text
            iconPaint.style = Paint.Style.STROKE
            iconPaint.strokeWidth = dpf(1.8f)
            path.reset()
            path.moveTo(cx - scale * 1.15f, cy)
            path.lineTo(cx - scale * 0.45f, cy - scale * 0.78f)
            path.lineTo(cx + scale * 1.15f, cy - scale * 0.78f)
            path.lineTo(cx + scale * 1.15f, cy + scale * 0.78f)
            path.lineTo(cx - scale * 0.45f, cy + scale * 0.78f)
            path.close()
            canvas.drawPath(path, iconPaint)

            val xOff = scale * 0.34f
            val xCenter = cx + scale * 0.30f
            canvas.drawLine(xCenter - xOff, cy - xOff, xCenter + xOff, cy + xOff, iconPaint)
            canvas.drawLine(xCenter + xOff, cy - xOff, xCenter - xOff, cy + xOff, iconPaint)
        }

        private fun drawShiftIcon(canvas: Canvas, cx: Float, cy: Float, side: Float) {
            val s = (side * 0.21f).coerceIn(dpf(7f), dpf(11f))
            val filled = spec.shiftCase != ImeLetterCase.LOWER
            val caps = spec.shiftCase == ImeLetterCase.CAPS_LOCK
            val yOffset = if (caps) -dpf(1.8f) else 0f
            val center = cy + yOffset
            path.reset()
            path.moveTo(cx, center - s * 1.05f)
            path.lineTo(cx + s * 1.05f, center + s * 0.05f)
            path.lineTo(cx + s * 0.48f, center + s * 0.05f)
            path.lineTo(cx + s * 0.48f, center + s * 0.88f)
            path.lineTo(cx - s * 0.48f, center + s * 0.88f)
            path.lineTo(cx - s * 0.48f, center + s * 0.05f)
            path.lineTo(cx - s * 1.05f, center + s * 0.05f)
            path.close()
            iconPaint.color = if (filled) palette.accent else palette.text
            iconPaint.style = if (filled) Paint.Style.FILL_AND_STROKE else Paint.Style.STROKE
            iconPaint.strokeWidth = dpf(1.7f)
            canvas.drawPath(path, iconPaint)
            if (caps) {
                iconPaint.style = Paint.Style.STROKE
                iconPaint.strokeWidth = dpf(2.2f)
                canvas.drawLine(cx - s * 0.65f, center + s * 1.32f, cx + s * 0.65f, center + s * 1.32f, iconPaint)
            }
        }

        private fun drawLanguageBadge(canvas: Canvas, cx: Float, cy: Float, w: Float, h: Float) {
            val pinyin = currentLanguage == ImeTypingLanguage.PINYIN
            val main = if (pinyin) "中" else "英"
            val sub = if (pinyin) "/英" else "/中"
            val mainSize = minOf(dpf(15.5f), h * 0.36f, w * 0.36f).coerceAtLeast(dpf(10.5f))
            val subSize = (mainSize * 0.72f).coerceAtLeast(dpf(8.5f))

            primaryPaint.textAlign = Paint.Align.LEFT
            primaryPaint.color = palette.text
            secondaryPaint.textAlign = Paint.Align.LEFT
            secondaryPaint.alpha = 255
            secondaryPaint.color = palette.secondaryText
            if (needsFit(main, sub)) {
                primaryPaint.typeface = displayTypeface(true)
                primaryPaint.textSize = mainSize
                secondaryPaint.typeface = displayTypeface()
                secondaryPaint.textSize = subSize
                badgeMainWidth = primaryPaint.measureText(main)
                badgeTotalWidth = badgeMainWidth + secondaryPaint.measureText(sub)
                primaryPaint.getFontMetrics(metrics)
                primaryBaseline = cy - (metrics.ascent + metrics.descent) / 2f
                markFit(main, sub)
            }
            val startX = cx - badgeTotalWidth / 2f
            canvas.drawText(main, startX, primaryBaseline, primaryPaint)
            canvas.drawText(sub, startX + badgeMainWidth, primaryBaseline, secondaryPaint)

            primaryPaint.textAlign = Paint.Align.CENTER
            secondaryPaint.textAlign = Paint.Align.RIGHT
        }

    }

    private fun accessibilityLabel(spec: ImeKeySpec): String = if (spec.id.startsWith("symbol_category_")) {
        "符号分类：" + ImeKeyboardLayouts.symbolCategories.getOrNull(spec.id.removePrefix("symbol_category_").toIntOrNull() ?: -1).orEmpty()
    } else when (spec.action) {
        ImeKeyAction.Backspace -> if (english) "Backspace" else "退格"
        ImeKeyAction.Shift -> if (spec.label == "⇪") {
            if (english) "Caps lock" else "大写锁定"
        } else if (english) "Shift" else "大小写"
        ImeKeyAction.Space -> if (english) "Space, hold to speak" else "空格，按住说话"
        ImeKeyAction.Language -> if (english) "Switch language; long-press for keyboard mode and form" else "切换中英文；长按选择键盘模式与形态"
        ImeKeyAction.ShowKeyboardModes -> if (english) "Keyboard mode and form" else "键盘模式与形态切换"
        else -> spec.label
    }

    /** Owns key hit testing, multi-touch rollover, swipe gestures, and repeat timers. */
    private inner class KeyGrid(context: Context) : ViewGroup(context) {
        private val handler = Handler(Looper.getMainLooper())
        private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        private var rows = emptyList<List<ImeKeySpec>>()
        private val keys = linkedMapOf<KeyCapView, ImeKeySpec>()
        private val controls = ImeSurfaceHost.controls(context, palette)
        private var blocked = false
        fun invalidateActions() { controls?.cancelInteractions() }
        fun updateBlocked(value: Boolean) {
            if (blocked == value) return
            blocked = value
            if (blocked) invalidateActions()
            publishKeys()
        }

        // Keep native geometry, gesture arbitration and custom function-key artwork.
        // Only ordinary text faces are replaced; the grid remains the sole touch owner.
        private var lastFaces = emptyList<ImeControlContent.Face>()
        private var lastBlocked: Boolean? = null
        private fun publishKeys() {
            val slot = controls ?: return
            val hints = uxPrefs.getBoolean("ime_secondary_preview", OpenLessAndroidPreferences.DEFAULT_SECONDARY_KEY_LABELS)
            val faces = keys.mapNotNull { (key, spec) ->
                val replace = spec.action is ImeKeyAction.Text && currentLayer == ImeKeyboardLayer.LETTERS &&
                    key.width > 0 && key.height > 0 && ImeKeyLabels.codeHint(spec, currentLanguage, currentLayer, hintMode) == null
                key.alpha = if (replace) 0f else 1f
                key.importantForAccessibility = if (replace) IMPORTANT_FOR_ACCESSIBILITY_NO else IMPORTANT_FOR_ACCESSIBILITY_AUTO
                if (!replace) return@mapNotNull null
                ImeControlContent.Face(spec, key.activeOverride ?: spec.label, accessibilityLabel(spec),
                    spec.secondary?.takeIf { key.activeOverride == null && hints },
                    false, key.isPressed, key.left, key.top, key.width, key.height)
            }
            if (lastFaces == faces && lastBlocked == blocked) return
            lastFaces = faces
            lastBlocked = blocked
            // A background-only slot would also cover the numeric rail drawn by the grid.
            slot.visibility = if (faces.isEmpty()) INVISIBLE else VISIBLE
            slot.render(ImeControlContent.Keys(faces, !blocked) { spec ->
                if (!blocked && captures.isEmpty()) keyById[spec.id]?.takeIf { keys[it] == spec }?.performClick()
            })
        }
        private val keyById = hashMapOf<String,KeyCapView>()
        private fun specOf(view: KeyCapView?): ImeKeySpec? = if (view == null) null else keys[view]
        private var insetSecondRow = false
        private var pressed: KeyCapView? = null
        private var visualOwner: Capture? = null
        private var choices = emptyList<String>()
        private var choiceIndex = 0
        private var choiceGeneration = 0L
        private var accessibleChoiceOwner: KeyCapView? = null

        fun openAccessibleChoices(key: KeyCapView): Boolean {
            val spec = specOf(key) ?: return false
            if (!isShown || !isAttachedToWindow || !key.isShown || listening || processing ||
                spec.action !is ImeKeyAction.Text || spec.secondary == null) return false
            cancelTouch()
            accessibleChoiceOwner = key
            pressed = key
            // A dedicated number row only suppresses the duplicate keycap hint.
            choices = ImeLetterTouchPolicy.alternatives(spec.action.value, spec.secondary)
            showChoicesBubble()
            choiceBubble.getChildAt(0)?.let {
                it.requestFocus()
                it.performAccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null)
            }
            return true
        }

        fun dismissChoices(): Boolean {
            if (choiceBubble.visibility != VISIBLE) return false
            cancelTouch()
            return true
        }

        private fun closeAccessibleChoices() {
            ++choiceGeneration
            val owner = accessibleChoiceOwner
            accessibleChoiceOwner = null
            choiceBubble.visibility = GONE
            if (owner != null && owner.isAttachedToWindow && owner.isShown) {
                owner.requestFocus()
                owner.performAccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null)
            }
        }

        private val choiceBubble = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL; layoutDirection = LAYOUT_DIRECTION_LTR
            tag = "ime-long-press-choices"; visibility = GONE; elevation = dpf(8f)
            // Long-press choices always sit on a white card for clear contrast.
            background = GradientDrawable().apply { cornerRadius = dpf(14f); setColor(Color.WHITE) }
            clipToOutline = true
        }
        private inner class Capture(val key: KeyCapView, val spec: ImeKeySpec,
            val field: ImeDynamicHitField, val x: Float, val y: Float) {
            var voiceRejected = false
            var visualActive = false
            /** Long-press on the merged language key popped the mode popup. */
            var popupOpened = false
            val startedWithPreedit = spec.action == ImeKeyAction.Backspace && !candidatePreedit.isNullOrEmpty()
            var clearLease: (() -> Unit)? = null
            @Volatile var repeatValid = true
            var path = if (currentLayer == ImeKeyboardLayer.LETTERS && key.letter in 'a'..'z' && preferGlide() &&
                ImeLetterGestureMode.read(uxPrefs) == ImeLetterGestureMode.Glide && collectLetterTrace()) ImeGlideBuffer() else null
            var cancelGlideTap = false
            val trail = if (path != null) ImeGlideBuffer() else null
        }
        private val captures = mutableMapOf<Int, Capture>()
        private val glidePath = Path()
        private val glidePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = palette.accent; alpha = 190; style = Paint.Style.STROKE
            strokeWidth = dpf(4f); strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND
        }
        private val mergedRailRect = RectF()
        private val mergedRailCell = RectF()
        private val mergedRailOutline = Path()
        private val mergedRailShadow = Paint(Paint.ANTI_ALIAS_FLAG)
        private val mergedRailFill = Paint(Paint.ANTI_ALIAS_FLAG)
        private val mergedRailBorder = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = 1f }
        override fun dispatchDraw(canvas: Canvas) {
            drawMergedNumericRail(canvas)
            super.dispatchDraw(canvas)
            for (capture in captures.values) if (capture.path?.isGlide == true) {
                glidePath.rewind()
                capture.trail?.forEachPoint { i,x,y ->
                    if (i == 0) glidePath.moveTo(x*width,y*height) else glidePath.lineTo(x*width,y*height)
                }
                canvas.drawPath(glidePath, glidePaint)
            }
        }
        private fun sampleGlide(capture: Capture, x: Float, y: Float) {
            val buffer = capture.path ?: return
            val key = hit(x,y)?.takeIf { it.letter in 'a'..'z' } ?: return
            buffer.add((key.zeroX + x * key.unitX).coerceIn(0f,1f), (key.zeroY + y * key.unitY).coerceIn(0f,1f), key.letter)
            capture.trail?.add(x/width,y/height)
            if (buffer.isGlide) { preview.visibility = INVISIBLE; invalidate() }
        }
        private var layoutRevision = 0L
        private var compositionRevision = 0L
        fun fieldIdentity() = layoutRevision to compositionRevision
        fun shadowCounts() = shadowSamples to shadowDisagreements
        fun acknowledgeComposition() {
            compositionRevision++
            // Existing pointers retain their captured immutable generation.
            hitField = ImeDynamicHitField(layoutRevision,compositionRevision,fieldCells)
        }
        fun publishPinyin(raw: String) {
            val allowed = ImePinyinPrior.after(raw)
            if (allowed.isEmpty()) return
            val probabilities = mutableMapOf<String, Float>()
            for ((key, spec) in keys) if (key.letter in allowed) probabilities[spec.id] = 1f / allowed.size
            if (probabilities.isNotEmpty()) publishTouchPrior(layoutRevision, compositionRevision, probabilities)
        }
        fun publishPrior(layout: Long,composition: Long,probabilities: Map<String,Float>): Boolean {
            check(Looper.myLooper() == Looper.getMainLooper())
            uiTrace.record(ImeUiTrace.Event.PRIOR_OFFER)
            if(layout != layoutRevision || composition != compositionRevision) { uiTrace.record(ImeUiTrace.Event.PRIOR_STALE); return false }
            hitField = ImeDynamicHitField(layoutRevision,compositionRevision,fieldCells,probabilities.toMap(),layout,composition)
            return true
        }
        private var hitField: ImeDynamicHitField? = null
        private var fieldCells = emptyList<ImeDynamicHitField.Cell>()
        private var shadowSamples = 0L
        private var shadowDisagreements = 0L
        private val arbiter = ImeTouchArbiter(false,::dispatchTouchEffect)
        private var timerOffset = 0L
        private val pulse = object : Runnable {
            override fun run() {
                if (!isAttachedToWindow || !isShown) { cancelTouch(); return }
                arbiter.tick(android.os.SystemClock.uptimeMillis()-timerOffset)
                if (arbiter.active) handler.postDelayed(this, 16)
            }
        }
        private fun normalizedLetter(x: Float, y: Float): Pair<Float, Float>? {
            if (!collectLetterTrace()) return null
            val key = hit(x, y) ?: return null
            if (key.letter == '\u0000') return null
            val nx = (key.zeroX + x * key.unitX).coerceIn(0f,1f)
            val ny = (key.zeroY + y * key.unitY).coerceIn(0f,1f)
            return nx to ny
        }
        private fun dispatchTouchEffect(effect: ImeTouchArbiter.Effect) {
            applyTouchEffect(effect)
            when (effect.action) {
                ImeTouchArbiter.Action.PRESS, ImeTouchArbiter.Action.RELEASE,
                ImeTouchArbiter.Action.POPUP, ImeTouchArbiter.Action.CHOICE -> publishKeys()
                else -> Unit
            }
        }
        private fun applyTouchEffect(effect: ImeTouchArbiter.Effect) {
            val capture = captures[effect.pointer] ?: return
            val key = capture.key
            val spec = capture.spec
            when (effect.action) {
                ImeTouchArbiter.Action.PRESS -> { capture.visualActive=true; visualOwner=capture; pressed = key; key.isPressed = true; showPreview(key); echoPressedLetter(spec); if (spec.action == ImeKeyAction.Backspace) echoBackspace() }
                ImeTouchArbiter.Action.FEEDBACK -> onSemanticFeedback(if (spec.action is ImeKeyAction.Text) ImeFeedbackIntent.TAP else ImeFeedbackIntent.FUNCTION)
                ImeTouchArbiter.Action.TAP -> {
                    ImeFrameTrace.mark("OL.ime.arbitrated")
                    if (capture.field === hitField && capture.field.priorValid) acknowledgeComposition()
                    if (!capture.cancelGlideTap) completeKey(spec, false, normalizedLetter(capture.x,capture.y),
                        capture.path?.takeIf { it.isGlide }?.finish().orEmpty())
                }
                ImeTouchArbiter.Action.SECONDARY -> if (spec.action == ImeKeyAction.Language) {
                    capture.popupOpened = true
                    showKeyboardModePopup(key)
                } else completeKey(spec, true, null, emptyList())
                ImeTouchArbiter.Action.POPUP -> {
                    visualOwner = capture; pressed = key
                    if (spec.action == ImeKeyAction.Language) {
                        capture.popupOpened = true
                        // Merged language key: long press pops the compact
                        // keyboard-mode/form popup anchored above this key.
                        showKeyboardModePopup(key)
                        onSemanticFeedback(ImeFeedbackIntent.LOCK)
                        arbiter.session(effect.pointer)?.choice = -1
                    } else {
                        choices = ImeLetterTouchPolicy.alternatives((spec.action as? ImeKeyAction.Text)?.value ?: spec.label, spec.secondary)
                        choiceIndex = 0; showChoicesBubble(); onSemanticFeedback(ImeFeedbackIntent.LOCK)
                        arbiter.session(effect.pointer)?.choice = choiceIndex
                    }
                }
                ImeTouchArbiter.Action.CHOICE -> when {
                    spec.action == ImeKeyAction.Language -> {
                        // Release after a long press (or a hold that missed
                        // its tick): open the popup; it stays up for tap-out
                        // or back dismissal, and never toggles the language.
                        if (!capture.popupOpened) { capture.popupOpened = true; showKeyboardModePopup(key) }
                    }
                    effect.value >= 1000 -> {
                        // Language key released: a slid highlight commits; no
                        // movement keeps the popup open for a tap.
                        if (spec.action == ImeKeyAction.Language) {
                            if (modePopup?.commitSlideHighlight() != true) capture.popupOpened = true
                        } else choices.getOrNull(effect.value-1000)?.let(onDirectKey)
                    }
                    arbiter.session(effect.pointer)?.state == ImeTouchArbiter.State.VOICE -> Unit
                    else -> { choiceIndex = effect.value; paintChoices() }
                }
                ImeTouchArbiter.Action.CURSOR -> { key.cursorSlideActive = true; key.invalidate(); onCursorMove(effect.value) }
                ImeTouchArbiter.Action.DELETE_PREVIEW -> { showDeleteCount(effect.value); onDeleteGesture(effect.value,false,false) }
                ImeTouchArbiter.Action.DELETE_FINISH -> { hideDeleteCount(); onDeleteGesture(effect.value,true,false) }
                ImeTouchArbiter.Action.DELETE_CANCEL -> { hideDeleteCount(); onDeleteGesture(0,true,true) }
                ImeTouchArbiter.Action.DELETE_ONE -> {
                    // The press echo may already have hidden the final composing letter.
                    // Never let a hold begun on a spelling continue into committed text.
                    if (capture.startedWithPreedit || !candidatePreedit.isNullOrEmpty()) {
                        arbiter.cancel()
                        onClearPreedit()
                        return
                    }
                    if (effect.value == 1) showClearHint(false)
                    echoBackspace()
                    uiTrace.record(ImeUiTrace.Event.REPEAT_PENDING, 1)
                    onRepeatDelete({capture.repeatValid}) {
                        uiTrace.record(ImeUiTrace.Event.REPEAT_PENDING, 0)
                        handler.post { arbiter.acknowledgeRepeat(effect.pointer,effect.token,effect.value) }
                    }
                }
                ImeTouchArbiter.Action.CLEAR_PREVIEW -> {
                    // Repeats change the editor revision. Snapshot only once they stop.
                    capture.repeatValid = false
                    capture.clearLease = acquireClearField()
                    showClearPreview()
                }
                ImeTouchArbiter.Action.CLEAR -> capture.clearLease?.invoke()
                ImeTouchArbiter.Action.VOICE_START -> {
                    capture.voiceRejected = !beginVoiceSlide(capture.y)
                }
                ImeTouchArbiter.Action.VOICE_END -> {
                    if(!capture.voiceRejected) finishVoiceSlide(effect.value == 1)
                }
                ImeTouchArbiter.Action.RELEASE -> {
                    capture.repeatValid=false; capture.visualActive=false
                    key.isPressed = captures.values.any { it !== capture && it.key === key && it.visualActive }
                    if (visualOwner === capture) {
                        visualOwner=null; key.activeOverride=null; key.cursorSlideActive=false
                        pressed=null; preview.visibility=INVISIBLE; choices=emptyList(); choiceBubble.visibility=GONE
                        hideClearPreview()
                    }
                    key.invalidate()
                    if(arbiter.session(effect.pointer) == null) captures.remove(effect.pointer)
                    if (capture.trail != null) invalidate()
                    if(!arbiter.active) { handler.removeCallbacks(pulse); post { paintPageSymbols() } }
                }

            }
        }

        init {
            clipChildren = false
            clipToPadding = false
            setChildrenDrawingOrderEnabled(controls != null)
        }

        // setKeys appends the full-grid, opaque Compose surface after the indexed caps.
        // Paint it first so native function keys and code hints remain visible above it.
        override fun getChildDrawingOrder(childCount: Int, drawingPosition: Int): Int =
            if (drawingPosition == 0) childCount - 1 else drawingPosition - 1

        fun refreshKeyVisuals() {
            publishKeys()
            for (i in 0 until childCount) {
                (getChildAt(i) as? KeyCapView)?.apply {
                    syncMetadata()
                    invalidate()
                }
            }
        }

        // Font task: short scale pulse on a font-size change so caps ease
        // between stops instead of snapping; skipped when the animator
        // duration scale is 0 (reduce-motion equivalent). KeyCapView is a
        // TextView, so view scaling pulses the whole cap uniformly.
        fun animateFontChange(key: KeyCapView) {
            if (android.animation.ValueAnimator.areAnimatorsEnabled()) {
                key.animate().scaleX(1.06f).scaleY(1.06f).setDuration(120).withEndAction {
                    key.animate().scaleX(1f).scaleY(1f).setDuration(120).start()
                }.start()
            }
        }

        fun setKeys(layout: List<List<ImeKeySpec>>, inset: Boolean) {
            val nextGeometry = GeometryStamp(width, height, resources.displayMetrics.density,
                layout.map { row -> row.map { it.id to it.weight } }, inset)
            val sameGeometry = insetSecondRow == inset && geometryStamp?.layout == nextGeometry.layout
            geometryStamp = nextGeometry
            if (accessibleChoiceOwner != null && rows != layout) cancelTouch()
            if (sameGeometry && keys.size == layout.sumOf { it.size }) {
                rows = layout
                layout.flatten().forEachIndexed { index, spec ->
                    val key = getChildAt(index) as KeyCapView
                    keys[key] = spec
                    val preserveSecondary = key === pressed && key.activeOverride != null && spec.secondary != null
                    key.updateSpec(spec)
                    if (preserveSecondary) key.activeOverride = choices.getOrNull(choiceIndex) ?: spec.secondary
                }
                publishKeys()
                if (pressed != null && pressed?.activeOverride == null) showPreview(pressed)
                return
            }
            cancelTouch()
            invalidateActions()
            removeAllViews()
            keys.clear();keyById.clear()
            rows = layout
            insetSecondRow = inset
            layout.flatten().forEach { spec ->
                val key = KeyCapView(context, spec).apply {
                    setOnClickListener {
                        if (!listening && !processing) keys[this]?.let {
                            completeKey(it, false, normalizedLetter(left + width / 2f, top + height / 2f), emptyList())
                        }
                    }
                }
                keys[key] = spec;keyById[spec.id]=key
                addView(key)
            }
            controls?.let { addView(it) }
        }

        // The optional number row precedes Q-P; only A-L gets the half-key inset.
        // Thumb/split keeps the same outer half-key inset on A-L, but the
        // centre seam stays flush (only the outer edges move in).
        private fun letterSecondRowIndex() =
            if (rows.firstOrNull()?.firstOrNull()?.id?.startsWith("top_number_") == true) 2 else 1
        private fun isInsetRow(index: Int) = insetSecondRow && keyboardForm != ImeKeyboardForm.Split &&
            index == letterSecondRowIndex()
        private fun isSplitInsetRow(index: Int) = insetSecondRow && keyboardForm == ImeKeyboardForm.Split &&
            index == letterSecondRowIndex()
        // Numeric page left rail: the four operators share one unified rounded frame
        // (single fill/border, no dividers between cells).
        private fun drawMergedNumericRail(canvas: Canvas) {
            if (!isNumeric()) return
            val keys = numericRailIds.map { keyById[it] ?: return }
            val left = keys.minOf { it.left }.toFloat()
            val top = keys.minOf { it.top }.toFloat()
            val right = keys.maxOf { it.right }.toFloat()
            val bottom = keys.maxOf { it.bottom }.toFloat()
            val w = right - left
            val h = bottom - top
            if (w <= 0f || h <= 0f) return
            val radius = dpf(5.5f)
            val shadowHeight = dpf(1f)
            val insetX = minOf(dpf(2f), w * .08f)
            val insetY = minOf(dpf(1.5f), h * .08f)
            mergedRailRect.set(left + insetX, top + insetY + shadowHeight, right - insetX, bottom - insetY)
            mergedRailShadow.color = palette.shadow(true)
            canvas.drawRoundRect(mergedRailRect, radius, radius, mergedRailShadow)
            mergedRailRect.set(left + insetX, top + insetY, right - insetX, (bottom - insetY - shadowHeight).coerceAtLeast(top + insetY + 1f))
            mergedRailFill.color = palette.auxiliary
            canvas.drawRoundRect(mergedRailRect, radius, radius, mergedRailFill)
            val pressed = keys.indexOfFirst { it.isPressed }
            if (pressed >= 0) {
                mergedRailOutline.reset()
                mergedRailOutline.addRoundRect(mergedRailRect, radius, radius, Path.Direction.CW)
                val save = canvas.save()
                canvas.clipPath(mergedRailOutline)
                val cellH = mergedRailRect.height() / keys.size
                mergedRailCell.set(mergedRailRect.left, mergedRailRect.top + pressed * cellH, mergedRailRect.right, mergedRailRect.top + (pressed + 1) * cellH)
                mergedRailFill.color = palette.key
                canvas.drawRoundRect(mergedRailCell, radius, radius, mergedRailFill)
                canvas.restoreToCount(save)
            }
            mergedRailBorder.color = palette.border(true)
            mergedRailCell.set(mergedRailRect)
            mergedRailCell.inset(0.5f, 0.5f)
            canvas.drawRoundRect(mergedRailCell, radius, radius, mergedRailBorder)
        }
        private fun numericBoxes() = ImeNumericGeometry.boxes(rows, measuredWidth.toFloat(), measuredHeight.toFloat())
        private fun isNumeric() = rows.flatten().any { it.id == "number_0" }
        private fun rowDesignHeights(): List<Int> = when {
            rows.size == 4 -> listOf(156, 158, 158, 156)
            rows.size == 5 && rows.first().firstOrNull()?.id?.startsWith("top_number_") == true ->
                listOf(156, 156, 158, 158, 156)
            else -> List(rows.size) { 156 }
        }
        private fun horizontalGap(w: Int) = if (currentLayer == ImeKeyboardLayer.LETTERS) dpf(3.5f).coerceAtMost(w/40f) else keyGap(w)
        private fun keyGap(w: Int) = dpf(3f).coerceAtMost(w/40f)
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val width = MeasureSpec.getSize(widthMeasureSpec)
            val height = MeasureSpec.getSize(heightMeasureSpec)
            controls?.measure(widthMeasureSpec, heightMeasureSpec)
            if (isNumeric()) {
                setMeasuredDimension(width, height)
                val boxes = numericBoxes()
                rows.flatten().forEachIndexed { i, spec ->
                    val box = boxes.getValue(spec.id)
                    getChildAt(i).measure(MeasureSpec.makeMeasureSpec((box.right-box.left-keyGap(width)).toInt().coerceAtLeast(1), MeasureSpec.EXACTLY),
                        MeasureSpec.makeMeasureSpec((box.bottom-box.top-keyGap(width)).toInt().coerceAtLeast(1), MeasureSpec.EXACTLY))
                }
                return
            }
            val heights = rowDesignHeights()
            val verticalScale = height.toFloat() / heights.sum().coerceAtLeast(1)
            val split = keyboardForm == ImeKeyboardForm.Split
            val usableWidth = width - if(split)width/7 else 0
            var index = 0
            rows.forEachIndexed { rowIndex, row ->
                // Use the same pixel rounding for the number row and Q-P.
                val start = if (rowIndex == 0 && row.firstOrNull()?.id?.startsWith("top_number_") == true)
                    heights.first() else heights.take(rowIndex).sum()
                val keyHeight = ImeKeyGeometry.rowHeight(start, heights[rowIndex], verticalScale).coerceAtLeast(1)
                val gap = horizontalGap(width)
                if (split) {
                    val splitIndex = row.size / 2
                    val half = usableWidth / 2f
                    val insetExtra = if (isSplitInsetRow(rowIndex)) .5f else 0f
                    val leftSum = row.take(splitIndex).sumOf { it.weight.toDouble() }.toFloat().coerceAtLeast(.001f) + insetExtra
                    val rightSum = row.drop(splitIndex).sumOf { it.weight.toDouble() }.toFloat().coerceAtLeast(.001f) + insetExtra
                    row.forEachIndexed { column, spec ->
                        val key = getChildAt(index++)
                        val unit = if (column < splitIndex) half / leftSum else half / rightSum
                        val keyWidth = (unit * spec.weight - gap).toInt().coerceAtLeast(1)
                        key.measure(
                            MeasureSpec.makeMeasureSpec(keyWidth, MeasureSpec.EXACTLY),
                            MeasureSpec.makeMeasureSpec(keyHeight, MeasureSpec.EXACTLY),
                        )
                    }
                } else {
                    val unit = usableWidth.toFloat() / (row.sumOf { it.weight.toDouble() }.toFloat() + if (isInsetRow(rowIndex)) 1f else 0f)
                    row.forEach { spec ->
                        val key = getChildAt(index++)
                        val keyWidth = (unit * spec.weight - gap).toInt().coerceAtLeast(1)
                        key.measure(
                            MeasureSpec.makeMeasureSpec(keyWidth, MeasureSpec.EXACTLY),
                            MeasureSpec.makeMeasureSpec(keyHeight, MeasureSpec.EXACTLY),
                        )
                    }
                }
            }
            geometryStamp = geometryStamp?.let {
                if (it.widthPx == width && it.heightPx == height) it else it.copy(widthPx = width, heightPx = height)
            }
            setMeasuredDimension(width, height)
        }

        override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
            controls?.layout(0, 0, width, height)
            if (isNumeric()) {
                publishKeys()
                val boxes = numericBoxes()
                val cells = rows.flatten().mapIndexed { i, spec ->
                    val box = boxes.getValue(spec.id)
                    val key = getChildAt(i)
                    val l = (box.left + keyGap(width)/2).toInt(); val t = (box.top + keyGap(width)/2).toInt()
                    key.layout(l, t, l + key.measuredWidth, t + key.measuredHeight)
                    ImeDynamicHitField.Cell(spec.id,
                        ImeDynamicHitField.Box(key.left.toFloat(), key.top.toFloat(), key.right.toFloat(), key.bottom.toFloat()),
                        ImeDynamicHitField.Box(box.left, box.top, box.right, box.bottom), false, 0)
                }
                if (cells != fieldCells) {
                    studioOwner?.invalidateTouchLayout()
                    cancelTouch(ImeUiTrace.CancelReason.GEOMETRY); layoutRevision++; fieldCells = cells
                    hitField = ImeDynamicHitField(layoutRevision, compositionRevision, cells)
                }
                return
            }
            // Candidate updates and editor acknowledgements may relayout the grid
            // while a finger is held. They must not revoke repeat/voice/cursor ownership.
            val heights = rowDesignHeights()
            val verticalScale = height.toFloat() / heights.sum().coerceAtLeast(1)
            val split = keyboardForm == ImeKeyboardForm.Split
            val splitGap=if(split)width/7 else 0
            val usableWidth=width-splitGap
            var index = 0
            rows.forEachIndexed { rowIndex, row ->
                val keyTop = ImeKeyGeometry.rowTop(heights.take(rowIndex).sum(), verticalScale)
                val gap = horizontalGap(width)
                if (split) {
                    val splitIndex = row.size / 2
                    val half = usableWidth / 2f
                    val insetExtra = if (isSplitInsetRow(rowIndex)) .5f else 0f
                    val leftSumRaw = row.take(splitIndex).sumOf { it.weight.toDouble() }.toFloat().coerceAtLeast(.001f)
                    val rightSumRaw = row.drop(splitIndex).sumOf { it.weight.toDouble() }.toFloat().coerceAtLeast(.001f)
                    val leftSum = leftSumRaw + insetExtra
                    val rightSum = rightSumRaw + insetExtra
                    // Outer half-key inset only: left half starts half a key
                    // in, right half ends half a key short; the centre seam
                    // (xRight start) is unchanged in both halves.
                    var xLeft = if (isSplitInsetRow(rowIndex)) (half / leftSum) * .5f else 0f
                    var xRight = half + splitGap
                    row.forEachIndexed { column, spec ->
                        val key = getChildAt(index++)
                        val unit = if (column < splitIndex) half / leftSum else half / rightSum
                        val start = if (column < splitIndex) xLeft else xRight
                        val keyLeft = (start + gap / 2f).toInt()
                        key.layout(keyLeft, keyTop, keyLeft + key.measuredWidth, keyTop + key.measuredHeight)
                        if (column < splitIndex) xLeft += unit * spec.weight else xRight += unit * spec.weight
                    }
                } else {
                    val inset = isInsetRow(rowIndex)
                    val unit = usableWidth.toFloat() / (row.sumOf { it.weight.toDouble() }.toFloat() + if (inset) 1f else 0f)
                    var x = if (inset) unit / 2 else 0f
                    row.forEach { spec ->
                        val key = getChildAt(index++)
                        val keyLeft = (x + gap / 2f).toInt()
                        key.layout(keyLeft, keyTop, keyLeft + key.measuredWidth, keyTop + key.measuredHeight)
                        x += unit * spec.weight
                    }
                }
            }
            publishKeys()
            val cells = mutableListOf<ImeDynamicHitField.Cell>()
            var offset = 0
            rows.forEachIndexed { r, row ->
                val rowKeys = row.indices.map { getChildAt(offset+it) as KeyCapView }
                val rowTop = heights.take(r).sum()*verticalScale
                val rowBottom = heights.take(r+1).sum()*verticalScale
                rowKeys.forEachIndexed { c, key ->
                    val splitLeft = splitGap > 0 && c == row.size/2-1
                    val splitRight = splitGap > 0 && c == row.size/2
                    val l = if(splitRight) key.left.toFloat() else if(c == 0) 0f else (rowKeys[c-1].right+key.left)/2f
                    val rr = if(splitLeft) key.right.toFloat() else if(c == row.lastIndex) width.toFloat() else (key.right+rowKeys[c+1].left)/2f
                    val text = (row[c].action as? ImeKeyAction.Text)?.value?.lowercase()
                    key.normalizeFor(text?.singleOrNull())
                    cells.add(ImeDynamicHitField.Cell(row[c].id,
                        ImeDynamicHitField.Box(key.left.toFloat(),key.top.toFloat(),key.right.toFloat(),key.bottom.toFloat()),
                        ImeDynamicHitField.Box(l,rowTop,rr,rowBottom),text?.singleOrNull() in 'a'..'z',
                        if(splitGap > 0 && c >= row.size/2) 1 else 0))
                }
                offset += row.size
            }
            val previewKey=keys.keys.firstOrNull { specOf(it)?.action is ImeKeyAction.Text }
            val previewScale=(width/1080f).coerceAtLeast(.1f)
            val pw=((previewKey?.width ?: 0)+72f*previewScale).toInt().coerceAtMost(width)
            val ph=(180f*previewScale).toInt()
            if (preview.layoutParams.width != pw || preview.layoutParams.height != ph)
                preview.layoutParams=FrameLayout.LayoutParams(pw,ph)
            if(cells != fieldCells) {
                studioOwner?.invalidateTouchLayout()
                cancelTouch(ImeUiTrace.CancelReason.GEOMETRY); layoutRevision++; fieldCells = cells
                hitField = ImeDynamicHitField(layoutRevision,compositionRevision,cells)
                if (allowPinyinShadow()) candidatePreedit?.let(::publishPinyin)
            }
        }

        override fun onInterceptTouchEvent(event: MotionEvent) = true

        override fun onTouchEvent(event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> { uiTrace.record(ImeUiTrace.Event.TOUCH_DOWN); ImeFrameTrace.mark("OL.ime.down") }
                MotionEvent.ACTION_UP -> uiTrace.record(ImeUiTrace.Event.TOUCH_UP)
                MotionEvent.ACTION_CANCEL -> uiTrace.record(ImeUiTrace.Event.TOUCH_CANCEL)
            }
            // A new Android stream supersedes any lost UP/CANCEL, including a
            // language swipe. Reset before routing to any exclusive recognizer.
            if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                cancelTouch()
            } else if (keyboardSwipe.tracking) return keyboardSwipe.touch(this, event)
            // The language key no longer opens the swipe picker: a short tap
            // toggles 中/英 and a long press (arbiter POPUP below) opens the
            // compact mode/form popup, so the key stays in the arbiter.
            val mode=if(studioOwner!=null || preferGlide()) ImeLetterGestureMode.read(uxPrefs) else ImeLetterGestureMode.NormalTap
            // Overlay ink never owns a stream from DOWN. A held letter keeps the
            // ordinary long-press/up-swipe path; only a real drag becomes a stroke.
            if(routeInk(event, overlayInkEnabled(mode))) return true
            if (event.actionMasked == MotionEvent.ACTION_CANCEL) {
                cancelTouch()
                return true
            }
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                    if(event.actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
                        // A pointer-down for an already captured pointer id is an
                        // inconsistent stream (a genuine second finger carries a
                        // new id). Revoke the pending press so a hold timer can
                        // never turn it into a tap or a long-press popup.
                        if(captures.containsKey(event.getPointerId(event.actionIndex))) {
                            cancelTouch(); return true
                        }
                        for (capture in captures.values) {
                            capture.cancelGlideTap = capture.cancelGlideTap || capture.path?.isGlide == true
                            capture.path = null
                            if (capture.cancelGlideTap) invalidate()
                        }
                    }
                    if(listening || processing) return true
                    val i = event.actionIndex
                    beginPointer(event.getPointerId(i),event.getX(i),event.getY(i),event.eventTime,mode,overlayInkEnabled(mode))
                }
                MotionEvent.ACTION_MOVE -> {
                    if(captures.keys.any { event.findPointerIndex(it) < 0 }) { cancelTouch(); return true }
                    for(h in 0 until event.historySize) for(i in 0 until event.pointerCount)
                        movePointer(event.getPointerId(i),event.getHistoricalX(i,h),event.getHistoricalY(i,h),event.getHistoricalEventTime(h))
                    updateVoicePointer(event)
                    for(i in 0 until event.pointerCount) movePointer(event.getPointerId(i),event.getX(i),event.getY(i),event.eventTime)
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                    val i = event.actionIndex; val id = event.getPointerId(i)
                    val capture = captures[id]
                    if(capture != null) {
                        val x = event.getX(i); val y = event.getY(i)
                        updateVoicePointer(event)
                        if (capture.spec.action == ImeKeyAction.Backspace) for (h in 0 until event.historySize) {
                            movePointer(id, event.getHistoricalX(i, h), event.getHistoricalY(i, h), event.getHistoricalEventTime(h))
                        }
                        movePointer(id,x,y,event.eventTime)
                        val state = arbiter.session(id)?.state
                        val inside = x >= 0 && x < width && y >= -dp(96) && y < height
                        val glide = capture.path?.isGlide == true
                        arbiter.up(id, inside && if (glide) y >= 0 else (
                            state == ImeTouchArbiter.State.DELETE_CLEAR || state == ImeTouchArbiter.State.DELETE_PREVIEW ||
                                capture.spec.action is ImeKeyAction.Text || capture.spec.action == ImeKeyAction.Language ||
                                hit(x,y) === capture.key), clearHit = clearHit(this, x, y))
                    } else arbiter.up(id, false)
                }
            }
            return true
        }

        private val inkGate = ImeOverlayInkGate(touchSlop)
        private var inkDown: MotionEvent? = null
        // Ink must clearly leave the key (not a tiny hold jitter), so a stationary
        // long press keeps ownership and opens its long-press choices.
        private fun inkActivation(letter: Boolean) = maxOf(touchSlop, dpf(if (letter) 24f else 18f))

        private fun overlayInkEnabled(mode: ImeLetterGestureMode): Boolean =
            mode == ImeLetterGestureMode.OverlayHandwriting &&
                studioOwner?.handwritingEnabled == true && studioOwner?.blocked == false

        /** Overlay ink owns a stream only after it clearly leaves its letter key. */
        private fun routeInk(event: MotionEvent, enabled: Boolean): Boolean {
            if (!enabled) { inkGate.end(); recycleInkDown(); return false }
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    recycleInkDown()
                    val spec = specOf(hit(event.x, event.y))
                    val action = spec?.action
                    val letter = event.pointerCount == 1 && action is ImeKeyAction.Text &&
                        action.value.length == 1 && action.value[0].isLetter()
                    // A letter key that owns an up-swipe keeps every steep upward drag;
                    // that drag is its secondary character, never a stroke.
                    val upSwipe = letter && spec?.secondary != null &&
                        uxPrefs.getBoolean("ime_swipe_symbols", true)
                    inkGate.begin(event.getPointerId(0), event.x, event.y, letter, upSwipe, inkActivation(letter))
                    if (letter) inkDown = MotionEvent.obtain(event)
                }
                MotionEvent.ACTION_MOVE -> {
                    if (inkPointer) { letterInk.feed(event); return true }
                    if (!inkGate.armed) return false
                    val id = inkGate.pointer
                    val index = event.findPointerIndex(id)
                    if (index < 0) { inkGate.abandon(); recycleInkDown(); return false }
                    val state = arbiter.session(id)?.state
                    // A held key owns its own popup: never convert it to ink afterwards.
                    if (state != null && state != ImeTouchArbiter.State.PRESSED) {
                        inkGate.abandon(); recycleInkDown(); return false
                    }
                    // A decisive drag is handwriting; small jitter stays with the
                    // key so its ordinary hold timer can still open long-press input.
                    if (!inkGate.claim(event.getX(index), event.getY(index), true)) return false
                    beginInk(id)
                    inkDown?.let { letterInk.feed(it) }
                    recycleInkDown()
                    letterInk.feed(event)
                    return true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL,
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> {
                    inkGate.end(); recycleInkDown()
                    if (!inkPointer) return false
                    letterInk.feed(event)
                    inkPointer = false
                    return true
                }
            }
            return false
        }

        /** Ink takes the pointer: drop the key press without emitting a tap. */
        private fun beginInk(pointer: Int) {
            captures.remove(pointer)?.let { capture ->
                capture.repeatValid = false; capture.visualActive = false
                capture.key.isPressed = false; capture.key.activeOverride = null; capture.key.cursorSlideActive = false
                capture.key.invalidate()
            }
            visualOwner = null; pressed = null; preview.visibility = INVISIBLE
            arbiter.up(pointer, false)
            // The space row keeps cursor dragging, except while a stroke owns the surface.
            arbiter.suspendCursor()
            publishKeys()
            inkPointer = true
        }

        private fun recycleInkDown() { inkDown?.recycle(); inkDown = null }

        private fun updateVoicePointer(event: MotionEvent) {
            if (!voiceSlide.active) return
            for (i in 0 until event.pointerCount) {
                if (arbiter.session(event.getPointerId(i))?.state != ImeTouchArbiter.State.VOICE) continue
                if (android.os.Build.VERSION.SDK_INT >= 29) updateVoiceSlide(event.getRawX(i), event.getRawY(i))
                else updateVoiceSlide(event.rawX + event.getX(i) - event.x, event.rawY + event.getY(i) - event.y)
                return
            }
        }

        private fun movePointer(id: Int,x: Float,y: Float,time: Long) {
            val capture = captures[id] ?: return
            sampleGlide(capture,x,y)
            // Language key: the finger that opened the mode popup keeps sliding
            // over it — convert grid coords to raw and move the highlight.
            if (capture.spec.action == ImeKeyAction.Language) {
                val loc = IntArray(2); getLocationOnScreen(loc)
                modePopup?.slideHighlight(x + loc[0], y + loc[1])
            }
            val popup = arbiter.session(id)?.state == ImeTouchArbiter.State.POPUP
            val selection = if (popup && choices.isNotEmpty() && kotlin.math.abs(x - capture.x) <= touchSlop && kotlin.math.abs(y - capture.y) <= touchSlop) choices.size / 2
            else if(popup && choices.isNotEmpty() && x >= choiceBubble.x && x < choiceBubble.x+choiceBubble.width &&
                y >= choiceBubble.y-dp(32) && y <= maxOf((capture.key.bottom+dp(24)).toFloat(),choiceBubble.y+choiceBubble.height+dp(64)))
                ImeLetterTouchPolicy.selection(x,choiceBubble.x,choiceBubble.width.toFloat()/choices.size,choices.size) else -1
            // A bounded upper gesture corridor permits top-row up-swipes; never nearest-key clamp.
            arbiter.move(id,x,y,time,x >= 0 && x < width && y >= -dp(96) && y < height,selection,
                sameKey = !capture.spec.id.startsWith("number_") || hit(x,y) === capture.key,
                clearHit = clearHit(this, x, y))
            val session = arbiter.session(id) ?: return
            if(session.state == ImeTouchArbiter.State.CURSOR) {
                capture.key.cursorSlideActive=true;capture.key.invalidate();preview.visibility=INVISIBLE
            }
            if(session.state == ImeTouchArbiter.State.SWIPE) {
                val secondary = capture.spec.secondary.takeIf { session.swipeActive }
                if (capture.key.activeOverride != secondary) {
                    capture.key.activeOverride = secondary
                    publishKeys()
                }
                showPreview(capture.key,capture.key.activeOverride,session.swipeActive)
            }
        }

        private fun beginPointer(pointerId: Int, x: Float, y: Float, time: Long, mode: ImeLetterGestureMode, inkEnabled: Boolean = false) {
            val field = hitField ?: return
            if(!arbiter.active) timerOffset=android.os.SystemClock.uptimeMillis()-time
            val exact = (context.getSystemService(Context.ACCESSIBILITY_SERVICE) as android.view.accessibility.AccessibilityManager).isTouchExplorationEnabled ||
                (!collectLetterTrace() && !allowPinyinShadow()) || mode != ImeLetterGestureMode.NormalTap
            val hitMode = ImeDynamicHitField.Mode.parse(uxPrefs.getString("ime_dynamic_hit_mode","SHADOW"))
            val result = field.hit(x,y,hitMode,exact)
            if(hitMode == ImeDynamicHitField.Mode.SHADOW && !exact) {
                shadowSamples++; uiTrace.record(ImeUiTrace.Event.SHADOW_TAP)
                if (field.priorValid) uiTrace.record(ImeUiTrace.Event.PRIOR_COVERED)
                if(result.raw != result.proposed) { shadowDisagreements++; uiTrace.record(ImeUiTrace.Event.SHADOW_DISAGREE) }
            }
            val key = keyById[result.resolved]
            if (key == null) {
                arbiter.down(pointerId,ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.FUNCTION),
                    ImeTouchArbiter.Policy(touchSlop,dpf(26f),dpf(18f),dpf(38f),dpf(48f),dpf(14f),holdDelay(),40),x,y,time,hit=false)
                return
            }
            val spec = specOf(key) ?: return
            val capture = Capture(key,spec,field,x,y)
            if (physicalPointerCount > 1 || arbiter.active) capture.path = null
            captures[pointerId] = capture
            sampleGlide(capture,x,y)
            val kind = when(spec.action) { ImeKeyAction.Space -> ImeTouchArbiter.Kind.SPACE; ImeKeyAction.Backspace -> ImeTouchArbiter.Kind.DELETE; is ImeKeyAction.Text -> ImeTouchArbiter.Kind.TEXT; else -> ImeTouchArbiter.Kind.FUNCTION }
            val normal = capture.path == null
            // Overlay ink owns the letter area's horizontal gesture, and a live stroke
            // temporarily suspends the space row's cursor drags.
            val letterCursor = kind == ImeTouchArbiter.Kind.TEXT && normal && !inkEnabled &&
                uxPrefs.getBoolean("ime_letter_cursor", true) &&
                (spec.action as? ImeKeyAction.Text)?.value?.singleOrNull()?.isLetter() == true
            val spaceCursor = kind == ImeTouchArbiter.Kind.SPACE && !inkPointer
            val languagePopup = spec.action == ImeKeyAction.Language
            // The merged language key opens its popup from the hold timer only:
            // an upward drift stays inert so an accidental slide never pops the
            // mode list (T9/stroke keep their slide picker instead).
            val behavior = ImeTouchArbiter.Behavior(kind,
                normal && spec.secondary != null && uxPrefs.getBoolean("ime_swipe_symbols", true),
                (normal && spec.secondary != null && uxPrefs.getBoolean("ime_long_press_symbols", true)) || languagePopup,
                spaceCursor || letterCursor,
                kind == ImeTouchArbiter.Kind.SPACE, cancelOnKeyExit = spec.id.startsWith("number_"),
                lenientHold = languagePopup)
            val letter = currentLayer == ImeKeyboardLayer.LETTERS && key.letter in 'a'..'z'
            val swipeDp = uxPrefs.getInt("ime_swipe_distance", if (letter) 31 else 26).coerceIn(if (letter) 26 else 16, 64)
            val swipeDistance = maxOf(dpf(swipeDp.toFloat()), touchSlop * 1.8f)
            val holdSlop = if (inkEnabled && letter) inkActivation(true) else touchSlop
            val policy = ImeTouchArbiter.Policy(holdSlop,swipeDistance,
                maxOf(touchSlop*1.4f,dpf(if (letter) 23f else 18f)),dpf(20f),if (kind == ImeTouchArbiter.Kind.DELETE) dpf(30f) else dpf(48f),if (kind == ImeTouchArbiter.Kind.DELETE) dpf(20f) else dpf(14f),
                if (kind == ImeTouchArbiter.Kind.SPACE) spaceVoiceHoldMs(uxPrefs) else holdDelay(),
                this@ImeTypingPanel.policy.repeatIntervalMs,
                uxPrefs.getInt("ime_swipe_delay",0).coerceIn(0,300).toLong())
            arbiter.down(pointerId,behavior,policy,x,y,time,physicalMulti=physicalPointerCount>1)
            parent?.requestDisallowInterceptTouchEvent(true)
            handler.removeCallbacks(pulse); handler.postDelayed(pulse,16)
        }


        private fun completeKey(spec: ImeKeySpec, secondary: Boolean, point: Pair<Float, Float>?, path: List<Pair<Float, Float>>) {
            if (spec.id == "numeric_emoji") { openEmojiPanel(); return }
            // The mode/form key is pure presentation: open the popup here instead
            // of forwarding a text action to the service.
            if (spec.action == ImeKeyAction.ShowKeyboardModes) { showKeyboardModePopup(); return }
            if (spec.id.startsWith("symbol_category_")) {
                if (listening || processing) return
                val index = spec.id.removePrefix("symbol_category_").toIntOrNull() ?: return
                symbolCategory = ImeKeyboardLayouts.symbolCategories.getOrNull(index) ?: return
                renderKeyboard(ImeKeyboardLayer.SYMBOLS, currentLanguage, currentLetterCase, lastEnterLabel, english, hintMode)
                onFeedback()
                return
            }
            val action = if (secondary && spec.secondary != null) ImeKeyAction.Text(spec.secondary) else spec.action
            val text = action as? ImeKeyAction.Text
            // Digits and arithmetic operators must use the same literal path. Mixing
            // host digits with an actor draft for '+' leaves the expression split.
            if (text != null && (spec.id.startsWith("top_number_") || spec.id.startsWith("number_") ||
                (spec.id.startsWith("numeric_symbol_") && text.value.singleOrNull() in listOf('+', '-', '*', '/', '.')))) {
                onDirectKey(text.value)
                return
            }
            if(symbolsVisible&&text!=null&&studioOwner!=null){sendSymbol("page",text.value);return}
            if (text == null || text.literalDecimal || point == null || !onLetterTouch(text.value, point.first, point.second, path)) onAction(action)
        }

        /**
         * Zero-perceived-latency pinyin echo: on the UI thread, the instant a
         * letter key goes DOWN, append the raw typed letter to the composing
         * preview (no separator yet) so fast typists see their keystroke
         * immediately. The async decoder's formatted spelling replaces it
         * wholesale when it returns (see applyCandidates' stale guard).
         * Glide paths, secondary swipes and tool drafts keep their existing
         * candidate rendering untouched.
         */
        private fun echoPressedLetter(spec: ImeKeySpec) {
            val text = spec.action as? ImeKeyAction.Text ?: return
            val letter = text.value.singleOrNull()?.lowercaseChar() ?: return
            if (letter !in 'a'..'z') return
            if (currentLanguage != ImeTypingLanguage.PINYIN || currentLayer != ImeKeyboardLayer.LETTERS) return
            if (studioOwner?.blocked == true || toolEditor?.isTranslation == false) return
            val base = candidatePreedit.orEmpty()
            if (base.any { it !in 'a'..'z' && it != '\'' }) return
            val pending = pendingPinyinEcho
            if (pending != null && !pending.startsWith(base)) {
                // The decoder already answered past our echo; trust it.
                pendingPinyinEcho = null
                return
            }
            val next = base + letter
            pendingPinyinEcho = next
            candidatePreedit = next
            spelling = ImePinyinDisplay.from(next, null)
            candidateStrip.composing = true
            paintDraft()
            updatePreeditVisibility()
            scrollPreeditToEnd()
        }

        private var preeditScrollPending = false
        private fun scrollPreeditToEnd() {
            if (preeditScrollPending) return
            preeditScrollPending = true
            preeditScroll.post { preeditScrollPending = false; preeditScroll.fullScroll(android.view.View.FOCUS_RIGHT) }
        }

        private fun showChoicesBubble() {
            preview.visibility=INVISIBLE
            val key=pressed?:return
            if(choiceBubble.parent==null)body.addView(choiceBubble)
            choiceBubble.removeAllViews()
            val cell=minOf(dp(48),(width/choices.size.coerceAtLeast(1))).coerceAtLeast(1)
            val token = ++choiceGeneration
            val capturedSpec = specOf(key)
            choices.forEach { text -> choiceBubble.addView(label(text,20f).apply {
                gravity=Gravity.CENTER
                contentDescription=text
                isFocusable=true
                isClickable=true
                importantForAccessibility=IMPORTANT_FOR_ACCESSIBILITY_YES
                setOnClickListener {
                    if (token == choiceGeneration && choiceBubble.isShown && key.isShown &&
                        isAttachedToWindow && !listening && !processing && specOf(key) == capturedSpec) {
                        closeAccessibleChoices()
                        cancelTouch()
                        onDirectKey(text)
                    }
                }
            },LinearLayout.LayoutParams(cell,dp(48))) }
            choiceBubble.layoutParams=FrameLayout.LayoutParams(cell*choices.size,dp(48))
            val anchor = captures.values.firstOrNull { it.key === key }?.x ?: (key.left+key.width/2f)
            val popup = ImeWindowGeometry.popup(anchor-cell*choices.size/2f,(key.top-dp(52)).toFloat(),cell*choices.size,dp(48),
                ImeWindowGeometry.Frame(0,0,width,height))
            choiceBubble.x=popup.left.toFloat();choiceBubble.y=popup.top.toFloat()
            choiceIndex = choices.size / 2
            choiceBubble.visibility=VISIBLE;choiceBubble.bringToFront();paintChoices()
        }
        private fun paintChoices() {
            choices.forEachIndexed { index,_ -> (choiceBubble.getChildAt(index) as TextView).apply {
                isSelected = index == choiceIndex
                // White card: dark labels, white text on the accent selection pill.
                setTextColor(if (isSelected) Color.WHITE else 0xFF111111.toInt())
                background = if (isSelected) android.graphics.drawable.InsetDrawable(GradientDrawable().apply {
                    setColor(palette.accent); cornerRadius = dpf(11f)
                }, dp(3)) else null
            } }
            pressed?.activeOverride=choices.getOrNull(choiceIndex)
        }
        private fun showPreview(key: KeyCapView?, override: String? = null, accented: Boolean = false) {
            val spec = specOf(key)
            if (!uxPrefs.getBoolean("ime_key_popup",true) || key == null || spec?.action !is ImeKeyAction.Text || holdingVoice) {
                preview.visibility = INVISIBLE
                return
            }
            val text = override ?: spec.label
            preview.tag="ime-key-popup"
            val scale = (width / 1080f).coerceAtLeast(0.1f)
            // Geometry is prepared by onLayout, never requested by a transient press.
            val popupWidth = preview.layoutParams.width.coerceAtMost(width)
            val popupHeight = preview.layoutParams.height
            preview.show(text, accented)
            preview.x = (key.left + key.width / 2f - popupWidth / 2f).coerceIn(0f, (width - popupWidth).coerceAtLeast(0).toFloat())
            preview.y = (key.top - popupHeight + 16f * scale).coerceIn(0f,(height-popupHeight).coerceAtLeast(0).toFloat())
            preview.animate().cancel()
            preview.alpha = if (android.animation.ValueAnimator.areAnimatorsEnabled()) 0.82f else 1f
            preview.visibility = VISIBLE
            if (android.animation.ValueAnimator.areAnimatorsEnabled()) preview.animate().alpha(1f).setDuration(70L).start()
            // Elevation supplies overlay order; bringToFront would requestLayout per press.
        }

        private fun hit(x: Float, y: Float): KeyCapView? {
            if (x < 0 || y < 0 || x >= width || y >= height) return null
            hitField?.let { field ->
                val id = field.staticHit(x,y)
                return keyById[id]
            }
            val rowIndex = (y * rows.size / height.coerceAtLeast(1)).toInt().coerceIn(0, rows.lastIndex.coerceAtLeast(0))
            val row = rows.getOrNull(rowIndex) ?: return null
            var offset = 0
            for (index in 0 until rowIndex) offset += rows[index].size
            if(keyboardForm==ImeKeyboardForm.Split&&row.size>1){val middle=row.size/2;val a=getChildAt(offset+middle-1);val b=getChildAt(offset+middle);if(x>=a.right&&x<b.left)return null}
            var nearest: KeyCapView? = null
            var distance = Float.POSITIVE_INFINITY
            for (index in row.indices) {
                val key = getChildAt(offset + index) as? KeyCapView ?: continue
                val next = abs(x - (key.left + key.right) / 2f)
                if (next < distance) { distance = next; nearest = key }
            }
            return nearest
        }

        fun pointerIsActive():Boolean=arbiter.active
        fun cancelTouch(reason: ImeUiTrace.CancelReason = ImeUiTrace.CancelReason.EXPLICIT) {
            uiTrace.cancel(reason)
            if (inkPointer) { inkPointer = false; letterInk.reset() }
            inkGate.end(); recycleInkDown()
            val wasHoldingVoice = holdingVoice
            arbiter.cancel()
            if (wasHoldingVoice) revokeVoiceCancel()
            captures.values.forEach { it.repeatValid=false;it.key.isPressed=false;it.key.activeOverride=null;it.key.cursorSlideActive=false;it.key.invalidate() }
            captures.clear()
            publishKeys()
            handler.removeCallbacks(pulse)
            closeAccessibleChoices()
            choices=emptyList();choiceIndex=0;choiceBubble.visibility=GONE
            preview.animate().cancel(); preview.alpha=1f
            visualOwner=null;pressed=null;preview.visibility=INVISIBLE;hideClearPreview()
            if (cancelSpace == null) {
                holdingVoice=false;voiceCancelled=false
                parent?.requestDisallowInterceptTouchEvent(false)
            }
        }

        override fun onVisibilityChanged(changedView: View, visibility: Int) {
            super.onVisibilityChanged(changedView, visibility)
            // May be called by View's constructor before grid state exists.
            if (visibility != VISIBLE && accessibleChoiceOwner != null) cancelTouch()
        }

        override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
            super.onWindowFocusChanged(hasWindowFocus)
            if(!hasWindowFocus) cancelTouch()
        }

        override fun onDetachedFromWindow() {
            cancelTouch()
            super.onDetachedFromWindow()
        }
    }

    internal class LevelView(context: Context, palette: ImePalette) : View(context) {
        private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
        private val samples = FloatArray(16)
        private val displayed = FloatArray(samples.size)
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = palette.accent; strokeCap = Paint.Cap.ROUND }
        fun push(value: Float) {
            samples.copyInto(samples, 1, 0, samples.lastIndex)
            samples[0] = kotlin.math.sqrt(value)
            postInvalidateOnAnimation()
        }
        fun clear() { samples.fill(0f); displayed.fill(0f); invalidate() }
        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val spacing = minOf(width / 32f, dp(9).toFloat())
            paint.strokeWidth = spacing * .56f
            val animate = android.animation.ValueAnimator.areAnimatorsEnabled()
            var settling = false
            val mid = height / 2f
            for (i in samples.indices) {
                val delta = samples[i] - displayed[i]
                if (animate && kotlin.math.abs(delta) > .01f) {
                    displayed[i] += delta * (if (delta > 0) .48f else .25f)
                    settling = true
                } else displayed[i] = samples[i]
                val half = dp(1) + minOf(height * .4f, dp(36).toFloat()) * displayed[i]
                val offset = i * spacing
                canvas.drawLine(width / 2f + offset, mid - half, width / 2f + offset, mid + half, paint)
                if (i != 0) canvas.drawLine(width / 2f - offset, mid - half, width / 2f - offset, mid + half, paint)
            }
            if (settling) postInvalidateOnAnimation()
        }
    }
}
