package com.openless.app.mainui.components

import android.animation.ValueAnimator
import android.content.Context
import android.os.Build
import android.view.animation.PathInterpolator
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.BitmapDrawable
import kotlin.math.exp
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.drawable.Drawable
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.FrameLayout

/**
 * Native compound control following the two iOS ProductDock platters (62dp + 10dp gap).
 * Buttons own touch/keyboard/TalkBack; Canvas drawables are decorative original geometry.
 * No timer, network, storage or business state; bind() never dispatches a user action.
 * Place as an overlay and reserve MainUiSpace.DOCK_CLEARANCE in scroll tails, not a blank slab.
 */
class FloatingMainDock(
    context: Context,
    labels: DockLabels,
    onDestination: (MainDestination) -> Unit,
    onStyleSection: (StyleSection) -> Unit,
    private var theme: MainUiTheme = MainUiTheme.from(context)
) : LinearLayout(context) {
    private var copy = labels
    private var destinationAction = onDestination
    private var sectionAction = onStyleSection
    private var destination = MainDestination.OVERVIEW
    private var section = StyleSection.MY_STYLES
    private var dockEnabled = true
    private var expanded = false
    private val primary = platter()
    private val styles = platter()
    private val buttons = mutableListOf<Item>()
    private val groups = mutableMapOf<Pair<FrameLayout, Boolean>, LinearLayout>()
    private data class Item(val button: Button, val destination: MainDestination?, val section: StyleSection?, val expanded: Boolean)
    private var morph: ValueAnimator? = null
    private val outgoing = mutableListOf<Pair<FrameLayout, BitmapDrawable>>()
    private var lens: ValueAnimator? = null
    private var selectionX = 0f
    private var selectionWidth = 0f
    private var selectionSide = -1
    private val lensPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = if (Color.red(theme.canvas) < 64) 0x44787880 else 0x24787880
    }
    private var selectionKey: MainDockEntry? = null
    private var visibilityKnown = false

    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        clipChildren = false
        clipToPadding = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        addView(primary)
        addView(View(context), LayoutParams(context.dp(MainUiSpace.DOCK_GAP), 1))
        addView(styles)
        for (group in listOf(false, true)) {
            val plan = MainDockModel.plan(if (group) MainDestination.STYLE else MainDestination.OVERVIEW)
            plan.primary.forEach { addItem(primary, it.destination, it.section, group) }
            plan.styles.forEach { addItem(styles, it.destination, it.section, group) }
        }
        applySplit(false)
        attachCurrentGroup()
        updateSelection()
    }

    private fun platter(): FrameLayout = object : FrameLayout(context) {
        override fun dispatchDraw(canvas: Canvas) {
            if ((if (this === primary) 0 else 1) == selectionSide && selectionWidth > 0f) {
                val y = context.dp(4f)
                canvas.drawRoundRect(selectionX, y, selectionX + selectionWidth, height - y,
                    context.dp(28f), context.dp(28f), lensPaint)
            }
            super.dispatchDraw(canvas)
        }
    }.apply {
        background = dockGlass(context, theme)
        elevation = context.dp(4f)
        clipToOutline = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    private fun motionAllowed() = isShown && isLaidOut && (Build.VERSION.SDK_INT < 26 || ValueAnimator.areAnimatorsEnabled())

    private fun applySplit(expanded: Boolean, left: Int? = null) {
        val narrow = context.dp(MainUiSpace.DOCK_HEIGHT)
        val h = narrow
        primary.layoutParams = if (left != null) LayoutParams(left, h)
            else LayoutParams(if (expanded) narrow else 0, h, if (expanded) 0f else 1f)
        styles.layoutParams = if (left != null) LayoutParams(0, h, 1f)
            else LayoutParams(if (expanded) 0 else narrow, h, if (expanded) 1f else 0f)
    }

    private fun clearOutgoing() {
        outgoing.forEach { (parent, image) -> parent.overlay.remove(image) }
        outgoing.clear()
    }
    private fun captureOutgoing() {
        clearOutgoing()
        if (!motionAllowed()) return
        for (parent in listOf(primary, styles)) {
            val old = groups.getValue(parent to !expanded)
            if (old.parent !== parent || old.width <= 0 || old.height <= 0) continue
            val bitmap = Bitmap.createBitmap(old.width, old.height, Bitmap.Config.ARGB_8888)
            old.draw(Canvas(bitmap))
            val drawable = BitmapDrawable(resources, bitmap).apply { setBounds(0, 0, old.width, old.height) }
            parent.overlay.add(drawable)
            outgoing += parent to drawable
        }
    }
    private fun morphToGroup() {
        val from = primary.width
        val narrow = context.dp(MainUiSpace.DOCK_HEIGHT)
        val end = if (expanded) narrow else (width - narrow - context.dp(MainUiSpace.DOCK_GAP)).coerceAtLeast(narrow)
        if (!motionAllowed() || from <= 0 || from == end) {
            applySplit(expanded); clearOutgoing(); resetGroupAlpha(); return
        }
        val incoming = listOf(primary, styles).map { groups.getValue(it to expanded) }
        incoming.forEach { it.alpha = 0f }
        morph = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 220
            // Critically damped spring response, normalized to reach the exact measured end at 220 ms.
            interpolator = android.animation.TimeInterpolator { t ->
                val z = 7.0 * t
                ((1.0 - (1.0 + z) * exp(-z)) / (1.0 - 8.0 * exp(-7.0))).toFloat()
            }
            addUpdateListener {
                val p = it.animatedValue as Float
                val phase = (it.currentPlayTime / 220f).coerceIn(0f, 1f)
                applySplit(expanded, (from + (end - from) * p).toInt())
                outgoing.forEach { (_, image) -> image.alpha = (255 * (1f - phase / 0.32f).coerceIn(0f, 1f)).toInt() }
                incoming.forEach { it.alpha = ((phase - 0.30f) / 0.70f).coerceIn(0f, 1f) }
            }
            addListener(object : android.animation.AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: android.animation.Animator) {
                    if (morph !== animation) return
                    morph = null
                    applySplit(expanded)
                    clearOutgoing()
                    resetGroupAlpha()
                }
            })
            start()
        }
    }

    private fun resetGroupAlpha() {
        for (parent in listOf(primary, styles)) for (i in 0 until parent.childCount) parent.getChildAt(i).alpha = 1f
    }

    fun updateTheme(theme: MainUiTheme) {
        if (this.theme == theme) return
        this.theme = theme
        primary.background = dockGlass(context, theme)
        styles.background = dockGlass(context, theme)
        lensPaint.color = if (Color.red(theme.canvas) < 64) 0x44787880 else 0x24787880
        buttons.forEach { it.button.background = ripple(Color.TRANSPARENT, context.dp(30f), null, theme.accent) }
        updateSelection()
        primary.invalidate(); styles.invalidate()
    }

    /** Parent can rebind localization and handlers without recreating the control. */
    fun bindLabels(labels: DockLabels) {
        if (copy == labels) return
        copy = labels
        updateSelection()
    }

    fun bindCallbacks(onDestination: (MainDestination) -> Unit, onStyleSection: (StyleSection) -> Unit) {
        destinationAction = onDestination
        sectionAction = onStyleSection
    }

    fun bind(destination: MainDestination, section: StyleSection = StyleSection.MY_STYLES,
             enabled: Boolean = true) {
        val needsRebuild = expanded != (destination == MainDestination.STYLE)
        this.destination = destination
        this.section = section
        this.dockEnabled = enabled
        this.expanded = destination == MainDestination.STYLE
        if (needsRebuild) {
            val previous = morph
            morph = null
            previous?.cancel()
            captureOutgoing()
            attachCurrentGroup()
            morphToGroup()
        }
        updateSelection()
    }

    /** Hidden means no pointer, keyboard or accessibility targets, not merely transparent. */
    fun setDockVisible(visible: Boolean) {
        if (!visible && morph != null) {
            val previous = morph; morph = null; previous?.cancel()
            clearOutgoing(); applySplit(expanded); resetGroupAlpha()
        }
        visibility = if (visible) VISIBLE else GONE
        importantForAccessibility = if (visible) IMPORTANT_FOR_ACCESSIBILITY_NO
            else IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        updateSelection()
    }

    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled)
        dockEnabled = enabled
        // setEnabled can run from View construction before Kotlin fields initialize.
        if (childCount > 0) updateSelection()
    }

    private fun addItem(platter: FrameLayout, destination: MainDestination?, section: StyleSection?, group: Boolean) {
        val button = Button(context).apply {
            isAllCaps = false
            textSize = 10f
            typeface = mediumTypeface
            gravity = Gravity.CENTER
            minimumWidth = context.dp(48)
            minWidth = context.dp(48)
            minimumHeight = context.dp(54)
            minHeight = context.dp(54)
            setPadding(context.dp(2), context.dp(3), context.dp(2), context.dp(3))
            setSingleLine(false)
            maxLines = 2
            ellipsize = android.text.TextUtils.TruncateAt.END
            compoundDrawablePadding = context.dp(2)
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        }
        val item = Item(button, destination, section, group)
        button.setOnClickListener {
            if (!dockEnabled || !isEnabled || visibility != VISIBLE || !button.isEnabled || group != expanded) return@setOnClickListener
            if (motionAllowed()) (button.compoundDrawables[1] as? DockIcon)?.bounce()
            if (item.section != null) {
                if (this.destination != MainDestination.STYLE || this.section != item.section)
                    sectionAction(item.section)
            } else if (item.destination != null && this.destination != item.destination) {
                destinationAction(item.destination)
            }
        }
        buttons.add(item)
        val parent = groups.getOrPut(platter to group) { LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dp(3), 0, context.dp(3), 0)
        } }
        parent.addView(button, LayoutParams(0, -1, 1f))
        button.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            if (group == expanded && button.isSelected) positionLens(item, false)
        }
        button.background = ripple(Color.TRANSPARENT, context.dp(30f), null, theme.accent)
    }

    private fun attachCurrentGroup() {
        for (platter in listOf(primary, styles)) {
            val outgoing = groups.getValue(platter to !expanded)
            if (outgoing.parent === platter) platter.removeView(outgoing)
            val incoming = groups.getValue(platter to expanded)
            incoming.alpha = 1f
            if (incoming.parent == null) platter.addView(incoming, FrameLayout.LayoutParams(-1, -1))
        }
    }

    private fun label(item: Item): String =
        MainDockModel.label(MainDockEntry(item.destination, item.section), copy)

    private fun updateSelection() {
        var selectedItem: Item? = null
        for (item in buttons) {
            val shown = item.expanded == expanded
            (item.button.parent as View).visibility = if (shown) VISIBLE else GONE
            val selected = shown && MainDockModel.selected(MainDockEntry(item.destination, item.section), destination, section)
            if (selected) selectedItem = item
            item.button.text = label(item)
            item.button.contentDescription = label(item)
            item.button.isSelected = selected
            item.button.isEnabled = shown && dockEnabled && isEnabled && visibility == VISIBLE
            item.button.importantForAccessibility = if (shown) IMPORTANT_FOR_ACCESSIBILITY_YES else IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            item.button.isFocusable = item.button.isEnabled
            val tint = if (selected) theme.accent else theme.text
            item.button.setTextColor(tint)
            item.button.alpha = if (item.button.isEnabled) 1f else 0.45f
            val drawable = item.button.compoundDrawables[1] as? DockIcon
                ?: DockIcon(item.destination, item.section, tint).apply {
                    setBounds(0, 0, context.dp(22), context.dp(22))
                    item.button.setCompoundDrawables(null, this, null, null)
                }
            drawable.tint(tint, if (selected && item.destination == MainDestination.OVERVIEW) 0xff30b0c7.toInt() else tint)
        }
        selectedItem?.let {
            val key = MainDockEntry(it.destination, it.section)
            if (key != selectionKey || !visibilityKnown) positionLens(it, selectionKey != null)
            selectionKey = key
            visibilityKnown = true
        }
    }
    private fun positionLens(item: Item, animate: Boolean) {
        val b = item.button
        if (b.width == 0) return
        val side = if (b.parent.parent === primary) 0 else 1
        val x = b.left.toFloat() + context.dp(2f)
        val w = (b.width - context.dp(4f)).coerceAtLeast(0f)
        if (side == selectionSide && x == selectionX && w == selectionWidth) return
        lens?.cancel()
        if (animate && side == selectionSide && motionAllowed()) {
            val start = selectionX
            val startWidth = selectionWidth
            lens = ValueAnimator.ofFloat(0f, 1f).apply {
                duration = 180
                interpolator = PathInterpolator(0.22f, 1f, 0.36f, 1f)
                addUpdateListener { val p = it.animatedValue as Float; drawLens(side, start + (x - start) * p, startWidth + (w - startWidth) * p) }
                start()
            }
        } else drawLens(side, x, w)
    }
    private fun drawLens(side: Int, x: Float, w: Float) {
        selectionSide = side; selectionX = x; selectionWidth = w
        primary.invalidate(); styles.invalidate()
    }
    override fun onDetachedFromWindow() {
        val previous = morph; morph = null; previous?.cancel()
        clearOutgoing(); applySplit(expanded); resetGroupAlpha()
        lens?.cancel(); lens = null
        buttons.forEach { (it.button.compoundDrawables[1] as? DockIcon)?.stopMotion() }
        super.onDetachedFromWindow()
    }
}

