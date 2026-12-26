package com.openless.app

import android.content.Context
import android.graphics.Bitmap
import android.inputmethodservice.InputMethodService
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ScrollView


// Also copied by the non-Compose Android build. Only the standalone candidate
// installs a factory; never retain an Activity, window, editor or service here.
internal fun interface ImeControlFactory {
    fun create(context: Context, palette: ImePalette): ImeControlSlot
}

internal abstract class ImeControlSlot(context: Context) : FrameLayout(context) {
    abstract fun render(content: ImeControlContent)
    abstract fun cancelInteractions()
}

internal sealed interface ImeControlContent {
    class Brand(val bitmap: Bitmap?, val settings: () -> Unit, val keyboardSettings: () -> Unit) : ImeControlContent
    class Modes(val labels: List<String>, val selected: Int, val select: (Int) -> Unit) : ImeControlContent
    class Preedit(val text: String, val clearLabel: String, val enabled: Boolean,
        val commit: () -> Unit, val clear: () -> Unit) : ImeControlContent
    class VoiceCancel(val label: String, val enabled: Boolean,
        private val onCancel: (VoiceCancel) -> Unit) : ImeControlContent {
        fun cancel() { if (enabled) onCancel(this) }
    }
    class Keys(val faces: List<Face>, val enabled: Boolean, val activate: (ImeKeySpec) -> Unit) : ImeControlContent
    data class Face(val spec: ImeKeySpec, val label: String, val description: String,
        val hint: String?, val selected: Boolean, val pressed: Boolean,
        val left: Int, val top: Int, val width: Int, val height: Int)
    class Candidates(val cells: List<Cell>, val enabled: Boolean, val expanded: Boolean,
        val preedit: String?, val hint: String, val chip: String?, val dismissLabel: String,
        val paste: () -> Unit, val dismiss: () -> Unit, val toggleLabel: String,
        val toggle: () -> Unit) : ImeControlContent
    class Expanded(val cells: List<Cell>, val enabled: Boolean, val showFilter: Boolean,
        val single: Boolean, val labels: List<String>, val filter: (Boolean) -> Unit) : ImeControlContent
    class Cell(val index: Int, val label: String, val select: () -> Unit, val forget: (() -> Unit)?)
}

/** Stable system input-view root; only its presentation children are replaced. */
internal class ImeSurfaceHost(context: Context) : ViewGroup(context) {
    companion object {
        var candidate: ImeControlFactory? = null

        fun controls(context: Context, palette: ImePalette): ImeControlSlot? =
            if (context is InputMethodService) candidate?.create(context, palette) else null
    }

    private val draftScroll = ScrollView(context).apply {
        isFillViewport = false
        isVerticalScrollBarEnabled = true
        visibility = GONE
        tag = "ime-draft-scroll"
    }
    private var keyboard: View? = null
    private var draft: View? = null
    private var draftKey: Any? = null
    private var resetDraftScroll = false

