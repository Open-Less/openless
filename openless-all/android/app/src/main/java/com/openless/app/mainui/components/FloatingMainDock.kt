package com.openless.app.mainui.components

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.drawable.Drawable
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout

/** Fixed 4+1 geometry. A constant-size capsule translates on one timeline; there is no group morph or icon squash. */
class FloatingMainDock(context: Context, labels: DockLabels, onDestination: (MainDestination) -> Unit,
    onStyleSection: (StyleSection) -> Unit, private var theme: MainUiTheme = MainUiTheme.from(context)
) : FrameLayout(context) {
    private var copy = labels
    private var destinationAction = onDestination
    private var sectionAction = onStyleSection
    private var destination = MainDestination.OVERVIEW
    private var section = StyleSection.MY_STYLES
    private var dockEnabled = true
    private val heightPx = context.dp(MainUiSpace.DOCK_HEIGHT)
    private val gap = context.dp(MainUiSpace.DOCK_GAP)
    private val inset = context.dp(4f)
    private var shell = dockGlass(context, theme, heightPx / 2f)
    private val lensPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var lensRect: RectF? = null
    private var lensTarget: RectF? = null
    private var lens: ValueAnimator? = null
    private var lastWidth = 0
    private var menu: android.widget.PopupWindow? = null
    private data class Item(val entry: MainDockEntry, val button: NativeDockItem, val icon: DockIcon)
    private val plan = MainDockModel.plan(MainDestination.OVERVIEW)
    private val items = mutableListOf<Item>()
    private val primary = makeRow(plan.primary, false)
    private val fab = makeRow(plan.styles, true)
    internal data class LensFrame(val bounds: RectF, val side: Int, val alpha: Float)
    init {
        setPadding(0, 0, 0, 0)
        clipChildren = true; clipToPadding = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        addView(primary); addView(fab)
        updateLensColor(); updateButtons()
    }
    private fun makeRow(entries: List<MainDockEntry>, isFab: Boolean) = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL; layoutDirection = View.LAYOUT_DIRECTION_LTR
        gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
        setPadding(if (isFab) 0 else context.dp(4), 0, if (isFab) 0 else context.dp(4), 0)
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        entries.forEach { entry ->
            val icon = DockIcon(entry, isFab, theme.text)
            val button = NativeDockItem(context, icon, isFab).apply {
                background = null // HTML .nav2-tab is transparent: no Android ripple/dark press overlay.
                stateListAnimator = null; elevation = 0f; translationZ = 0f
                setOnClickListener {
                    if (!isEnabled || !dockEnabled || !isShown) return@setOnClickListener
                    if (isFab) showMenu(this)
                    else {
                        entry.section?.let { if (destination != MainDestination.STYLE || section != it) sectionAction(it) }
                        entry.destination?.let { if (destination != it) destinationAction(it) }
                    }
                }
            }
            items += Item(entry, button, icon)
            addView(button, LinearLayout.LayoutParams(0, -1, 1f))
        }
    }
    internal fun displayedSplit() = (width - gap - heightPx).coerceAtLeast(0)
    private fun shellBounds(side: Int) = if (side == 0) RectF(0f, 0f, displayedSplit().toFloat(), heightPx.toFloat())
        else RectF((displayedSplit() + gap).toFloat(), 0f, width.toFloat(), heightPx.toFloat())
    internal fun feedbackBounds(side: Int) = shellBounds(side).apply { inset(this@FloatingMainDock.inset, this@FloatingMainDock.inset) }
    private fun clipFeedback(canvas: Canvas, side: Int) {
        val bounds = feedbackBounds(side)
        canvas.clipPath(Path().apply { addRoundRect(bounds, bounds.height() / 2f, bounds.height() / 2f, Path.Direction.CW) })
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = resolveSize(context.dp(360), widthMeasureSpec)
        setMeasuredDimension(w, heightPx)
        primary.measure(MeasureSpec.makeMeasureSpec((w - gap - heightPx).coerceAtLeast(0), MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(heightPx, MeasureSpec.EXACTLY))
        fab.measure(MeasureSpec.makeMeasureSpec(heightPx, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(heightPx, MeasureSpec.EXACTLY))
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        primary.layout(0, 0, primary.measuredWidth, heightPx)
        fab.layout(displayedSplit() + gap, 0, width, heightPx)
        val resized = lastWidth != width
        lastWidth = width
        if (resized) syncLens(false, force = true)
        else if (lens?.isRunning != true) syncLens(false)
    }
    override fun dispatchDraw(canvas: Canvas) {
        for (side in 0..1) {
            val bounds = shellBounds(side)
            shell.setBounds(bounds.left.toInt(), 0, bounds.right.toInt(), heightPx)
            shell.draw(canvas)
        }
        lensRect?.let {
            val save = canvas.save(); clipFeedback(canvas, 0)
            canvas.drawRoundRect(it, it.height() / 2f, it.height() / 2f, lensPaint)
            canvas.restoreToCount(save)
        }
        super.dispatchDraw(canvas)
    }
    override fun drawChild(canvas: Canvas, child: View, drawingTime: Long): Boolean {
        val save = canvas.save()
        clipFeedback(canvas, if (child === primary) 0 else 1)
        return try { super.drawChild(canvas, child, drawingTime) } finally { canvas.restoreToCount(save) }
    }
    internal fun displayedLens(): RectF? = lensRect?.let(::RectF)
    internal fun displayedLenses(): List<LensFrame> = lensRect?.let { listOf(LensFrame(RectF(it), 0, 1f)) }.orEmpty()
    private fun selectedBounds(): RectF? {
        val selected = items.take(4).indexOfFirst { it.button.isSelected }
        if (selected < 0 || primary.width <= 0) return null
        val bounds = feedbackBounds(0)
        val slot = bounds.width() / 4f
        return RectF(bounds.left + selected * slot, bounds.top, bounds.left + (selected + 1) * slot, bounds.bottom)
    }
    private fun cancelLens() { val old = lens; lens = null; old?.cancel() }
    private fun syncLens(animate: Boolean, force: Boolean = false) {
        val target = selectedBounds()
        if (target == null) { cancelLens(); lensTarget = null; lensRect = null; invalidate(); return }
        if (!force && target == lensTarget) return // Insets/layout/rebinds cannot restart a running slide.
        val from = lensRect?.let(::RectF)
        cancelLens(); lensTarget = RectF(target)
        if (!animate || force || from == null || !isShown || !isLaidOut || !nativeMotionEnabled()) {
            lensRect = RectF(target); invalidate(); return
        }
        // Width and height are fixed by the current track, never interpolated or overshot.
        val frame = RectF(from.left, target.top, from.left + target.width(), target.bottom)
        lensRect = frame
        val animator = ValueAnimator.ofFloat(from.left, target.left).apply {
            duration = 340L
            // Normalized critically damped spring: zero initial velocity, smooth landing, no edge overshoot.
            interpolator = android.animation.TimeInterpolator { input ->
                val t = input.coerceIn(0f, 1f).toDouble()
                val k = 8.0
                ((1.0 - (1.0 + k * t) * kotlin.math.exp(-k * t)) /
                    (1.0 - (1.0 + k) * kotlin.math.exp(-k))).toFloat()
            }
            addUpdateListener {
                val x = (it.animatedValue as Float).coerceIn(feedbackBounds(0).left, feedbackBounds(0).right - target.width())
                frame.set(x, target.top, x + target.width(), target.bottom)
                invalidate()
            }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    if (lens === animation) { lens = null; lensRect = RectF(target); invalidate() }
                }
            })
        }
        lens = animator
        animator.start()
    }
    fun bind(destination: MainDestination, section: StyleSection = StyleSection.MY_STYLES, enabled: Boolean = true) {
        this.destination = destination; this.section = section; dockEnabled = enabled
        updateButtons(); syncLens(true)
    }
    private fun updateButtons() {
        items.forEachIndexed { index, item ->
            val label = if (index == 4) (if (java.util.Locale.getDefault().language == "zh") "更多功能" else "More actions") else MainDockModel.label(item.entry, copy)
            item.button.text = label; item.button.contentDescription = label
            val selected = index < 4 && MainDockModel.selected(item.entry, destination, section)
            item.button.isSelected = selected
            val usable = dockEnabled && isEnabled && visibility == VISIBLE
            item.button.isEnabled = usable; item.button.isFocusable = usable
            item.button.importantForAccessibility = if (usable) IMPORTANT_FOR_ACCESSIBILITY_YES else IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            item.button.alpha = if (usable) 1f else 0.45f
            val tint = if (selected) theme.accent else theme.text
            item.button.setTextColor(tint); item.icon.tint(tint)
        }
    }
    private fun updateLensColor() {
        // The single HTML --dock-sel layer, not a second press shadow.
        lensPaint.color = if (Color.red(theme.canvas) < 64) 0x24ffffff else 0x24787880
    }
    fun updateTheme(theme: MainUiTheme) {
        if (this.theme == theme) return
        closeMenu()
        this.theme = theme; shell = dockGlass(context, theme, heightPx / 2f)
        items.forEach { it.button.background = null }
        updateLensColor(); updateButtons(); invalidate()
    }
    fun bindLabels(labels: DockLabels) { copy = labels; updateButtons() }
    fun bindCallbacks(onDestination: (MainDestination) -> Unit, onStyleSection: (StyleSection) -> Unit) { destinationAction = onDestination; sectionAction = onStyleSection }
    fun setDockVisible(visible: Boolean) {
        if ((visibility == VISIBLE) == visible) return
        visibility = if (visible) VISIBLE else GONE
        importantForAccessibility = if (visible) IMPORTANT_FOR_ACCESSIBILITY_NO else IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        if (!visible) closeMenu()
        updateButtons(); syncLens(false, force = true)
    }
    override fun setEnabled(enabled: Boolean) { super.setEnabled(enabled); dockEnabled = enabled; if (childCount > 0) updateButtons() }
    fun closeMenu(): Boolean { val popup = menu ?: return false; popup.dismiss(); return true }
    private fun showMenu(anchor: View) {
        if (closeMenu() || !dockEnabled) return
        // Separate floating capsules, not platform Buttons stacked on a second glass slab.
        // Padding reserves room for each capsule's shadow; wrap-content height respects font scale.
        val content = MainUiViews.column(context, 12).apply { clipChildren = false; clipToPadding = false }
        val popupWidth = context.dp(264).coerceAtMost(resources.displayMetrics.widthPixels - context.dp(24))
        val popup = android.widget.PopupWindow(content, popupWidth, -2, true).apply {
            setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT)); isOutsideTouchable = true
            elevation = 0f
        }
        fun item(label: String, icon: Drawable, action: () -> Unit) {
            icon.setBounds(0, 0, context.dp(24), context.dp(24))
            content.addView(MainUiViews.action(context, label, theme, false) { popup.dismiss(); action() }.apply {
                gravity = Gravity.START or Gravity.CENTER_VERTICAL
                minWidth = 0; minimumWidth = 0
                minimumHeight = context.dp(56)
                setPadding(context.dp(18), context.dp(14), context.dp(18), context.dp(14))
                setTextColor(theme.text)
                background = ripple(theme.surface, context.dp(24f), theme.outline, theme.accent)
                stateListAnimator = null
                elevation = context.dp(4f)
                compoundDrawablePadding = context.dp(14)
                setCompoundDrawablesRelative(icon, null, null, null)
            }, LinearLayout.LayoutParams(-1, -2).apply {
                if (content.childCount > 0) topMargin = context.dp(8)
            })
        }
        item(copy.marketplace, SettingsGlyphDrawable(SettingsGlyph.SPARKLE, theme.accent)) { sectionAction(StyleSection.MARKETPLACE) }
        item(copy.translation, SettingsGlyphDrawable(SettingsGlyph.TRANSLATE, theme.accent)) { sectionAction(StyleSection.TRANSLATION) }
        item(copy.history, context.getDrawable(android.R.drawable.ic_menu_recent_history)!!.mutate().apply { setTint(theme.accent) }) { destinationAction(MainDestination.HISTORY) }
        menu = popup
        anchor.animate().cancel()
        if (nativeMotionEnabled()) anchor.animate().rotation(45f).setDuration(180).start() else anchor.rotation = 45f
        popup.setOnDismissListener {
            if (menu === popup) menu = null
            anchor.animate().cancel()
            if (nativeMotionEnabled() && anchor.isAttachedToWindow) anchor.animate().rotation(0f).setDuration(180).start() else anchor.rotation = 0f
        }
        content.measure(MeasureSpec.makeMeasureSpec(popupWidth, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
        popup.showAsDropDown(anchor, anchor.width - popupWidth + context.dp(12), -anchor.height - content.measuredHeight)
        if (nativeMotionEnabled()) {
            content.alpha = 0f; content.translationY = context.dp(8f)
            content.animate().alpha(1f).translationY(0f).setDuration(180L).start()
        }
    }
    override fun onDetachedFromWindow() { closeMenu(); cancelLens(); super.onDetachedFromWindow() }
}

