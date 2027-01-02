package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.roundToInt

/** Line icons for the editor's four round action buttons, drawn with an
 *  anti-aliased stroke paint (no font glyphs, so rendering does not depend
 *  on the device font covering the symbol). [MOVE] is a four-way move
 *  cross, [RESET] an arc with an arrowhead, [CANCEL] an x, [CONFIRM] a check. */
internal enum class ActionIconKind { MOVE, RESET, CANCEL, CONFIRM }

/** One round, borderless editor action button: a uniform circular fill
 *  with a centred fine line icon. The view is always square (enforced by
 *  the editor's sizing math), so the fill reads as a circle. */
internal class ActionIconView(
    context: Context,
    private val kind: ActionIconKind,
    private val fg: Int,
    private val fill: Int,
) : View(context) {
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL; color = fill
    }
    private val linePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
        color = fg
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val w = width.toFloat(); val h = height.toFloat()
        if (w <= 0f || h <= 0f) return
        val side = minOf(w, h)
        val cx = w / 2f; val cy = h / 2f
        canvas.drawCircle(cx, cy, side / 2f, fillPaint)
        // Fine line weight, scaled to the button so small (narrow-screen)
        // buttons keep the same proportions as the preferred 56dp ones.
        linePaint.strokeWidth = (side * 0.048f).coerceAtLeast(1.5f)
        val half = side * 0.26f
        fun line(x1: Float, y1: Float, x2: Float, y2: Float) =
            canvas.drawLine(cx + x1, cy + y1, cx + x2, cy + y2, linePaint)
        fun arrowhead(tipX: Float, tipY: Float, dirX: Float, dirY: Float) {
            // Offsets are relative to the centre; line() adds cx/cy.
            val len = side * 0.095f
            val backX = tipX - dirX * len; val backY = tipY - dirY * len
            val perpX = -dirY; val perpY = dirX
            val spread = len * 0.92f
            line(tipX, tipY, backX + perpX * spread, backY + perpY * spread)
            line(tipX, tipY, backX - perpX * spread, backY - perpY * spread)
        }
        when (kind) {
            ActionIconKind.MOVE -> {
                line(-half, 0f, half, 0f); line(0f, -half, 0f, half)
                arrowhead(half, 0f, 1f, 0f); arrowhead(-half, 0f, -1f, 0f)
                arrowhead(0f, half, 0f, 1f); arrowhead(0f, -half, 0f, -1f)
            }
            ActionIconKind.RESET -> {
                val r = side * 0.215f
                canvas.drawArc(RectF(cx - r, cy - r, cx + r, cy + r), -90f, 295f, false, linePaint)
                arrowhead(0f, -r, -1f, 0f)
            }
            ActionIconKind.CANCEL -> {
                val d = side * 0.20f
                line(-d, -d, d, d); line(d, -d, -d, d)
            }
            ActionIconKind.CONFIRM -> {
                line(-side * 0.24f, side * 0.02f, -side * 0.07f, side * 0.19f)
                line(-side * 0.07f, side * 0.19f, side * 0.26f, -side * 0.18f)
            }
        }
    }
}

/** A live, non-typing overlay on the docked keys, like the reference adjustment sheet.
 * Raw screen coordinates keep a drag stable while the IME itself moves/resizes. */
