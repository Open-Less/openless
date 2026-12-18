package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Rect
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeGesturesModesReplayTest {
    @Test fun numberRowAndToolbarOrderVisibilityAreRealNativeViews(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val c=activity.get();val prefs=c.getSharedPreferences("openless_ime_ui",0)
            prefs.edit().putBoolean("ime_number_row",true).putString("ime_toolbar_order","voice,system,kaomoji").putString("ime_toolbar_hidden","kaomoji,settings,numbers,language").commit()
            var voice=0
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{}, {},{false},{},onToolbarVoice={voice++})
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            assertNotNull(panel.findViewWithTag<View>("ime-key-top_number_0"));assertNull(header.findViewWithTag<View>("ime-toolbar-kaomoji"))
            assertNull(panel.findViewWithTag<View>("ime-toolbar-voice"))
            val button=panel.findViewWithTag<View>("ime-toolbar-system");assertEquals(0,(button.parent as android.view.ViewGroup).indexOfChild(button));button.performClick();assertEquals(0,voice)
            prefs.edit().putBoolean("ime_number_row",false).commit();panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false);assertNull(panel.findViewWithTag<View>("ime-key-top_number_0"))
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun independentLetterGesturesCoexistAndCanBeDisabled() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putBoolean("ime_letter_cursor", true).putBoolean("ime_swipe_symbols", true)
                .putBoolean("ime_long_press_symbols", true).putInt("ime_hold_delay", 250).commit()
            val actions = mutableListOf<ImeKeyAction>(); val moves = mutableListOf<Int>()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), { actions.add(it) }, {}, { false }, {}, onCursorMove = { moves.add(it) })
            c.setContentView(panel, android.view.ViewGroup.LayoutParams(1080, 900)); shadowOf(Looper.getMainLooper()).idle()
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY)); panel.layout(0, 0, 1080, 900)
            val key = panel.findViewWithTag<View>("ime-key-letters_r1_c1")
            val rect = Rect(0, 0, key.width, key.height); panel.offsetDescendantRectToMyCoords(key, rect)
            shadowOf(Looper.getMainLooper()).idle()
            var time = 100L
            fun touch(action: Int, dx: Float = 0f, dy: Float = 0f) {
                panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY)); panel.layout(0, 0, 1080, 900)
                time += 20
                val e = MotionEvent.obtain(100, time, action, rect.exactCenterX() + dx, rect.exactCenterY() + dy, 0)
                panel.dispatchTouchEvent(e); e.recycle()
            }
            fun swipe(dx: Float, dy: Float) {
                touch(MotionEvent.ACTION_DOWN)
                // Cursor entry anchors at the threshold, without consuming entry displacement.
                if(dx != 0f) touch(MotionEvent.ACTION_MOVE, dx*.6f, dy)
                touch(MotionEvent.ACTION_MOVE, dx, dy); touch(MotionEvent.ACTION_UP, dx, dy)
            }
            touch(MotionEvent.ACTION_DOWN); touch(MotionEvent.ACTION_UP)
            assertEquals(listOf(ImeKeyAction.Text("q")), actions); actions.clear()
            swipe(110f, 0f); assertTrue(moves.isNotEmpty()); assertTrue(actions.isEmpty()); moves.clear()
            swipe(0f, -130f); assertEquals(listOf(ImeKeyAction.Text("1")), actions); actions.clear()
            touch(MotionEvent.ACTION_DOWN); shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(300)); touch(MotionEvent.ACTION_UP)
            assertEquals(listOf(ImeKeyAction.Text("1")), actions); actions.clear()
            prefs.edit().putBoolean("ime_letter_cursor", false).putBoolean("ime_swipe_symbols", false).putBoolean("ime_long_press_symbols", false).commit()
            shadowOf(Looper.getMainLooper()).idle()
            swipe(110f, 0f); swipe(0f, -130f)
            touch(MotionEvent.ACTION_DOWN); shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(300)); touch(MotionEvent.ACTION_UP)
            assertEquals(List(3) { ImeKeyAction.Text("q") }, actions); assertTrue(moves.isEmpty())
            for (disabled in listOf("ime_letter_cursor", "ime_swipe_symbols", "ime_long_press_symbols")) {
                prefs.edit().putBoolean("ime_letter_cursor", true).putBoolean("ime_swipe_symbols", true)
                    .putBoolean("ime_long_press_symbols", true).putBoolean(disabled, false).commit()
                shadowOf(Looper.getMainLooper()).idle(); actions.clear(); moves.clear()
                swipe(110f, 0f)
                assertEquals(if (disabled == "ime_letter_cursor") listOf(ImeKeyAction.Text("q")) else emptyList<ImeKeyAction>(), actions)
                assertEquals(disabled != "ime_letter_cursor", moves.isNotEmpty()); actions.clear()
                swipe(0f, -130f)
                assertEquals(listOf(ImeKeyAction.Text(if (disabled == "ime_swipe_symbols") "q" else "1")), actions); actions.clear()
                touch(MotionEvent.ACTION_DOWN); shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(300)); touch(MotionEvent.ACTION_UP)
                assertEquals(listOf(ImeKeyAction.Text(if (disabled == "ime_long_press_symbols") "q" else "1")), actions)
            }
            prefs.edit().putString("ime_letter_gesture_mode", "SwipeCursor").commit()
            assertEquals(ImeLetterGestureMode.NormalTap, ImeLetterGestureMode.read(prefs))
        }
    }

    @Test fun numberRowPreservesUniformLetterGeometryAndTextSize() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putBoolean("ime_number_row", true).commit()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, { false }, {})
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.CAPS_LOCK, "Enter", false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY)); panel.layout(0, 0, 1080, 900)
            val letters = (0..2).flatMap { row -> (0 until listOf(10, 9, 7)[row]).map { col -> panel.findViewWithTag<View>("ime-key-letters_r${row + 1}_c${col + 1}") } }
            assertTrue(letters.all { it.width == letters.first().width })
            val sizes = letters.map { key ->
                key.draw(Canvas(Bitmap.createBitmap(key.width, key.height, Bitmap.Config.ARGB_8888)))
                (key.javaClass.getDeclaredField("primaryPaint").apply { isAccessible = true }.get(key) as android.graphics.Paint).textSize
            }
            assertTrue(sizes.toString(), sizes.all { it == sizes.first() })
        }
    }

    @Test fun clearRequiresReleaseCancelNeverClearsAndModeSwitchCancelsOldPointer(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val c=activity.get();val prefs=c.getSharedPreferences("openless_ime_ui",0);prefs.edit().clear().commit()
            var clears=0;val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions.add(it)}, {},{false},{},acquireClearField={ {clears++; Unit} })
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));panel.layout(0,0,1080,900)
            var time=10L
            fun touch(id:String,action:Int,dx:Float=0f,dy:Float=0f){val key=panel.findViewWithTag<View>("ime-key-$id");val r=Rect(0,0,key.width,key.height);panel.offsetDescendantRectToMyCoords(key,r);time+=10;val e=MotionEvent.obtain(10,time,action,r.exactCenterX()+dx,r.exactCenterY()+dy,0);panel.dispatchTouchEvent(e);e.recycle()}
            touch("backspace",MotionEvent.ACTION_DOWN);touch("backspace",MotionEvent.ACTION_MOVE,dy=-70f);assertEquals(0,clears);touch("backspace",MotionEvent.ACTION_CANCEL,dy=-70f);assertEquals(0,clears)
            touch("backspace",MotionEvent.ACTION_DOWN);touch("backspace",MotionEvent.ACTION_MOVE,dy=-70f);touch("backspace",MotionEvent.ACTION_UP,dy=-70f);assertEquals(1,clears);assertTrue(actions.isEmpty())
            touch("letters_r1_c1",MotionEvent.ACTION_DOWN);prefs.edit().putString("ime_letter_gesture_mode","SwipeCursor").commit();shadowOf(Looper.getMainLooper()).idle();touch("letters_r1_c1",MotionEvent.ACTION_UP);assertTrue(actions.isEmpty())
        }finally{activity.pause().stop().destroy()}
    }
    private fun layoutT9(panel: View) {
        imePresentationFrame()
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY))
        panel.layout(0,0,1080,900)
    }
    @Test fun t9DeleteReleaseClearsOnceAndCancelDoesNotDelete(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val c=activity.get();var clears=0;val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions.add(it)}, {},{false},{},acquireClearField={ {clears++; Unit} })
            c.setContentView(panel);panel.setExperimentalT9(true,emptyList());layoutT9(panel);val delete=panel.findViewWithTag<View>("ime-t9-delete")
            fun touch(action:Int,y:Float){val event=MotionEvent.obtain(10,20,action,20f,y,0);delete.dispatchTouchEvent(event);event.recycle()}
            touch(MotionEvent.ACTION_DOWN,30f);touch(MotionEvent.ACTION_MOVE,-40f);assertEquals(0,clears);touch(MotionEvent.ACTION_CANCEL,-40f);assertEquals(0,clears);assertTrue(actions.isEmpty())
            touch(MotionEvent.ACTION_DOWN,30f);touch(MotionEvent.ACTION_UP,-40f);assertEquals(1,clears);assertTrue(actions.isEmpty())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun t9FarOutsideSurfaceUpCannotClearOrTap() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val actions=mutableListOf<ImeKeyAction>();var clears=0
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions.add(it)},{},{false},{},acquireClearField={ {clears++;Unit} })
            c.setContentView(panel);panel.setExperimentalT9(true,emptyList());layoutT9(panel)
            val delete=panel.findViewWithTag<View>("ime-t9-delete")
            for ((action,y) in listOf(MotionEvent.ACTION_DOWN to 30f,MotionEvent.ACTION_MOVE to -20000f,MotionEvent.ACTION_UP to -20000f)) {
                val e=MotionEvent.obtain(10,20,action,20f,y,0);delete.dispatchTouchEvent(e);e.recycle()
            }
            assertEquals(0,clears);assertTrue(actions.isEmpty())
        }
    }
    @Test fun t9HistoricalExcursionCannotRegainRepeatByReturningToDownPoint() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions.add(it)},{},{false},{})
            c.setContentView(panel);panel.setExperimentalT9(true,emptyList());layoutT9(panel)
            val delete=panel.findViewWithTag<View>("ime-t9-delete")
            val now=android.os.SystemClock.uptimeMillis()
            val down=MotionEvent.obtain(now,now,MotionEvent.ACTION_DOWN,30f,30f,0);delete.dispatchTouchEvent(down);down.recycle()
            val move=MotionEvent.obtain(now,now+10,MotionEvent.ACTION_MOVE,70f,30f,0)
            move.addBatch(now+20,30f,30f,1f,1f,0);assertEquals(1,move.historySize);delete.dispatchTouchEvent(move);move.recycle()
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(1200));assertTrue(actions.isEmpty())
            val cancel=MotionEvent.obtain(now,now+1300,MotionEvent.ACTION_CANCEL,30f,30f,0);delete.dispatchTouchEvent(cancel);cancel.recycle()
        }
    }
    @Test fun t9DeleteCancelsWhenSecondPointerLiftsFirst() = t9MultiPointerCancel(activeLiftsFirst=false)
    @Test fun t9DeleteCancelsWhenActivePointerLiftsFirst() = t9MultiPointerCancel(activeLiftsFirst=true)
    private fun t9MultiPointerCancel(activeLiftsFirst:Boolean){
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();var clears=0;var words=0;val actions=mutableListOf<ImeKeyAction>()
            val gestures=mutableListOf<Triple<Int,Boolean,Boolean>>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions.add(it)}, {},{false},{},
                acquireClearField={ {clears++; Unit} },onDeleteWord={words++},onDeleteGesture={steps,finish,cancel->gestures.add(Triple(steps,finish,cancel));true})
            c.setContentView(panel);panel.setExperimentalT9(true,emptyList());layoutT9(panel)
            val delete=panel.findViewWithTag<View>("ime-t9-delete")
            var time=10L
            fun touch(action:Int,ids:List<Int>,x:Float=delete.width/2f,y:Float=delete.height/2f){
                val properties=ids.map { id->MotionEvent.PointerProperties().apply{this.id=id;toolType=MotionEvent.TOOL_TYPE_FINGER} }.toTypedArray()
                val coordinates=ids.map { MotionEvent.PointerCoords().apply{this.x=x;this.y=y;pressure=1f;size=1f} }.toTypedArray()
                time+=10
                val event=MotionEvent.obtain(10,time,action,ids.size,properties,coordinates,0,0,1f,1f,0,0,0,0)
                delete.dispatchTouchEvent(event);event.recycle()
            }
            // Cover a pending repeat, a live left-delete preview, and an armed clear.
            for(mode in listOf("hold","swipe","clear")){
                gestures.clear();actions.clear()
                touch(MotionEvent.ACTION_DOWN,listOf(7))
                if(mode=="swipe")touch(MotionEvent.ACTION_MOVE,listOf(7),x=-100f)
                if(mode=="clear")touch(MotionEvent.ACTION_MOVE,listOf(7),y=-100f)
                if(mode=="swipe")assertTrue(gestures.any{!it.second})
                touch(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT),listOf(7,11))
                if(mode=="swipe")assertEquals(Triple(0,true,true),gestures.last())
                val afterCancel=gestures.toList()
                shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(2))
                val liftedIndex=if(activeLiftsFirst)0 else 1
                touch(MotionEvent.ACTION_POINTER_UP or (liftedIndex shl MotionEvent.ACTION_POINTER_INDEX_SHIFT),listOf(7,11))
                val remaining=listOf(if(activeLiftsFirst)11 else 7)
                touch(MotionEvent.ACTION_MOVE,remaining,x=-200f)
                touch(MotionEvent.ACTION_MOVE,remaining,y=-200f)
                touch(MotionEvent.ACTION_UP,remaining,y=-200f)
                assertEquals(afterCancel,gestures);assertEquals(0,clears);assertEquals(0,words);assertTrue(actions.isEmpty())
            }
            touch(MotionEvent.ACTION_DOWN,listOf(7));touch(MotionEvent.ACTION_UP,listOf(7))
            assertEquals(listOf(ImeKeyAction.Backspace),actions)
        }
    }
    @Test fun lateRecognitionCannotEraseNewerStrokes() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val outputs = mutableListOf<List<List<Pair<Float,Float>>>>()
            val view = ImeHandwritingView(owner.get()) { outputs.add(it) }
            view.layout(0, 0, 200, 100)
            for (y in listOf(20f, 70f)) for ((action, x) in listOf(0 to 20f, 1 to 180f)) {
                val e = MotionEvent.obtain(1, 20, action, x, y, 0); view.dispatchTouchEvent(e); e.recycle()
            }
            assertEquals(2, outputs.last().size)
            view.setInk(outputs.first()) // Delayed recognition of the first pen-up.
            view.backstroke()
            assertEquals(1, outputs.last().size)
            view.setInk(emptyList()) // Committing/clearing still removes all ink.
            assertFalse(view.backstroke())
        }
    }
    @Test fun displayBrushNeverChangesRecognitionCoordinatesAndCancelDropsStroke(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val c=activity.get();val prefs=c.getSharedPreferences("openless_ime_ui",0)
            val outputs=mutableListOf<List<List<Pair<Float,Float>>>>()
            for(width in listOf(1,8)){
                prefs.edit().putInt("ime_ink_width",width).putInt("ime_ink_color",0xffa33b36.toInt()).putBoolean("ime_ink_fade",true).commit()
                val view=ImeHandwritingView(c){outputs.add(it)};c.setContentView(view);view.layout(0,0,200,100)
                fun touch(action:Int,time:Long,x:Float,y:Float){val e=MotionEvent.obtain(1,time,action,x,y,0);view.dispatchTouchEvent(e);e.recycle()}
                touch(MotionEvent.ACTION_DOWN,10,20f,20f);touch(MotionEvent.ACTION_MOVE,20,100f,50f);touch(MotionEvent.ACTION_UP,100,180f,80f)
                val field=view.javaClass.getDeclaredField("display").apply{isAccessible=true}
                val samples=(field.get(view) as List<*>).first() as List<*>
                val widths=samples.map{sample->sample!!.javaClass.getDeclaredField("width").apply{isAccessible=true}.getFloat(sample)}
                assertTrue(widths.all{it.isFinite()&&it>0});assertNotEquals(widths.first(),widths.last())
                view.draw(Canvas(Bitmap.createBitmap(200,100,Bitmap.Config.ARGB_8888)))
                touch(MotionEvent.ACTION_DOWN,110,30f,30f);touch(MotionEvent.ACTION_CANCEL,120,40f,40f)
            }
            assertEquals(2,outputs.size);assertEquals(outputs[0],outputs[1]);assertEquals(listOf(.1f to .1f,.5f to .25f,.9f to .4f),outputs[0].single())
        }finally{activity.pause().stop().destroy()}
    }
}