/** Original 24-unit line drawings. No SF Symbols, external font or copied asset. */
private class DockIcon(private val destination: MainDestination?, private val section: StyleSection?,
                       color: Int) : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        this.color = color; style = Paint.Style.STROKE; strokeWidth = 1.8f
        strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND
    }
    private var secondary = color
    private var scale = 1f
    private var motion: ValueAnimator? = null
    fun tint(color: Int, secondary: Int) { paint.color = color; this.secondary = secondary; invalidateSelf() }
    fun stopMotion() { motion?.cancel(); motion = null; scale = 1f; invalidateSelf() }
    fun bounce() {
        stopMotion()
        motion = ValueAnimator.ofFloat(1f, 0.86f, 1.15f, 1f).apply {
            duration = 400
            addUpdateListener { scale = it.animatedValue as Float; invalidateSelf() }
            start()
        }
    }
    override fun draw(canvas: Canvas) {
        val saved = canvas.save()
        canvas.translate(bounds.left.toFloat(), bounds.top.toFloat())
        canvas.scale(bounds.width() / 24f, bounds.height() / 24f)
        canvas.scale(scale, scale, 12f, 12f)
        when {
            destination == MainDestination.OVERVIEW -> {
                canvas.drawLine(4f, 20f, 20f, 20f, paint)
                canvas.drawLine(7f, 16f, 7f, 11f, paint)
                val original = paint.color
                paint.color = secondary
                canvas.drawLine(12f, 16f, 12f, 5f, paint)
                canvas.drawLine(17f, 16f, 17f, 8f, paint)
                paint.color = original
            }
            destination == MainDestination.HISTORY -> {
                canvas.drawCircle(12f, 12f, 8f, paint)
                canvas.drawLine(12f, 7f, 12f, 12f, paint)
                canvas.drawLine(12f, 12f, 16f, 14f, paint)
            }
            destination == MainDestination.VOCABULARY -> {
                canvas.drawRoundRect(RectF(5f, 4f, 19f, 20f), 2f, 2f, paint)
                canvas.drawLine(9f, 4f, 9f, 20f, paint)
                canvas.drawLine(12f, 8f, 16f, 8f, paint)
                canvas.drawLine(12f, 12f, 16f, 12f, paint)
            }
            destination == MainDestination.SETTINGS -> {
                for ((y, x) in listOf(6f to 9f, 12f to 16f, 18f to 7f)) {
                    canvas.drawLine(4f, y, x - 2f, y, paint)
                    canvas.drawLine(x + 2f, y, 20f, y, paint)
                    canvas.drawCircle(x, y, 2f, paint)
                }
            }
            section == StyleSection.TRANSLATION -> {
                canvas.drawLine(4f, 7f, 19f, 7f, paint)
                canvas.drawLine(16f, 4f, 19f, 7f, paint)
                canvas.drawLine(19f, 7f, 16f, 10f, paint)
                canvas.drawLine(5f, 17f, 20f, 17f, paint)
                canvas.drawLine(5f, 17f, 8f, 14f, paint)
                canvas.drawLine(5f, 17f, 8f, 20f, paint)
            }
            section == StyleSection.MARKETPLACE -> {
                canvas.drawRoundRect(RectF(5f, 8f, 19f, 20f), 2f, 2f, paint)
                canvas.drawArc(RectF(9f, 3f, 15f, 13f), 180f, 180f, false, paint)
            }
            else -> {
                val star = Path().apply {
                    moveTo(12f, 3f); lineTo(14.5f, 9.5f); lineTo(21f, 12f)
                    lineTo(14.5f, 14.5f); lineTo(12f, 21f); lineTo(9.5f, 14.5f)
                    lineTo(3f, 12f); lineTo(9.5f, 9.5f); close()
                }
                canvas.drawPath(star, paint)
            }
        }
        canvas.restoreToCount(saved)
    }
    override fun setAlpha(alpha: Int) { paint.alpha = alpha; invalidateSelf() }
    override fun setColorFilter(colorFilter: ColorFilter?) { paint.colorFilter = colorFilter; invalidateSelf() }
    @Deprecated("Deprecated by Android")
    override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
}
