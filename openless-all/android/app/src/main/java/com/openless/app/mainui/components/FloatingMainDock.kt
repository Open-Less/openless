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
    internal data class LensFrame(val bounds: RectF, val side: Int, val alpha: Float)
    internal data class ContentFrame(val side: Int, val centerX: Float, val centerY: Float, val scale: Float, val alpha: Float)
    private data class Snapshot(val bitmap: Bitmap, val width: Int, val split: Int, val contents: List<ContentFrame>)
    private data class Morph(val outgoing: Snapshot?, val width: Int, val from: Int, val fromLenses: List<LensFrame>, var to: Int = from,
                             var incoming: Snapshot? = null, var toLens: RectF? = null, var fraction: Float = 0f, var phase: Float = 0f)
    private var transition: Morph? = null
    private var morph: ValueAnimator? = null
    private var lastWidth = 0
    private var menu: android.widget.PopupWindow? = null

    fun closeMenu(): Boolean {
        val popup = menu ?: return false
        popup.dismiss()
        return true
    }

    private fun showMenu(anchor: View) {
        if (closeMenu() || !dockEnabled) return
        val content = MainUiViews.column(context, 8).apply {
            background = dockGlass(context, theme, context.dp(26f))
        }
        val popup = android.widget.PopupWindow(content, context.dp(240), -2, true).apply {
            setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT))
            isOutsideTouchable = true
            elevation = if (theme.canvas == Color.BLACK) 0f else context.dp(8f)
        }
        fun item(label: String, action: () -> Unit) {
            content.addView(MainUiViews.action(context, label, theme, false) {
                popup.dismiss()
                action()
            }, LinearLayout.LayoutParams(-1, context.dp(48)))
        }
        item(copy.marketplace) { sectionAction(StyleSection.MARKETPLACE) }
        item(copy.translation) { sectionAction(StyleSection.TRANSLATION) }
        item(copy.history) { destinationAction(MainDestination.HISTORY) }
        menu = popup
        anchor.animate().cancel()
        anchor.rotation = if (nativeMotionEnabled()) 0f else 45f
        if (nativeMotionEnabled()) anchor.animate().rotation(45f).setDuration(220).start()
        popup.setOnDismissListener {
            if (menu === popup) menu = null
            anchor.animate().cancel()
            if (nativeMotionEnabled() && anchor.isAttachedToWindow) anchor.animate().rotation(0f).setDuration(180).start()
            else anchor.rotation = 0f
        }
        content.measure(MeasureSpec.makeMeasureSpec(context.dp(240), MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
        // A separate window is the Android portal: never clipped by cards or the Dock.
        popup.showAsDropDown(anchor, anchor.width - context.dp(240), -anchor.height - content.measuredHeight - context.dp(12))
        content.pivotX = context.dp(220f); content.pivotY = content.measuredHeight.toFloat()
        if (nativeMotionEnabled()) {
            content.scaleX = 0.8f; content.scaleY = 0.8f; content.alpha = 0f
            content.animate().scaleX(1f).scaleY(1f).alpha(1f).setDuration(270)
                .setInterpolator(PathInterpolator(0.22f, 1f, 0.36f, 1f)).start()
        }
    }

    init {
        // Only MainActivity applies navigationBars insets. Never add another bottom offset here.
        setPadding(0, 0, 0, 0)
        clipChildren = true
        clipToPadding = true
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
                background = ripple(Color.TRANSPARENT, context.dp(24f), null, theme.accent)
                stateListAnimator = null
                elevation = 0f
                translationZ = 0f
                setOnClickListener {
                    if (!isEnabled || group != expanded || !isShown || transition != null) return@setOnClickListener
                    if (entries.size == 1) { showMenu(this); return@setOnClickListener }
                    if (motionAllowed()) icon.bounce()
                    entry.section?.let { if (destination != MainDestination.STYLE || section != it) sectionAction(it) }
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
        return Snapshot(bitmap, width, displayedSplit(), displayedContents())
    }
    private fun startMorph(next: Morph, left: Int) {
        next.to = left
        next.toLens = selectedBounds()
        // Capture the newly laid-out real items, not the old transition's composite.
        val previous = transition
        transition = null
        next.incoming = snapshot()
        transition = previous
        if (!motionAllowed() || next.width != width || next.incoming == null) { finishMorph(); return }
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
    override fun drawChild(canvas: Canvas, child: View, drawingTime: Long): Boolean {
        val side = current().indexOfFirst { it.row === child }
        if (side < 0) return super.drawChild(canvas, child, drawingTime)
        val save = canvas.save()
        clipPlatter(canvas, side, displayedSplit())
        return try { super.drawChild(canvas, child, drawingTime) } finally { canvas.restoreToCount(save) }
    }
    internal fun feedbackBounds(side: Int): RectF = platter(side, displayedSplit()).apply { inset(context.dp(4f), context.dp(4f)) }
    override fun dispatchDraw(canvas: Canvas) {
        val next = transition
        val left = displayedSplit()
        drawShell(canvas, 0, left)
        drawShell(canvas, left + gap, width)
        val alpha = lensPaint.alpha
        displayedLenses().forEach { frame ->
            val save = canvas.save()
            clipPlatter(canvas, frame.side, left)
            lensPaint.alpha = (alpha * frame.alpha).roundToInt()
            val radius = frame.bounds.height() / 2f
            canvas.drawRoundRect(frame.bounds, radius, radius, lensPaint)
            canvas.restoreToCount(save)
        }
        lensPaint.alpha = alpha
        if (next == null) super.dispatchDraw(canvas) else drawMorphContents(canvas, next)
    }
    internal fun displayedSplit(): Int = transition?.let { (it.from + (it.to - it.from) * it.fraction).roundToInt() } ?: split(width)
    private fun platter(side: Int, left: Int): RectF = if (side == 0) RectF(0f, 0f, left.toFloat(), heightPx.toFloat())
        else RectF((left + gap).toFloat(), 0f, width.toFloat(), heightPx.toFloat())
    private fun clipPlatter(canvas: Canvas, side: Int, left: Int) {
        val bounds = platter(side, left).apply { inset(context.dp(4f), context.dp(4f)) }
        canvas.clipPath(Path().apply { addRoundRect(bounds, bounds.height() / 2f, bounds.height() / 2f, Path.Direction.CW) })
    }
    private fun contentScale(source: RectF, target: RectF): Float = if (source.width() <= 0f) 0f
        else (target.width() / source.width()).coerceIn(0f, 1f)
    private fun drawMorphContents(canvas: Canvas, next: Morph) {
        val left = displayedSplit()
        fun draw(snapshot: Snapshot?, alpha: Float) {
            if (snapshot == null || snapshot.width != width || alpha <= 0f) return
            imagePaint.alpha = (alpha * 255).roundToInt()
            for (side in 0..1) {
                val source = platter(side, snapshot.split)
                val target = platter(side, left)
                val scale = contentScale(source, target)
                if (scale <= 0f) continue
                val save = canvas.save()
                clipPlatter(canvas, side, left)
                canvas.translate(target.centerX(), target.centerY())
                canvas.scale(scale, scale)
                canvas.translate(-source.centerX(), -source.centerY())
                canvas.clipRect(source)
                canvas.drawBitmap(snapshot.bitmap, 0f, 0f, imagePaint)
                canvas.restoreToCount(save)
            }
        }
        draw(next.outgoing, 1f - next.phase)
        draw(next.incoming, next.phase)
    }
    internal fun displayedContents(): List<ContentFrame> {
        val next = transition ?: return current().flatMapIndexed { side, p -> p.items.map { item ->
            ContentFrame(side, p.row.left + item.button.left + item.button.image.left + item.button.image.width / 2f,
                item.button.top + item.button.image.top + item.button.image.height / 2f, 1f, 1f)
        } }
        fun frames(snapshot: Snapshot?, alpha: Float): List<ContentFrame> = snapshot?.contents.orEmpty().map { item ->
            val source = platter(item.side, snapshot!!.split)
            val target = platter(item.side, displayedSplit())
            val scale = contentScale(source, target)
            item.copy(centerX = target.centerX() + (item.centerX - source.centerX()) * scale,
                centerY = target.centerY() + (item.centerY - source.centerY()) * scale,
                scale = item.scale * scale, alpha = item.alpha * alpha)
        }.filter { it.alpha > 0f }
        return frames(next.outgoing, 1f - next.phase) + frames(next.incoming, next.phase)
    }
    internal fun displayedLenses(): List<LensFrame> {
        val next = transition ?: return lensRect?.let { listOf(LensFrame(RectF(it), if (it.centerX() < split(width)) 0 else 1, 1f)) }.orEmpty()
        fun map(frame: LensFrame, sourceSplit: Int, alpha: Float): LensFrame {
            val source = platter(frame.side, sourceSplit)
            val target = platter(frame.side, displayedSplit())
            val inset = context.dp(4f)
            val scale = ((target.width() - inset * 2).coerceAtLeast(0f) / (source.width() - inset * 2).coerceAtLeast(1f))
            val rect = frame.bounds
            return LensFrame(RectF(target.left + inset + (rect.left - source.left - inset) * scale, rect.top,
                target.left + inset + (rect.right - source.left - inset) * scale, rect.bottom), frame.side, frame.alpha * alpha)
        }
        val outgoing = next.fromLenses.map { map(it, next.from, 1f - next.phase) }
        val incoming = next.toLens?.let { map(LensFrame(it, if (it.centerX() < next.to) 0 else 1, 1f), next.to, next.phase) }
        return (outgoing + listOfNotNull(incoming)).filter { it.alpha > 0f }
    }
    // Compatibility for single-selection geometry checks; rendering always uses
    // the independent per-base lenses, never a global rectangle interpolation.
    internal fun displayedLens(): RectF? = displayedLenses().maxByOrNull { it.alpha }?.bounds
    private fun drawShell(canvas: Canvas, start: Int, end: Int) {
        if (end <= start) return
        shell.setBounds(start, 0, end, heightPx)
        shell.draw(canvas)
    }
    fun bind(destination: MainDestination, section: StyleSection = StyleSection.MY_STYLES, enabled: Boolean = true) {
        val group = false // Final mobile design: the four root tabs never rearrange.
        val change = group != expanded
        val outgoing = if (change && motionAllowed()) snapshot() else null
        val fromLenses = displayedLenses().map { it.copy(bounds = RectF(it.bounds)) }
        val previousSplit = displayedSplit()
        if (change) {
            val old = morph; morph = null; old?.cancel()
            cancelLens(); lensTarget = null
            transition = if (motionAllowed()) Morph(outgoing, width, previousSplit, fromLenses) else null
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
            val fab = platter.items.size == 1
            val label = if (fab) (if (java.util.Locale.getDefault().language == "zh") "更多功能" else "More actions") else MainDockModel.label(entry, copy)
            icon.fab = fab
            if (button.text != label) button.text = label
            if (button.contentDescription != label) button.contentDescription = label
            val selected = shown && !fab && MainDockModel.selected(entry, destination, section)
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
        if (!visible) closeMenu()
        if (!visible && transition != null) finishMorph() else updateSelection(false)
    }
    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled); dockEnabled = enabled
        if (childCount > 0) updateSelection(false)
    }
    override fun onDetachedFromWindow() {
        closeMenu()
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
    var fab = false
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
            fab -> {
                canvas.drawLine(5f, 12f, 19f, 12f, paint)
                canvas.drawLine(12f, 5f, 12f, 19f, paint)
            }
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
