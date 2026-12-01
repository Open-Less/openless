package com.openless.app.mainui.components

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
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
import android.view.animation.PathInterpolator
import android.widget.FrameLayout
import android.widget.LinearLayout
import kotlin.math.exp
import kotlin.math.roundToInt

/** Steady-state buttons are laid out once per group. Animators draw only independent chrome/content layers. */
class FloatingMainDock(
    context: Context, labels: DockLabels, onDestination: (MainDestination) -> Unit,
    onStyleSection: (StyleSection) -> Unit, private var theme: MainUiTheme = MainUiTheme.from(context)
) : FrameLayout(context) {
    private var copy = labels
    private var destinationAction = onDestination
    private var sectionAction = onStyleSection
    private var destination = MainDestination.OVERVIEW
    private var section = StyleSection.MY_STYLES
    private var dockEnabled = true
    private var expanded = false
    private val heightPx = context.dp(MainUiSpace.DOCK_HEIGHT)
    private val gap = context.dp(MainUiSpace.DOCK_GAP)
    private var shell = dockGlass(context, theme, heightPx / 2f)
    private val lensPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val imagePaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var groups: Map<Boolean, List<Platter>> = emptyMap()
    private var lensRect: RectF? = null
    private var lensTarget: RectF? = null
    private var lens: ValueAnimator? = null
    private data class Item(val entry: MainDockEntry, val button: NativeDockItem, val icon: DockIcon)
    private data class Platter(val row: LinearLayout, val items: List<Item>)
    private data class Snapshot(val bitmap: Bitmap, val width: Int)
    private data class Morph(val outgoing: Snapshot?, val width: Int, val from: Int, val fromLens: RectF?, var to: Int = from,
                             var incoming: Snapshot? = null, var toLens: RectF? = null, var fraction: Float = 0f, var phase: Float = 0f)
    private val movingLens = RectF()
    private var transition: Morph? = null
    private var morph: ValueAnimator? = null
    private var lastWidth = 0

    init {
        clipChildren = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        groups = listOf(false, true).associateWith { group ->
            val plan = MainDockModel.plan(if (group) MainDestination.STYLE else MainDestination.OVERVIEW)
            listOf(makePlatter(plan.primary, group), makePlatter(plan.styles, group))
        }
        updateLensColor()
        attachGroup()
        updateSelection(false)
    }

    private fun current() = groups[expanded].orEmpty()
    private fun motionAllowed() = isShown && isLaidOut && nativeMotionEnabled()
    private fun makePlatter(entries: List<MainDockEntry>, group: Boolean): Platter {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            // Preserve the 4+1 ordering even for RTL labels; TextView still shapes its own text.
            layoutDirection = View.LAYOUT_DIRECTION_LTR
            gravity = Gravity.CENTER_VERTICAL
            val inset = if (entries.size == 1) 0 else context.dp(4)
            setPadding(inset, 0, inset, 0)
            setBaselineAligned(false)
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        return Platter(row, entries.map { entry ->
            val icon = DockIcon(entry.destination, entry.section, theme.text).apply { setBounds(0, 0, context.dp(22), context.dp(22)) }
            val button = NativeDockItem(context, icon, iconOnly = entries.size == 1).apply {
                background = ripple(Color.TRANSPARENT, context.dp(31f), null, theme.accent)
                setOnClickListener {
                    if (!isEnabled || group != expanded || !isShown || transition != null) return@setOnClickListener
                    if (motionAllowed()) icon.bounce()
                    entry.section?.let { if (section != it) sectionAction(it) }
                    entry.destination?.let { if (destination != it) destinationAction(it) }
                }
            }
            row.addView(button, LinearLayout.LayoutParams(0, -1, 1f))
            Item(entry, button, icon)
        })
    }
    private fun attachGroup() {
        groups[!expanded].orEmpty().forEach { if (it.row.parent === this) removeView(it.row) }
        current().forEach { if (it.row.parent == null) addView(it.row) }
    }
    private fun split(w: Int): Int {
        val remaining = (w - gap).coerceAtLeast(0)
        val narrow = heightPx.coerceAtMost(remaining / 2)
        return if (expanded) narrow else remaining - narrow
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = resolveSize(context.dp(360), widthMeasureSpec)
        setMeasuredDimension(w, heightPx)
        val left = split(w)
        current().forEachIndexed { index, group ->
            val part = if (index == 0) left else (w - gap - left).coerceAtLeast(0)
            group.row.measure(MeasureSpec.makeMeasureSpec(part, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(heightPx, MeasureSpec.EXACTLY))
        }
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val left = split(width)
        current().forEachIndexed { index, group ->
            val x = if (index == 0) 0 else (left + gap).coerceAtMost(width)
            group.row.layout(x, 0, x + group.row.measuredWidth, heightPx)
        }
        if (lastWidth != 0 && lastWidth != width) {
            // A slide's captured target belongs to the old row widths. Reconcile in this
            // layout, not in onAnimationEnd (which otherwise leaves chrome behind).
            cancelLens()
            lensTarget = null
            if (transition != null) finishMorph()
        }
        lastWidth = width
        val next = transition
        if (next != null && morph == null) startMorph(next, left)
        else if (next != null) next.toLens = selectedBounds()
        else if (transition == null && lens?.isRunning != true) syncLens(false)
    }

    private fun snapshot(): Snapshot? {
        if (width <= 0 || height <= 0 || current().any { it.row.width <= 0 }) return null
        val bitmap = Bitmap.createBitmap(width, heightPx, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        if (transition != null) drawMorphContents(canvas, checkNotNull(transition))
        else current().forEach { platter ->
            val save = canvas.save()
            canvas.translate(platter.row.left.toFloat(), 0f)
            platter.row.draw(canvas)
            canvas.restoreToCount(save)
        }
        return Snapshot(bitmap, width)
    }
    private fun startMorph(next: Morph, left: Int) {
        next.to = left
        next.toLens = selectedBounds()
        // Capture the newly laid-out real items, not the old transition's composite.
        val previous = transition
        transition = null
        next.incoming = snapshot()
        transition = previous
        if (!motionAllowed() || next.width != width || next.from == left || next.incoming == null) { finishMorph(); return }
        val animator = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 220L
            interpolator = android.view.animation.LinearInterpolator()
            addUpdateListener {
                next.phase = it.animatedValue as Float
                val z = 7.0 * next.phase
                next.fraction = ((1.0 - (1.0 + z) * exp(-z)) / (1.0 - 8.0 * exp(-7.0))).toFloat()
                invalidate()
            }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) { if (morph === animation) finishMorph() }
            })
        }
        morph = animator
        animator.start()
    }
    private fun finishMorph() {
        val running = morph
        morph = null; transition = null
        running?.cancel()
        updateSelection(false)
        syncLens(false)
        invalidate()
    }
    override fun dispatchDraw(canvas: Canvas) {
        val next = transition
        val left = if (next == null) split(width) else (next.from + (next.to - next.from) * next.fraction).roundToInt()
        drawShell(canvas, 0, left)
        drawShell(canvas, left + gap, width)
        displayedLens()?.let {
            val radius = it.height() / 2f
            canvas.drawRoundRect(it, radius, radius, lensPaint)
        }
        if (next == null) super.dispatchDraw(canvas) else drawMorphContents(canvas, next)
    }
    private fun drawMorphContents(canvas: Canvas, next: Morph) {
        next.outgoing?.takeIf { it.width == width }?.let {
            imagePaint.alpha = ((1f - next.phase) * 255).roundToInt()
            canvas.drawBitmap(it.bitmap, 0f, 0f, imagePaint)
        }
        next.incoming?.let {
            imagePaint.alpha = (next.phase * 255).roundToInt()
            canvas.drawBitmap(it.bitmap, 0f, 0f, imagePaint)
        }
    }
    internal fun displayedLens(): RectF? {
        val next = transition ?: return lensRect
        val from = next.fromLens ?: next.toLens ?: return null
        val to = next.toLens ?: from
        val f = next.fraction
        movingLens.set(from.left + (to.left - from.left) * f, from.top + (to.top - from.top) * f,
            from.right + (to.right - from.right) * f, from.bottom + (to.bottom - from.bottom) * f)
        return movingLens
    }
    private fun drawShell(canvas: Canvas, start: Int, end: Int) {
        if (end <= start) return
        shell.setBounds(start, 0, end, heightPx)
        shell.draw(canvas)
    }
    fun bind(destination: MainDestination, section: StyleSection = StyleSection.MY_STYLES, enabled: Boolean = true) {
        val group = destination == MainDestination.STYLE
        val change = group != expanded
        val outgoing = if (change && motionAllowed()) snapshot() else null
        val fromLens = displayedLens()?.let(::RectF)
        val previousSplit = transition?.let { (it.from + (it.to - it.from) * it.fraction).roundToInt() } ?: split(width)
        if (change) {
            val old = morph; morph = null; old?.cancel()
            cancelLens(); lensTarget = null
            transition = if (motionAllowed()) Morph(outgoing, width, previousSplit, fromLens) else null
        }
        this.destination = destination; this.section = section; dockEnabled = enabled
        if (change) { expanded = group; attachGroup() }
        updateSelection(!change)
        // A programmatic section change can arrive while the group is still morphing.
        // Keep its lens target bound to the current selection rather than the first one.
        if (!change) transition?.toLens = selectedBounds()
        if (change) requestLayout()
        invalidate()
    }
    private fun updateSelection(animate: Boolean) {
        for ((group, platters) in groups) for (platter in platters) for ((entry, button, icon) in platter.items) {
            val shown = group == expanded
            val label = MainDockModel.label(entry, copy)
            if (button.text != label) button.text = label
            if (button.contentDescription != label) button.contentDescription = label
            val selected = shown && MainDockModel.selected(entry, destination, section)
            button.isSelected = selected
            val usable = shown && dockEnabled && isEnabled && visibility == VISIBLE
            val interactive = usable && transition == null
            button.isEnabled = interactive
            button.isFocusable = interactive
            button.importantForAccessibility = if (interactive) IMPORTANT_FOR_ACCESSIBILITY_YES else IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            button.alpha = if (usable) 1f else 0.45f
            val tint = if (selected) theme.accent else theme.text
            if (button.currentTextColor != tint) button.setTextColor(tint)
            icon.tint(tint, if (selected && entry.destination == MainDestination.OVERVIEW) 0xff30b0c7.toInt() else tint)
        }
        if (transition == null) syncLens(animate)
    }
    private fun selectedBounds(): RectF? = current().firstNotNullOfOrNull { platter ->
        val button = platter.items.firstOrNull { it.button.isSelected }?.button ?: return@firstNotNullOfOrNull null
        if (button.width <= 0) return@firstNotNullOfOrNull null
        val x = platter.row.left + button.left
        // Shared coordinate space: multi-item rows already provide the shell's 4dp horizontal inset.
        val inset = if (platter.items.size == 1) context.dp(4f) else 0f
        RectF(x + inset, context.dp(4f), x + button.width - inset, heightPx - context.dp(4f))
    }
    private fun syncLens(animate: Boolean) {
        if (transition != null) return
        val target = selectedBounds() ?: return
        if (target == lensTarget && (animate || lens?.isRunning == true || lensRect == target)) return
        val from = lensRect?.let(::RectF)
        cancelLens()
        lensTarget = target
        if (!animate || from == null || !motionAllowed()) { lensRect = target; invalidate(); return }
        val frame = RectF()
        lens = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 180L
            interpolator = PathInterpolator(0.22f, 1f, 0.36f, 1f)
            addUpdateListener {
                val f = it.animatedValue as Float
                frame.set(from.left + (target.left - from.left) * f, target.top, from.right + (target.right - from.right) * f, target.bottom)
                lensRect = frame; invalidate()
            }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    if (lens === animation) {
                        lens = null
                        syncLens(false) // Reconcile a genuine resize only after the slide settles.
                    }
                }
            })
            start()
        }
    }
    private fun cancelLens() { val running = lens; lens = null; running?.cancel() }
    private fun updateLensColor() { lensPaint.color = if (Color.red(theme.canvas) < 64) 0x44787880 else 0x24787880 }
    fun updateTheme(theme: MainUiTheme) {
        if (this.theme == theme) return
        this.theme = theme
        shell = dockGlass(context, theme, heightPx / 2f)
        updateLensColor(); updateSelection(false); invalidate()
    }
    fun bindLabels(labels: DockLabels) { if (copy != labels) { copy = labels; updateSelection(false) } }
    fun bindCallbacks(onDestination: (MainDestination) -> Unit, onStyleSection: (StyleSection) -> Unit) {
        destinationAction = onDestination; sectionAction = onStyleSection
    }
    fun setDockVisible(visible: Boolean) {
        visibility = if (visible) VISIBLE else GONE
        importantForAccessibility = if (visible) IMPORTANT_FOR_ACCESSIBILITY_NO else IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        if (!visible && transition != null) finishMorph() else updateSelection(false)
    }
    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled); dockEnabled = enabled
        if (childCount > 0) updateSelection(false)
    }
    override fun onDetachedFromWindow() {
        finishMorph(); cancelLens()
        groups.values.flatten().flatMap { it.items }.forEach { it.icon.stopMotion() }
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
