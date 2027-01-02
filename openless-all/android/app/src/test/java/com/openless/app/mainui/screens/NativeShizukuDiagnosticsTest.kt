package com.openless.app.mainui.screens

import android.app.Activity
import android.os.Handler
import android.os.Looper
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.ArrayDeque
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],manifest=Config.NONE)
class NativeShizukuDiagnosticsTest {
    private class Worker:Executor {
        val tasks=ArrayDeque<Runnable>()
        override fun execute(command:Runnable){tasks.addLast(command)}
        fun runOne(){val thread=Thread(tasks.removeFirst());thread.start();thread.join(2000);assertFalse(thread.isAlive)}
    }
    @Test fun slowBinderReadCannotBlockMainQueueAndReceivesOnlyApplicationContext(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val executor=Executors.newSingleThreadExecutor()
            val entered=CountDownLatch(1);val release=CountDownLatch(1)
            val replies=mutableListOf<NativeShizukuDiagnostics.Status>()
            val reader=NativeShizukuDiagnostics(owner.get(),executor,{context->
                assertNotSame(Looper.getMainLooper(),Looper.myLooper())
                assertSame(owner.get().applicationContext,context)
                entered.countDown();check(release.await(2,TimeUnit.SECONDS))
                "{\"state\":\"Authorized\",\"accessibility\":{\"operational\":true}}"
            }){reply->assertSame(Looper.getMainLooper(),Looper.myLooper());replies+=reply.getOrThrow()}
            try {
                reader.refresh();assertTrue(entered.await(2,TimeUnit.SECONDS))
                var marker=false
                Handler(Looper.getMainLooper()).post{marker=true}
                shadowOf(Looper.getMainLooper()).idle()
                assertTrue(marker);assertTrue(replies.isEmpty())
                release.countDown();executor.submit{}.get(2,TimeUnit.SECONDS)
                shadowOf(Looper.getMainLooper()).idle()
                assertEquals(listOf(NativeShizukuDiagnostics.Status("Authorized",true)),replies)
            } finally {release.countDown();reader.close();executor.shutdownNow()}
        }
    }
    @Test fun refreshBurstsAreCoalescedAndStaleReadCannotOverwriteTheNewestStatus(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val worker=Worker();var reads=0;val replies=mutableListOf<String>()
            val reader=NativeShizukuDiagnostics(owner.get(),worker,{
                reads++;"{\"state\":\"${if(reads==1)"NotRunning" else "Authorized"}\"}"
            }){replies+=it.getOrThrow().state}
            repeat(50){reader.refresh()}
            assertEquals(1,worker.tasks.size)
            worker.runOne();shadowOf(Looper.getMainLooper()).idle()
            assertTrue(replies.isEmpty());assertEquals(1,worker.tasks.size)
            worker.runOne();shadowOf(Looper.getMainLooper()).idle()
            assertEquals(2,reads);assertEquals(listOf("Authorized"),replies)
            reader.close()
        }
    }
    @Test fun closingDropsQueuedReadsAndAlreadyPostedRepliesWithoutTouchingDeadViews(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val worker=Worker();var reads=0;var updates=0
            val reader=NativeShizukuDiagnostics(owner.get(),worker,{reads++;"{\"state\":\"NotInstalled\"}"}){updates++}
            reader.refresh();reader.close();worker.runOne();shadowOf(Looper.getMainLooper()).idle()
            assertEquals(0,reads);assertEquals(0,updates)
            val second=NativeShizukuDiagnostics(owner.get(),worker,{reads++;"{\"state\":\"Authorized\"}"}){updates++}
            second.refresh();worker.runOne();second.close();shadowOf(Looper.getMainLooper()).idle()
            assertEquals(1,reads);assertEquals(0,updates)
            second.refresh();assertTrue(worker.tasks.isEmpty())
        }
    }
    @Test fun readFailuresCompleteOnMainAndDoNotPoisonLaterRefreshes(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val worker=Worker();var fail=true;val successes=mutableListOf<Boolean>()
            val reader=NativeShizukuDiagnostics(owner.get(),worker,{
                if(fail)error("binder unavailable") else "{\"state\":\"NotRunning\"}"
            }){assertSame(Looper.getMainLooper(),Looper.myLooper());successes+=it.isSuccess}
            reader.refresh();worker.runOne();shadowOf(Looper.getMainLooper()).idle()
            fail=false;reader.refresh();worker.runOne();shadowOf(Looper.getMainLooper()).idle()
            assertEquals(listOf(false,true),successes)
            reader.close()
        }
    }
}