internal class ImeDockedPositionEditor(
    context: Context,
    private val prefs: SharedPreferences,
    private val onPreview: () -> Unit,
    private val onClose: () -> Unit,
    palette: ImePalette? = null,
    visibleTopInsetPx: Int = 0,
) : FrameLayout(context) {
    companion object {
        const val SIDE_INSET_KEY = "keyboard_side_inset_dp"
        const val HEIGHT_KEY = OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP
        const val RAISE_KEY = OpenLessImeService.PREF_KEYBOARD_RAISE_DP
        const val MAX_SIDE_INSET_DP = 64
        const val SIDE_HANDLE_DP = 32
        const val ACTION_HEIGHT_DP = 64
        const val ACTION_BUTTON_DP = 56
        const val ACTION_GAP_DP = 8
        const val ACTION_GAP_MIN_DP = 4
        const val ACTION_MIN_BUTTON_DP = 32
        /** dp -> px with rounding, never truncation: truncating shrinks
         *  sizes at fractional densities (e.g. 2.75) and can leave a
         *  layout a pixel short of / over its intended extent. */
        fun dpToPxRounded(valueDp: Int, density: Float): Int =
            (valueDp * density).roundToInt().coerceAtLeast(if (valueDp > 0) 1 else 0)
        /** Gap between the four action buttons for [availableWidthPx]:
         *  the preferred [ACTION_GAP_DP], shrinking toward
         *  [ACTION_GAP_MIN_DP] only when that keeps every button at least
         *  [ACTION_MIN_BUTTON_DP]. Pure so narrow-screen layout is testable. */
        fun actionGapPx(availableWidthPx: Int, density: Float): Int {
            if (availableWidthPx <= 0) return 0
            val minButtonPx = dpToPxRounded(ACTION_MIN_BUTTON_DP, density)
            val ideal = Math.floorDiv(availableWidthPx - 4 * minButtonPx, 3)
            return ideal.coerceIn(
                dpToPxRounded(ACTION_GAP_MIN_DP, density),
                dpToPxRounded(ACTION_GAP_DP, density),
            )
        }
        /** Equal square size for the four round action buttons inside
         *  [availableWidthPx] (already frame-minus-edge-margin): the
         *  preferred [ACTION_BUTTON_DP] capped so that
         *  `4 * size + 3 * gap <= availableWidthPx` always holds (floor
         *  division, so the buttons can never overlap or overflow), and
         *  capped by [availableHeightPx] so each button stays a circle.
         *  At 320dp wide with the maximum 64dp side inset per side the
         *  available width is ~176dp, giving ~38dp buttons at an 8dp gap
         *  instead of the old fixed 304dp row overflowing the frame. */
        fun actionButtonSizePx(
            availableWidthPx: Int,
            density: Float,
            availableHeightPx: Int = Int.MAX_VALUE,
        ): Int {
            if (availableWidthPx <= 0 || availableHeightPx <= 0) return 0
            val gapPx = actionGapPx(availableWidthPx, density)
            val byWidth = Math.floorDiv(availableWidthPx - 3 * gapPx, 4)
            return minOf(dpToPxRounded(ACTION_BUTTON_DP, density), byWidth, availableHeightPx)
                .coerceAtLeast(0)
        }
        /** Alpha of the editor scrim: clearly translucent so the keys beneath
         *  stay legible instead of being covered by an opaque mask. */
        const val SCRIM_COLOR: Int = 0x33000000

        /** Overall keyboard height for a vertical drag (dragging up grows it,
         *  dragging down shrinks it), clamped to the same bounds the IME and
         *  settings page enforce. Pure so the boundary logic is unit-testable. */
        fun heightForDrag(startHeightDp: Int, dragUpDp: Int): Int =
            (startHeightDp + dragUpDp).coerceIn(
                OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP,
                OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP,
            )
        /** Raise/lift for a vertical drag on the move button (dragging up
         *  lifts the bottom-anchored keyboard, dragging down lowers it),
         *  clamped to the same raise bounds the IME enforces. Pure so the
         *  boundary logic is unit-testable, mirroring [heightForDrag]. */
        fun raiseForDrag(startRaiseDp: Int, dragUpDp: Int): Int =
            (startRaiseDp + dragUpDp).coerceIn(
                OpenLessImeService.MIN_KEYBOARD_RAISE_DP,
                OpenLessImeService.MAX_KEYBOARD_RAISE_DP,
            )
        /** Bottom-edge drag geometry: the absolute screen top and both
         *  sides stay fixed while the bottom edge follows the finger.
         *  The docked host is bottom-anchored and measures
         *  `panelPx + raisePx` (Service `RaisedKeyboardHost`), so with the
         *  window bottom fixed, `topAbs = windowBottomAbs - (panel+raise)Px`:
         *  keeping the dp sum `panel + raise` constant is exactly what fixes
         *  the top edge. Dragging the bottom edge down therefore transfers dp
         *  from raise into panel, dragging it up transfers dp from panel into
         *  raise. The requested panel is clamped to the intersection of the
         *  panel bounds with the bounds implied by the raise range at this
         *  constant sum, so an overshooting finger stops cleanly at the joint
         *  boundary instead of jittering between the two clamps.
         *  Pure/deterministic from the drag-start pair, so repeated MOVE
         *  events past a boundary always resolve to the same pair. */
        fun bottomDragPanelRaise(startPanelDp: Int, startRaiseDp: Int, dragDownDp: Int): Pair<Int, Int> {
            val minPanel = OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP
            val maxPanel = OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP
            val minRaise = OpenLessImeService.MIN_KEYBOARD_RAISE_DP
            val maxRaise = OpenLessImeService.MAX_KEYBOARD_RAISE_DP
            val totalDp = (startPanelDp + startRaiseDp).coerceIn(minPanel + minRaise, maxPanel + maxRaise)
            val panelLo = maxOf(minPanel, totalDp - maxRaise)
            val panelHi = minOf(maxPanel, totalDp - minRaise)
            if (panelHi < panelLo) {
                val panel = startPanelDp.coerceIn(minPanel, maxPanel)
                return panel to (totalDp - panel).coerceIn(minRaise, maxRaise)
            }
            val panel = (startPanelDp + dragDownDp).coerceIn(panelLo, panelHi)
            return panel to (totalDp - panel)
        }
        /** Finger travel for a bottom-edge drag as dp (positive = finger moved
         *  down, growing the panel). Rounded, not truncated, so a finger that
         *  moved an exact number of dp in px lands on that dp at fractional
         *  densities instead of losing a dp to float truncation. */
        fun bottomDragDownDp(downRawY: Float, rawY: Float, density: Float): Int =
            if (density > 0f) ((rawY - downRawY) / density).roundToInt() else 0
        const val STATUS_TOP_DP = 30
        const val STATUS_HEIGHT_DP = 32
        const val EDGE_MARGIN_DP = 24
        /** ETS resize overlay leaves >=180vp of operable width; mirror it so a
         *  narrow phone can never inset the key area shut. */
        const val MIN_OPERABLE_WIDTH_DP = 180
    }
    private val density = resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).roundToInt().coerceAtLeast(0)
    // Height of the transparent strip above the visible keyboard. The editor
    // itself keeps the full size it is measured with; only its frame,
    // handles, status and action row are laid out inside the visible rect
    // below this inset (see syncFrame), so nothing is scaled.
    internal var visibleTopInsetPx: Int = visibleTopInsetPx.coerceAtLeast(0)
        set(value) {
            val next = value.coerceAtLeast(0)
            if (field == next) return
            field = next
            syncFrame()
        }
    var panelDp = OpenLessImeService.panelHeightDp(context)
        private set
    var raiseDp = OpenLessImeService.raiseHeightDp(context)
        private set
    var insetDp = prefs.getInt(SIDE_INSET_KEY, 0).coerceIn(0, MAX_SIDE_INSET_DP).coerceAtMost(maxInsetDp())
        private set
    private var reset = false
    // Translucent scrim only: no accent frame and no opaque mask, so the
    // adjustment UI sits over a dimmed-but-visible keyboard. Palette is
    // optional so legacy callers keep the white-on-black look; IME callers
    // pass their palette for correct dark/light rendering.
    private val frameColor: Int = palette?.accent ?: Color.WHITE
    private val scrimColor: Int = SCRIM_COLOR
    private val actionTextColor: Int = palette?.text ?: Color.WHITE
    private val actionKeyColor: Int = palette?.key ?: 0xFF3A3A3A.toInt()
    private val confirmFillColor: Int = palette?.accent?.let { (it and 0x00ffffff) or (0x33000000) } ?: 0xFF3A3A3A.toInt()
    private val activePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = frameColor
        strokeWidth = dp(3).coerceAtLeast(2).toFloat()
        style = Paint.Style.STROKE
    }
    private val status = TextView(context).apply {
        gravity = Gravity.CENTER; setTextColor(actionTextColor); textSize = 12f
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private var activeEdge: String? = null
    private fun maxInsetDp(): Int {
        // Divide by the real (fractional) density and round, not by the
        // truncated density: at 2.75x the old code computed screen dp
        // against 2x and over-allowed the inset.
        val screenDp = (resources.displayMetrics.widthPixels / density).roundToInt()
        val byOperable = ((screenDp - MIN_OPERABLE_WIDTH_DP) / 2).coerceAtLeast(0)
        return minOf(MAX_SIDE_INSET_DP, byOperable)
    }
    /** Current on-screen keyboard display rectangle in editor coordinates.
     * The side inset shrinks the actual character area symmetrically, so the
     * frame, handles, overlay icons and status all follow the same rectangle. */
    private val frame = Rect()
    private var topHandle: View? = null
    private var bottomHandle: View? = null
    private var leftHandle: View? = null
    private var rightHandle: View? = null
    private var actionBar: View? = null
    private val actionButtons = mutableListOf<View>()
    private var downY = 0f
    private var startHeight = OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP
    private var startRaise = OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP
    private fun syncFrame() {
        if (width <= 0 || height <= 0) return
        val inset = (insetDp * density).roundToInt()
            .coerceAtMost(width / 2)
        // Visible rect: full width/height minus the side inset and the
        // transparent top inset. Every control below is placed inside it
        // at its real (unscaled) size; the view itself stays full-size.
        val visibleTop = visibleTopInsetPx.coerceAtMost(height)
        val visibleHeight = (height - visibleTop).coerceAtLeast(0)
        frame.set(inset, visibleTop, width - inset, height)
        val f = frame
        val sideWidth = dp(SIDE_HANDLE_DP).coerceAtMost(width)
        val edgeHeight = dp(SIDE_HANDLE_DP).coerceAtMost(visibleHeight)
        place(topHandle, f.left, visibleTop, f.right, visibleTop + edgeHeight)
        place(bottomHandle, f.left, height - edgeHeight, f.right, height)
        place(leftHandle, f.left, visibleTop, f.left + sideWidth, height)
        place(rightHandle, f.right - sideWidth, visibleTop, f.right, height)
        // Status sits below the top handle strip (not over it) and inside
        // the visible rect, so its text stays clear of the handle/keys.
        val statusTop = visibleTop + maxOf(dp(STATUS_TOP_DP), edgeHeight)
            .coerceAtMost((visibleHeight - dp(STATUS_HEIGHT_DP)).coerceAtLeast(0))
        place(status, f.left + dp(4), statusTop, f.right - dp(4), statusTop + dp(STATUS_HEIGHT_DP))
        val margin = dp(if (width < dp(360)) 8 else EDGE_MARGIN_DP)
        val actionLeft = (f.left + margin).coerceAtMost(f.right)
        val actionRight = (f.right - margin).coerceAtLeast(actionLeft)
        val actionHeight = dp(ACTION_HEIGHT_DP).coerceAtMost(visibleHeight)
        val actionTop = visibleTop + ((visibleHeight - actionHeight) / 2).coerceAtLeast(0)
        // Four equal circles sized from the width actually available
        // inside the (possibly inset) frame, so the row fits a 320dp
        // screen even at the maximum 64dp inset and never overlaps.
        val availW = (actionRight - actionLeft).coerceAtLeast(0)
        val buttonPx = actionButtonSizePx(availW, density, actionHeight)
        val gapPx = actionGapPx(availW, density)
        var paramsChanged = false
        actionButtons.forEachIndexed { index, button ->
            val startMargin = if (index == 0) 0 else gapPx / 2
            val endMargin = if (index == actionButtons.lastIndex) 0 else gapPx - gapPx / 2
            val lp = button.layoutParams as? LinearLayout.LayoutParams ?: return@forEachIndexed
            if (lp.width != buttonPx || lp.height != buttonPx ||
                lp.marginStart != startMargin || lp.marginEnd != endMargin
            ) {
                lp.width = buttonPx; lp.height = buttonPx
                lp.marginStart = startMargin; lp.marginEnd = endMargin
                button.layoutParams = lp
                paramsChanged = true
            }
        }
        if (paramsChanged) {
            // Children changed size but the bar's own extent did not, so
            // place() would skip measuring; measure it explicitly here.
            actionBar?.measure(
                MeasureSpec.makeMeasureSpec(availW, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(actionHeight, MeasureSpec.EXACTLY),
            )
        }
        place(actionBar, actionLeft, actionTop, actionRight, actionTop + actionHeight)
    }
    private fun place(view: View?, l: Int, t: Int, r: Int, b: Int) {
        val v = view ?: return
        val w = (r - l).coerceAtLeast(0)
        val h = (b - t).coerceAtLeast(0)
        if (v.measuredWidth != w || v.measuredHeight != h) {
            v.measure(
                MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY),
            )
        }
        v.layout(l, t, l + v.measuredWidth, t + v.measuredHeight)
    }
    init {
        tag = "ime-position-editor"
        setWillNotDraw(false)
        setBackgroundColor(scrimColor)
        isClickable = true
        val top = handle("ime-position-height", "上下拖动调整键盘高度", true)
        topHandle = top
        addView(top, LayoutParams(LayoutParams.MATCH_PARENT, dp(32), Gravity.TOP))
        // Bottom edge: moves only the bottom edge (panel<->raise transfer at
        // a constant sum, see handle()); the move button owns whole-keyboard lift.
        val bottom = handle("ime-position-raise", "上下拖动调整整体键盘高度", false)
        bottomHandle = bottom
        addView(bottom, LayoutParams(LayoutParams.MATCH_PARENT, dp(32), Gravity.BOTTOM))
        for (left in listOf(true, false)) {
            var downX = 0f
            var startInset = 0
            val side = View(context).apply {
                tag = if (left) "ime-position-left" else "ime-position-right"
                contentDescription = "左右拖动对称收窄按键区域"
                setOnTouchListener { _, event ->
                    when (event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> { activeEdge = if (left) "left" else "right"; invalidate() }
                        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> { activeEdge = null; invalidate() }
                    }
                    fun applyInset(deltaDp: Float) {
                        val next = (startInset + deltaDp).toInt().coerceIn(0, MAX_SIDE_INSET_DP).coerceAtMost(maxInsetDp())
                        if (insetDp == next) return
                        insetDp = next
                        preview()
                    }
                    when (event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> {
                            downX = event.rawX
                            startInset = insetDp
                            parent?.requestDisallowInterceptTouchEvent(true)
                        }
                        MotionEvent.ACTION_MOVE -> applyInset((event.rawX - downX) / density * if (left) 1 else -1)
                        MotionEvent.ACTION_UP -> {
                            applyInset((event.rawX - downX) / density * if (left) 1 else -1)
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                        MotionEvent.ACTION_CANCEL -> {
                            if (insetDp != startInset) {
                                insetDp = startInset
                                preview()
                            }
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                    }
                    true
                }
            }
            if (left) leftHandle = side else rightHandle = side
            addView(side, LayoutParams(dp(SIDE_HANDLE_DP), LayoutParams.MATCH_PARENT, if (left) Gravity.LEFT else Gravity.RIGHT))
        }
        addView(status, LayoutParams(-1, dp(STATUS_HEIGHT_DP), Gravity.TOP).apply { topMargin = dp(STATUS_TOP_DP) })
        // Four round icon buttons floating on the translucent scrim: no
        // panel rectangle behind them, only the circular button fills.
        val actions = LinearLayout(context).apply {
            tag = "ime-position-actions"
            gravity = Gravity.CENTER
            orientation = LinearLayout.HORIZONTAL
        }
        actionBar = actions
        // Self-drawn anti-aliased line icons on a uniform round fill (no
        // outline/frame, no font glyphs). Foreground defaults to the
        // palette text colour (high contrast in both themes); the confirm
        // button uses the accent foreground on a translucent accent fill.
        fun action(kind: ActionIconKind, title: String, id: String, primary: Boolean = false, run: () -> Unit) {
            val button = ActionIconView(
                context, kind,
                fg = if (primary) (palette?.accent ?: actionTextColor) else actionTextColor,
                fill = if (primary) confirmFillColor else actionKeyColor,
            ).apply {
                contentDescription = title; tag = id
                isFocusable = true
                setOnClickListener { run() }
            }
            actionButtons += button
            actions.addView(button, LinearLayout.LayoutParams(dp(ACTION_BUTTON_DP), dp(ACTION_BUTTON_DP)))
        }
        action(ActionIconKind.CANCEL, "取消", "ime-position-cancel") {
            panelDp = OpenLessImeService.panelHeightDp(context)
            raiseDp = OpenLessImeService.raiseHeightDp(context)
            insetDp = prefs.getInt(SIDE_INSET_KEY, 0).coerceIn(0, MAX_SIDE_INSET_DP).coerceAtMost(maxInsetDp())
            reset = false
            syncFrame()
            onClose()
        }
        action(ActionIconKind.RESET, "重置", "ime-position-reset") {
            panelDp = OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP
            raiseDp = OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP
            insetDp = 0
            reset = true
            preview()
        }
        // Move = the vertical raise/lift drag, exposed as a round icon
        // button for narrow screens where the 32dp edge strip is hard to
        // grab. Dragging it previews raiseDp (keyboard stays bottom-anchored
        // and is lifted); cancel restores it. Deep translucent fill keeps the
        // glyph legible over any scrim.
        run {
            var moveDownY = 0f; var moveStartRaise = raiseDp
            // Deep translucent fill on every theme keeps the light line
            // legible; the line colour already contrast-adapts via palette.
            val moveButton = ActionIconView(
                context, ActionIconKind.MOVE,
                fg = if (palette != null && !palette.dark) Color.BLACK else actionTextColor,
                fill = if (palette != null && !palette.dark) 0xB3FFFFFF.toInt() else 0xB3000000.toInt(),
            ).apply {
                contentDescription = "上下拖动移动键盘"
                tag = "ime-position-move"; isFocusable = true
            }
            moveButton.apply {
                setOnTouchListener { _, event ->
                    when (event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> {
                            moveDownY = event.rawY; moveStartRaise = raiseDp
                            activeEdge = "bottom"; invalidate()
                            parent?.requestDisallowInterceptTouchEvent(true)
                        }
                        MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> {
                            val next = raiseForDrag(moveStartRaise, ((moveDownY - event.rawY) / density).toInt())
                            if (next != raiseDp) { raiseDp = next; reset = false; preview() }
                            if (event.actionMasked == MotionEvent.ACTION_UP) {
                                activeEdge = null; invalidate()
                                parent?.requestDisallowInterceptTouchEvent(false)
                            }
                        }
                        MotionEvent.ACTION_CANCEL -> {
                            if (raiseDp != moveStartRaise) { raiseDp = moveStartRaise; preview() }
                            activeEdge = null; invalidate()
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                    }
                    true
                }
            }
            actionButtons += moveButton
            actions.addView(moveButton, LinearLayout.LayoutParams(dp(ACTION_BUTTON_DP), dp(ACTION_BUTTON_DP)))
        }
        action(ActionIconKind.CONFIRM, "确定", "ime-position-confirm", primary = true) {
            prefs.edit().apply {
                if (reset && panelDp == OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP) remove(HEIGHT_KEY) else putInt(HEIGHT_KEY, panelDp)
                if (reset && raiseDp == OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP) remove(RAISE_KEY) else putInt(RAISE_KEY, raiseDp)
                if (reset && insetDp == 0) remove(SIDE_INSET_KEY) else putInt(SIDE_INSET_KEY, insetDp)
            }.apply()
            onClose()
        }
        addView(actions, LayoutParams(-1, dp(ACTION_HEIGHT_DP), Gravity.CENTER).apply {
            leftMargin = dp(EDGE_MARGIN_DP); rightMargin = dp(EDGE_MARGIN_DP)
        })
        updateStatus()
    }
    private fun updateStatus() {
        status.text = "高度 $panelDp  ·  抬高 $raiseDp\n两侧内收 $insetDp"
    }
    private fun preview() {
        updateStatus()
        syncFrame()
        onPreview()
        invalidate()
    }
    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        syncFrame()
    }
    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        syncFrame()
    }
    private fun handle(id: String, description: String, height: Boolean) = View(context).apply {
        tag = id; contentDescription = description
        minimumHeight = dp(48); minimumWidth = dp(48)
        setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> { activeEdge = if (height) "top" else "bottom"; invalidate() }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> { activeEdge = null; invalidate() }
            }
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downY = event.rawY
                    startHeight = panelDp
                    startRaise = raiseDp
                    parent?.requestDisallowInterceptTouchEvent(true)
                }
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> {
                    if (height) {
                        // Top edge: resize the panel toward/away from the
                        // fixed bottom (raise and sides untouched).
                        val delta = ((downY - event.rawY) / density).toInt()
                        val nextHeight = heightForDrag(startHeight, delta)
                        if (nextHeight != panelDp) {
                            panelDp = nextHeight
                            reset = false
                            preview()
                        }
                    } else {
                        // Bottom edge: bottom follows the finger while the
                        // screen top and sides stay fixed, i.e. the sum
                        // panel+raise is constant (see bottomDragPanelRaise).
                        // Drag down: panel grows, raise shrinks by the same
                        // amount (clamped jointly); drag up: the reverse.
                        val (nextPanel, nextRaise) = bottomDragPanelRaise(
                            startHeight, startRaise,
                            bottomDragDownDp(downY, event.rawY, density),
                        )
                        if (nextPanel != panelDp || nextRaise != raiseDp) {
                            panelDp = nextPanel
                            raiseDp = nextRaise
                            reset = false
                            preview()
                        }
                    }
                    if (event.actionMasked == MotionEvent.ACTION_UP) parent?.requestDisallowInterceptTouchEvent(false)
                }
                MotionEvent.ACTION_CANCEL -> {
                    panelDp = startHeight
                    raiseDp = startRaise
                    preview()
                    parent?.requestDisallowInterceptTouchEvent(false)
                }
            }
            true
        }
    }
    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        if (width <= 0 || height <= 0) return
        if (frame.isEmpty) syncFrame()
        val f = frame
        if (f.right <= f.left || f.bottom <= f.top) return
        // No outer rectangle: the preview/keyboard boundary is never outlined.
        // Only the edge currently being dragged shows a thicker highlight
        // line so the touch point reads.
        val ah = activePaint.strokeWidth / 2f
        when (activeEdge) {
            "top" -> canvas.drawLine(f.left + ah, f.top + ah, f.right - ah, f.top + ah, activePaint)
            "bottom" -> canvas.drawLine(f.left + ah, f.bottom - ah, f.right - ah, f.bottom - ah, activePaint)
            "left" -> canvas.drawLine(f.left + ah, f.top + ah, f.left + ah, f.bottom - ah, activePaint)
            "right" -> canvas.drawLine(f.right - ah, f.top + ah, f.right - ah, f.bottom - ah, activePaint)
        }
        // Visible grip pills at edge midpoints (ETS 18x4 / 4x12 bars), sized to
        // the actual touch strips so narrow screens still show a grab target.
        val gripPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = frameColor; style = Paint.Style.FILL }
        fun grip(cx: Float, cy: Float, wDp: Int, hDp: Int) {
            val w = dp(wDp).toFloat(); val h = dp(hDp).toFloat()
            canvas.drawRoundRect(RectF(cx - w / 2f, cy - h / 2f, cx + w / 2f, cy + h / 2f), h / 2f, h / 2f, gripPaint)
        }
        grip((f.left + f.right) / 2f, f.top + dp(16).toFloat(), 36, 6)
        grip((f.left + f.right) / 2f, f.bottom - dp(16).toFloat(), 36, 6)
        // Keep the side grips clear of the circular controls: place them
        // above the centred action row (whose centre is height/2), or
        // below it when the editor is too short for that to stay on-screen.
        // The previous 0.73*height fallback still sat on the row's lower
        // half for short/wide keyboards, and 0.5*height centred the grip
        // exactly on the buttons. (Kotlin does not widen Int -> Float:
        // dp() returns Int, so the offsets below need an explicit .toFloat().)
        val actionCenterY = (f.top + f.bottom) / 2f
        val gripHalfPx = dp(11).toFloat()
        val aboveRowY = actionCenterY - dp(ACTION_HEIGHT_DP).toFloat() / 2f - dp(8).toFloat() - gripHalfPx
        val gripY = if (aboveRowY - gripHalfPx >= f.top.toFloat()) aboveRowY
            else (f.bottom - dp(16)).toFloat().coerceAtLeast(f.top + gripHalfPx)
        grip(f.left + dp(16).toFloat(), gripY, 5, 22)
        grip(f.right - dp(16).toFloat(), gripY, 5, 22)
    }
}
