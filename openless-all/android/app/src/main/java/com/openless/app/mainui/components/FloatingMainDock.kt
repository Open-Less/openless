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
import com.openless.app.mainui.screens.MainUiCopy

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
    private var menu: FrameLayout? = null
    private var menuAnimation: ValueAnimator? = null
    private var closingMenu: FrameLayout? = null
    var onMenuChanged: (Boolean) -> Unit = {}
    var onContextAction: (MainDestination) -> Unit = {}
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
                        closeMenu()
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
            val label = if (index == 4) MainUiCopy().text("更多功能", "More actions") else MainDockModel.label(item.entry, copy)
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
    fun closeMenu(): Boolean {
        val overlay = menu ?: return false
        menu = null; menuAnimation?.cancel(); menuAnimation = null
        val content = overlay.findViewWithTag<LinearLayout>("fab-menu")
        setTreeEnabled(overlay, false)
        val field = (0 until overlay.childCount).map { overlay.getChildAt(it) }.filterIsInstance<LiquidFabField>().single()
        if (isAttachedToWindow && nativeMotionEnabled()) {
            closingMenu = overlay
            val params = content.layoutParams as LayoutParams
            val fromWidth = params.width; val fromHeight = content.height
            val fromTop = params.topMargin; val right = params.leftMargin + fromWidth
            val anchor = IntArray(2); val origin = IntArray(2)
            fab.getLocationInWindow(anchor); overlay.getLocationInWindow(origin)
            val endBottom = anchor[1] - origin[1] + fab.height
            menuAnimation = ValueAnimator.ofFloat(0f, 1f).apply {
                duration = 200
                interpolator = android.view.animation.PathInterpolator(0.4f, 0f, 1f, 1f)
                addUpdateListener {
                    val p = it.animatedValue as Float
                    params.width = (fromWidth + (context.dp(56) - fromWidth) * p).toInt()
                    params.height = (fromHeight + (context.dp(56) - fromHeight) * p).toInt()
                    params.leftMargin = right - params.width
                    params.topMargin = (fromTop + fromHeight + (endBottom - fromTop - fromHeight) * p).toInt() - params.height
                    content.layoutParams = params
                    field.frame(params.width, params.height, (endBottom - params.topMargin - params.height).toFloat(), false)
                    for (index in 0 until content.childCount) content.getChildAt(index).alpha = (1f - p * 2f).coerceAtLeast(0f)
                    overlay.alpha = 1f - p
                }
                addListener(object : AnimatorListenerAdapter() {
                    override fun onAnimationEnd(animation: Animator) {
                        (overlay.parent as? android.view.ViewGroup)?.removeView(overlay)
                        if (closingMenu === overlay) closingMenu = null
                        if (menuAnimation === animation) menuAnimation = null
                    }
                })
                start()
            }
        } else (overlay.parent as? android.view.ViewGroup)?.removeView(overlay)
        fab.getChildAt(0).animate().cancel()
        if (nativeMotionEnabled()) fab.getChildAt(0).animate().rotation(0f).setDuration(340).start()
        else fab.getChildAt(0).rotation = 0f
        onMenuChanged(false)
        return true
    }
    private fun showMenu(anchor: View) {
        if (closeMenu() || !dockEnabled) return
        menuAnimation?.cancel(); menuAnimation = null
        closingMenu?.let { (it.parent as? android.view.ViewGroup)?.removeView(it) }; closingMenu = null
        // HTML P07: ONE 202dp liquid flyer, 8dp inset, transparent 48dp rows, 2dp gaps.
        // Mount below the real dock: the four tabs never shift, blur or get covered by the scrim.
        val host = parent as? FrameLayout ?: return
        val uiCopy = MainUiCopy()
        var actionSubmitted = false
        val overlay = FrameLayout(context).apply { clipChildren = false; clipToPadding = false; tag = "fab-overlay" }
        val backdrop = View(context).apply {
            tag = "fab-backdrop"
            setBackgroundColor(if (Color.red(theme.canvas) < 64) 0x5c000000 else 0x240f172a)
            setOnClickListener { closeMenu() }
            contentDescription = uiCopy.text("关闭菜单", "Close menu")
        }
        if (android.os.Build.VERSION.SDK_INT < 31 && host.width > 0 && host.height > 0) {
            // RenderEffect is unavailable on the acceptance phone (Android 10). Blur a
            // downsampled native snapshot, never silently degrade to a dim-only backdrop.
            val bitmap = android.graphics.Bitmap.createBitmap((host.width / 4).coerceAtLeast(1), (host.height / 4).coerceAtLeast(1), android.graphics.Bitmap.Config.ARGB_8888)
            val canvas = Canvas(bitmap); canvas.scale(0.25f, 0.25f); host.draw(canvas)
            blurDockBitmap(bitmap, (context.dp(14f) / 4f).toInt().coerceAtLeast(1))
            overlay.addView(android.widget.ImageView(context).apply {
                setImageBitmap(bitmap); scaleType = android.widget.ImageView.ScaleType.FIT_XY
                importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LayoutParams(-1, -1))
        }
        overlay.addView(backdrop, LayoutParams(-1, -1))
        val content = MainUiViews.column(context, 8).apply {
            tag = "fab-menu"; clipToOutline = true
            background = rounded(Color.TRANSPARENT, context.dp(28f))
            elevation = 0f // LiquidFabField owns the ONE shared surface and rim.
        }
        fun item(label: String, glyph: SettingsGlyph, contextual: Boolean = false, action: () -> Unit) {
            val tint = if (contextual) theme.accent else theme.text
            val icon = SettingsGlyphDrawable(glyph, tint, if (contextual) 2f else 1.85f).apply { setBounds(0, 0, context.dp(20), context.dp(20)) }
            val row = MainUiViews.text(context, label, 16f, tint, true).apply {
                gravity = Gravity.START or Gravity.CENTER_VERTICAL
                setPadding(context.dp(14), 0, context.dp(14), 0)
                background = ripple(Color.TRANSPARENT, context.dp(20f), null, theme.text)
                compoundDrawablePadding = context.dp(12)
                setCompoundDrawablesRelative(icon, null, null, null)
                isFocusable = true
                setOnClickListener {
                    if (menu !== overlay || actionSubmitted || !isEnabled) return@setOnClickListener
                    actionSubmitted = true
                    closeMenu()
                    action()
                }
            }
            content.addView(row, LinearLayout.LayoutParams(-1, context.dp(48)).apply { if (content.childCount > 0) topMargin = context.dp(2) })
        }
        if (destination == MainDestination.VOCABULARY || destination == MainDestination.STYLE) {
            val vocab = destination == MainDestination.VOCABULARY
            item(if (vocab) uiCopy.text("添加新词", "Add word") else uiCopy.text("导入风格包", "Import style pack"), if (vocab) SettingsGlyph.PLUS else SettingsGlyph.BADGE_PLUS, true) { onContextAction(destination) }
            content.addView(View(context).apply { setBackgroundColor(theme.outline); alpha = 0.65f }, LinearLayout.LayoutParams(-1, context.dp(1)).apply {
                setMargins(context.dp(12), context.dp(4), context.dp(12), context.dp(4))
            })
        }
        item(copy.marketplace, SettingsGlyph.GRID) { sectionAction(StyleSection.MARKETPLACE) }
        item(copy.translation, SettingsGlyph.TRANSLATE) { sectionAction(StyleSection.TRANSLATION) }
        item(copy.history, SettingsGlyph.CLOCK) { destinationAction(MainDestination.HISTORY) }
        val panelWidth = context.dp(202).coerceAtMost((host.width - context.dp(28)).coerceAtLeast(context.dp(56)))
        content.measure(MeasureSpec.makeMeasureSpec(panelWidth, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
        val dockPos = IntArray(2); val hostPos = IntArray(2)
        anchor.getLocationInWindow(dockPos); host.getLocationInWindow(hostPos)
        val right = dockPos[0] - hostPos[0] + anchor.width
        val top = (dockPos[1] - hostPos[1] - context.dp(12) - content.measuredHeight).coerceAtLeast(host.paddingTop)
        val targetHeight = content.measuredHeight
        val startBottom = dockPos[1] - hostPos[1] + anchor.height
        val fieldWidth = panelWidth + context.dp(42)
        val fieldHeight = targetHeight + context.dp(124)
        val field = LiquidFabField(context, Color.red(theme.canvas) < 64)
        overlay.addView(field, LayoutParams(fieldWidth, fieldHeight).apply {
            leftMargin = right + context.dp(14) - fieldWidth
            topMargin = startBottom + context.dp(14) - fieldHeight
        })
        field.measure(MeasureSpec.makeMeasureSpec(fieldWidth, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(fieldHeight, MeasureSpec.EXACTLY))
        field.layout(0, 0, fieldWidth, fieldHeight)
        field.frame(panelWidth, targetHeight, (startBottom - top - targetHeight).toFloat(), true)
        overlay.addView(content, LayoutParams(panelWidth, -2).apply { leftMargin = right - panelWidth; topMargin = top })
        menu = overlay
        host.addView(overlay, host.indexOfChild(this), LayoutParams(-1, -1))
        anchor.animate().cancel()
        onMenuChanged(true)
        if (nativeMotionEnabled()) {
            anchor.animate().rotation(45f).setDuration(340).start()
            // The surface starts INSIDE the 56dp FAB, expands to one 202dp rounded
            // flyer and rises to 12dp above it. Text fades separately, never blurs.
            val surface = content.layoutParams as LayoutParams
            val animator = ValueAnimator.ofFloat(0f, 1f).apply {
                duration = 440
                interpolator = android.view.animation.PathInterpolator(0.2f, 0.9f, 0.2f, 1f)
                addUpdateListener { animation ->
                    val p = animation.animatedValue as Float
                    surface.width = (context.dp(56) + (panelWidth - context.dp(56)) * p).toInt()
                    surface.height = (context.dp(56) + (targetHeight - context.dp(56)) * p).toInt()
                    surface.leftMargin = right - surface.width
                    surface.topMargin = (startBottom + (top + targetHeight - startBottom) * p).toInt() - surface.height
                    content.layoutParams = surface
                    field.frame(surface.width, surface.height, (startBottom - surface.topMargin - surface.height).toFloat(), p >= 0.999f)
                    for (i in 0 until content.childCount) content.getChildAt(i).alpha = ((p - 0.22f - i * 0.025f) / 0.55f).coerceIn(0f, 1f)
                }
            }
            menuAnimation = animator
            backdrop.alpha = 0f
            backdrop.animate().alpha(1f).setDuration(240).start()
            animator.start()
        } else anchor.rotation = 45f
    }
    override fun onDetachedFromWindow() {
        closeMenu(); closingMenu?.let { (it.parent as? android.view.ViewGroup)?.removeView(it) }; closingMenu = null
        menuAnimation?.cancel(); menuAnimation = null
        cancelLens(); super.onDetachedFromWindow()
    }
}

/** Three separable box passes approximate the HTML Gaussian blur without GPU/API-31 dependencies. */
private fun blurDockBitmap(bitmap: android.graphics.Bitmap, radius: Int) {
    val w = bitmap.width; val h = bitmap.height
    var source = IntArray(w * h); var target = IntArray(w * h)
    bitmap.getPixels(source, 0, w, 0, 0, w, h)
    repeat(3) {
        for (horizontal in listOf(true, false)) {
            val lines = if (horizontal) h else w; val length = if (horizontal) w else h
            val window = radius * 2 + 1
            for (line in 0 until lines) {
                fun index(position: Int): Int = if (horizontal) line * w + position.coerceIn(0, w - 1) else position.coerceIn(0, h - 1) * w + line
                var red = 0; var green = 0; var blue = 0; var alpha = 0
                fun accumulate(pixel: Int, sign: Int) {
                    red += Color.red(pixel) * sign; green += Color.green(pixel) * sign
                    blue += Color.blue(pixel) * sign; alpha += Color.alpha(pixel) * sign
                }
                for (position in -radius..radius) accumulate(source[index(position)], 1)
                for (position in 0 until length) {
                    target[index(position)] = Color.argb(alpha / window, red / window, green / window, blue / window)
                    accumulate(source[index(position - radius)], -1)
                    accumulate(source[index(position + radius + 1)], 1)
                }
            }
            val old = source; source = target; target = old
        }
    }
    bitmap.setPixels(source, 0, w, 0, 0, w, h)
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
