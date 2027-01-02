package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeTouchArbiterTest {
    private val effects = mutableListOf<ImeTouchArbiter.Effect>()
    private val arbiter = ImeTouchArbiter { effects.add(it) }
    private val policy = ImeTouchArbiter.Policy(8f,26f,18f,38f,48f,14f,500,40)
    private fun down(id:Int=7,kind:ImeTouchArbiter.Kind=ImeTouchArbiter.Kind.TEXT) = arbiter.down(id,
        ImeTouchArbiter.Behavior(kind,kind==ImeTouchArbiter.Kind.TEXT,kind==ImeTouchArbiter.Kind.TEXT,
            kind==ImeTouchArbiter.Kind.TEXT || kind==ImeTouchArbiter.Kind.SPACE),policy,100f,100f,0)
    private fun actions(action:ImeTouchArbiter.Action) = effects.filter { it.action==action }
    @Test fun exactTwentyDpStepsRoundTripAndReleaseOnlyOnce() {
        arbiter.down(7, ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.DELETE),
            policy.copy(deleteEnter = 20f, step = 20f), 100f, 100f, 0)
        listOf(19,20,39,40,60,59,21,19,20).forEachIndexed { i, distance ->
            arbiter.move(7,100f-distance,100f,i+1L)
        }
        arbiter.up(7)
        assertEquals(listOf(1,2,3,2,1,0,1), actions(ImeTouchArbiter.Action.DELETE_PREVIEW).map { it.value })
        assertEquals(1, actions(ImeTouchArbiter.Action.DELETE_FINISH).single().value)
        assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty())
    }
    @Test fun lastMultiTouchReleaseMayStartANewSinglePointerStreamReentrantly() {
        lateinit var owner: ImeTouchArbiter
        fun press(id: Int) = owner.down(id, ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.TEXT), policy, 0f, 0f, 0)
        owner = ImeTouchArbiter { if (it.action == ImeTouchArbiter.Action.TAP && it.pointer == 2) press(3) }
        press(1); press(2); owner.up(1); owner.up(2)
        assertFalse(owner.session(3)!!.multi)
        owner.cancel()
        assertFalse(owner.active)
    }
    @Test fun tapAndStaleTimerAreIdempotent(){down();arbiter.up(7);arbiter.up(7);arbiter.tick(2000);assertEquals(1,actions(ImeTouchArbiter.Action.TAP).size)}
    @Test fun diagonalFastReleaseKeepsTheOriginalLetter() {
        down(); arbiter.move(7,124f,70f,15); arbiter.up(7)
        assertEquals(1,actions(ImeTouchArbiter.Action.TAP).size)
        assertTrue(actions(ImeTouchArbiter.Action.SECONDARY).isEmpty())
    }
    @Test fun edgeJitterCannotAccumulateIntoGlide() {
        val trace = ImeGlideBuffer()
        repeat(100) { trace.add(.10f,.3f,'q'); trace.add(.14f,.31f,'w') }
        assertFalse(trace.isGlide)
        trace.add(.23f,.3f,'e'); assertTrue(trace.isGlide)
        trace.add(.10f,.3f,'q'); assertTrue(trace.isGlide)
    }
    @Test fun keyLockDoesNotCommitDuringMove(){down();arbiter.move(7,112f,100f,10);assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty());arbiter.up(7);assertEquals(1,actions(ImeTouchArbiter.Action.TAP).size)}
    @Test fun swipeRetreatNeverFallsBackToTap(){down();arbiter.move(7,100f,60f,10);arbiter.move(7,100f,98f,20);arbiter.up(7);assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty());assertTrue(actions(ImeTouchArbiter.Action.SECONDARY).isEmpty())}
    @Test fun swipeCannotBeStolenByCursor(){down();arbiter.move(7,100f,60f,10);arbiter.move(7,250f,60f,20);arbiter.up(7);assertEquals(1,actions(ImeTouchArbiter.Action.SECONDARY).size);assertTrue(actions(ImeTouchArbiter.Action.CURSOR).isEmpty())}
    @Test fun cursorCannotBeStolenBySwipe(){down();arbiter.move(7,140f,100f,10);arbiter.move(7,154f,20f,20);arbiter.up(7);assertEquals(1,actions(ImeTouchArbiter.Action.CURSOR).single().value);assertTrue(actions(ImeTouchArbiter.Action.SECONDARY).isEmpty())}
    @Test fun cursorEntryAnchorsWithoutJumpAndKeepsFractions(){down(kind=ImeTouchArbiter.Kind.SPACE);arbiter.move(7,140f,100f,10);assertTrue(actions(ImeTouchArbiter.Action.CURSOR).isEmpty());repeat(56){arbiter.move(7,140f+(it+1)*.5f,100f,20L+it)};assertEquals(2,actions(ImeTouchArbiter.Action.CURSOR).sumOf{it.value});arbiter.up(7);assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty())}
    @Test fun cursorReversesWithoutLosingResidual(){down(kind=ImeTouchArbiter.Kind.SPACE);arbiter.move(7,140f,100f,10);arbiter.move(7,160f,100f,20);arbiter.move(7,140f,100f,30);assertEquals(0,actions(ImeTouchArbiter.Action.CURSOR).sumOf{it.value});assertEquals(0f,arbiter.session(7)!!.remainder,.0001f)}
    @Test fun feedbackIsPerGestureAndSemanticEvent(){down();repeat(30){arbiter.move(7,100f,50f,10L+it)};assertEquals(2,actions(ImeTouchArbiter.Action.FEEDBACK).size)}
    @Test fun deletePreviewBackToZeroDoesNotTap(){down(kind=ImeTouchArbiter.Kind.DELETE);arbiter.move(7,40f,100f,10);arbiter.move(7,100f,100f,20);arbiter.up(7);assertEquals(0,actions(ImeTouchArbiter.Action.DELETE_FINISH).single().value);assertTrue(actions(ImeTouchArbiter.Action.DELETE_ONE).isEmpty());assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty())}
    @Test fun cancelledPreviewOnlyReleasesLease(){down(kind=ImeTouchArbiter.Kind.DELETE);arbiter.move(7,40f,100f,10);arbiter.cancel();arbiter.up(7);assertEquals(1,actions(ImeTouchArbiter.Action.DELETE_CANCEL).size);assertTrue(actions(ImeTouchArbiter.Action.DELETE_FINISH).isEmpty())}
    @Test fun repeatCannotTurnIntoClearOrDragDelete(){down(kind=ImeTouchArbiter.Kind.DELETE);arbiter.tick(501);arbiter.move(7,20f,0f,520);arbiter.tick(2000);arbiter.up(7);assertEquals(1,actions(ImeTouchArbiter.Action.DELETE_ONE).size);assertTrue(actions(ImeTouchArbiter.Action.CLEAR).isEmpty());assertTrue(actions(ImeTouchArbiter.Action.DELETE_FINISH).isEmpty())}
    @Test fun slowRepeatDoesNotAccumulateBurst(){down(kind=ImeTouchArbiter.Kind.DELETE);arbiter.tick(501);arbiter.tick(5000);assertEquals(2,actions(ImeTouchArbiter.Action.DELETE_ONE).size)}
    @Test fun rapidDeleteTapsWithMinorUpwardDriftEachEmitOnce() {
        repeat(12) {
            down(kind = ImeTouchArbiter.Kind.DELETE)
            arbiter.move(7, 101f, 89f, 20)
            arbiter.up(7)
        }
        assertEquals(12, actions(ImeTouchArbiter.Action.TAP).size)
        assertTrue(actions(ImeTouchArbiter.Action.CLEAR).isEmpty())
    }
    @Test fun heldDeleteCanApproachOffsetHintDiagonally() {
        down(kind = ImeTouchArbiter.Kind.DELETE)
        arbiter.move(7, 100f, 90f, 120)
        arbiter.tick(501)
        arbiter.move(7, 84f, 87f, 520, clearHit = ImeTouchArbiter.ClearHit.BELOW)
        arbiter.tick(600)
        assertEquals(1, actions(ImeTouchArbiter.Action.DELETE_ONE).size)
        arbiter.move(7, 76f, 40f, 620, clearHit = ImeTouchArbiter.ClearHit.INSIDE)
        arbiter.up(7, clearHit = ImeTouchArbiter.ClearHit.INSIDE)
        assertEquals(1, actions(ImeTouchArbiter.Action.CLEAR).size)
    }
    @Test fun clearOnlyOnRelease(){
        armClear()
        assertTrue(actions(ImeTouchArbiter.Action.CLEAR).isEmpty())
        arbiter.up(7, clearHit = ImeTouchArbiter.ClearHit.INSIDE)
        assertEquals(1,actions(ImeTouchArbiter.Action.CLEAR).size)
    }
    private fun armClear() {
        down(kind = ImeTouchArbiter.Kind.DELETE)
        arbiter.tick(501)
        assertEquals(1, actions(ImeTouchArbiter.Action.DELETE_ONE).size)
        effects.clear()
        arbiter.move(7, 100f, 80f, 520, clearHit = ImeTouchArbiter.ClearHit.BELOW)
        arbiter.tick(650)
        assertTrue(actions(ImeTouchArbiter.Action.DELETE_ONE).isEmpty())
        arbiter.move(7, 100f, 0f, 660, clearHit = ImeTouchArbiter.ClearHit.INSIDE)
        assertEquals(ImeTouchArbiter.State.DELETE_CLEAR, arbiter.session(7)?.state)
    }
    private fun assertNoDelete() {
        assertTrue(effects.none { it.action in setOf(ImeTouchArbiter.Action.CLEAR, ImeTouchArbiter.Action.TAP,
            ImeTouchArbiter.Action.DELETE_ONE, ImeTouchArbiter.Action.DELETE_FINISH) })
    }
    @Test fun shortUpSwipeNeverArmsEvenWithAStaleTarget() {
        down(kind = ImeTouchArbiter.Kind.DELETE)
        arbiter.move(7, 100f, 0f, 10, clearHit = ImeTouchArbiter.ClearHit.INSIDE)
        assertEquals(ImeTouchArbiter.State.SUPPRESSED, arbiter.session(7)?.state)
        arbiter.up(7, clearHit = ImeTouchArbiter.ClearHit.INSIDE)
        assertTrue(actions(ImeTouchArbiter.Action.CLEAR_PREVIEW).isEmpty())
        assertNoDelete()
    }

    @Test fun clearReturnsToKey() {
        armClear(); arbiter.move(7, 100f, 100f, 670, clearHit = ImeTouchArbiter.ClearHit.BELOW)
        assertEquals(ImeTouchArbiter.State.SUPPRESSED, arbiter.session(7)?.state)
        arbiter.up(7); assertNoDelete()
    }
    @Test fun clearTurnsLeftWhileStillAboveThreshold() {
        armClear(); arbiter.move(7, 0f, 40f, 670)
        assertEquals(ImeTouchArbiter.State.SUPPRESSED, arbiter.session(7)?.state)
        arbiter.move(7, 100f, 0f, 680, clearHit = ImeTouchArbiter.ClearHit.INSIDE)
        arbiter.up(7, clearHit = ImeTouchArbiter.ClearHit.INSIDE); assertNoDelete()
    }
    @Test fun clearChecksFinalCoordinatesEvenWithoutMove() {
        armClear(); arbiter.up(7, true, ImeTouchArbiter.ClearHit.OUTSIDE); assertNoDelete()
    }
    @Test fun cancelArmedClearIsZeroWrite() {
        armClear(); arbiter.cancel(); arbiter.up(7); assertNoDelete()
    }
    @Test fun twoThumbsTerminateInEventOrderNotPointerOrder(){down(17);down(3);assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty());arbiter.tick(900);arbiter.up(3);arbiter.up(17);assertEquals(listOf(3,17),actions(ImeTouchArbiter.Action.TAP).map{it.pointer});assertTrue(actions(ImeTouchArbiter.Action.POPUP).isEmpty())}
    @Test fun multiCycleCannotStartSpecialAfterOtherFingerLifts(){down(17);down(3);arbiter.up(3);arbiter.move(17,100f,0f,600);arbiter.tick(900);arbiter.up(17);assertEquals(2,actions(ImeTouchArbiter.Action.TAP).size);assertTrue(actions(ImeTouchArbiter.Action.SECONDARY).isEmpty())}
    @Test fun popupExcludesLateFingerAndNoPromotion(){down(17);arbiter.tick(501);down(3);arbiter.up(17);arbiter.move(3,200f,100f,700);arbiter.up(3);assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty());assertEquals(1,actions(ImeTouchArbiter.Action.CHOICE).size)}
    @Test fun popupOutOfCancelBandHasNoCommit(){down();arbiter.tick(501);arbiter.move(7,400f,400f,600,false,-1);arbiter.up(7);assertTrue(actions(ImeTouchArbiter.Action.CHOICE).none{it.value>=1000})}
    @Test fun holdBudgetCannotBeRegainedByReturning(){down();arbiter.move(7,112f,100f,10);arbiter.move(7,100f,100f,20);arbiter.tick(501);assertTrue(actions(ImeTouchArbiter.Action.POPUP).isEmpty())}
    @Test fun equalTimestampUpBeatsHold(){down();arbiter.tick(500);arbiter.up(7);assertTrue(actions(ImeTouchArbiter.Action.POPUP).isEmpty());assertEquals(1,actions(ImeTouchArbiter.Action.TAP).size)}
    @Test fun outsideSuppressesUntilUp(){down();arbiter.move(7,-100f,100f,10,false);arbiter.move(7,100f,100f,20);arbiter.up(7);assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty())}
    @Test fun cancelThenPointerReuseGetsNewToken(){down();val token=arbiter.session(7)!!.token;arbiter.cancel();down();assertTrue(arbiter.session(7)!!.token>token);arbiter.up(7);assertEquals(1,actions(ImeTouchArbiter.Action.TAP).size)}
    @Test fun allActiveStatesCancelWithoutNewText(){for(kind in ImeTouchArbiter.Kind.entries){down(kind=kind);arbiter.cancel();arbiter.tick(2000);arbiter.up(7)};assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty())}
    @Test fun repeatBackpressureRejectsStaleAckAndNeverQueuesBurst(){
        val output=mutableListOf<ImeTouchArbiter.Effect>()
        val reducer=ImeTouchArbiter(false){output.add(it)}
        reducer.down(7,ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.DELETE),policy,100f,100f,0)
        reducer.tick(501);repeat(100){reducer.tick(600L+it*100)}
        val first=output.single{it.action==ImeTouchArbiter.Action.DELETE_ONE}
        reducer.acknowledgeRepeat(7,first.token,first.value);reducer.tick(20000)
        assertEquals(2,output.count{it.action==ImeTouchArbiter.Action.DELETE_ONE})
        reducer.acknowledgeRepeat(7,first.token,first.value);reducer.tick(21000)
        assertEquals(2,output.count{it.action==ImeTouchArbiter.Action.DELETE_ONE})
        reducer.cancel();reducer.tick(30000);assertFalse(reducer.active)
    }
    @Test fun suspendingACursorDragNeverFinishesOrResumesIt() {
        arbiter.down(7,ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.SPACE, cursor=true),policy,100f,100f,0)
        arbiter.move(7,160f,100f,10)
        arbiter.move(7,240f,100f,11)
        assertTrue(actions(ImeTouchArbiter.Action.CURSOR).isNotEmpty())
        effects.clear()
        arbiter.suspendCursor()
        arbiter.move(7,240f,100f,20)
        arbiter.up(7)
        assertTrue(actions(ImeTouchArbiter.Action.CURSOR).isEmpty())
        assertTrue(actions(ImeTouchArbiter.Action.TAP).isEmpty())
    }
    @Test fun fractionalScrollSlowAndReverse(){val f=ImeFractionalMotion();assertEquals(2,(1..20).sumOf{f.consume(.125f)});assertEquals(.5f,f.remainder,0f);assertEquals(-2,(1..20).sumOf{f.consume(-.125f)});assertEquals(0f,f.remainder,0f);f.consume(.4f);f.reset();assertEquals(0f,f.remainder,0f)}
}
