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

/** Real JNI/Core mailbox + actual production Kotlin coordinator. Only ASR/provider input is
 * deterministic; full backend event/pipeline coverage is in Core tests. No fake JSON Core. */
class ImeSpeechDraftTest {
    @Before fun load(){ val p=System.getenv("IME_LIVE_JNI_LIBRARY");assumeTrue(!p.isNullOrEmpty());System.load(requireNotNull(p)) }
    private class Fixture(val gate:CountDownLatch?=null,val polish:String?="最终润色。"):AutoCloseable {
        @Volatile var handle=""
        val ready=CountDownLatch(1)
        val requests=AtomicInteger()
        val claimed=CountDownLatch(1)
        val allowed=java.util.concurrent.atomic.AtomicBoolean(true)
        val frames=LinkedBlockingQueue<ImeSpeechFrame>()
        fun call(op:String,p:JSONObject=JSONObject()):JSONObject=JSONObject(OpenLessNative.nativeImeActorLiveCall(op,handle,p.toString()))
        val model=ImeSpeechDraft(11,OpenLessNative::nativeImeActorLiveCall,{op,payload->
            val v=when(op){
                "ime_speech_create"->{val created=JSONObject(OpenLessNative.nativeImeActorLiveCall("speech_create","","{\"enabled\":true,\"generation\":11}"));assertEquals("draft_only",created.getString("writer"));handle=created.getString("handle");created}
                "ime_speech_poll"->call("speech_poll")
                "ime_speech_polish"->{
                    val claim=call("speech_claim");check(claim.getBoolean("ok"));requests.incrementAndGet();claimed.countDown()
                    gate?.await(8,TimeUnit.SECONDS)
                    call("speech_result",JSONObject().put("text",polish?:JSONObject.NULL))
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
    @Test fun realJniDraftOnlyRejectsLegacyWriterAndEveryLeaseOperation(){
        Fixture().use {f->
            // The production mailbox admits only DraftOnly. Legacy writer coverage lives
            // in native cfg(test) tests and cannot be enabled through the JNI protocol.
            val legacy=JSONObject(OpenLessNative.nativeImeActorLiveCall("speech_create","","{\"enabled\":true,\"generation\":11,\"draft_only\":false}"))
            assertFalse(legacy.getBoolean("ok"));assertEquals("disabled_or_busy",legacy.getString("error"))
            val evidence=JSONObject().put("editor_generation",11).put("speech_session",99).put("document","甲乙")
                .put("selection",org.json.JSONArray().put(1).put(1))
                .put("owned_range",org.json.JSONArray().put(1).put(1)).put("native_owned",false)
            f.call("speech_partial",JSONObject().put("text","草稿"));val before=f.await{it.text=="草稿"}
            for(op in listOf("speech_lease_acquire","speech_lease_plan","speech_lease_ack")) {
                val reply=f.call(op,JSONObject().put("evidence",evidence).put("text","草稿").put("finish",false))
                assertFalse(op,reply.getBoolean("ok"));assertEquals(op,"draft_only",reply.getString("error"))
                assertFalse(op,f.model.lease(op,evidence,"草稿",false))
            }
            val after=f.call("speech_poll")
            assertEquals(before.revision.toString(),after.getString("revision"));assertEquals("草稿",after.getString("text"))
            assertFalse(after.getBoolean("revoked"));assertEquals(0,f.requests.get())
            f.model.revoke();f.await{it.revoked}
            assertFalse(f.model.lease("speech_lease_acquire",evidence))
        }
    }
    @Test fun realJniDraftOnlyTimeoutRetainsDraftAndDiscardsLatePolish(){
        Fixture(CountDownLatch(1)).use {f->
            f.call("speech_partial",JSONObject().put("text","👩🏽‍💻草稿"))
            f.model.finalText("👩🏽‍💻草稿")
            assertTrue(f.claimed.await(5,TimeUnit.SECONDS))
            val settled=f.await{it.settled};assertEquals("👩🏽‍💻草稿",settled.text)
            assertTrue(f.call("speech_poll").getBoolean("timed_out"))
            f.frames.clear();f.gate!!.countDown();val late=f.await{it.settled}
            assertEquals(settled.text,late.text);assertEquals(settled.target,late.target)
            assertEquals(settled.revision,late.revision);assertNull(late.suggestion);assertTrue(late.words.isEmpty())
            assertEquals(1,f.requests.get());assertFalse(f.call("speech_claim").getBoolean("ok"))
        }
    }
    @Test fun realJniDraftOnlyHidesWordAlternativesAndRejectsLegacyChoices(){
        Fixture(polish=null).use { f->
            val words=org.json.JSONArray().put(JSONObject().put("start",2).put("end",4).put("original","北京").put("alternatives",org.json.JSONArray().put("背景").put("北平市")))
            f.model.finalText("北京北京",words)
            val frame=f.await{it.settled};assertEquals("北京北京",frame.text);assertTrue(frame.words.isEmpty())
            for(op in listOf("speech_nbest_choose","speech_nbest_finish")) {
                val reply=f.call(op,JSONObject().put("revision",frame.revision.toString()).put("word",0).put("alternative",2).put("preview_only",true))
                assertFalse(op,reply.getBoolean("ok"));assertEquals(op,"draft_only",reply.getString("error"))
            }
            val unchanged=f.call("speech_poll")
            assertEquals(frame.revision.toString(),unchanged.getString("revision"))
            assertEquals(frame.text,unchanged.getString("text"));assertEquals(0,unchanged.getJSONArray("words").length())
            f.model.revoke();val final=f.await{it.revoked}
            assertTrue(final.words.isEmpty());assertEquals(frame.text,final.text)
            val rejected=f.call("speech_nbest_choose",JSONObject().put("revision",final.revision.toString()).put("word",0).put("alternative",1).put("preview_only",true))
            assertFalse(rejected.getBoolean("ok"));assertEquals("draft_only",rejected.getString("error"))
        }
    }
    @Test fun realJniDraftOnlyRevokeAndCloseNeverReviveOwner(){
        Fixture(CountDownLatch(1)).use {f->
            f.model.finalText("本地草稿");assertTrue(f.claimed.await(5,TimeUnit.SECONDS))
            f.model.revoke();val revoked=f.await{it.revoked};assertEquals("本地草稿",revoked.text)
            f.frames.clear();f.gate!!.countDown();val frame=f.await{it.revoked&&it.settled}
            assertEquals(revoked.text,frame.text);assertEquals(revoked.target,frame.target)
            assertEquals(revoked.revision,frame.revision);assertNull(frame.suggestion);assertTrue(frame.words.isEmpty())
            assertEquals(1,f.requests.get());assertFalse(f.call("speech_claim").getBoolean("ok"))
            assertFalse(f.call("speech_partial",JSONObject().put("text","不得复活")).getBoolean("ok"))
            f.model.close()
        }
    }
}
