package com.openless.app.mainui.compose.assembly

import androidx.activity.OnBackPressedCallback
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.layout
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.PointerInputModifierNode
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.IntSize
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.openless.app.mainui.compose.designsystem.LocalBackButtonHit
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.motion.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlin.math.abs

/** A visible page publishes its most specific action. Null means the existing Activity reducer. */
private class BackTarget(val slide: Slide?, val pop: Boolean, val action: () -> (() -> Unit)?)
private val LocalTargetOwner = staticCompositionLocalOf<ShellBackOwner?> { null }
private val LocalSlide = staticCompositionLocalOf<Slide?> { null }
private val LocalFront = compositionLocalOf { true }

private class Slide(enter: Boolean) {
    var fraction by mutableFloatStateOf(if (enter) 1f else 0f)
    var entering by mutableStateOf(enter)

    suspend fun move(to: Float, millis: Int) {
        val curve = if (to == 1f) CubicBezierEasing(.28f, .08f, .22f, 1f)
        else CubicBezierEasing(.22f, 1f, .36f, 1f)
        animate(fraction, to, animationSpec = tween(millis, easing = curve)) { value, _ -> fraction = value }
    }
}

/** Only the shell owns a dispatcher callback. A later modal callback still wins at the dispatcher. */
private class ShellBackOwner(
    val dispatcher: OnBackPressedDispatcher,
    private val scope: CoroutineScope,
    val imeVisible: () -> Boolean,
    val hideIme: () -> Unit,
) : OnBackPressedCallback(true) {
    var target by mutableStateOf<BackTarget?>(null)
    var buttonDown: PointerId? = null
    var buttonRelease: PointerId? = null
    var reduced = false
    var active = true
    private var settling: Job? = null
    private var dragging: BackTarget? = null
    private var release: BackTarget? = null
    private var busy by mutableStateOf(false)
    val blockInput: Boolean get() = busy || target?.slide?.entering == true

    fun invalidate() {
        buttonDown = null
        buttonRelease = null
        settling?.cancel()
        settling = null
        dragging = null
        release = null
        busy = false
        target?.slide?.takeUnless { it.entering }?.fraction = 0f
    }

    fun canBegin(page: BackTarget) = active && page === target && page.pop && !busy &&
        dragging == null && page.slide?.entering != true && !imeVisible()

    fun claim(page: BackTarget) { dragging = page }
    fun owns(page: BackTarget) = dragging === page && target === page && active && !imeVisible()

    fun finish(page: BackTarget, commit: Boolean) {
        if (dragging !== page) return
        if (commit && owns(page)) {
            // Use the same dispatcher as the icon, so a modal mounted during tracking has first refusal.
            release = page
            try { dispatcher.onBackPressed() } finally { release = null }
        }
        if (dragging === page) {
            dragging = null
            settle(page, pop = false)
        }
    }

    override fun handleOnBackPressed() {
        val page = target
        if (!active || busy || page?.slide?.entering == true) return
        if (dragging != null && dragging !== release) return
        if (imeVisible()) { hideIme(); return }
        if (page == null) { delegate(); return }
        dragging = null
        settle(page, pop = true)
    }

    private fun settle(page: BackTarget, pop: Boolean) {
        busy = true
        settling = scope.launch {
            val slide = page.slide
            if (slide != null && page.pop && !reduced) {
                if (pop) slide.move(1f, 320) else slide.move(0f, 280)
            }
            if (pop && active && target === page && !imeVisible()) {
                val action = page.action()
                if (action != null) action() else delegate()
                // Fence duplicate key/semantics releases until the new target is composed.
                withFrameNanos { }
            }
            // The host can legitimately decline navigation (e.g. mutation in flight).
            if (target === page) slide?.fraction = 0f
            busy = false
        }
    }

    private fun delegate() {
        isEnabled = false
        try { dispatcher.onBackPressed() } finally { isEnabled = true }
    }
}

@Composable
internal fun LocalBack(enabled: Boolean, pop: Boolean = false, action: (() -> Unit)?) {
    val owner = LocalTargetOwner.current ?: return
    if (!enabled || !LocalFront.current) return
    val slide = LocalSlide.current
    val latest by rememberUpdatedState(action)
    DisposableEffect(owner, slide, pop, action == null) {
        val target = BackTarget(slide, pop) { latest }
        owner.target = target
        onDispose {
            if (owner.target === target) {
                owner.invalidate()
                owner.target = null
            }
        }
    }
}

