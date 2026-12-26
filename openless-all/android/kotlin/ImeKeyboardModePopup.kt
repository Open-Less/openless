package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewParent
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/**
 * Compact keyboard-mode/form popup (Xiaoyi IME style): a narrow vertical list
 * of keyboard modes with icon-only keyboard form buttons below. The card is
 * anchored above the active language key (clamped to the host edges) so it
 * opens directly over the key that triggered it. The mode list scrolls; the
 * four keyboard forms stay pinned at the card bottom (see [attachTo]).
 */
internal class ImeKeyboardModePopup(
    context: Context,
    private val palette: ImePalette,
    selectedMode: String,
    selectedForm: ImeKeyboardForm,
    private val onMode: (String) -> Unit,
    private val onForm: (ImeKeyboardForm) -> Unit,
    onDismiss: () -> Unit = {},
    private val onSystemInputMethod: (() -> Unit)? = null,
) : LinearLayout(context) {
    // Slide-to-select: the finger that opened this popup keeps ownership;
    // sliding moves the highlight over mode rows / form cells and releasing
    // commits the highlighted cell. No movement leaves the popup up for taps.
    private val modeRowViews = mutableListOf<Pair<String, TextView>>()
    private val formCellViews = mutableListOf<Pair<String, View>>()
    // The mode list lives in this ScrollView so a height-capped card scrolls
    // the modes instead of squeezing (or clipping) the fixed form footer.
    private lateinit var modeScrollView: ScrollView
    private lateinit var modeColumnView: LinearLayout
    private lateinit var formRowView: LinearLayout
    private val activeModeId = if (selectedMode == "english") "pinyin26" else selectedMode
    private val activeFormId = FormOption.all.firstOrNull { it.matches(selectedForm) }?.id
    private val slideLocation = IntArray(2)
    internal var slideHighlightedMode: String? = null
        private set
    internal var slideHighlightedForm: String? = null
        private set
    internal val slideHighlighted: Boolean get() = slideHighlightedMode != null || slideHighlightedForm != null

    /** Move the slide highlight to the cell under (rawX, rawY); true when a cell was hit. */
    internal fun slideHighlight(rawX: Float, rawY: Float): Boolean {
        var mode: String? = null
        var form: String? = null
        // Rows scrolled out of the mode viewport can project outside the card
        // (the last row past the footer when unscrolled); only hit rows whose
        // point is actually inside the visible scroll viewport.
        val inModeViewport = !::modeScrollView.isInitialized || run {
            modeScrollView.getLocationOnScreen(slideLocation)
            rawX >= slideLocation[0] && rawX < slideLocation[0] + modeScrollView.width &&
                rawY >= slideLocation[1] && rawY < slideLocation[1] + modeScrollView.height
        }
        if (inModeViewport) for ((id, row) in modeRowViews) {
            if (!row.isShown || row.width <= 0) continue
            row.getLocationOnScreen(slideLocation)
            if (rawX >= slideLocation[0] && rawX < slideLocation[0] + row.width &&
                rawY >= slideLocation[1] && rawY < slideLocation[1] + row.height) { mode = id; break }
        }
        if (mode == null) {
            for ((id, cell) in formCellViews) {
                if (!cell.isShown || cell.width <= 0) continue
                cell.getLocationOnScreen(slideLocation)
                if (rawX >= slideLocation[0] && rawX < slideLocation[0] + cell.width &&
                    rawY >= slideLocation[1] && rawY < slideLocation[1] + cell.height) { form = id; break }
            }
        }
        if (mode != slideHighlightedMode || form != slideHighlightedForm) {
            slideHighlightedMode = mode; slideHighlightedForm = form; paintSlideHighlight()
        }
        return slideHighlighted
    }

    internal fun clearSlideHighlight() {
        if (!slideHighlighted) return
        slideHighlightedMode = null; slideHighlightedForm = null; paintSlideHighlight()
    }

    /** Commit the slide-highlighted cell exactly like a tap on it; false when nothing is highlighted. */
    internal fun commitSlideHighlight(): Boolean {
        slideHighlightedMode?.let { onMode(it); return true }
        slideHighlightedForm?.let { id ->
            FormOption.all.firstOrNull { it.id == id }?.let { onForm(it.form); return true }
        }
        return false
    }

    /** Accent-tinted selected fill (ETS ImeTheme.selected): accent at ~18% over
     *  the popup surface so the active row reads by fill, not only by bold text. */
    private fun selectedFill(alpha: Int): Int =
        (palette.accent and 0x00ffffff) or (alpha shl 24)

    private fun paintSlideHighlight() {
        for ((id, row) in modeRowViews) {
            val sliding = slideHighlightedMode == id
            val active = id == activeModeId
            row.setTextColor(if (sliding || active) palette.accent else palette.text)
            row.typeface = row.typeface?.let { Typeface.create(it, if (sliding || active) Typeface.BOLD else Typeface.NORMAL) }
            row.isSelected = sliding || active
            row.background = GradientDrawable().apply {
                cornerRadius = dpf(6f)
                setColor(when {
                    sliding -> selectedFill(0x33)
                    active -> selectedFill(0x18)
                    else -> palette.key
                })
                if (active || sliding) setStroke(dp(1), palette.accent)
            }
        }
        for ((id, cell) in formCellViews) {
            val sliding = slideHighlightedForm == id
            val active = id == activeFormId
            cell.isSelected = sliding || active
            cell.background = GradientDrawable().apply {
                cornerRadius = dpf(6f)
                setColor(when {
                    sliding -> selectedFill(0x33)
                    active -> selectedFill(0x18)
                    else -> palette.auxiliary
                })
                if (active || sliding) setStroke(dp(1), palette.accent)
            }
        }
    }

    /** Transparent scrim sharing the popup tag: taps outside the card land here. */
    private val scrim = View(context).apply {
        tag = "ime-keyboard-mode-popup-scrim"
        setBackgroundColor(Color.TRANSPARENT)
        isClickable = true
        setOnClickListener { onDismiss() }
    }

    init {
        tag = "ime-keyboard-mode-popup"
        orientation = VERTICAL
        val density = resources.displayMetrics.density
        fun dp(value: Int) = (value * density).toInt()
        background = GradientDrawable().apply {
            cornerRadius = dpf(12f)
            setColor(palette.key)
            setStroke(dp(1), palette.separator)
        }
        elevation = dpf(6f)
        // 360x300dp budget (see MODE_ROW_DP): vertical padding is 2dp (was
        // 3dp) so the capped card can fit four whole mode rows.
        setPadding(dp(4), dp(2), dp(4), dp(2))

        // Top: centred vertical list of keyboard modes (normal rows, no grid)
        // inside a ScrollView tagged ime-keyboard-mode-scroll; the footer
        // below stays fixed outside the scroll container.
        val modeColumn = LinearLayout(context).apply {
            tag = "ime-keyboard-mode-list"
            orientation = VERTICAL
        }
        modeColumnView = modeColumn
        modeScrollView = ScrollView(context).apply {
            tag = "ime-keyboard-mode-scroll"
            isFillViewport = false
            // R80: no visible scrollbar on the right edge; touch/drag scrolling
            // and slide-to-select are unaffected (scrollability is separate
            // from scrollbar rendering on Android).
            isVerticalScrollBarEnabled = false
            isHorizontalScrollBarEnabled = false
            overScrollMode = OVER_SCROLL_IF_CONTENT_SCROLLS
            addView(modeColumn, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        }
        val activeMode = activeModeId
        ImeKeyboardChoices.all.forEach { choice ->
            val active = choice.id == activeMode
            val row = TextView(context).apply {
                tag = "ime-keyboard-mode-${choice.id}"
                text = choice.label
                gravity = Gravity.CENTER
                isSingleLine = true
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                includeFontPadding = false
                setAutoSizeTextTypeUniformWithConfiguration(9, 12, 1, TypedValue.COMPLEX_UNIT_SP)
                setPadding(dp(4), dp(2), dp(4), dp(2))
                setTextColor(if (active) palette.accent else palette.text)
                val tint = currentTextColor
                val glyph = object : android.graphics.drawable.ShapeDrawable() {
                    override fun draw(canvas: Canvas) {
                        paint.color = tint
                        ImeIcons.tool(canvas, paint, choice.id, bounds.exactCenterX(), bounds.exactCenterY(), bounds.width().toFloat())
                    }
                }.apply { setBounds(0, 0, dp(16), dp(16)) }
                setCompoundDrawablesRelative(glyph, null, null, null)
                compoundDrawablePadding = dp(4)
                setTypeface(typeface, if (active) Typeface.BOLD else Typeface.NORMAL)
                isSelected = active
                isClickable = true
                isFocusable = true
                contentDescription = "${choice.label}，${if (active) "已选中" else "点击切换"}"
                background = GradientDrawable().apply {
                    cornerRadius = dpf(6f)
                    setColor(if (active) selectedFill(0x18) else palette.key)
                    if (active) setStroke(dp(1), palette.accent)
                }
                setOnClickListener { onMode(choice.id) }
            }
            modeRowViews += choice.id to row
            // MODE_ROW_DP pitch: four whole rows must fit the 300dp-host cap
            // (see the constant), while staying a usable touch target.
            modeColumn.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, dp(MODE_ROW_DP)))
        }
        // WRAP_CONTENT (no weight, which would layout to 0 under AT_MOST):
        // onMeasure caps this region under an AT_MOST height so it is the
        // part that scrolls when the host caps the card.
        addView(modeScrollView, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        onSystemInputMethod?.let { systemAction ->
            val systemRow = TextView(context).apply {
                tag = "ime-system-input-method"
                text = "其他输入法"
                gravity = Gravity.CENTER
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                includeFontPadding = false
                setAutoSizeTextTypeUniformWithConfiguration(9, 12, 1, TypedValue.COMPLEX_UNIT_SP)
                setPadding(dp(4), dp(2), dp(4), dp(2))
                setTextColor(palette.text)
                val tint = currentTextColor
                val glyph = object : android.graphics.drawable.ShapeDrawable() {
                    override fun draw(canvas: Canvas) {
                        paint.color = tint
                        ImeIcons.tool(canvas, paint, "system", bounds.exactCenterX(), bounds.exactCenterY(), bounds.width().toFloat())
                    }
                }.apply { setBounds(0, 0, dp(16), dp(16)) }
                setCompoundDrawablesRelative(glyph, null, null, null)
                compoundDrawablePadding = dp(4)
                isClickable = true
                isFocusable = true
                contentDescription = "其他输入法，调用系统选择器"
                background = GradientDrawable().apply {
                    cornerRadius = dpf(6f)
                    setColor(palette.key)
                }
                setOnClickListener { systemAction() }
            }
            modeColumn.addView(systemRow, LayoutParams(LayoutParams.MATCH_PARENT, dp(MODE_ROW_DP)))
        }

        // Divider between the mode list and the form row.
        addView(View(context).apply {
            setBackgroundColor(palette.separator)
        }, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)).apply { setMargins(dp(2), dp(2), dp(2), dp(2)) })

        // Bottom: horizontal grey row of concise icon-only keyboard forms.
        val formRow = LinearLayout(context).apply {
            tag = "ime-keyboard-form-list"
            orientation = HORIZONTAL
            gravity = Gravity.CENTER
        }
        FormOption.all.forEach { form ->
            val active = form.matches(selectedForm)
            val cell = object : View(context) {
                private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                    style = Paint.Style.STROKE
                    strokeCap = Paint.Cap.ROUND
                    strokeJoin = Paint.Join.ROUND
                    strokeWidth = dpf(1.7f)
                }

                override fun onDraw(canvas: Canvas) {
                    val w = width.toFloat()
                    val h = height.toFloat()
                    if (w <= 0f || h <= 0f) return
                    val cx = w / 2f
                    val cy = h / 2f
                    paint.color = if (active) palette.accent else palette.text
                    drawFormIcon(canvas, paint, form.id, cx, cy, minOf(w, h))
                }
            }.apply {
                tag = "ime-keyboard-form-${form.id}"
                isSelected = active
                isClickable = true
                isFocusable = true
                contentDescription = "${form.label}，${if (active) "已选中" else "点击切换"}"
                background = GradientDrawable().apply {
                    cornerRadius = dpf(6f)
                    setColor(if (active) selectedFill(0x18) else palette.auxiliary)
                    if (active) setStroke(dp(1), palette.accent)
                }
                setOnClickListener { onForm(form.form) }
            }
            formCellViews += form.id to cell
            // R80: footer cells shrink 36dp -> 28dp tall (side margins stay
            // 1dp so the four cells still fill the footer width as touch
            // targets); the freed height goes to the mode scroll region
            // above under a height cap (see onMeasure), not to decoration.
            formRow.addView(cell, LayoutParams(0, dp(FORM_CELL_DP), 1f).apply {
                setMargins(dp(FORM_CELL_MARGIN_DP), dp(FORM_CELL_MARGIN_DP), dp(FORM_CELL_MARGIN_DP), dp(FORM_CELL_MARGIN_DP))
            })
        }
        formRowView = formRow
        addView(formRow, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    private fun dpf(value: Float): Float = value * resources.displayMetrics.density
    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    /**
     * The host supplies a full-width card slot; narrow the card itself so the
     * icon-only form row stays compact and centred. A height cap shrinks only
     * the [modeScrollView] region: the divider + fixed form footer are
     * measured at their natural height first, and the scroll region takes the
     * remaining height (at least [MODE_ROW_DP] so a row stays touchable).
     * The scroll region is then snapped DOWN to a whole number of
     * [MODE_ROW_DP] rows: at scrollY=0 that shows only whole rows, and
     * because the content height is also a whole number of rows, the
     * maximum scroll offset is row-aligned too, so the last screen shows
     * only whole rows. Without a cap the card is its natural height.
     */
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec)
            return
        }
        val maxWidth = (MAX_CARD_WIDTH_DP * resources.displayMetrics.density).toInt()
        val width = minOf(MeasureSpec.getSize(widthMeasureSpec), maxWidth)
        val exactWidth = MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY)
        val modeMode = MeasureSpec.getMode(heightMeasureSpec)
        val heightCap = MeasureSpec.getSize(heightMeasureSpec)
        // EXACTLY (set by attachTo from the available space above the anchor)
        // and AT_MOST both act as a cap: the scroll region takes what is left
        // after the fixed footer, never more than its natural content height
        // and never less than one touchable row.
        if (modeMode != MeasureSpec.UNSPECIFIED && heightCap > 0 && ::modeScrollView.isInitialized && ::formRowView.isInitialized) {
            val density = resources.displayMetrics.density
            val topBottomPad = paddingTop + paddingBottom
            val dividerH = dpf(5f).toInt() // 1dp line + 2+2dp margins
            val footerSpec = MeasureSpec.makeMeasureSpec(width - paddingLeft - paddingRight, MeasureSpec.EXACTLY)
            formRowView.measure(footerSpec, MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
            val footerH = formRowView.measuredHeight
            val rowPx = (MODE_ROW_DP * density).toInt()
            val minRegion = rowPx
            val naturalRegion = (modeColumnView.childCount * rowPx).coerceAtLeast(minRegion)
            val rawRegion = (heightCap - topBottomPad - dividerH - footerH).coerceIn(minRegion, naturalRegion)
            // Snap down to whole rows (see MODE_ROW_DP): the leftover pixels
            // stay unused below the scroll region instead of exposing a
            // partial next row at scrollY=0 or a partial first row at the
            // bottom (maxScroll = content - region stays a row multiple).
            val regionH = (rawRegion / rowPx).coerceAtLeast(1) * rowPx
            val totalH = topBottomPad + regionH + dividerH + footerH
            measureChildrenCapped(exactWidth, regionH)
            setMeasuredDimension(width, totalH)
            return
        }
        super.onMeasure(exactWidth, heightMeasureSpec)
    }

    /** Measure children, giving the scroll region a capped height; footer/divider stay natural. */
    private fun measureChildrenCapped(widthSpec: Int, regionH: Int) {
        val availableW = width - paddingLeft - paddingRight
        val availableWSpec = MeasureSpec.makeMeasureSpec(availableW, MeasureSpec.EXACTLY)
        val modeHSpec = MeasureSpec.makeMeasureSpec(regionH, MeasureSpec.AT_MOST)
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            val lp = child.layoutParams as LayoutParams
            // NB: 'width' here is the measured width property, which during
            // onMeasure is still the previous (often 0) value; derive the
            // available width from the spec size instead.
            val childW = getChildMeasureSpec(widthSpec, paddingLeft + paddingRight, lp.width).let {
                MeasureSpec.makeMeasureSpec(MeasureSpec.getSize(widthSpec) - paddingLeft - paddingRight, MeasureSpec.getMode(it))
            }
            val childH = if (child === modeScrollView) {
                getChildMeasureSpec(modeHSpec, 0, lp.height)
            } else {
                getChildMeasureSpec(
                    MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED), 0, lp.height)
            }
            child.measure(childW, childH)
        }
    }

    /** Natural (uncapped) card height: padding + mode rows + divider + form footer. */
    internal fun naturalCardHeightPx(): Int {
        if (!::modeColumnView.isInitialized || !::formRowView.isInitialized) return measuredHeight
        val density = resources.displayMetrics.density
        val modeH = (modeColumnView.childCount * (MODE_ROW_DP * density).toInt())
        val dividerH = dpf(5f).toInt()
        return paddingTop + paddingBottom + modeH + dividerH + formRowView.measuredHeight.coerceAtLeast((FORM_CELL_DP * density).toInt() + (2 * FORM_CELL_MARGIN_DP * density).toInt())
    }

    /** Scroll the mode list so the last row sits at the bottom of its viewport. */
    internal fun scrollModeListToBottom() {
        modeScrollView.post {
            val content = modeColumnView
            modeScrollView.scrollTo(0, (content.height - modeScrollView.height).coerceAtLeast(0))
        }
    }

    /** Current scroll offset of the mode list (0 = top). */
    internal fun modeScrollY(): Int = if (::modeScrollView.isInitialized) modeScrollView.scrollY else 0

    /**
     * Full-bleed transparent scrim wrapping the card; a tap anywhere outside
     * dismisses. When [anchor] is supplied (the current 中/英 key), the card is
     * horizontally centred above that key with edge clamping and sits directly
     * above the bottom row. Without a laid-out anchor it falls back to the
     * centred [fallbackBottomInset].
     */
    internal fun attachTo(
        host: FrameLayout,
        cardParams: FrameLayout.LayoutParams,
        anchor: View? = null,
        fallbackBottomInset: Int = cardParams.bottomMargin,
    ) {
        val density = resources.displayMetrics.density
        val safeMargin = (8 * density).toInt()
        val gap = (6 * density).toInt()
        val maxCardWidth = (MAX_CARD_WIDTH_DP * density).toInt()
        val contentWidth = (host.width - host.paddingLeft - host.paddingRight).takeIf { it > 0 }
            ?: (resources.displayMetrics.widthPixels - host.paddingLeft - host.paddingRight).coerceAtLeast(1)
        val contentHeight = (host.height - host.paddingTop - host.paddingBottom).takeIf { it > 0 } ?: 0
        val requestedWidth = cardParams.width.takeIf { it > 0 } ?: maxCardWidth
        val cardWidth = minOf(requestedWidth, maxCardWidth, (contentWidth - 2 * safeMargin).coerceAtLeast(1)).coerceAtLeast(1)
        cardParams.width = cardWidth
        cardParams.bottomMargin = fallbackBottomInset
        val anchorRect = anchorRectInHost(host, anchor)
        if (anchorRect != null) {
            val maxLeft = (contentWidth - cardWidth - safeMargin).coerceAtLeast(safeMargin)
            val left = (anchorRect.centerX() - cardWidth / 2).coerceIn(safeMargin, maxLeft)
            cardParams.gravity = Gravity.BOTTOM or Gravity.LEFT
            cardParams.leftMargin = left
            cardParams.rightMargin = 0
            if (contentHeight > 0) {
                val cardBottom = anchorRect.top - gap
                cardParams.bottomMargin = (contentHeight - cardBottom).coerceAtLeast(0)
                // Height-cap the card so it never rises above the host top
                // edge (4dp safe inset retained): a taller card would clip
                // the footer off-host, so the mode list scrolls instead.
                val available = (cardBottom - (4 * density).toInt()).coerceAtLeast(1)
                cardParams.height = available
            }
        }
        val wrap = FrameLayout(host.context).apply {
            tag = "ime-keyboard-mode-popup-wrap"
            isClickable = true
            addView(scrim, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
            addView(this@ImeKeyboardModePopup, cardParams)
        }
        host.addView(wrap, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        post {
            // Without an anchor-in-host lift, still cap height to available
            // space above the fallback bottom inset (or host top when only a
            // fallback lift is used).
            if (anchorRect == null && contentHeight > 0) {
                val available = (contentHeight - (4 * density).toInt() - cardParams.bottomMargin).coerceAtLeast(1)
                val natural = naturalCardHeightPx()
                if (cardParams.height <= 0 || cardParams.height > available) {
                    if (natural > available) {
                        cardParams.height = available
                        layoutParams = cardParams
                        requestLayout()
                    }
                }
            }
            val hostContentHeight = (host.height - host.paddingTop - host.paddingBottom).coerceAtLeast(height)
            val maxLift = (hostContentHeight - height - (4 * density).toInt()).coerceAtLeast(0)
            if (cardParams.bottomMargin > maxLift) {
                cardParams.bottomMargin = maxLift
                layoutParams = cardParams
                requestLayout()
            }
            val hostContentWidth = (host.width - host.paddingLeft - host.paddingRight).coerceAtLeast(width)
            val maxLeft = (hostContentWidth - width - safeMargin).coerceAtLeast(safeMargin)
            if ((cardParams.gravity and Gravity.HORIZONTAL_GRAVITY_MASK) == Gravity.LEFT &&
                cardParams.leftMargin !in safeMargin..maxLeft) {
                cardParams.leftMargin = cardParams.leftMargin.coerceIn(safeMargin, maxLeft)
                layoutParams = cardParams
                requestLayout()
            }
            val card = parent as? View ?: return@post
            card.translationY = 0f
        }
    }

    /** Anchor bounds relative to the popup host's content area. */
    private fun anchorRectInHost(host: FrameLayout, anchor: View?): Rect? {
        if (anchor == null || anchor.width <= 0 || anchor.height <= 0) return null
        val rect = Rect(0, 0, anchor.width, anchor.height)
        var parent: ViewParent? = anchor.parent
        var descendant = false
        while (parent != null) {
            if (parent === host) { descendant = true; break }
            parent = parent.parent
        }
        if (descendant) {
            host.offsetDescendantRectToMyCoords(anchor, rect)
        } else {
            if (!host.isAttachedToWindow || !anchor.isAttachedToWindow) return null
            val hostLoc = IntArray(2)
            val anchorLoc = IntArray(2)
            host.getLocationInWindow(hostLoc)
            anchor.getLocationInWindow(anchorLoc)
            rect.offset(anchorLoc[0] - hostLoc[0], anchorLoc[1] - hostLoc[1])
        }
        rect.offset(-host.paddingLeft, -host.paddingTop)
        return rect
    }

    /** Four 24-unit outline glyphs: full keyboard, split thumb halves, one-hand + arrows, floating window. */
    private fun drawFormIcon(canvas: Canvas, paint: Paint, id: String, cx: Float, cy: Float, extent: Float) {
        // R80: slightly smaller glyph inside the (already shorter) footer
        // cell; the cell bounds remain the full touch/slide hit area.
        val side = extent * .66f
        if (side <= 0f) return
        val scale = side / 24f
        val stroke = dpf(1.55f).coerceAtLeast(1f)
        canvas.save()
        canvas.translate(cx - side / 2f, cy - side / 2f)
        canvas.scale(scale, scale)
        paint.style = Paint.Style.STROKE
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeJoin = Paint.Join.ROUND
        paint.strokeWidth = stroke / scale
        val box = RectF()
        fun frame(l: Float, t: Float, r: Float, b: Float, radius: Float) {
            box.set(l, t, r, b)
            canvas.drawRoundRect(box, radius, radius, paint)
        }
        fun key(l: Float, t: Float, r: Float, b: Float, radius: Float = .45f) {
            paint.style = Paint.Style.FILL
            box.set(l, t, r, b)
            canvas.drawRoundRect(box, radius, radius, paint)
            paint.style = Paint.Style.STROKE
        }
        fun dot(x: Float, y: Float, radius: Float = .75f) {
            paint.style = Paint.Style.FILL
            canvas.drawCircle(x, y, radius, paint)
            paint.style = Paint.Style.STROKE
        }
        fun line(x1: Float, y1: Float, x2: Float, y2: Float) =
            canvas.drawLine(x1, y1, x2, y2, paint)
        when (id) {
            "normal" -> {
                // Standard complete rectangular key grid with a spacebar.
                frame(2.5f, 5.4f, 21.5f, 19.0f, 2.3f)
                for (row in 0..1) {
                    val top = if (row == 0) 8.2f else 11.3f
                    for (col in 0..3) {
                        val left = 4.9f + col * 3.7f
                        key(left, top, left + 2.7f, top + 1.7f)
                    }
                }
                key(7.0f, 14.3f, 17.0f, 16.1f, .8f)
            }
            "thumb" -> {
                // Two independent keyboard halves with a clear central vertical seam.
                frame(2.4f, 5.4f, 10.8f, 19.0f, 2.2f)
                frame(13.2f, 5.4f, 21.6f, 19.0f, 2.2f)
                for (row in 0..1) {
                    val top = if (row == 0) 8.2f else 11.3f
                    key(4.1f, top, 6.0f, top + 1.7f)
                    key(7.2f, top, 9.1f, top + 1.7f)
                    key(14.9f, top, 16.8f, top + 1.7f)
                    key(18.0f, top, 19.9f, top + 1.7f)
                }
                key(4.1f, 14.3f, 9.1f, 16.1f, .8f)
                key(14.9f, 14.3f, 19.9f, 16.1f, .8f)
            }
            "onehand" -> {
                // Compact keyboard shifted to one side with left/right inward arrows.
                frame(9.0f, 7.0f, 18.6f, 17.0f, 1.9f)
                dot(11.4f, 9.8f, .7f); dot(13.8f, 9.8f, .7f); dot(16.2f, 9.8f, .7f)
                dot(11.4f, 12.4f, .7f); dot(13.8f, 12.4f, .7f); dot(16.2f, 12.4f, .7f)
                key(11.0f, 14.4f, 16.6f, 15.8f, .7f)
                line(1.6f, 12.0f, 6.4f, 12.0f)
                line(4.2f, 9.8f, 6.4f, 12.0f)
                line(4.2f, 14.2f, 6.4f, 12.0f)
                line(22.4f, 12.0f, 20.0f, 12.0f)
                line(22.0f, 9.8f, 20.0f, 12.0f)
                line(22.0f, 14.2f, 20.0f, 12.0f)
            }
            "floating" -> {
                // Large frame containing a smaller floating window with a drag handle.
                frame(2.5f, 4.8f, 21.5f, 19.4f, 2.4f)
                frame(6.6f, 7.0f, 18.4f, 16.9f, 2.0f)
                key(9.4f, 8.8f, 15.6f, 10.0f, .6f)
                dot(10.0f, 12.3f, .7f); dot(12.5f, 12.3f, .7f); dot(15.0f, 12.3f, .7f)
                key(9.8f, 14.2f, 15.2f, 15.5f, .65f)
            }
            else -> {
                frame(2.5f, 5.4f, 21.5f, 19.0f, 2.3f)
                key(7.0f, 14.3f, 17.0f, 16.1f, .8f)
            }
        }
        paint.style = Paint.Style.FILL
        canvas.restore()
    }

    /** True while this popup is attached (inside its scrim wrap). */
    internal val attached: Boolean get() = parent != null

    private companion object {
        // R80: slightly narrower than the previous 160dp card.
        const val MAX_CARD_WIDTH_DP = 144
        // R80: form footer cell height (was 36dp) and its outer margin;
        // footer row total is FORM_CELL_DP + 2*FORM_CELL_MARGIN_DP = 30dp.
        const val FORM_CELL_DP = 28
        const val FORM_CELL_MARGIN_DP = 1
        // Mode-row pitch. 300dp-host budget (density-independent, in dp):
        // the anchor sits above the bottom keyboard row, leaving ~136dp of
        // card height; fixed overhead is vertical padding 2+2 + divider 5 +
        // form footer 30 (28dp cells + 1dp margins) = 39dp, leaving ~97dp
        // for the scroll region. At 28dp rows that is 3.5 rows, so the
        // fourth row (initial) and first row (scrolled to bottom) showed
        // as half-rows. At 24dp the region fits four whole rows (96dp,
        // snapped down in onMeasure) and content 7x24=168dp leaves
        // maxScroll 72dp = exactly 3 rows, so both ends are row-aligned.
        // 24dp remains a touchable row for the auto-sized 9..12sp labels.
        const val MODE_ROW_DP = 24
    }


    /** The four forms offered by the popup; 单手 maps to the current hand side. */
    internal data class FormOption(val id: String, val label: String, val form: ImeKeyboardForm) {
        fun matches(selected: ImeKeyboardForm): Boolean = when (id) {
            "normal" -> selected == ImeKeyboardForm.Normal
            "thumb" -> selected == ImeKeyboardForm.Split
            "onehand" -> selected == ImeKeyboardForm.Left || selected == ImeKeyboardForm.Right
            "floating" -> selected == ImeKeyboardForm.Floating
            else -> false
        }
        companion object {
            val all = listOf(
                FormOption("normal", "普通模式", ImeKeyboardForm.Normal),
                FormOption("thumb", "拇指模式", ImeKeyboardForm.Split),
                FormOption("onehand", "单手模式", ImeKeyboardForm.Right),
                FormOption("floating", "悬浮窗模式", ImeKeyboardForm.Floating),
            )
        }
    }
}

/**
 * White rounded bubble dropdown (Xiaoyi reference photo_4): 快捷翻译 / 润色帮写 /
 * 拍摄输入 / 语音键盘 / 语音设置, each row separated by a thin inset hairline.
 * Only routes this IME's own existing actions; never touches translation logic.
 */
internal class ImeToolDropdownMenu(
    context: Context,
    private val palette: ImePalette,
    onTranslation: () -> Unit,
    onPolish: () -> Unit,
    onCamera: () -> Unit,
    onVoice: () -> Unit,
    onVoiceSettings: () -> Unit,
) : LinearLayout(context) {
    init {
        tag = "ime-tool-dropdown"
        orientation = VERTICAL
        val density = resources.displayMetrics.density
        fun dp(value: Int) = (value * density).toInt()
        background = GradientDrawable().apply {
            cornerRadius = dp(18).toFloat()
            setColor(if (palette.dark) palette.auxiliary else Color.WHITE)
            if (!palette.dark) setStroke(dp(1).coerceAtLeast(1), 0x14000000)
        }
        elevation = dp(8).toFloat()
        setPadding(0, dp(6), 0, dp(6))

        fun row(tag: String, iconId: String, label: String, action: () -> Unit) {
            val row = LinearLayout(context).apply {
                this.tag = tag
                orientation = HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(dp(16), 0, dp(16), 0)
                isClickable = true
                isFocusable = true
                contentDescription = label
                setOnClickListener { action() }
            }
            val icon = object : View(context) {
                private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
                override fun onDraw(canvas: Canvas) {
                    paint.color = palette.text
                    val size = minOf(width, height) * .82f
                    ImeIcons.tool(canvas, paint, iconId, width / 2f, height / 2f, size)
                }
            }
            row.addView(icon, LayoutParams(dp(20), dp(20)))
            row.addView(TextView(context).apply {
                text = label
                textSize = 15f
                setTextColor(palette.text)
                includeFontPadding = false
                isSingleLine = true
                gravity = Gravity.CENTER_VERTICAL
            }, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply { marginStart = dp(12) })
            addView(row, LayoutParams(LayoutParams.MATCH_PARENT, dp(46)))
        }
        fun divider() {
            addView(View(context).apply { setBackgroundColor(palette.separator) },
                LayoutParams(LayoutParams.MATCH_PARENT, 1).apply { setMargins(dp(46), 0, dp(16), 0) })
        }

        row("ime-tool-menu-translation", "translation", "快捷翻译", onTranslation)
        divider()
        row("ime-tool-menu-polish", "polish", "润色帮写", onPolish)
        divider()
        row("ime-tool-menu-camera", "camera", "拍摄输入", onCamera)
        divider()
        row("ime-tool-menu-voice", "voice", "语音键盘", onVoice)
        divider()
        row("ime-tool-menu-voice-settings", "settings", "语音设置", onVoiceSettings)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val maxWidth = (MAX_WIDTH_DP * resources.displayMetrics.density).toInt()
        val width = when {
            MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED -> maxWidth
            else -> minOf(MeasureSpec.getSize(widthMeasureSpec), maxWidth)
        }.coerceAtLeast(1)
        super.onMeasure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), heightMeasureSpec)
    }

    private companion object {
        const val MAX_WIDTH_DP = 224
    }
}