private class DockIcon(private val entry: MainDockEntry, private val fab: Boolean, color: Int) : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color; style = Paint.Style.STROKE; strokeWidth = 1.8f; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND }
    fun tint(color: Int) { paint.color = color; invalidateSelf() }
    override fun draw(canvas: Canvas) {
        val save = canvas.save(); canvas.translate(bounds.left.toFloat(), bounds.top.toFloat()); canvas.scale(bounds.width() / 24f, bounds.height() / 24f)
        when {
            fab -> { canvas.drawLine(5f, 12f, 19f, 12f, paint); canvas.drawLine(12f, 5f, 12f, 19f, paint) }
            entry.destination == MainDestination.OVERVIEW -> { canvas.drawLine(4f, 20f, 20f, 20f, paint); canvas.drawLine(7f, 16f, 7f, 11f, paint); canvas.drawLine(12f, 16f, 12f, 5f, paint); canvas.drawLine(17f, 16f, 17f, 8f, paint) }
            entry.destination == MainDestination.VOCABULARY -> { canvas.drawRoundRect(RectF(5f, 4f, 19f, 20f), 2f, 2f, paint); canvas.drawLine(9f, 4f, 9f, 20f, paint); canvas.drawLine(12f, 8f, 16f, 8f, paint); canvas.drawLine(12f, 12f, 16f, 12f, paint) }
            entry.destination == MainDestination.SETTINGS -> for ((y, x) in listOf(6f to 9f, 12f to 16f, 18f to 7f)) { canvas.drawLine(4f, y, x - 2f, y, paint); canvas.drawLine(x + 2f, y, 20f, y, paint); canvas.drawCircle(x, y, 2f, paint) }
            else -> canvas.drawPath(Path().apply { moveTo(12f, 3f); lineTo(14.5f, 9.5f); lineTo(21f, 12f); lineTo(14.5f, 14.5f); lineTo(12f, 21f); lineTo(9.5f, 14.5f); lineTo(3f, 12f); lineTo(9.5f, 9.5f); close() }, paint)
        }
        canvas.restoreToCount(save)
    }
    override fun setAlpha(alpha: Int) { paint.alpha = alpha; invalidateSelf() }
    override fun setColorFilter(colorFilter: ColorFilter?) { paint.colorFilter = colorFilter; invalidateSelf() }
    @Deprecated("Deprecated by Android") override fun getOpacity() = PixelFormat.TRANSLUCENT
}