@Composable
internal fun ShellStage(content: @Composable () -> Unit) {
    val host = LocalView.current.findViewTreeOnBackPressedDispatcherOwner()
    if (host == null) { content(); return }
    val keyboard = LocalSoftwareKeyboardController.current
    val ime = WindowInsets.ime
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val owner = remember(host, scope, ime, density, keyboard) {
        ShellBackOwner(host.onBackPressedDispatcher, scope, { ime.getBottom(density) > 0 }, { keyboard?.hide() })
    }
    val reduced = OpenLessTheme.tokens.motion.reduced
    val focused = LocalWindowInfo.current.isWindowFocused
    SideEffect {
        if (!focused || owner.reduced != reduced) owner.invalidate()
        owner.reduced = reduced
        owner.active = focused && host.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)
    }
    val windowFocused by rememberUpdatedState(focused)
    DisposableEffect(host, owner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> owner.active = windowFocused
                Lifecycle.Event.ON_STOP, Lifecycle.Event.ON_DESTROY -> {
                    owner.active = false
                    owner.invalidate()
                }
                else -> Unit
            }
        }
        host.lifecycle.addObserver(observer)
        host.onBackPressedDispatcher.addCallback(host, owner)
        onDispose {
            owner.invalidate()
            owner.remove()
            host.lifecycle.removeObserver(observer)
        }
    }
    CompositionLocalProvider(LocalTargetOwner provides owner, LocalBackButtonHit provides MarkBackHit(owner)) {
        Box(Modifier.fillMaxSize().clipToBounds().edgeReturn(owner)) {
            content()
            // Prevent another control (including an exposed source row) from taking a new down
            // between the release decision and host acknowledgement. Never cover the Portal.
            if (owner.blockInput) Box(Modifier.matchParentSize().pointerInput(Unit) {})
        }
    }
}

// Only the actual Back hit path participates. The stage sees all fingers, so a
// release needs its approval before the adapter's observer runs in Initial.
private data class MarkBackHit(val owner: ShellBackOwner) : ModifierNodeElement<BackHitNode>() {
    override fun create() = BackHitNode(owner)
    override fun update(node: BackHitNode) { node.owner = owner }
}

private class BackHitNode(var owner: ShellBackOwner) : Modifier.Node(), PointerInputModifierNode {
    override fun interceptOutOfBoundsChildEvents() = true
    override fun onPointerEvent(pointerEvent: PointerEvent, pass: PointerEventPass, bounds: IntSize) {
        if (pass != PointerEventPass.Initial) return
        val change = pointerEvent.changes.singleOrNull() ?: return
        if (change.changedToDown()) {
            owner.buttonDown = change.id
            owner.buttonRelease = null
        } else if (change.changedToUp()) {
            if (owner.buttonRelease != change.id) change.consume()
            owner.buttonRelease = null
        }
    }
    override fun onCancelPointerInput() = Unit
}

private fun Modifier.edgeReturn(owner: ShellBackOwner) = pointerInput(owner) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        owner.buttonDown = null
        owner.buttonRelease = null
        if (down.isConsumed || currentEvent.changes.size != 1) return@awaitEachGesture
        val page = owner.target ?: return@awaitEachGesture
        val slide = page.slide
        val imeAtDown = owner.imeVisible()
        val canDrag = slide != null && owner.canBegin(page) && size.width >= MotionTokens.EdgeBackEdgeZoneDp * density
        awaitPointerEvent(PointerEventPass.Final)
        val fromBack = owner.buttonDown == down.id
        if (!canDrag && !fromBack) return@awaitEachGesture
        val controller = if (canDrag) OpenLessEdgeBackController(EdgeBackConfig.fromDensity(
            size.width.toFloat(), density, commitDisplacementFraction = .28f, commitVelocityPxPerSecond = 450f * density,
        )) else null
        val id = down.id.value
        var pose = controller?.let { it.begin(it.initialState(), id, down.position.x) }
        var dragCandidate = pose?.isTracking == true
        var claimed = false
        try {
            while (fromBack || dragCandidate) {
                // Only the non-yielding Back reserves every move in Main. All other
                // controls still have first refusal until the stage claims the drag.
                val event = awaitPointerEvent(if (claimed || fromBack) PointerEventPass.Initial else PointerEventPass.Main)
                // A second finger may never reach Back. Leaving without approving
                // its eventual UP vetoes the tap, without consuming the other finger.
                val change = event.changes.singleOrNull() ?: break
                if (change.id != down.id || change.isConsumed || !change.position.x.isFinite() || !change.position.y.isFinite()) break
                val delta = change.position - down.position
                if (fromBack && (owner.buttonDown != down.id || !owner.active || owner.target !== page ||
                        owner.blockInput || owner.imeVisible() != imeAtDown)) break
                if (fromBack && !claimed && !change.pressed) {
                    if (change.changedToUp() && event.type == PointerEventType.Release) owner.buttonRelease = down.id
                    break
                }
                if (!dragCandidate || controller == null || pose == null || slide == null) continue
                if (!claimed) {
                    if (!owner.canBegin(page) || !change.pressed) break
                    if (delta.x < 0f || abs(delta.y) > viewConfiguration.touchSlop) {
                        // Retire only the drag. A small left jitter can still be a tap.
                        dragCandidate = false
                        continue
                    }
                    if (delta.x <= viewConfiguration.touchSlop) continue
                    owner.claim(page)
                    claimed = true
                }
                if (!owner.owns(page)) break
                if (!change.pressed) {
                    // Compose cancellation can look like Up, but is consumed or has no real Release.
                    if (!change.changedToUp() || event.type != PointerEventType.Release) break
                    change.consume()
                    pose = controller.end(pose, id)
                    owner.finish(page, pose.decision == EdgeBackDecision.COMMIT)
                    break
                }
                change.consume()
                val elapsed = (change.uptimeMillis - change.previousUptimeMillis).coerceAtLeast(1L)
                val speed = (change.position.x - change.previousPosition.x) * 1000f / elapsed
                pose = controller.update(pose, id, change.position.x, speed)
                if (!owner.reduced) slide.fraction = pose.progress
            }
        } finally {
            owner.buttonDown = null
            if (claimed && controller != null && pose != null && pose.isTracking) {
                controller.cancel(pose, id, EdgeBackCancelReason.POINTER_CANCEL)
                owner.finish(page, commit = false)
            }
        }
    }
}

