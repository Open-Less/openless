package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Rect
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs

internal fun imeNumberRowExtraPx(panelHeight: Int, toolbarHeight: Int): Int =
    ((panelHeight - toolbarHeight).coerceAtLeast(0) * 66f / 718f + .5f).toInt()

/** Owns the actual interactive rectangle for every IME page. Floating size is
 * independent of docked height; corner grips overlay the content, never extend it. */
internal class ImeFlexShell(context: Context, private val content: View) : ViewGroup(context), SharedPreferences.OnSharedPreferenceChangeListener {
    private var overlay: ViewGroup? = null
    private var overhang = 0
    private var bottomInset = 0
    private val gutter = Rect()
    private val gutterPaint = android.graphics.Paint()
    fun attachOverlay(layer: ViewGroup?) {
        if (overlay === layer) return
        overlay?.let(::removeView)
        overlay = layer
        if (layer != null) {
            (layer.parent as? ViewGroup)?.removeView(layer)
            addView(layer)
            if (voiceMode) layer.visibility = INVISIBLE
        }
    }
    override fun dispatchDraw(canvas: android.graphics.Canvas) {
        if (!gutter.isEmpty) canvas.drawRect(gutter, gutterPaint)
        super.dispatchDraw(canvas)
    }
    override fun drawChild(canvas: android.graphics.Canvas, child: View, drawingTime: Long): Boolean {
        val save = canvas.save()
        if (floating && !voiceMode && (child === content || child === controls.rail)) {
            val path = android.graphics.Path().apply {
                addRoundRect(android.graphics.RectF(visualBounds).apply { top -= controls.rail.height }, dp(12).toFloat(), dp(12).toFloat(), android.graphics.Path.Direction.CW)
            }
            canvas.clipPath(path)
        }
        val drawn = super.drawChild(canvas, child, drawingTime)
        canvas.restoreToCount(save)
        return drawn
    }
    private var motionStreamBlocked = false
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) motionStreamBlocked = ImeMotionGate.blocked(content)
        if (motionStreamBlocked || ImeMotionGate.blocked(content)) {
            if (!motionStreamBlocked) {
                val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                try { super.dispatchTouchEvent(cancel) } finally { cancel.recycle() }
            }
            motionStreamBlocked = event.actionMasked != MotionEvent.ACTION_UP && event.actionMasked != MotionEvent.ACTION_CANCEL
            return true
        }
        return super.dispatchTouchEvent(event)
    }
    private val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private val density get() = resources.displayMetrics.density
    private fun dp(n: Int) = (n * density).toInt()
    private val form get() = if (!voiceMode && (context as? OpenLessImeService)?.compactHardwarePanel() == true)
        ImeKeyboardForm.Normal else ImeKeyboardForm.entries.firstOrNull { it.name == prefs.getString("ime_keyboard_form", "Normal") } ?: ImeKeyboardForm.Normal
    val hardwareOverlay get() = !voiceMode && (context as? OpenLessImeService)?.compactHardwarePanel() == true
    val floating get() = form == ImeKeyboardForm.Floating
    var onBoundsChanged: (() -> Unit)? = null
    private var toolPosition: android.graphics.Point? = null
    private var composing = false
    fun dragHardwareTools(dx: Int, dy: Int) {
        if (!hardwareOverlay) return
        val point = toolPosition ?: android.graphics.Point(visualBounds.left, visualBounds.top)
        point.offset(dx, dy)
        toolPosition = point
        requestLayout()
    }
    private var offsetX = prefs.getInt("ime_floating_x", 50) / 100f
    private var lift = prefs.getInt("ime_floating_y", 0) * density
    private var floatingWidth = prefs.getInt("ime_floating_width_dp", 0)
    private var floatingHeight = prefs.getInt("ime_floating_height_dp", 0)
    private var downX = 0f; private var downY = 0f
    private var originX = 0f; private var originLift = 0f
    private var originBounds = Rect()
    private var eligible = false; private var dragging = false
    private var resizing = false
    private var resizeLeft = false
    private var resizeTop = false
    private var resizeBounds: Rect? = null
    private var visualWidth = 0
    private var visualHeight = 0
    private var visualBounds = Rect()
    private var safeFrame = ImeWindowGeometry.Frame(0,0,0,0)
    private var safeInsets = ImeWindowGeometry.Insets()
    private var lastForm: ImeKeyboardForm? = null
    private var standaloneEditor: ImeDockedPositionEditor? = null
    private var editorInsetTop: Int? = null
    val positionEditor: ImeDockedPositionEditor? get() = standaloneEditor ?: mountedTypingPanel?.positionEditor
    val mountedTypingPanel: ImeTypingPanel? get() = content.findTypingPanel()
    // Clipboard and stroke replace the typing view, not its footprint. Keep
    // only the row policy so a height edit still recomputes both measurements.
    private var reserveNumberRow = false
    fun numberRowExtraPx(panelHeight: Int): Int =
        if (reserveNumberRow) imeNumberRowExtraPx(panelHeight, dp(54)) else 0

    fun showStandaloneEditor() {
        if (standaloneEditor != null || floating || hardwareOverlay) return
        cancelContentTouches()
        standaloneEditor = ImeDockedPositionEditor(context, prefs, { content.requestLayout() }, ::dismissStandaloneEditor, palette = palette)
        addView(standaloneEditor)
        content.requestLayout()
    }
    fun dismissStandaloneEditor() {
        val editor = standaloneEditor ?: return
        standaloneEditor = null
        removeView(editor)
        content.requestLayout()
    }
    private fun choosingText(view: View): Boolean = when (view) {
        is ImeTypingPanel -> view.choosingText
        is ViewGroup -> (0 until view.childCount).any { choosingText(view.getChildAt(it)) }
        else -> false
    }
    private fun View.findTypingPanel(): ImeTypingPanel? = when (this) {
        is ImeTypingPanel -> this
        is ViewGroup -> (0 until childCount).firstNotNullOfOrNull { getChildAt(it).findTypingPanel() }
        else -> null
    }
    private fun extensionHeight() = content.findTypingPanel()?.toolExtensionHeightPx ?: 0
    override fun onApplyWindowInsets(insets: android.view.WindowInsets): android.view.WindowInsets {
        val next = ImeGestureInsets.fourSides(insets)
        // Avoid a redundant second layout pass when insets did not change;
        // the size editor re-applies insets on every committed drag.
        if (next != safeInsets) {
            safeInsets = next
            requestLayout()
        }
        return super.onApplyWindowInsets(insets)
    }
    private fun cancelContentTouches(view: View = content) {
        if (view === content) {
            val now = android.os.SystemClock.uptimeMillis()
            val cancel = MotionEvent.obtain(now,now,MotionEvent.ACTION_CANCEL,0f,0f,0)
            try { content.dispatchTouchEvent(cancel) } finally { cancel.recycle() }
            content.cancelPendingInputEvents()
        }
        if(view is ImeTypingPanel) view.cancelInteractions(ImeUiTrace.CancelReason.GEOMETRY)
        else if(view is ViewGroup) for(i in 0 until view.childCount) cancelContentTouches(view.getChildAt(i))
    }
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val palette get() = ImePalette.resolve(when (prefs.getString("theme_mode", null)) {
        "dark" -> true
        "light" -> false
        else -> resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK != android.content.res.Configuration.UI_MODE_NIGHT_NO
    })
    // Invisible resize hot-zones only: no corner glyphs/boxes are drawn at the
    // four floating corners; the 24dp rects still receive the drag (see
    // onInterceptTouchEvent/onTouchEvent) so size adjustment keeps working.
    private val corners = listOf("top-left", "top-right", "bottom-left", "bottom-right").mapIndexed { index, name ->
        TextView(context).apply {
            tag = "ime-resize-$name"
            text = ""
            alpha = 0f
            textSize = 18f; gravity = android.view.Gravity.CENTER
            contentDescription = "拖动${listOf("左上", "右上", "左下", "右下")[index]}角调整键盘大小"
        }
    }
    private val handControls = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL; tag = "ime-shell-onehand-controls"
        fun button(text: String, action: () -> Unit) = TextView(context).apply {
            this.text = text; gravity = android.view.Gravity.CENTER
            setTextColor(palette.text); setBackgroundColor(palette.surface); setOnClickListener { action() }
        }
        addView(button("⇄\n切换手位") { prefs.edit().putString("ime_keyboard_form", if (form == ImeKeyboardForm.Right) "Left" else "Right").apply() }, LinearLayout.LayoutParams(-1, 0, 1f))
        addView(button("↔\n退出单手") { prefs.edit().putString("ime_keyboard_form", "Normal").apply() }, LinearLayout.LayoutParams(-1, 0, 1f))
    }
    private var voiceMode = false
    // Keep the body and its drag limits stable when the preedit replaces the rail.
    private val railReserve get() = if (floating && !voiceMode) minOf(dp(40), safeFrame.height / 4) else 0
    var refreshVoice: () -> Unit = {}
    val controls = ImeFloatingControls(context, palette,
        switch = { if (floating) setVoice(!voiceMode) },
        dock = { prefs.edit().putString("ime_keyboard_form", ImeKeyboardForm.Normal.name).apply() })
    private fun applyOpacity() {
        val value = ImeFloatingPolicy.alpha(floating, prefs.getInt(ImeFloatingPolicy.OPACITY, 100))
        content.alpha = value; controls.voice.alpha = value; controls.rail.alpha = value
    }
    fun exitFloatingVoice() = setVoice(false)
    private fun setVoice(active: Boolean) {
        if (active == voiceMode) return
        cancelContentTouches(); finishGesture(false)
        voiceMode = active; controls.showVoice(active)
        content.visibility = if (active) INVISIBLE else VISIBLE
        overlay?.visibility = content.visibility
        refreshVoice(); requestLayout()
    }
    init { tag = "ime-flex-shell"; addView(content); addView(controls.rail); addView(controls.voice); addView(handControls); corners.forEach { addView(it) }; clipChildren = true }
    override fun onAttachedToWindow() { super.onAttachedToWindow(); prefs.registerOnSharedPreferenceChangeListener(this) }
    override fun onDetachedFromWindow() { prefs.unregisterOnSharedPreferenceChangeListener(this); finishGesture(false); super.onDetachedFromWindow() }
    override fun onSharedPreferenceChanged(p: SharedPreferences?, key: String?) {
        if (key == ImeFloatingPolicy.OPACITY) return applyOpacity()
        if (key == "ime_keyboard_form" && !floating) setVoice(false)
        if (key == "ime_keyboard_form" || key?.startsWith("ime_floating_") == true) {
            offsetX = prefs.getInt("ime_floating_x", 50) / 100f
            lift = prefs.getInt("ime_floating_y", 0) * density
            floatingWidth = prefs.getInt("ime_floating_width_dp", 0)
            floatingHeight = prefs.getInt("ime_floating_height_dp", 0)
            requestLayout(); onBoundsChanged?.invoke()
        }
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        val available = if (MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.UNSPECIFIED) resources.displayMetrics.heightPixels - dp(48) else MeasureSpec.getSize(heightMeasureSpec)
        val origin = IntArray(2); getLocationInWindow(origin)
        safeFrame = if(safeInsets == ImeWindowGeometry.Insets()) ImeWindowGeometry.Frame(0,0,w,available)
        else ImeWindowGeometry.safeLocal(w,available,origin[0],origin[1],
            rootView.width.takeIf { rootView !== this && it > 0 } ?: (w+origin[0]),
            rootView.height.takeIf { rootView !== this && it > 0 } ?: (available+origin[1]),safeInsets)
        bottomInset = available - safeFrame.bottom
        val safeWidth = safeFrame.width.coerceAtLeast(1)
        val cw = when (form) {
            ImeKeyboardForm.Floating -> (resizeBounds?.width() ?: if (floatingWidth > 0) dp(floatingWidth) else (safeWidth * .8f).toInt()).coerceIn(minOf(safeWidth, dp(316)), safeWidth)
            ImeKeyboardForm.Left, ImeKeyboardForm.Right -> (safeWidth * .78f).toInt().coerceAtLeast(1)
            else -> safeWidth
        }
        val layer = overlay
        // The transparent slot is part of the docked footprint, not of the body.
        // Visibility changes inside the overlay must never change either measurement.
        // Reserve the same transparent slot even when this mode has no preedit pill.
        val hardware = hardwareOverlay
        layer?.visibility = if (hardware || voiceMode) INVISIBLE else VISIBLE
        overhang = if (hardware) 0 else minOf(dp(52), (safeFrame.height - 1).coerceAtLeast(0))
        gutterPaint.color = palette.surface
        val showRail = floating && !voiceMode && !choosingText(content)
        val railHeight = if (showRail) railReserve else 0
        controls.rail.visibility = if (showRail) VISIBLE else GONE
        controls.voice.visibility = if (voiceMode) VISIBLE else GONE
        controls.rail.measure(MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(railHeight, MeasureSpec.EXACTLY))
        applyOpacity()
        val typingPanel = content.findTypingPanel()
        if (typingPanel != null) {
            reserveNumberRow = typingPanel.numberRowExtraPx(dp(OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP)) > 0
        }
        val extension = typingPanel?.toolExtensionHeightPx ?: 0
        // Raised editors own the space above the keys. On short displays give up
        // unused spelling headroom before compressing the keyboard itself.
        val maxHeight = (safeFrame.height - when {
            floating -> railReserve
            extension > 0 -> 0
            else -> overhang
        }).coerceAtLeast(1)
        val chosenHeight = resizeBounds?.height() ?: if (floatingHeight > 0) dp(floatingHeight) + extension else 0
        val heightSpec = if (floating && chosenHeight > 0) MeasureSpec.makeMeasureSpec(chosenHeight.coerceIn(minOf(dp(260)+extension, maxHeight), minOf(dp(520)+extension, maxHeight)), MeasureSpec.EXACTLY) else MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
        if (hardware) {
            val bar = typingPanel?.hardwareBar
            composing = bar?.composing == true
            visualWidth = minOf(dp(bar?.widthDp ?: 168), safeWidth)
            visualHeight = minOf(dp(bar?.heightDp ?: 40), maxHeight)
            content.measure(MeasureSpec.makeMeasureSpec(visualWidth, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(visualHeight, MeasureSpec.EXACTLY))
        } else if (voiceMode) {
            visualWidth = minOf(dp(164), safeWidth)
            visualHeight = minOf(controls.voiceHeight, maxHeight)
            controls.voice.measure(MeasureSpec.makeMeasureSpec(visualWidth, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(visualHeight, MeasureSpec.EXACTLY))
        } else if (floating) {
            // Reflow in the actual surface width. Text, hit cells and popup anchors
            // share local coordinates; shrinking the entire tree destroys font minima.
            content.scaleX = 1f; content.scaleY = 1f
            content.measure(MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY), heightSpec)
            val bounded = content.measuredHeight.coerceIn(minOf(dp(260) + extension, maxHeight), maxHeight)
            if (bounded != content.measuredHeight) content.measure(MeasureSpec.makeMeasureSpec(cw,MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(bounded,MeasureSpec.EXACTLY))
            visualWidth = content.measuredWidth; visualHeight = content.measuredHeight
        } else {
            content.scaleX = 1f; content.scaleY = 1f
            content.measure(MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY), heightSpec)
            if (content.measuredHeight > maxHeight) content.measure(MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(maxHeight, MeasureSpec.EXACTLY))
            visualWidth = content.measuredWidth; visualHeight = content.measuredHeight
        }
        if (!floating && extension > 0) overhang = minOf(overhang, (safeFrame.height - visualHeight).coerceAtLeast(0))
        layer?.measure(MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(overhang, MeasureSpec.EXACTLY))
        // Never resize the window on editor entry, drag or exit. The unused
        // envelope is transparent, outside touchBounds and outside app insets.
        val bodyBudget = if (!hardware && !floating) {
            val maximum = dp(OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP)
            // A wrap-content IME must already have room for the raised editor.
            // Otherwise opening it grows the window and moves the inset boundary.
            // Landscape: the stored 420dp ceiling cannot fit a short screen.
            // Budget only what this orientation can actually show (plus the
            // raised-editor allowance), so the window does not stretch past
            // the screen and then squish the keys back down in onLayout.
            val landscape = safeFrame.width > safeFrame.height
            val usable = (safeFrame.height - overhang).coerceAtLeast(1)
            val orientationCap = ImeSurfaceLayout.dockedKeyboardHeight(
                preferred = maximum,
                screenHeight = safeFrame.height,
                landscape = landscape,
                minimumKeyboard = dp(220),
                editorMargin = dp(48),
            )
            val boundedMaximum = if (landscape) minOf(maximum, orientationCap.coerceAtMost(usable)) else maximum
            boundedMaximum + dp(OpenLessImeService.MAX_KEYBOARD_RAISE_DP) + numberRowExtraPx(boundedMaximum) +
                dp(maxOf(ImeToolEditor.HEIGHT_DP, ImeTypingPanel.COMPUTER_EXTENSION_HEIGHT_DP))
        } else visualHeight
        val h = resolveSize(if (floating || hardware) available else maxOf(bodyBudget, visualHeight) + overhang + safeFrame.top + bottomInset, heightMeasureSpec)
        standaloneEditor?.measure(MeasureSpec.makeMeasureSpec(visualWidth, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec((visualHeight - dp(standaloneEditor?.raiseDp ?: 0)).coerceAtLeast(1), MeasureSpec.EXACTLY))
        corners.forEach {
            it.visibility = if (floating && !voiceMode) VISIBLE else GONE
            it.setTextColor(palette.text)
            it.measure(MeasureSpec.makeMeasureSpec(dp(24), MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(dp(24), MeasureSpec.EXACTLY))
        }
        handControls.visibility = if (form == ImeKeyboardForm.Left || form == ImeKeyboardForm.Right) VISIBLE else GONE
        if (handControls.visibility == VISIBLE) handControls.measure(MeasureSpec.makeMeasureSpec((safeFrame.width - cw).coerceAtLeast(0), MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(minOf(h, safeFrame.height, dp(160)), MeasureSpec.EXACTLY))
        setMeasuredDimension(w, h)
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val gap = (safeFrame.width - visualWidth).coerceAtLeast(0)
        if (hardwareOverlay) {
            val origin = IntArray(2)
            getLocationOnScreen(origin)
            val cursor = (context as OpenLessImeService).hardwareCursor.takeIf { composing }
            val tools = toolPosition.takeUnless { composing }
            val left = safeFrame.left
            val top = safeFrame.top
            val maxX = left + gap
            val maxY = (safeFrame.bottom - visualHeight).coerceAtLeast(top)
            val x = cursor?.let { (it.left.toInt() - origin[0]).coerceIn(left, maxX) } ?: tools?.x?.coerceIn(left, maxX) ?: (left + gap / 2)
            val y = cursor?.let {
                val below = it.bottom.toInt() - origin[1] + dp(4)
                val above = it.top.toInt() - origin[1] - dp(4) - visualHeight
                (if (below <= maxY) below else above).coerceIn(top, maxY)
            } ?: tools?.y?.coerceIn(top, maxY) ?: maxY
            tools?.set(x, y)
            visualBounds.set(x, y, x + visualWidth, y + visualHeight)
            content.layout(x, y, visualBounds.right, visualBounds.bottom)
            gutter.setEmpty()
            onBoundsChanged?.invoke()
            return
        }
        val railHeight = if (floating) controls.rail.measuredHeight else 0
        val room = (minOf(height,safeFrame.bottom) - safeFrame.top - railReserve - visualHeight).coerceAtLeast(0)
        // Re-anchor after rotation without persisting the clamp: the stored
        // portrait lift must survive a round-trip through landscape.
        val anchoredLift = ImeSurfaceLayout.floatingPosition(
            offsetXFraction = offsetX,
            liftPx = lift.toInt(),
            frameWidth = safeFrame.width,
            frameHeight = minOf(height, safeFrame.bottom) - safeFrame.top - railReserve,
            cardWidth = visualWidth,
            cardHeight = visualHeight,
        ).second.toFloat()
        val x = safeFrame.left + when (form) { ImeKeyboardForm.Right -> gap; ImeKeyboardForm.Floating -> resizeBounds?.left?.minus(safeFrame.left)?.coerceIn(0, gap) ?: (gap * offsetX.coerceIn(0f, 1f)).toInt(); else -> 0 }
        val y = if (floating) {
            safeFrame.top + railReserve + (resizeBounds?.top?.minus(safeFrame.top + railReserve)?.coerceIn(0, room) ?: (room - anchoredLift.toInt()))
        } else {
            // Bottom-anchor the body within the dock; the slot lies above it.
            (height - visualHeight - bottomInset).coerceAtLeast(safeFrame.top)
        }
        val nextBounds = Rect(x,y,x+visualWidth,y+visualHeight)
        if (lastForm != form || nextBounds.width() != visualBounds.width() || (positionEditor == null && nextBounds.height() != visualBounds.height()) ||
            (floating && nextBounds != visualBounds)) cancelContentTouches()
        lastForm = form
        if (floating) controls.rail.layout(x, y - railHeight, x + visualWidth, y)
        if (voiceMode) controls.voice.layout(x, y, x + visualWidth, y + visualHeight)
        else content.layout(x, y, x + content.measuredWidth, y + content.measuredHeight)
        standaloneEditor?.let { it.layout(x, y, x + visualWidth, y + it.measuredHeight) }
        visualBounds.set(x, y, x + visualWidth, y + visualHeight)
        editorInsetTop = if (!floating && positionEditor != null) editorInsetTop ?: y else null
        // The preedit overhang is transparent, not a resize rail. Keep top
        // grips on the keyboard body so empty space beside the pill passes through.
        val keyboardTop = visualBounds.top - railHeight
        val layerTop = if (floating && y - railHeight - overhang < safeFrame.top) y else y - railHeight - overhang
        overlay?.layout(x, layerTop, x + visualWidth, layerTop + overhang)
        gutter.setEmpty()
        if (floating) corners.forEachIndexed { index, grip ->
            val gx = if (index % 2 == 0) visualBounds.left else visualBounds.right - grip.measuredWidth
            val gy = if (index < 2) keyboardTop else visualBounds.bottom - grip.measuredHeight
            grip.layout(gx, gy, gx + grip.measuredWidth, gy + grip.measuredHeight)
        }
        if (handControls.visibility == VISIBLE) {
            val hx = if (form == ImeKeyboardForm.Right) safeFrame.left else content.right
            gutter.set(hx, keyboardTop, hx + handControls.measuredWidth, visualBounds.bottom)
            val hy = keyboardTop + (gutter.height() - handControls.measuredHeight).coerceAtLeast(0)/2
            handControls.layout(hx, hy, hx + handControls.measuredWidth, hy + handControls.measuredHeight)
        }
        onBoundsChanged?.invoke()
    }
    // Resize and saved height refer only to the body. The rail has its own inset union.
    fun touchBounds() = Rect(visualBounds)
    /** Local top of the persistent keyboard, excluding transient tool strips. */
    fun mainKeyboardTop(): Int = if (hardwareOverlay || voiceMode) visualBounds.top else
        editorInsetTop ?: (visualBounds.top + extensionHeight().coerceAtMost(visualHeight))
    /** Complete window safe domain, not the keyboard surface; draft/pills may extend above it. */
    fun safeWindowBounds(): Rect {
        val origin=IntArray(2); rootView.getLocationInWindow(origin)
        val local=ImeWindowGeometry.safeLocal(rootView.width,rootView.height,origin[0],origin[1],
            origin[0]+rootView.width,origin[1]+rootView.height,safeInsets)
        return Rect(origin[0]+local.left,origin[1]+local.top,origin[0]+local.right,origin[1]+local.bottom)
    }
    private fun toolbarHit(x: Float, y: Float): Boolean {
        fun visit(v: View): Boolean {
            if (v.visibility != VISIBLE) return false
            if (v is ImeKeyboardHeader) {
                val rect = Rect(0, 0, v.width, v.height); offsetDescendantRectToMyCoords(v, rect)
                val sx = content.scaleX; val sy = content.scaleY
                val localX = content.left + (x - content.left) / sx
                val localY = content.top + (y - content.top) / sy
                return rect.contains(localX.toInt(), localY.toInt())
            }
            return v is ViewGroup && (0 until v.childCount).any { visit(v.getChildAt(it)) }
        }
        return visit(content)
    }
    override fun requestDisallowInterceptTouchEvent(disallowIntercept: Boolean) {
        // A captured child gesture (notably toolbar voice hold) outranks shell dragging.
        super.requestDisallowInterceptTouchEvent(disallowIntercept)
    }
    override fun onInterceptTouchEvent(e: MotionEvent): Boolean {
        if (!floating) return false
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                resizing = !voiceMode && corners.any {
                    e.x >= it.left && e.x < it.right && e.y >= it.top && e.y < it.bottom
                }
                eligible = resizing || (controls.rail.visibility == VISIBLE && e.y >= controls.rail.top && e.y < controls.rail.bottom) ||
                    (!voiceMode && toolbarHit(e.x, e.y)) ||
                    (voiceMode && visualBounds.contains(e.x.toInt(), e.y.toInt()) && controls.canDragVoice(e.x - visualBounds.left))
                dragging = false
                resizeLeft = e.x < visualBounds.exactCenterX()
                resizeTop = e.y < visualBounds.exactCenterY()
                downX = e.x; downY = e.y; originX = offsetX; originLift = lift
                originBounds = Rect(visualBounds)
            }
            MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_CANCEL -> finishGesture(false)
            MotionEvent.ACTION_MOVE -> if (eligible && (abs(e.x - downX) > slop || abs(e.y - downY) > slop)) {
                dragging = true
                parent?.requestDisallowInterceptTouchEvent(true)
                // The intercepting MOVE only cancels the child. Apply its delta now.
                onTouchEvent(e)
                return true
            }
        }
        return dragging
    }
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (!dragging) {
            // If no child consumed DOWN, the shell owns the stream itself.
            if (!resizing) return false
            if (e.actionMasked == MotionEvent.ACTION_DOWN) return true
            if (e.actionMasked != MotionEvent.ACTION_MOVE) { finishGesture(false); return true }
            if (abs(e.x - downX) <= slop && abs(e.y - downY) <= slop) return true
            dragging = true
            parent?.requestDisallowInterceptTouchEvent(true)
        }
        when (e.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                if (resizing) {
                    val dx = (e.x - downX).toInt(); val dy = (e.y - downY).toInt()
                    val maxW = if (resizeLeft) originBounds.right-safeFrame.left else safeFrame.right-originBounds.left
                    val newW = (originBounds.width() + if (resizeLeft) -dx else dx).coerceIn(minOf(dp(316), maxW), maxW)
                    val maxH = (if (resizeTop) originBounds.bottom-safeFrame.top-railReserve else minOf(height,safeFrame.bottom)-originBounds.top).coerceAtLeast(1)
                    val extension = extensionHeight()
                    val newH = (originBounds.height() + if (resizeTop) -dy else dy).coerceIn(minOf(dp(260)+extension, maxH), minOf(dp(520)+extension, maxH))
                    val x = if (resizeLeft) originBounds.right - newW else originBounds.left
                    val y = if (resizeTop) originBounds.bottom - newH else originBounds.top
                    resizeBounds = Rect(x, y, x + newW, y + newH)
                } else {
                    offsetX = (originX + (e.x - downX) / (safeFrame.width - visualWidth).coerceAtLeast(1)).coerceIn(0f, 1f)
                    lift = (originLift - (e.y - downY)).coerceIn(0f, (minOf(height,safeFrame.bottom)-safeFrame.top-railReserve-visualHeight).coerceAtLeast(0).toFloat())
                }
                requestLayout()
            }
            MotionEvent.ACTION_UP -> finishGesture(true)
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> finishGesture(false)
        }
        return true
    }
    private fun finishGesture(persist: Boolean) {
        if (dragging && !persist) { offsetX = originX; lift = originLift }
        if (dragging && persist) {
            resizeBounds?.let {
                floatingWidth = (it.width() / density).toInt(); floatingHeight = ((it.height() - extensionHeight()).coerceAtLeast(dp(260)) / density).toInt()
                offsetX = (it.left-safeFrame.left).toFloat() / (safeFrame.width-it.width()).coerceAtLeast(1)
                lift = (minOf(height,safeFrame.bottom)-it.bottom).coerceAtLeast(0).toFloat()
            }
            prefs.edit().putInt("ime_floating_width_dp", floatingWidth).putInt("ime_floating_height_dp", floatingHeight)
                .putInt("ime_floating_x", (offsetX * 100).toInt()).putInt("ime_floating_y", (lift / density).toInt()).apply()
        }
        resizeBounds = null; dragging = false; eligible = false; resizing = false
        parent?.requestDisallowInterceptTouchEvent(false)
        requestLayout()
    }
}
