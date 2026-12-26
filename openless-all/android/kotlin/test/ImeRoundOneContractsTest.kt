package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeRoundOneContractsTest {
    @Test fun hundredOffersMapOnlyLatestOncePerFrame() {
        val frames=mutableListOf<() -> Unit>(); val mapped=mutableListOf<Int>()
        val box=ImeFrameMailbox<Int>({frames.add(it)},{mapped.add(it)})
        repeat(100) { box.offer(it); assertEquals(1,box.pendingCount) }
        assertEquals(1,frames.size); assertTrue(mapped.isEmpty())
        frames.removeAt(0)()
        assertEquals(listOf(99),mapped);assertEquals(99L,box.replaced);assertEquals(1L,box.applies)
        assertEquals(0,box.pendingCount)
    }
    @Test fun cancelledFrameCannotDrainNewGenerationOrApplyAfterDetach() {
        val frames=mutableListOf<() -> Unit>(); val applied=mutableListOf<Int>()
        val box=ImeFrameMailbox<Int>({frames.add(it)},{applied.add(it)})
        box.offer(1);box.cancel();box.offer(2)
        frames[0]();assertTrue(applied.isEmpty());assertEquals(1,box.pendingCount)
        frames[1]();assertEquals(listOf(2),applied)
    }
    @Test fun reentrantOfferBelongsToNextFrame() {
        val frames=mutableListOf<() -> Unit>(); val applied=mutableListOf<Int>()
        lateinit var box:ImeFrameMailbox<Int>
        box=ImeFrameMailbox({frames.add(it)},{applied.add(it);if(it==1)box.offer(2)})
        box.offer(1);frames[0]();assertEquals(listOf(1),applied)
        frames[1]();assertEquals(listOf(1,2),applied)
    }
    private data class Row(val identity:ImeCandidateIdentity,val enabled:Boolean=true)
    private fun row(text:String,source:String="local",slot:String=text,handle:Int=1)=Row(ImeCandidateIdentity(text,source,slot,handle))
    @Test fun lateSourceCannotInsertBeforeExposedRowsAndNewCompositionResets() {
        val lease=ImeExposureLease<Row>{it.identity}
        val a=row("甲");val b=row("乙");val cloud=row("云","cloud")
        lease.offer("c",listOf(a,b)){it.copy(enabled=false)}
        assertEquals(listOf(a,b,cloud),lease.offer("c",listOf(a,cloud,b)){it.copy(enabled=false)})
        assertEquals(listOf(cloud,b),lease.offer("new",listOf(cloud,b)){it.copy(enabled=false)})
    }
    @Test fun equalTextDifferentSourceAndHandleNeverShareAuthority() {
        val lease=ImeExposureLease<Row>{it.identity}
        val old=row("同词",handle=1);val cloud=row("同词","cloud",handle=2)
        lease.offer("c",listOf(old)){it.copy(enabled=false)}
        val next=lease.offer("c",listOf(cloud)){it.copy(enabled=false)}
        assertEquals(2,next.size);assertFalse(next[0].enabled);assertTrue(next[1].enabled)
        assertEquals(1,next[0].identity.commitHandle);assertEquals(2,next[1].identity.commitHandle)
    }
    @Test fun providerMustExplicitlyRetainPresentationToRefreshHandle() {
        val lease=ImeExposureLease<Row>{it.identity}
        val old=row("词",slot="slot:词",handle=1);val fresh=row("词",slot="slot:词",handle=7)
        lease.offer("c",listOf(old)){it.copy(enabled=false)}
        assertEquals(listOf(fresh),lease.offer("c",listOf(fresh)){it.copy(enabled=false)})
    }
    @Test fun missingHitStillRegistersPhysicalPointerAndDisablesSpecials() {
        val effects=mutableListOf<ImeTouchArbiter.Effect>();val a=ImeTouchArbiter{effects.add(it)}
        val p=ImeTouchArbiter.Policy(8f,26f,18f,38f,48f,14f,200,40)
        a.down(1,ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.FUNCTION),p,0f,0f,0,hit=false)
        a.down(2,ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.DELETE),p,100f,100f,10)
        a.up(1,false);a.move(2,100f,0f,100);a.tick(1000);a.up(2)
        assertEquals(1,effects.count{it.action==ImeTouchArbiter.Action.TAP})
        assertTrue(effects.none{it.action in listOf(ImeTouchArbiter.Action.CLEAR,ImeTouchArbiter.Action.DELETE_ONE)})
    }
    @Test fun invalidReleaseCancelsDragAndClearRatherThanFinishing() {
        for(clear in listOf(false,true)) {
            val effects=mutableListOf<ImeTouchArbiter.Effect>();val a=ImeTouchArbiter{effects.add(it)}
            val p=ImeTouchArbiter.Policy(8f,26f,18f,38f,48f,14f,200,40)
            a.down(1,ImeTouchArbiter.Behavior(ImeTouchArbiter.Kind.DELETE),p,100f,100f,0)
            a.move(1,if(clear)100f else 0f,if(clear)0f else 100f,10);a.up(1,false)
            assertTrue(effects.none{it.action in listOf(ImeTouchArbiter.Action.CLEAR,ImeTouchArbiter.Action.DELETE_FINISH)})
        }
    }
}
