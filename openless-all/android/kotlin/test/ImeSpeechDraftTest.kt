package com.openless.app

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/** Real JNI/Core mailbox + actual production Kotlin coordinator, using DraftOnly admission.
 * Retired preedit/word writers stay cfg(test)-only in Rust, never enabled through JNI.
 * Only ASR/provider input is deterministic; backend event/pipeline coverage is in Core tests. */
class ImeSpeechDraftTest {
    @Before fun load(){ val p=System.getenv("IME_LIVE_JNI_LIBRARY");assumeTrue(!p.isNullOrEmpty());System.load(requireNotNull(p)) }
    private class Fixture(val gate:CountDownLatch?=null,val polish:String?="最终润色。"):AutoCloseable {
        @Volatile var handle=""
        val ready=CountDownLatch(1)
        val requests=AtomicInteger()
        val claimed=CountDownLatch(1)
        val completed=CountDownLatch(1)
        val allowed=java.util.concurrent.atomic.AtomicBoolean(true)
        val frames=LinkedBlockingQueue<ImeSpeechFrame>()
        fun call(op:String,p:JSONObject=JSONObject()):JSONObject=JSONObject(OpenLessNative.nativeImeActorLiveCall(op,handle,p.toString()))
        val model=ImeSpeechDraft(11,OpenLessNative::nativeImeActorLiveCall,{op,payload->
            val v=when(op){
                "ime_speech_create"->{val created=JSONObject(OpenLessNative.nativeImeActorLiveCall("speech_create","","{\"enabled\":true,\"generation\":11}"));check(created.getString("writer")=="draft_only");handle=created.getString("handle");created}
                "ime_speech_poll"->call("speech_poll")
                "ime_speech_polish"->{
                    val claim=call("speech_claim");check(claim.getBoolean("ok"));requests.incrementAndGet();claimed.countDown()
                    gate?.await(8,TimeUnit.SECONDS)
                    call("speech_result",JSONObject().put("text",polish?:JSONObject.NULL)).also { completed.countDown() }
                }
                else->error(op)
            }
            JSONObject().put("ok",true).put("value",v).toString()
        },{frames.offer(it)},ready={ready.countDown()},allowed={allowed.get()})
        init {check(ready.await(10,TimeUnit.SECONDS))}
        fun await(predicate:(ImeSpeechFrame)->Boolean):ImeSpeechFrame {
            val deadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(12)
            while(System.nanoTime()<deadline){val f=frames.poll(1,TimeUnit.SECONDS)?:continue;if(predicate(f))return f}
            error("speech render timeout")
        }
        override fun close(){gate?.countDown();model.close()}
    }
    @Test fun privateFieldChangeRevokesFinalProviderAdmission(){
        Fixture().use {f->
            f.call("speech_partial",JSONObject().put("text","私密草稿"));f.await{it.target=="私密草稿"}
            f.allowed.set(false)
            f.model.finalText("不得上传")
            assertEquals(0,f.requests.get())
            assertFalse(f.call("speech_claim").getBoolean("ok"))
            f.model.close()
        }
    }
    @Test fun realJniPartialsRewritesAndSingleFinalPolish(){
        Fixture().use {f->
            assertTrue(f.call("speech_partial",JSONObject().put("text","你好Rust👨‍👩‍👧‍👦")).getBoolean("ok"))
            val first=f.await{it.target=="你好 Rust👨‍👩‍👧‍👦" && it.text==it.target};assertEquals(0,f.requests.get());assertEquals(first.target,first.text)
            f.call("speech_partial",JSONObject().put("text","改写中文,🙂"));f.await{it.target=="改写中文，🙂"}
            f.model.finalText("改写中文,🙂");f.model.finalText("重复松手")
            val final=f.await{it.settled};assertEquals("最终润色。",final.text);assertEquals(1,f.requests.get())
            assertFalse(f.call("speech_claim").getBoolean("ok"))
        }
    }
    @Test fun realJniDraftOnlyRejectsEveryRetiredLeaseOperation(){
        Fixture().use {f->
            fun evidence(document:String,start:Int,end:Int,ownedStart:Int,ownedEnd:Int,owned:Boolean)=JSONObject()
                .put("editor_generation",11).put("speech_session",99).put("document",document)
                .put("selection",org.json.JSONArray().put(start).put(end))
                .put("owned_range",org.json.JSONArray().put(ownedStart).put(ownedEnd)).put("native_owned",owned)
            val initial=evidence("甲乙",1,1,1,1,false)
            f.call("speech_partial",JSONObject().put("text","草稿"));f.await{it.text=="草稿"}
            for(op in listOf("speech_lease_acquire","speech_lease_plan","speech_lease_ack")) {
                assertEquals("draft_only",f.call(op,JSONObject().put("evidence",initial).put("text","草稿").put("finish",false)).getString("error"))
                assertFalse(f.model.lease(op,initial,"草稿",false))
            }
            // The public native mailbox must not expose the cfg(test)-only legacy writer.
            val legacy=JSONObject(OpenLessNative.nativeImeActorLiveCall("speech_create","","{\"enabled\":true,\"generation\":11,\"draft_only\":false}"))
            assertFalse(legacy.getBoolean("ok"))
            f.model.revoke()
            assertFalse(f.model.lease("speech_lease_plan",initial,"草稿",false))
            assertFalse(f.model.lease("speech_lease_acquire",initial))
        }
    }
    @Test fun realJniTimeoutKeepsDraftAndDiscardsLateProviderResult(){
        Fixture(CountDownLatch(1)).use {f->
            f.call("speech_partial",JSONObject().put("text","👩🏽‍💻草稿"))
            f.model.finalText("👩🏽‍💻草稿")
            val settled=f.await{it.settled};assertEquals("👩🏽‍💻草稿",settled.text)
            f.gate!!.countDown();assertTrue(f.completed.await(10,TimeUnit.SECONDS))
            val late=f.call("speech_poll")
            assertEquals(settled.text,late.getString("text"));assertTrue(late.isNull("suggestion"));assertEquals(1,f.requests.get())
            assertTrue(settled.timedOut);assertFalse(f.call("speech_claim").getBoolean("ok"))
        }
    }
    @Test fun realJniDraftOnlyNeverPublishesLegacyWordAlternatives(){
        Fixture(polish=null).use { f->
            val words=org.json.JSONArray().put(JSONObject().put("start",2).put("end",4).put("original","北京").put("alternatives",org.json.JSONArray().put("背景").put("北平市")))
            f.model.finalText("北京北京",words)
            val frame=f.await{it.settled};assertEquals("北京北京",frame.text);assertTrue(frame.words.isEmpty())
            fun choose(revision:Long)=f.call("speech_nbest_choose",JSONObject().put("revision",revision.toString()).put("word",0).put("alternative",2).put("preview_only",true))
            assertEquals("draft_only",choose(frame.revision).getString("error"))
            assertEquals("draft_only",f.call("speech_nbest_finish").getString("error"))
            assertEquals("北京北京",f.call("speech_poll").getString("text"))
            f.model.revoke()
            val final=f.await{it.revoked&&it.words.isEmpty()}
            assertEquals("draft_only",choose(final.revision).getString("error"))
        }
    }
    @Test fun realJniCursorMoveRevokeAndCloseNeverReviveOwner(){
        Fixture(CountDownLatch(1)).use {f->
            f.model.finalText("本地草稿");assertTrue(f.claimed.await(10,TimeUnit.SECONDS))
            f.model.revoke();val revoked=f.await{it.revoked};assertEquals("本地草稿",revoked.target)
            f.gate!!.countDown();assertTrue(f.completed.await(10,TimeUnit.SECONDS))
            val frame=f.call("speech_poll");assertEquals("本地草稿",frame.getString("target"));assertTrue(frame.getBoolean("revoked"));assertTrue(frame.isNull("suggestion"))
            assertFalse(f.call("speech_claim").getBoolean("ok"));assertEquals(1,f.requests.get());f.model.close()
        }
    }
}
