package com.openless.app

import android.animation.ValueAnimator
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.platform.createLifecycleAwareWindowRecomposer
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.setViewTreeLifecycleOwner
import androidx.savedstate.SavedStateRegistryController
import androidx.savedstate.SavedStateRegistryOwner
import androidx.savedstate.setViewTreeSavedStateRegistryOwner
import com.openless.app.mainui.compose.designsystem.OpenLessAccessibilityPreferences
import com.openless.app.mainui.compose.designsystem.OpenLessAppearance
import com.openless.app.mainui.compose.designsystem.OpenLessImeControls
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessTheme

/** A slot is one independently attached region, never one composition per letter. */
internal object ComposeImeControls : ImeControlFactory {
    override fun create(context: Context, palette: ImePalette): ImeControlSlot =
        KeyboardSlot(context, palette.surface == ImePalette.resolve(true).surface)
}

// The IME decor isn't a ComponentActivity. An attachment has no saved input to
// restore and never exports a saved-state bundle to the next editing session.
private class KeyboardOwner : SavedStateRegistryOwner {
    override val lifecycle = LifecycleRegistry(this)
    private val controller = SavedStateRegistryController.create(this)
    override val savedStateRegistry get() = controller.savedStateRegistry

    init {
        controller.performAttach()
        controller.performRestore(null)
        lifecycle.currentState = Lifecycle.State.CREATED
    }
}

@OptIn(androidx.compose.ui.ExperimentalComposeUiApi::class)
private class KeyboardSlot(context: Context, private val dark: Boolean) : ImeControlSlot(context) {
    private var owner: KeyboardOwner? = null
    private var content by mutableStateOf<ImeControlContent?>(null)
    private var generation by mutableLongStateOf(0L)
    private var reduced by mutableStateOf(!ValueAnimator.areAnimatorsEnabled())

    override fun render(content: ImeControlContent) { this.content = content }

    override fun cancelInteractions() {
        // Invalidate immediately, including the frame before Compose disposes
        // a pending long press or an armed hardware key on a cached input view.
        generation++
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        val attachment = KeyboardOwner()
        owner = attachment
        val view = ComposeView(context).apply {
            isSaveEnabled = false
            setViewTreeLifecycleOwner(attachment)
            setViewTreeSavedStateRegistryOwner(attachment)
            // Don't resolve a window recomposer against the ownerless IME decor.
            setParentCompositionContext(createLifecycleAwareWindowRecomposer(lifecycle = attachment.lifecycle))
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
            setContent {
                val ticket = generation
                val tokens = androidx.compose.runtime.remember(reduced) {
                    OpenLessMochiAdapter.tokens(OpenLessAppearance(
                        dark = dark,
                        accessibility = OpenLessAccessibilityPreferences(reduceMotion = reduced, flatDark = dark),
                    ), backdropAvailable = false)
                }
                OpenLessTheme(tokens) {
                    key(ticket) {
                        this@KeyboardSlot.content?.let { model ->
                            OpenLessImeControls(model) {
                                owner === attachment && generation == ticket && isShown && windowVisibility == VISIBLE
                            }
                        }
                    }
                }
            }
        }
        addView(view, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        syncVisibility()
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        syncVisibility()
    }

    override fun onVisibilityAggregated(isVisible: Boolean) {
        super.onVisibilityAggregated(isVisible)
        syncVisibility()
    }

    private fun syncVisibility() {
        val current = owner ?: return
        if (isShown && windowVisibility == VISIBLE) {
            reduced = !ValueAnimator.areAnimatorsEnabled()
            current.lifecycle.currentState = Lifecycle.State.RESUMED
        } else if (current.lifecycle.currentState != Lifecycle.State.CREATED) {
            cancelInteractions()
            current.lifecycle.currentState = Lifecycle.State.CREATED
        }
    }

    override fun onDetachedFromWindow() {
        val previous = owner
        owner = null
        cancelInteractions()
        (getChildAt(0) as? ComposeView)?.disposeComposition()
        previous?.lifecycle?.currentState = Lifecycle.State.DESTROYED
        removeAllViews()
        super.onDetachedFromWindow()
    }
}
