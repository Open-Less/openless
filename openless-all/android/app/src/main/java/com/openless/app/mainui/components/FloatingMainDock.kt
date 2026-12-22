package com.openless.app.mainui.components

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
import android.widget.Button
import android.widget.LinearLayout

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
    private val theme: MainUiTheme = MainUiTheme.from(context)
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
    private data class Item(val button: Button, val destination: MainDestination?, val section: StyleSection?)

    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        clipChildren = false
        clipToPadding = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        addView(primary)
        addView(View(context), LayoutParams(context.dp(MainUiSpace.DOCK_GAP), 1))
        addView(styles)
        rebuild()
        updateSelection()
    }

    private fun platter(): LinearLayout = LinearLayout(context).apply {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(context.dp(4), context.dp(4), context.dp(4), context.dp(4))
        background = rounded(theme.surface, context.dp(100).toFloat(), theme.outline)
        elevation = context.dp(5f)
        minimumHeight = context.dp(MainUiSpace.DOCK_HEIGHT)
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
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
        if (needsRebuild) rebuild()
        updateSelection()
    }

    /** Hidden means no pointer, keyboard or accessibility targets, not merely transparent. */
    fun setDockVisible(visible: Boolean) {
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

    private fun rebuild() {
        // Retained/outgoing child references must not remain actionable after a group switch.
        buttons.forEach {
            it.button.isEnabled = false
            it.button.isFocusable = false
            it.button.setOnClickListener(null)
            it.button.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        primary.removeAllViews()
        styles.removeAllViews()
        buttons.clear()
        primary.layoutParams = LayoutParams(if (expanded) context.dp(62) else 0,
            LayoutParams.WRAP_CONTENT, if (expanded) 0f else 1f)
        styles.layoutParams = LayoutParams(if (expanded) 0 else context.dp(62),
            LayoutParams.WRAP_CONTENT, if (expanded) 1f else 0f)
        val plan = MainDockModel.plan(destination)
        plan.primary.forEach { addItem(primary, it.destination, it.section) }
        plan.styles.forEach { addItem(styles, it.destination, it.section) }
    }

    private fun addItem(parent: LinearLayout, destination: MainDestination?, section: StyleSection?) {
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
        val item = Item(button, destination, section)
        button.setOnClickListener {
            if (!dockEnabled || !isEnabled || visibility != VISIBLE || !button.isEnabled) return@setOnClickListener
            if (item.section != null) {
                if (this.destination != MainDestination.STYLE || this.section != item.section)
                    sectionAction(item.section)
            } else if (item.destination != null && this.destination != item.destination) {
                destinationAction(item.destination)
            }
        }
        buttons.add(item)
        parent.addView(button, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
    }

    private fun label(item: Item): String =
        MainDockModel.label(MainDockEntry(item.destination, item.section), copy)

    private fun updateSelection() {
        for (item in buttons) {
            val selected = MainDockModel.selected(MainDockEntry(item.destination, item.section), destination, section)
            item.button.text = label(item)
            item.button.contentDescription = label(item)
            item.button.isSelected = selected
            item.button.isEnabled = dockEnabled && isEnabled && visibility == VISIBLE
            item.button.isFocusable = item.button.isEnabled
            val tint = if (selected) theme.accent else theme.text
            item.button.setTextColor(tint)
            item.button.background = ripple(if (selected) theme.accentSoft else Color.TRANSPARENT,
                context.dp(100).toFloat(), null, tint)
            item.button.alpha = if (item.button.isEnabled) 1f else 0.45f
            item.button.setCompoundDrawables(null, DockIcon(item.destination, item.section, tint).apply {
                setBounds(0, 0, context.dp(22), context.dp(22))
            }, null, null)
        }
    }
}

/** Original 24-unit line drawings. No SF Symbols, external font or copied asset. */
private class DockIcon(private val destination: MainDestination?, private val section: StyleSection?,
                       color: Int) : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        this.color = color; style = Paint.Style.STROKE; strokeWidth = 1.8f
        strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND
    }
    override fun draw(canvas: Canvas) {
        val saved = canvas.save()
        canvas.translate(bounds.left.toFloat(), bounds.top.toFloat())
        canvas.scale(bounds.width() / 24f, bounds.height() / 24f)
        when {
            destination == MainDestination.OVERVIEW -> {
                canvas.drawLine(4f, 20f, 20f, 20f, paint)
                canvas.drawLine(7f, 16f, 7f, 11f, paint)
                canvas.drawLine(12f, 16f, 12f, 5f, paint)
                canvas.drawLine(17f, 16f, 17f, 8f, paint)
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
