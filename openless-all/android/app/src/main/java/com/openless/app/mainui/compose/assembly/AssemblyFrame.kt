package com.openless.app.mainui.compose.assembly

import android.Manifest
import androidx.activity.OnBackPressedCallback
import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.*
import com.openless.app.mainui.compose.designsystem.*
import com.openless.app.mainui.compose.motion.*
import java.util.UUID
import kotlin.math.abs

@Composable
internal fun rememberMicrophoneRequest(report: (PreviewStatus) -> Unit): () -> Unit {
    val owner = LocalView.current.findViewTreeOnBackPressedDispatcherOwner() as? ActivityResultRegistryOwner
    val key = rememberSaveable { "openless.voice.${UUID.randomUUID()}" }
    val result by rememberUpdatedState(report)
    var launch by remember { mutableStateOf<(() -> Unit)?>(null) }
    DisposableEffect(owner, key) {
        val launcher = owner?.activityResultRegistry?.register(key, ActivityResultContracts.RequestPermission()) {
            result(if (it) PreviewStatus.PermissionGranted else PreviewStatus.PermissionDenied)
        }
        launch = launcher?.let { request -> { request.launch(Manifest.permission.RECORD_AUDIO) } }
        onDispose { launcher?.unregister() }
    }
    return {
        try {
            launch?.invoke() ?: report(PreviewStatus.PermissionUnavailable)
        } catch (_: RuntimeException) {
            report(PreviewStatus.PermissionUnavailable)
        }
    }
}

@Composable
internal fun Feedback(message: String) {
    val tokens = OpenLessTheme.tokens
    BasicText(message, Modifier.padding(horizontal = tokens.spacing.page).semantics {
        liveRegion = LiveRegionMode.Polite
    }, style = tokens.typography.footnote.copy(color = tokens.colors.contentPrimary))
}

@Composable
internal fun LocalBack(enabled: Boolean, action: () -> Unit) {
    if (!enabled) return
    val owner = LocalView.current.findViewTreeOnBackPressedDispatcherOwner() ?: return
    val current by rememberUpdatedState(action)
    DisposableEffect(owner) {
        val callback = object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() = current()
        }
        owner.onBackPressedDispatcher.addCallback(owner, callback)
        onDispose { callback.remove() }
    }
}

/** A null local handler delegates to the existing Activity (including History and FAB Back). */
@Composable
internal fun ChildPage(
    onBack: (() -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    val dispatcher = LocalView.current.findViewTreeOnBackPressedDispatcherOwner()?.onBackPressedDispatcher
    val back by rememberUpdatedState(onBack ?: { dispatcher?.onBackPressed(); Unit })
    LocalBack(onBack != null) { back() }
    val reduced = OpenLessTheme.tokens.motion.reduced
    var offset by remember { mutableFloatStateOf(0f) }
    Column(Modifier.fillMaxSize().pointerInput(reduced, onBack != null) {
        try {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                if (size.width <= 0) return@awaitEachGesture
                val controller = OpenLessEdgeBackController(EdgeBackConfig.fromDensity(size.width.toFloat(), density))
                val id = down.id.value
                var pose = controller.begin(controller.initialState(), id, down.position.x)
                var claimed = false
                while (pose.isTracking) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    val change = event.changes.singleOrNull() ?: break
                    if (change.id != down.id || change.isConsumed) break
                    val delta = change.position - down.position
                    if (!claimed) {
                        if (!change.pressed || abs(delta.y) > viewConfiguration.touchSlop || delta.x < 0f) break
                        if (delta.x < viewConfiguration.touchSlop) continue
                        claimed = true
                    }
                    change.consume()
                    val elapsed = (change.uptimeMillis - change.previousUptimeMillis).coerceAtLeast(1L)
                    val speed = (change.position.x - change.previousPosition.x) * 1000f / elapsed
                    if (change.pressed) {
                        pose = controller.update(pose, id, change.position.x, speed)
                        if (!reduced) offset = pose.displacementPx
                    } else {
                        pose = controller.end(pose, id)
                        if (pose.decision == EdgeBackDecision.COMMIT) back()
                        break
                    }
                }
                offset = if (pose.isTracking) {
                    controller.cancel(pose, id, EdgeBackCancelReason.POINTER_CANCEL).displacementPx
                } else 0f
            }
        } finally {
            offset = 0f
        }
    }.graphicsLayer { translationX = offset }) {
        Row(Modifier.fillMaxWidth()) {
            OpenLessSemanticButton(label = "Back", onClick = { back() })
            actions()
        }
        content()
    }
}