    init {
        clipChildren = true
        addView(draftScroll, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        tag = "ime-surface-host"
    }

    fun render(keyboard: View, draft: View?, draftKey: Any? = draft) {
        if (this.keyboard !== keyboard) {
            val previous = this.keyboard
            (keyboard.parent as? ViewGroup)?.removeView(keyboard)
            this.keyboard = keyboard
            addView(keyboard, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
            previous?.let(::removeView)
        }
        if (this.draft !== draft) {
            draftScroll.removeAllViews()
            if (draft != null) {
                (draft.parent as? ViewGroup)?.removeView(draft)
                draftScroll.addView(draft, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
            }
            this.draft = draft
        }
        resetDraftScroll = resetDraftScroll || this.draftKey !== draftKey
        this.draftKey = draftKey
        draftScroll.visibility = if (draft == null) GONE else VISIBLE
        requestLayout()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        // The standard InputMethodService window owns navigation-bar insets.
        // Only RaisedKeyboardHost reserves the user's explicit keyboard raise.
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val requestedLimit = MeasureSpec.getSize(heightMeasureSpec)
        val screenLimit = resources.displayMetrics.heightPixels.coerceAtLeast(1)
        val limit = if (MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.UNSPECIFIED || requestedLimit == 0) {
            screenLimit
        } else requestedLimit
        val editorMargin = minOf(dp(48), screenLimit / 5)
        val available = (minOf(limit, (screenLimit - editorMargin).coerceAtLeast(0)) - paddingBottom).coerceAtLeast(0)
        val widthSpec = MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY)
        val keys = keyboard
        if (keys == null) {
            // cam302: extra children (camera overlay) must still get a real
            // non-zero size even before any keyboard is rendered. Measure
            // them against the available height instead of collapsing the
            // host to 0, which pinned the overlay at 0x0.
            var extraHeight = 0
            for (i in 0 until childCount) {
                val child = getChildAt(i)
                if (child === draftScroll) continue
                child.measure(widthSpec, MeasureSpec.makeMeasureSpec(available, MeasureSpec.AT_MOST))
                if (child.measuredHeight > extraHeight) extraHeight = child.measuredHeight
            }
            setMeasuredDimension(width, extraHeight)
            return
        }
        keys.measure(widthSpec, MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
        val preferredKeys = keys.measuredHeight
        val draftBudget = (available - minOf(preferredKeys, dp(220))).coerceAtLeast(0)
        val desiredDraft = if (draft != null) {
            draftScroll.measure(widthSpec, MeasureSpec.makeMeasureSpec(draftBudget, MeasureSpec.AT_MOST))
            draftScroll.measuredHeight
        } else 0
        val size = ImeSurfaceLayout.resolve(preferredKeys, desiredDraft, available, dp(220))
        if (keys.measuredHeight != size.keyboard) keys.measure(widthSpec, MeasureSpec.makeMeasureSpec(size.keyboard, MeasureSpec.EXACTLY))
        if (draft != null && draftScroll.measuredHeight != size.draft) {
            draftScroll.measure(widthSpec, MeasureSpec.makeMeasureSpec(size.draft, MeasureSpec.EXACTLY))
        }
        var measuredHeight = keys.measuredHeight + (if (draft != null) draftScroll.measuredHeight else 0) + paddingBottom
        // cam302: measure extra children (camera overlay) so onLayout can
        // give them a real size; host height stays keyboard-driven when a
        // keyboard exists (overlay fills that height, never 0x0/WRAP).
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            if (child === keys || child === draftScroll) continue
            child.measure(widthSpec, MeasureSpec.makeMeasureSpec(measuredHeight.coerceAtLeast(available), MeasureSpec.EXACTLY))
            if (measuredHeight == 0) measuredHeight = child.measuredHeight
        }
        setMeasuredDimension(width, measuredHeight)
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        val draftHeight = if (draft != null) draftScroll.measuredHeight else 0
        if (draft != null) draftScroll.layout(0, 0, width, draftHeight)
        keyboard?.let { it.layout(0, draftHeight, width, draftHeight + it.measuredHeight) }
        // Camera fix (a278cam): extra children added directly to this host (the in-IME camera
        // overlay, MATCH_PARENT x MATCH_PARENT from showCameraOcrOverlay)
        // were previously never measured or laid out, so they sat at
        // 0x0 / unpositioned despite being "topmost". Measure/layout any
        // such child to fill the host. Keyboard/draft children keep the
        // existing path above.
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            if (child === keyboard || child === draftScroll) continue
            child.measure(
                MeasureSpec.makeMeasureSpec(maxOf(0, width - paddingLeft - paddingRight), MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(maxOf(0, height - paddingTop - paddingBottom), MeasureSpec.EXACTLY),
            )
            child.layout(paddingLeft, paddingTop, paddingLeft + child.measuredWidth, paddingTop + child.measuredHeight)
        }
        if (resetDraftScroll) {
            draftScroll.scrollTo(0, 0)
            resetDraftScroll = false
        }
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
}
