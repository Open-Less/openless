package com.openless.app

import android.content.Context
import android.view.MotionEvent
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.platform.createLifecycleAwareWindowRecomposer
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.setViewTreeLifecycleOwner
import androidx.savedstate.SavedStateRegistryController
import androidx.savedstate.SavedStateRegistryOwner
import androidx.savedstate.setViewTreeSavedStateRegistryOwner
import com.openless.app.mainui.compose.designsystem.OpenLessVoiceControls

/** One owner per visible attachment, not per service. Never save an editor or a pending gesture. */
private class VoiceWindowOwner : SavedStateRegistryOwner {
    override val lifecycle = LifecycleRegistry(this)
    private val controller = SavedStateRegistryController.create(this)
    override val savedStateRegistry get() = controller.savedStateRegistry

    init {
        controller.performAttach()
        controller.performRestore(null)
        lifecycle.currentState = Lifecycle.State.CREATED
    }
}

internal class ComposeImeVoiceControls(
    context: Context,
    private val onGesture: (ImeVoiceGesture) -> Unit,
) : ImeVoiceControls(context) {
    private var model by mutableStateOf<ImeVoiceControlState?>(null)
    private var owner: VoiceWindowOwner? = null
    private var content: ComposeView? = null

    override fun render(state: ImeVoiceControlState) {
        model = state
    }

    override fun onVisibilityAggregated(isVisible: Boolean) {
        super.onVisibilityAggregated(isVisible)
        if (isVisible && isAttachedToWindow) mount() else unmount()
    }

    override fun onDetachedFromWindow() {
        unmount()
        super.onDetachedFromWindow()
    }

    private fun mount() {
        if (owner != null) return
        val window = VoiceWindowOwner()
        owner = window
        val view = ComposeView(context).apply {
            setViewTreeLifecycleOwner(window)
            setViewTreeSavedStateRegistryOwner(window)
            // The IME decor is not a ComponentActivity. Do not install owners on it or
            // let the default window recomposer look there for an Activity lifecycle.
            setParentCompositionContext(createLifecycleAwareWindowRecomposer(lifecycle = window.lifecycle))
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                val state = model ?: return@setContent
                val actions = state.actions
                // Cancel a held key or pointer on target/command changes, not on audio frames.
                key(actions) {
                    val send: (ImeVoiceGesture) -> Unit = { gesture ->
                        if (owner === window && isShown && windowVisibility == VISIBLE &&
                            model?.actions == actions && actions.accepts(gesture)) {
                            onGesture(gesture)
                        }
                    }
                    OpenLessVoiceControls(
                        dark = state.dark,
                        label = state.label,
                        cancelLabel = if (state.english) "Cancel dictation" else "取消听写",
                        levelLabel = if (state.english) "Microphone level" else "麦克风音量",
                        processingLabel = state.processingLabel,
                        level = state.level,
                        enabled = actions.enabled,
                        finishing = actions.canFinish,
                        cancellable = actions.canCancel,
                        // STARTING allows tap-to-finish. Only a non-null level (even zero)
                        // confirms capture. Read the slot at release, even before recomposition.
                        microphone = Modifier.voiceSwipes(actions, recording = { model?.level != null }, send = send),
                        onToggle = { send(ImeVoiceGesture.TAP) },
                        onCancel = { send(ImeVoiceGesture.CANCEL) },
                    )
                }
            }
        }
        content = view
        addView(view, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        window.lifecycle.currentState = Lifecycle.State.RESUMED
    }

    private fun unmount() {
        val window = owner ?: return
        owner = null
        window.lifecycle.currentState = Lifecycle.State.DESTROYED
        content?.let { view ->
            view.disposeComposition()
            removeView(view)
        }
        content = null
    }

    // A second finger must not activate the adjacent cancel button or finish a tap.
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.pointerCount == 1) return super.dispatchTouchEvent(event)
        val cancel = MotionEvent.obtain(event)
        try {
            cancel.action = MotionEvent.ACTION_CANCEL
            super.dispatchTouchEvent(cancel)
        } finally {
            cancel.recycle()
        }
        return true
    }
}

/** Leave normal clicks to the fork. After it yields to movement, resolve the
 * original keyboard's gesture from the final coordinates, never a move preview. */
private fun Modifier.voiceSwipes(
    actions: ImeVoiceActions,
    recording: () -> Boolean,
    send: (ImeVoiceGesture) -> Unit,
): Modifier {
    if (!actions.enabled) return this
    return pointerInput(actions) {
        val slop = viewConfiguration.touchSlop
        val threshold = maxOf(slop, 28.dp.toPx())
        awaitEachGesture {
            val down = awaitFirstDown(pass = PointerEventPass.Initial)
            var moved = false
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val change = event.changes.singleOrNull() ?: break
                if (change.id != down.id || change.isConsumed) break
                val delta = change.position - down.position
                if (delta.getDistance() > slop) moved = true
                if (change.changedToUp()) {
                    if (moved) {
                        // Close the adapter's Initial-pass release gate before ButtonCore's Main pass.
                        change.consume()
                        resolveVoiceGesture(delta.x, delta.y, threshold, recording = recording(),
                            cloud = actions.mode == ImeVoiceMode.CLOUD_NOTE)?.let(send)
                    }
                    break
                }
            }
        }
    }
}