/** One progress value for both surfaces. No routing state or service ownership lives here. */
@Composable
internal fun ShellLevel(
    open: Boolean,
    push: Boolean,
    returnOnly: Boolean = false,
    sourceKey: Any? = null,
    sourceMenuOpen: Boolean = false,
    fromFab: Boolean = false,
    source: @Composable () -> Unit,
    destination: @Composable () -> Unit,
) {
    val reduced = OpenLessTheme.tokens.motion.reduced
    val front = LocalFront.current
    // A replacement route is not a pop to the previous route's focused child.
    val focus = remember(sourceKey) { FocusRequester() }
    var hadFocus by remember(sourceKey) { mutableStateOf(false) }
    val prior = remember(sourceKey) { mutableStateOf(open) }
    // A page may have an interactive exit without a push. Only a pop target can move it.
    val slide = remember(sourceKey, open, push, returnOnly) {
        if (open && (push || returnOnly)) Slide(enter = push && !prior.value && !reduced) else null
    }
    val returning = !open && prior.value
    SideEffect { prior.value = open }
    LaunchedEffect(slide, reduced) {
        if (slide != null && slide.entering) {
            if (!reduced) slide.move(0f, 380) else slide.fraction = 0f
            slide.entering = false
        }
    }
    val childFocus = remember { FocusRequester() }
    val focusChild = open && !prior.value && (hadFocus || fromFab)
    val restoreSource = returning && hadFocus
    LaunchedEffect(sourceKey, open) {
        if (front && (focusChild || restoreSource)) {
            // Request after placement, not while the source is still excluded from layout.
            withFrameNanos { }
            if (focusChild) childFocus.requestFocus() else focus.requestFocus()
        }
    }
    Box(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalFront provides (front && !open)) {
            Box(primaryLayer(open).focusRequester(focus).focusProperties {
                if (open) onEnter = { cancelFocusChange() }
            }.onFocusChanged {
                // The FAB portal borrows focus before its destination opens.
                if (!open && front && !sourceMenuOpen) hadFocus = it.hasFocus
            }.focusRestorer().focusGroup().layout { measurable, constraints ->
                val child = measurable.measure(constraints)
                layout(child.width, child.height) {
                    // Keep composition and list state, but remove the covered page from traversal.
                    if (!open || (slide?.fraction ?: 0f) > 0f) child.place(0, 0)
                }
            }.drawWithContent {
                if (!open) drawContent() else {
                    val p = slide?.fraction ?: 0f
                    if (p > 0f) clipRect(right = size.width * p) {
                        translate(left = -.22f * size.width * (1f - p)) { this@drawWithContent.drawContent() }
                        drawRect(Color.Black, alpha = .06f * (1f - p))
                    }
                }
            }) { source() }
        }
        if (open) {
            CompositionLocalProvider(LocalSlide provides slide) {
                // The full-size hit surface shields the retained source, even through transparent pixels.
                Box(Modifier.fillMaxSize().focusRequester(childFocus).focusGroup().pointerInput(Unit) {}.graphicsLayer {
                    translationX = size.width * (slide?.fraction ?: 0f)
                }) { destination() }
            }
        }
    }
}